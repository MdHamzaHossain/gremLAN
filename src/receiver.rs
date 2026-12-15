//! The laptop side: accept connections from paired devices and pass their input through the gate
//! to the injector. Everything a sender can do is decided here, on the receiving machine
//! (docs/THREAT_MODEL.md): who may connect (pinned keys), who may ask for input (capability),
//! whether input reaches the injector (`InputGate`), and what happens when anything ends.
//!
//! One thread per connection reads messages; one tick thread (`Receiver::tick`, every
//! `TICK`) ends expired grants, follows the lock state and updates the indicator. Both take the
//! same lock, so every decision sees one consistent state.
//!
//! What ends a session: the connection closing or failing, a malformed or unexpected message,
//! or `RECEIVE_TIMEOUT` of silence (the controller sends `KeepAlive` when idle). Whenever control
//! ends, every held key is released. Whenever a grant ends (expired, replaced, session over), its
//! holder is told `Ended`; `Leave` only gives up control for now, and the grant stays.

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gremlan_proto::{Control, Event, Message};
use gremlan_trust::{
    Capability, Channel, ChannelReader, ChannelWriter, Decision, DeviceKey, InputGate, PublicKey,
    SessionId, TrustStore,
};

/// How long the handshake may take before the connection is dropped (a peer that connects and
/// says nothing can't hold a thread forever).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Silence after which a session is ended. The controller sends `KeepAlive` well within this.
pub const RECEIVE_TIMEOUT: Duration = Duration::from_secs(15);

/// How often `tick` should run.
pub const TICK: Duration = Duration::from_millis(100);

/// Where input goes on this machine (uinput on Linux, a recorder in tests).
pub trait Injector: Send {
    fn inject(&mut self, event: Event) -> Result<(), String>;
    fn release_all(&mut self) -> Result<(), String>;
}

/// Asks this machine's user whether a device may control it, and for how long. `None` is no.
pub trait GrantPrompt: Send + Sync {
    fn ask(&self, device_name: &str) -> Option<Duration>;
}

/// Whether this machine is locked. Must answer true when unsure (D-21).
pub trait LockState: Send + Sync {
    fn is_locked(&self) -> bool;
}

/// Shows who controls this machine (terminal line, desktop notification).
pub trait Indicator: Send {
    fn show(&mut self, controller: Option<&str>);
}

pub struct Receiver {
    key: DeviceKey,
    store: TrustStore,
    screen: (u32, u32),
    prompt: Box<dyn GrantPrompt>,
    lock: Box<dyn LockState>,
    state: Mutex<State>,
    next_session: AtomicU64,
    receive_timeout: Duration,
    /// keys to hold while crossing out of this screen, told to each controller (D-32)
    edge_keys: Vec<u16>,
}

struct State {
    gate: InputGate,
    injector: Box<dyn Injector>,
    indicator: Box<dyn Indicator>,
    writers: HashMap<SessionId, ChannelWriter<TcpStream>>,
    /// last controller the indicator showed
    shown: Option<PublicKey>,
}

impl Receiver {
    pub fn new(
        key: DeviceKey,
        store: TrustStore,
        screen: (u32, u32),
        injector: Box<dyn Injector>,
        prompt: Box<dyn GrantPrompt>,
        lock: Box<dyn LockState>,
        indicator: Box<dyn Indicator>,
    ) -> Self {
        Self {
            key,
            store,
            screen,
            prompt,
            lock,
            state: Mutex::new(State {
                gate: InputGate::new(),
                injector,
                indicator,
                writers: HashMap::new(),
                shown: None,
            }),
            next_session: AtomicU64::new(1),
            receive_timeout: RECEIVE_TIMEOUT,
            edge_keys: Vec::new(),
        }
    }

    /// Ask controllers to cross back out of this screen only while these keys are held (this
    /// machine's `edge` setting). Without this they cross on touch.
    pub fn with_edge_keys(mut self, keys: Vec<u16>) -> Self {
        self.edge_keys = keys;
        self
    }

    /// Use a different silence limit (tests use a short one).
    pub fn with_receive_timeout(mut self, timeout: Duration) -> Self {
        self.receive_timeout = timeout;
        self
    }

    /// Accept connections until the listener fails. Each runs on its own thread.
    pub fn serve(self: &Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        loop {
            let (stream, address) = listener.accept()?;
            let receiver = Arc::clone(self);
            std::thread::spawn(move || {
                if let Err(reason) = receiver.handle(stream) {
                    eprintln!("connection from {address} ended: {reason}");
                }
            });
        }
    }

    /// Run the tick thread's loop forever.
    pub fn run_ticks(self: &Arc<Self>) {
        loop {
            self.tick(Instant::now());
            std::thread::sleep(TICK);
        }
    }

