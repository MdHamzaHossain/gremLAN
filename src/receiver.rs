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
//!
//! Clipboard (D-36), decided here for this machine's clipboard:
//! - text is written only from a device with `clipboard-in`, never while locked;
//! - this clipboard is sent only to a device with `clipboard-out`, never while locked, never if
//!   it looks secret (`gremlan_clipboard::outgoing`); a device may *ask* for it only while it
//!   holds the input grant, so a paired device can't read it at any time unseen;
//! - in auto mode it is sent when the controller crosses back (`Leave`).

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gremlan_clipboard::{Assembler, Clipboard};
use gremlan_proto::{Control, Event, Message, NoClipboard};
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
    /// this machine's clipboard, if sharing is set up; its own lock, never held with `state`'s
    clipboard: Option<Mutex<Box<dyn Clipboard>>>,
    /// send this clipboard when the controller crosses back (`clipboard = auto`)
    clipboard_auto: bool,
    /// programs whose copies are never sent (`clipboard-ignore`)
    ignored_apps: Vec<String>,
}

struct State {
    gate: InputGate,
    injector: Box<dyn Injector>,
    indicator: Box<dyn Indicator>,
    writers: HashMap<SessionId, ChannelWriter<TcpStream>>,
    /// who is at the other end of each session
    peers: HashMap<SessionId, PublicKey>,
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
                peers: HashMap::new(),
                shown: None,
            }),
            next_session: AtomicU64::new(1),
            receive_timeout: RECEIVE_TIMEOUT,
            edge_keys: Vec::new(),
            clipboard: None,
            clipboard_auto: false,
            ignored_apps: Vec::new(),
        }
    }

    /// Share this machine's clipboard (D-36). `auto`: send it when the controller crosses back.
    /// Without this, clipboard messages are answered `Unavailable`.
    pub fn with_clipboard(
        mut self,
        clipboard: Box<dyn Clipboard>,
        auto: bool,
        ignored_apps: Vec<String>,
    ) -> Self {
        self.clipboard = Some(Mutex::new(clipboard));
        self.clipboard_auto = auto;
        self.ignored_apps = ignored_apps;
        self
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
        {
            let mut state = self.lock_state();
            state.writers.insert(session, writer);
            state.peers.insert(session, peer);
        }

        let result = self.read_loop(&mut reader, peer, session);

        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        if state.gate.session_ended(session) {
            release_all(&mut state);
        }
        self.after_change(&mut state, before);
        state.writers.remove(&session);
        state.peers.remove(&session);
        result
    }

    fn read_loop(
        &self,
        reader: &mut ChannelReader<TcpStream>,
        peer: PublicKey,
        session: SessionId,
    ) -> Result<(), String> {
        let mut incoming = Assembler::new();
        loop {
            let bytes = reader.receive().map_err(|e| e.to_string())?;
            let message = Message::decode(&bytes).map_err(|e| e.to_string())?;
            match message {
                Message::Input(event) => {
                    let left = self.on_input(peer, session, event);
                    if left && self.clipboard_auto {
                        let _ = self.send_clipboard(peer, session, false);
                    }
                }
                Message::Control(Control::RequestInput) => self.on_request(peer, session)?,
                Message::Control(Control::KeepAlive) => {}
                Message::Control(Control::ClipboardStart { length }) => incoming.start(length)?,
                Message::Control(Control::ClipboardData { bytes }) => {
                    if let Some(text) = incoming.data(&bytes, Instant::now())? {
                        self.on_clipboard_text(peer, session, &text);
                    }
                }
                Message::Control(Control::ClipboardRequest) => {
                    self.on_clipboard_request(peer, session)
                }
                Message::Control(Control::NoClipboard { reason }) => println!(
                    "{} sent no clipboard: {}",
                    self.name_of(&peer),
                    gremlan_clipboard::describe(reason)
                ),
                Message::Control(other) => return Err(format!("unexpected message: {other:?}")),
            }
        }
    }

    /// Send this clipboard to every connected device allowed to receive it (the terminal's
    /// `send`). Returns one line per device for the terminal.
    pub fn send_clipboard_to_all(&self) -> Vec<String> {
        let sessions: Vec<(SessionId, PublicKey)> = self
            .lock_state()
            .peers
            .iter()
            .map(|(session, peer)| (*session, *peer))
            .filter(|(_, peer)| self.store.allows(peer, Capability::ClipboardOut))
            .collect();
        if sessions.is_empty() {
            return vec!["no connected device may receive this clipboard".into()];
        }
        sessions
            .into_iter()
            .map(
                |(session, peer)| match self.send_clipboard(peer, session, true) {
                    Ok(bytes) => format!("sent {bytes} bytes to {}", self.name_of(&peer)),
                    Err(reason) => format!(
                        "not sent to {}: {}",
                        self.name_of(&peer),
                        gremlan_clipboard::describe(reason)
                    ),
                },
            )
            .collect()
    }

    fn on_clipboard_text(&self, peer: PublicKey, session: SessionId, text: &str) {
        let refused = if !self.store.allows(&peer, Capability::ClipboardIn) {
            Some(NoClipboard::NotAllowed)
        } else if self.lock.is_locked() {
            Some(NoClipboard::Locked)
        } else {
            match &self.clipboard {
                None => Some(NoClipboard::Unavailable),
                Some(clipboard) => match lock(clipboard).write(text) {
                    Ok(()) => {
                        println!(
                            "Clipboard from {}: {} bytes",
                            self.name_of(&peer),
                            text.len()
                        );
                        None
                    }
                    Err(error) => {
                        eprintln!("could not write the clipboard: {error}");
                        Some(NoClipboard::Unavailable)
                    }
                },
            }
        };
        if let Some(reason) = refused {
            self.send_to(session, &[Control::NoClipboard { reason }]);
        }
    }

    fn on_clipboard_request(&self, peer: PublicKey, session: SessionId) {
        let holds_grant = self.lock_state().gate.grant_session() == Some(session);
        if holds_grant {
            let _ = self.send_clipboard(peer, session, true);
        } else {
            self.send_to(
                session,
                &[Control::NoClipboard {
                    reason: NoClipboard::NotAllowed,
                }],
            );
        }
    }

    /// Send this clipboard to `peer` in `session`, if the rules allow. `answer`: a refusal is
    /// sent back too (it was asked for, or the user typed `send`); otherwise a refusal is only
    /// printed. Returns the bytes sent, or why none were.
    fn send_clipboard(
        &self,
        peer: PublicKey,
        session: SessionId,
        answer: bool,
    ) -> Result<usize, NoClipboard> {
        let result = self.read_outgoing(&peer);
        match &result {
            Ok(text) => self.send_to(session, &gremlan_clipboard::pieces(text)),
            Err(reason) if answer => {
                self.send_to(session, &[Control::NoClipboard { reason: *reason }])
            }
            Err(NoClipboard::Empty) => {}
            Err(reason) => println!(
                "Clipboard not sent to {}: {}",
                self.name_of(&peer),
                gremlan_clipboard::describe(*reason)
            ),
        }
        result.map(|text| text.len())
    }

    fn read_outgoing(&self, peer: &PublicKey) -> Result<String, NoClipboard> {
        if !self.store.allows(peer, Capability::ClipboardOut) {
            return Err(NoClipboard::NotAllowed);
        }
        if self.lock.is_locked() {
            return Err(NoClipboard::Locked);
        }
        let clipboard = self.clipboard.as_ref().ok_or(NoClipboard::Unavailable)?;
        let copied = lock(clipboard).read().map_err(|error| {
            eprintln!("could not read the clipboard: {error}");
            NoClipboard::Unavailable
        })?;
        gremlan_clipboard::outgoing(&copied, &self.ignored_apps).map(str::to_owned)
    }

    /// Send messages to one session, all under one lock so nothing comes between them.
    fn send_to(&self, session: SessionId, controls: &[Control]) {
        let mut state = self.lock_state();
        if let Some(writer) = state.writers.get_mut(&session) {
            for control in controls {
                if send(writer, control.clone()).is_err() {
                    break;
                }
            }
        }
    }

    fn name_of(&self, peer: &PublicKey) -> String {
        self.store
            .device(peer)
            .map(|device| device.name.clone())
            .unwrap_or_default()
    }

    /// Returns true if this was a `Leave` that was let through (the controller crossed back).
    fn on_input(&self, peer: PublicKey, session: SessionId, event: Event) -> bool {
        let mut state = self.lock_state();
        let before = state.gate.grant_session();
        let left = match state
            .gate
            .decide(&self.store, peer, session, event, Instant::now())
        {
            Decision::Inject(event) => {
                if let Err(error) = state.injector.inject(event) {
                    eprintln!("could not inject input: {error}");
                }
                event == Event::Leave
            }
            Decision::Accept => false,
            Decision::Refuse {
                release_all: true, ..
            } => {
                release_all(&mut state);
                false
            }
            Decision::Refuse { .. } => false,
        };
        self.after_change(&mut state, before);
        left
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

fn lock(clipboard: &Mutex<Box<dyn Clipboard>>) -> MutexGuard<'_, Box<dyn Clipboard>> {
    clipboard
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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