    /// End expired grants, follow the lock state, update the indicator.
    pub fn tick(&self, now: Instant) {
        let locked = self.lock.is_locked();
        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        let mut release = state.gate.tick(now);
        release |= state.gate.set_locked(locked);
        if release {
            release_all(&mut state);
        }
        self.after_change(&mut state, before);
    }

    /// One connection, from handshake to end.
    pub fn handle(&self, stream: TcpStream) -> Result<(), String> {
        stream
            .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let channel = Channel::accept(
            stream.try_clone().map_err(|e| e.to_string())?,
            &self.key,
            |peer| self.store.is_paired(peer),
        )
        .map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(self.receive_timeout))
            .map_err(|e| e.to_string())?;
        let peer = *channel.peer();
        let session = SessionId(self.next_session.fetch_add(1, Ordering::SeqCst));
        let (mut reader, mut writer) = channel.split().map_err(|e| e.to_string())?;

        let (width, height) = self.screen;
        send(&mut writer, Control::Screen { width, height })?;
        send(
            &mut writer,
            Control::EdgeKeys {
                keys: self.edge_keys.clone(),
            },
        )?;
        self.lock_state().writers.insert(session, writer);

        let result = self.read_loop(&mut reader, peer, session);

        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        if state.gate.session_ended(session) {
            release_all(&mut state);
        }
        self.after_change(&mut state, before);
        state.writers.remove(&session);
        result
    }

    fn read_loop(
        &self,
        reader: &mut ChannelReader<TcpStream>,
        peer: PublicKey,
        session: SessionId,
    ) -> Result<(), String> {
        loop {
            let bytes = reader.receive().map_err(|e| e.to_string())?;
            let message = Message::decode(&bytes).map_err(|e| e.to_string())?;
            match message {
                Message::Input(event) => self.on_input(peer, session, event),
                Message::Control(Control::RequestInput) => self.on_request(peer, session)?,
                Message::Control(Control::KeepAlive) => {}
                Message::Control(other) => return Err(format!("unexpected message: {other:?}")),
            }
        }
    }

    fn on_input(&self, peer: PublicKey, session: SessionId, event: Event) {
        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        match state
            .gate
            .decide(&self.store, peer, session, event, Instant::now())
        {
            Decision::Inject(event) => {
                if let Err(error) = state.injector.inject(event) {
                    eprintln!("could not inject input: {error}");
                }
            }
            Decision::Accept => {}
            Decision::Refuse {
                release_all: true, ..
            } => release_all(&mut state),
            Decision::Refuse { .. } => {}
        }
        self.after_change(&mut state, before);
    }

    fn on_request(&self, peer: PublicKey, session: SessionId) -> Result<(), String> {
        let name = self
            .store
            .device(&peer)
            .map(|device| device.name.clone())
            .unwrap_or_default();
        let answer = if self.store.allows(&peer, Capability::Input) {
            // Asked without holding the state lock: the user may take a while.
            self.prompt.ask(&name)
        } else {
            None
        };
        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        let reply = match answer {
            Some(duration) => {
                match state
                    .gate
                    .grant(&self.store, peer, session, duration, Instant::now())
                {
                    Ok(release) => {
                        if release {
                            release_all(&mut state);
                        }
                        let seconds = duration
                            .min(gremlan_trust::gate::MAX_GRANT)
                            .as_secs()
                            .clamp(1, u64::from(u32::MAX))
                            as u32;
                        Control::Granted { seconds }
                    }
                    Err(_) => Control::Ended,
                }
            }
            None => Control::Ended,
        };
        self.after_change(&mut state, before);
        match state.writers.get_mut(&session) {
            Some(writer) => send(writer, reply),
            None => Ok(()),
        }
    }

    /// After anything that may change who is in control: tell a session that lost its grant
    /// (expired, replaced, ended), and update the indicator. Leaving by `Leave` keeps the grant,
    /// so it is not told anything and may cross again.
    fn after_change(&self, state: &mut State, before: Option<SessionId>) {
        if let Some(old_session) = before {
            if state.gate.grant_session() != Some(old_session) {
                if let Some(writer) = state.writers.get_mut(&old_session) {
                    let _ = send(writer, Control::Ended);
                }
            }
        }
        let current = state.gate.controlled_by();
        if current != state.shown {
            state.shown = current;
            let name = current.and_then(|key| self.store.device(&key).map(|d| d.name.as_str()));
            state.indicator.show(name);
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves the gate as it was; carry on with it rather than
        // stop releasing keys.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn release_all(state: &mut State) {
    if let Err(error) = state.injector.release_all() {
        eprintln!("could not release keys: {error}");
    }
}

fn send(writer: &mut ChannelWriter<TcpStream>, control: Control) -> Result<(), String> {
    let bytes = Message::Control(control)
        .encode()
        .map_err(|e| e.to_string())?;
    writer.send(&bytes).map_err(|e| e.to_string())
}
