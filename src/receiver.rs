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
//! A grant running out (D-57, D-58): the user is warned shortly before. At expiry input comes
//! back here at once (keys released, the PC's input refused), but the connection stays open for
//! the extend window: the PC is told `Extending`, and this machine's user is asked whether to
//! extend. Yes gives a new grant (`Granted`); no, or the window passing, sends `Ended`. The PC's
//! input is refused while asking, and the answer needs a code shown only then (`code_answer`),
//! so the PC can't answer for the user, not even with text typed before.
//!
//! Asking while someone controls (D-61): the device holding the grant (or waiting to extend)
//! is never asked about again, since its keys could answer. Another device asking pauses
//! everyone's input for the question (`Asking` to the controller), which then needs a code.
//!
//! Clipboard (D-36), decided here for this machine's clipboard:
//! - text is written only from a device with `clipboard-in`, never while locked;
//! - this clipboard is sent only to a device with `clipboard-out`, never while locked, never if
//!   it looks secret (`gremlan_clipboard::outgoing`); a device may *ask* for it only while it
//!   holds the input grant, so a paired device can't read it at any time unseen;
//! - in auto mode it is sent when the controller crosses back (`Leave`), only if it is a new
//!   copy (D-47).
//!
//! Shared folders (D-44, D-45): a connection whose first message is `OpenFolder` is a folder
//! connection, never a control session (no grant, no clipboard, no input). `yours: true`: the
//! other side browses this machine's folder, by what this machine's store allows it
//! (`gremlan_files::Host`). `yours: false`: the other side (a PC, which this machine can't
//! connect to) offers its folder; it is kept for this machine's terminal (`ask_folder`).

use std::collections::HashMap;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gremlan_clipboard::{Assembler, Clipboard, LastShared};
use gremlan_files::{Access, AskError, Asker, Host};
use gremlan_proto::{Control, Event, Message, NoClipboard};
use gremlan_trust::{
    Capability, Channel, ChannelReader, ChannelWriter, Decision, DeviceKey, InputGate, PublicKey,
    Refusal, SessionId, TrustStore,
};

/// How long the handshake may take before the connection is dropped (a peer that connects and
/// says nothing can't hold a thread forever).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Silence after which a session is ended. The controller sends `KeepAlive` well within this.
pub const RECEIVE_TIMEOUT: Duration = Duration::from_secs(15);

/// How often `tick` should run.
pub const TICK: Duration = Duration::from_millis(100);

/// Messages waiting to be written to one PC. Each session has its own writer thread, so no
/// socket write ever happens under the state lock; a PC that lets this many pile up has stopped
/// reading, and its connection is closed (review 2026-12-16, Puku C-1/F2). A whole clipboard is
/// 16 messages.
pub const OUTGOING_QUEUE: usize = 64;

/// A backstop for the writer thread: a single write blocked this long fails.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long this machine waits for each answer when it uses another machine's folder, and for
/// the other machine to take each piece of a transfer.
pub const FOLDER_ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// After the user refuses a device control, its requests are refused without asking for this
/// long, so it can't keep the prompt up (D-53, review 2026-12-16 Puku files-4 F-02).
pub const REFUSAL_PAUSE: Duration = Duration::from_secs(60);

/// Folder connections one device may have served at once (each is a thread); one more is
/// closed at once (review 2026-12-16, Puku files-2 F3).
pub const MAX_FOLDER_CONNECTIONS: usize = 4;

/// The user is warned this long before a grant runs out (half the grant, if that is shorter).
pub const WARN_BEFORE: Duration = Duration::from_secs(60);

/// Longest grant or extension the user can type with a code, in minutes (8 hours).
pub const MAX_ANSWER_MINUTES: u64 = 480;

/// Tries at a code before the answer counts as no (D-61).
pub const CODE_TRIES: u32 = 3;

/// How long a question asked while another device controls this machine may pause that
/// device's input (D-61); the asking PC gives up at the same time (`controller::ANSWER_TIMEOUT`).
pub const GUARDED_WAIT: Duration = Duration::from_secs(120);

/// Where input goes on this machine (uinput on Linux, a recorder in tests).
pub trait Injector: Send {
    fn inject(&mut self, event: Event) -> Result<(), String>;
    fn release_all(&mut self) -> Result<(), String>;
}

/// Asks this machine's user whether a device may control it, and for how long. `None` is no.
pub trait GrantPrompt: Send + Sync {
    fn ask(&self, device_name: &str) -> Option<Duration>;

    /// The device's grant ran out (D-58): ask whether to extend it, and for how long. Stop and
    /// answer `None` as soon as `still_wanted` turns false (the window passed, the device
    /// disconnected, or another was granted). The device's input is refused meanwhile, but it
    /// may have typed into this terminal before: only an answer it can't know in advance may
    /// count (`fresh_code`, `ask_with_code`). Unless implemented, never extends.
    fn ask_extend(&self, device_name: &str, still_wanted: &dyn Fn() -> bool) -> Option<Duration> {
        let _ = (device_name, still_wanted);
        None
    }

    /// `device_name` asks while another device controls this machine (or waits to extend), so
    /// that one could type into this terminal (D-61): only an answer it can't know in advance
    /// may count (`fresh_code`, `ask_with_code`). Everyone's input is refused meanwhile. Stop
    /// and answer `None` once `still_wanted` turns false. Unless implemented, never allows.
    fn ask_guarded(&self, device_name: &str, still_wanted: &dyn Fn() -> bool) -> Option<Duration> {
        let _ = (device_name, still_wanted);
        None
    }
}

/// Whether this machine is locked. Must answer true when unsure (D-21).
pub trait LockState: Send + Sync {
    fn is_locked(&self) -> bool;
}

/// Shows who controls this machine (terminal line, desktop notification).
pub trait Indicator: Send {
    fn show(&mut self, controller: Option<&str>);

    /// `controller`'s grant runs out in `left` (D-57). Not a question: nothing to answer.
    fn warn(&mut self, controller: &str, left: Duration) {
        let _ = (controller, left);
    }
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
    /// what last crossed either way, so auto mode sends only new copies (D-47)
    last_shared: LastShared,
    /// this machine's shared folder, or `Host::none()`
    folder: Host,
    /// folders other machines offered this one (`OpenFolder { yours: false }`), one each
    offered: Mutex<Vec<Offered>>,
    /// the socket of the offer `ask_folder` is using, so `cancel_folder` stops that one only
    in_use: Mutex<Option<TcpStream>>,
    /// how many folder connections each device has being served (`MAX_FOLDER_CONNECTIONS`)
    folder_served: Mutex<HashMap<PublicKey, usize>>,
    /// when the user last refused each device control (`REFUSAL_PAUSE`)
    refused: Mutex<HashMap<PublicKey, Instant>>,
    refusal_pause: Duration,
    /// how long the user may extend a grant that ran out; zero never asks (D-58)
    extend_window: Duration,
    /// how long a question asked while someone controls may pause input (D-61)
    guarded_wait: Duration,
    /// connections from paired devices open now, sessions and folders alike (D-62)
    open: AtomicUsize,
    /// when the last of them ended (or when this receiver started)
    quiet_since: Mutex<Instant>,
    /// a session has ended since start (for `Stop::once`)
    session_ended: AtomicBool,
    /// this machine's kill switch was pressed (D-73): nothing more is let in
    killed: AtomicBool,
}

/// A folder another machine offered: ask it things with `Receiver::ask_folder`.
struct Offered {
    peer: PublicKey,
    asker: Asker<TcpStream, TcpStream>,
    socket: TcpStream,
    /// when it was offered: the list stays in this order, newest last
    at: Instant,
}

/// One of a device's served folder connections; gives its place back when dropped.
struct Served<'r> {
    receiver: &'r Receiver,
    peer: PublicKey,
}

impl Drop for Served<'_> {
    fn drop(&mut self) {
        let mut served = lock_any(&self.receiver.folder_served);
        if let Some(count) = served.get_mut(&self.peer) {
            *count -= 1;
            if *count == 0 {
                served.remove(&self.peer);
            }
        }
    }
}

struct State {
    gate: InputGate,
    injector: Box<dyn Injector>,
    indicator: Box<dyn Indicator>,
    /// each session's queue to its writer thread
    writers: HashMap<SessionId, SyncSender<Control>>,
    /// each session's socket, to close it when its queue is full
    sockets: HashMap<SessionId, TcpStream>,
    /// who is at the other end of each session
    peers: HashMap<SessionId, PublicKey>,
    /// last controller the indicator showed
    shown: Option<PublicKey>,
    /// the grant to warn about: its session, when to warn, when it runs out
    warning: Option<(SessionId, Instant, Instant)>,
    /// a grant that ran out, whose session waits for the user's answer (D-58)
    extending: Option<Extending>,
    /// numbers each extend question, so an old one can tell it's over
    asks: u64,
    /// questions up about another device while one controls: input is refused meanwhile (D-61)
    guarded: u32,
}

#[derive(Debug, Clone, Copy)]
struct Extending {
    session: SessionId,
    /// the end of the extend window
    until: Instant,
    ask: u64,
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
                sockets: HashMap::new(),
                peers: HashMap::new(),
                shown: None,
                warning: None,
                extending: None,
                asks: 0,
                guarded: 0,
            }),
            next_session: AtomicU64::new(1),
            receive_timeout: RECEIVE_TIMEOUT,
            edge_keys: Vec::new(),
            clipboard: None,
            clipboard_auto: false,
            ignored_apps: Vec::new(),
            last_shared: LastShared::default(),
            folder: Host::none(),
            offered: Mutex::new(Vec::new()),
            in_use: Mutex::new(None),
            folder_served: Mutex::new(HashMap::new()),
            refused: Mutex::new(HashMap::new()),
            refusal_pause: REFUSAL_PAUSE,
            extend_window: crate::settings::DEFAULT_EXTEND_WINDOW,
            guarded_wait: GUARDED_WAIT,
            open: AtomicUsize::new(0),
            quiet_since: Mutex::new(Instant::now()),
            session_ended: AtomicBool::new(false),
            killed: AtomicBool::new(false),
        }
    }

    /// How long a question asked while someone controls may pause input (`GUARDED_WAIT`
    /// unless set; tests use a short one).
    pub fn with_guarded_wait(mut self, wait: Duration) -> Self {
        self.guarded_wait = wait;
        self
    }

    /// How long the user may extend a grant that ran out (this machine's `extend-window`);
    /// zero ends it at once, as before D-58.
    pub fn with_extend_window(mut self, window: Duration) -> Self {
        self.extend_window = window;
        self
    }

    /// How long a device isn't asked again after a refusal (`REFUSAL_PAUSE` unless set).
    pub fn with_refusal_pause(mut self, pause: Duration) -> Self {
        self.refusal_pause = pause;
        self
    }

    /// Share this machine's folder (D-44). Without this, folder requests are answered
    /// `NotShared` (or `NotAllowed`).
    pub fn with_folder(mut self, host: Host) -> Self {
        self.folder = host;
        self
    }

    /// Whether some machine has offered its folder to this one.
    pub fn folder_offered(&self) -> bool {
        !lock_any(&self.offered).is_empty()
    }

    /// Use the folder the most recent machine offered. If the connection breaks (or is
    /// cancelled), it is dropped; the offering machine opens a new one. If that machine offered
    /// again meanwhile, the newer offer is kept (review 2026-12-16, Puku files-2 F4).
    pub fn ask_folder<T>(
        &self,
        use_it: impl FnOnce(&mut Asker<TcpStream, TcpStream>) -> Result<T, AskError>,
    ) -> Result<T, AskError> {
        let Some(mut offered) = lock_any(&self.offered).pop() else {
            return Err(AskError::Broken(
                "no connected device offers its folder".into(),
            ));
        };
        *lock_any(&self.in_use) = offered.socket.try_clone().ok();
        let result = use_it(&mut offered.asker);
        lock_any(&self.in_use).take();
        let mut list = lock_any(&self.offered);
        if matches!(result, Err(AskError::Broken(_))) || list.iter().any(|o| o.peer == offered.peer)
        {
            let _ = offered.socket.shutdown(Shutdown::Both);
        } else {
            // back in its place by when it was offered, so "the most recent offer" stays the
            // one offered last, not the one used last
            let place = list.partition_point(|o| o.at <= offered.at);
            list.insert(place, offered);
        }
        result
    }

    /// Stop the transfer `ask_folder` is doing now (the terminal's `cancel`), and only that one
    /// (review 2026-12-16, Puku files-2 F5). The partial file is deleted by the transfer.
    pub fn cancel_folder(&self) {
        if let Some(socket) = lock_any(&self.in_use).as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// The first message decided this is a folder connection.
    fn folder_connection(
        &self,
        mut reader: ChannelReader<TcpStream>,
        mut writer: ChannelWriter<TcpStream>,
        stream: TcpStream,
        peer: PublicKey,
        yours: bool,
    ) -> Result<(), String> {
        // A transfer may meet a slow disk over there; `WRITE_TIMEOUT` is for a session's small
        // messages (Puku files-4 F-04).
        writer
            .get_ref()
            .set_write_timeout(Some(FOLDER_ANSWER_TIMEOUT))
            .map_err(|e| e.to_string())?;
        if yours {
            let _served = {
                let mut served = lock_any(&self.folder_served);
                let count = served.entry(peer).or_insert(0);
                if *count >= MAX_FOLDER_CONNECTIONS {
                    return Err(format!(
                        "{} has {MAX_FOLDER_CONNECTIONS} folder connections already",
                        self.name_of(&peer)
                    ));
                }
                *count += 1;
                Served {
                    receiver: self,
                    peer,
                }
            };
            let access = Access::of(&self.store, &peer);
            let ended = self
                .folder
                .serve(&mut reader, &mut writer, &self.name_of(&peer), access);
            // The asking side closes the connection when its command is done: not news.
            return match ended {
                Err(reason) if reason.starts_with("connection error") => Ok(()),
                other => other,
            };
        }
        // On the handle that reads: on Windows each handle keeps its own timeouts.
        reader
            .get_ref()
            .set_read_timeout(Some(FOLDER_ANSWER_TIMEOUT))
            .map_err(|e| e.to_string())?;
        // One offer per machine: a new one replaces the last waiting one. One being used
        // carries on, and is dropped when it is done (`ask_folder`).
        let mut offered = lock_any(&self.offered);
        for old in offered.iter().filter(|o| o.peer == peer) {
            let _ = old.socket.shutdown(Shutdown::Both);
        }
        offered.retain(|o| o.peer != peer);
        offered.push(Offered {
            peer,
            asker: Asker::new(reader, writer),
            socket: stream,
            at: Instant::now(),
        });
        Ok(())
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

    /// Accept connections like `serve`, until `stop` says to stop (D-62), and say why. The
    /// listener is polled every `TICK`, so a stop is noticed within one.
    pub fn serve_until(
        self: &Arc<Self>,
        listener: TcpListener,
        stop: Stop,
    ) -> std::io::Result<Stopped> {
        listener.set_nonblocking(true)?;
        loop {
            // The kill switch stops at once, even with devices connected (D-73).
            if self.is_killed() {
                return Ok(Stopped::Killed);
            }
            match listener.accept() {
                Ok((stream, address)) => {
                    // Accepted sockets may inherit non-blocking mode (Windows does).
                    stream.set_nonblocking(false)?;
                    let receiver = Arc::clone(self);
                    std::thread::spawn(move || {
                        if let Err(reason) = receiver.handle(stream) {
                            eprintln!("connection from {address} ended: {reason}");
                        }
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    // Read in this order: a connection that ends sets `quiet_since` and
                    // `session_ended` before it lowers `open`.
                    let open = self.open.load(Ordering::SeqCst);
                    let quiet_since = *lock_any(&self.quiet_since);
                    let ended = self.session_ended.load(Ordering::SeqCst);
                    if let Some(why) = stop_reason(stop, open, quiet_since, ended, Instant::now()) {
                        return Ok(why);
                    }
                    std::thread::sleep(TICK);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// This machine's kill switch (D-73): input stops and every key is released, every
    /// connection closes (sessions and folder connections), and `serve_until` returns
    /// `Stopped::Killed`. Pressing it again does nothing more.
    pub fn kill(&self) {
        let mut state = self.lock_state();
        self.killed.store(true, Ordering::SeqCst);
        let before = state.gate.grant_holder();
        let sessions: Vec<SessionId> = state.sockets.keys().copied().collect();
        for session in sessions {
            state.gate.session_ended(session);
        }
        state.extending = None;
        release_all(&mut state);
        self.after_change(&mut state, before);
        for socket in state.sockets.values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        drop(state);
        for offer in lock_any(&self.offered).drain(..) {
            let _ = offer.socket.shutdown(Shutdown::Both);
        }
        if let Some(socket) = lock_any(&self.in_use).as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Whether this machine's kill switch was pressed.
    pub fn is_killed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }

    /// Run the tick thread's loop forever.
    pub fn run_ticks(self: &Arc<Self>) {
        loop {
            self.tick(Instant::now());
            std::thread::sleep(TICK);
        }
    }

    /// End expired grants (asking to extend them), end extend windows, warn before a grant runs
    /// out, follow the lock state, update the indicator.
    pub fn tick(self: &Arc<Self>, now: Instant) {
        let locked = self.lock.is_locked();
        let mut state = self.lock_state();
        let mut before = state.gate.grant_holder();
        let mut release = state.gate.tick(now);
        // In `gate.tick` only expiry removes a grant.
        if let Some(session) = before.filter(|_| state.gate.grant_holder().is_none()) {
            if self.grant_ran_out(&mut state, session, now) {
                before = None; // asked, not ended: no `Ended` yet
            }
        }
        if let Some(waiting) = state.extending.filter(|waiting| now >= waiting.until) {
            state.extending = None;
            queue(&state, waiting.session, Control::Ended);
        }
        if let Some((session, at, expires)) = state.warning {
            if state.gate.grant_holder() != Some(session) {
                state.warning = None;
            } else if now >= at {
                state.warning = None;
                let name = state
                    .peers
                    .get(&session)
                    .map(|peer| self.name_of(peer))
                    .unwrap_or_default();
                state
                    .indicator
                    .warn(&name, expires.saturating_duration_since(now));
            }
        }
        let newly_locked = state.gate.set_locked(locked);
        if newly_locked {
            // Locked while controlled: the PC takes input back at once (D-55).
            if let Some(session) = state.gate.grant_holder() {
                queue(&state, session, Control::Locked);
            }
        }
        release |= newly_locked;
        if release {
            release_all(&mut state);
        }
        self.after_change(&mut state, before);
    }

    /// `session`'s grant just ran out (D-58). With an extend window, the PC is told `Extending`
    /// and the user is asked on another thread; returns true. Without one, returns false: the
    /// caller's `after_change` sends `Ended`. Input is refused either way: the grant is gone.
    fn grant_ran_out(
        self: &Arc<Self>,
        state: &mut State,
        session: SessionId,
        now: Instant,
    ) -> bool {
        let Some(peer) = state.peers.get(&session).copied() else {
            return false;
        };
        if self.extend_window.is_zero() {
            return false;
        }
        state.asks += 1;
        let ask = state.asks;
        state.extending = Some(Extending {
            session,
            until: now + self.extend_window,
            ask,
        });
        state.warning = None;
        queue(state, session, Control::Extending);
        let receiver = Arc::clone(self);
        std::thread::spawn(move || receiver.ask_extend(peer, session, ask));
        true
    }

    /// The extend question, asked without holding the state lock.
    fn ask_extend(&self, peer: PublicKey, session: SessionId, ask: u64) {
        let current = |state: &State| state.extending.is_some_and(|waiting| waiting.ask == ask);
        // The window is over at its deadline, not only once the tick thread has noticed
        // (Copilot D57-3).
        let in_time = |state: &State| {
            state
                .extending
                .is_some_and(|waiting| waiting.ask == ask && Instant::now() < waiting.until)
        };
        let still_wanted = || in_time(&self.lock_state());
        let answer = self.prompt.ask_extend(&self.name_of(&peer), &still_wanted);
        let mut state = self.lock_state();
        // Over meanwhile (window passed, disconnected, another device granted): whoever ended
        // it has told the PC.
        if !current(&state) {
            return;
        }
        let late = !in_time(&state);
        state.extending = None;
        if late {
            // answered after the window: the same as no answer, not a "no"
            queue(&state, session, Control::Ended);
            return;
        }
        let before = state.gate.grant_holder();
        let reply = match answer {
            Some(duration) => self.give_grant(&mut state, peer, session, duration, Instant::now()),
            None => {
                // as after any "no": not asked again for a while (D-53)
                lock_any(&self.refused).insert(peer, Instant::now());
                Control::Ended
            }
        };
        self.after_change(&mut state, before);
        queue(&state, session, reply);
    }

    /// Grant `peer` control in `session` (asked or extended; the capability is checked again)
    /// and set the warning. Returns the reply for the PC.
    fn give_grant(
        &self,
        state: &mut State,
        peer: PublicKey,
        session: SessionId,
        duration: Duration,
        now: Instant,
    ) -> Control {
        let release = match state.gate.grant(&self.store, peer, session, duration, now) {
            Ok(release) => release,
            Err(_) => return Control::Ended,
        };
        if release {
            release_all(state);
        }
        let duration = duration.min(gremlan_trust::gate::MAX_GRANT);
        state.warning = Some((
            session,
            now + duration - WARN_BEFORE.min(duration / 2),
            now + duration,
        ));
        // A new grant ends any extend question; another session waiting on one is told.
        if let Some(waiting) = state.extending.take() {
            if waiting.session != session {
                queue(state, waiting.session, Control::Ended);
            }
        }
        let seconds = duration.as_secs().clamp(1, u64::from(u32::MAX)) as u32;
        Control::Granted { seconds }
    }

    /// One connection, from handshake to end.
    pub fn handle(self: &Arc<Self>, stream: TcpStream) -> Result<(), String> {
        stream
            .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let channel = Channel::accept(
            stream.try_clone().map_err(|e| e.to_string())?,
            &self.key,
            |peer| self.store.is_paired(peer),
        )
        .map_err(|e| e.to_string())?;
        // Only a paired device's connection counts as someone connected (D-62): a stranger's
        // handshakes can't keep `receive` running.
        let mut open = Open::new(self);
        if self.is_killed() {
            return Err("this machine's kill switch was pressed".into());
        }
        // On the channel's own handle, before `split`: on Windows each handle keeps its own
        // timeouts, so setting them on `stream` left the writing half without one.
        let socket = channel.get_ref();
        socket
            .set_read_timeout(Some(self.receive_timeout))
            .and_then(|()| socket.set_write_timeout(Some(WRITE_TIMEOUT)))
            .map_err(|e| e.to_string())?;
        let peer = *channel.peer();
        let (mut reader, mut writer) = channel.split().map_err(|e| e.to_string())?;

        let (width, height) = self.screen;
        send(&mut writer, Control::Screen { width, height })?;
        send(
            &mut writer,
            Control::EdgeKeys {
                keys: self.edge_keys.clone(),
            },
        )?;
        // The first message decides what this connection is (D-45). Nothing is registered
        // before it, so a folder connection never becomes a session.
        let first = Message::decode(&reader.receive().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if let Message::Control(Control::OpenFolder { yours }) = first {
            return self.folder_connection(reader, writer, stream, peer, yours);
        }
        open.session = true;
        let session = SessionId(self.next_session.fetch_add(1, Ordering::SeqCst));
        let (queue, outgoing) = mpsc::sync_channel::<Control>(OUTGOING_QUEUE);
        let socket = stream.try_clone().map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            // Ends when the session drops its queue, or at the first failed write.
            for control in outgoing {
                if send(&mut writer, control).is_err() {
                    let _ = socket.shutdown(Shutdown::Both);
                    break;
                }
            }
        });
        {
            let mut state = self.lock_state();
            state.writers.insert(session, queue);
            state.sockets.insert(session, stream);
            state.peers.insert(session, peer);
        }

        let result = self.read_loop(&mut reader, peer, session, first);

        let mut state = self.lock_state();
        let before = state.gate.grant_holder();
        if state.gate.session_ended(session) {
            release_all(&mut state);
        }
        if state
            .extending
            .is_some_and(|waiting| waiting.session == session)
        {
            state.extending = None; // the question is withdrawn
        }
        self.after_change(&mut state, before);
        state.writers.remove(&session);
        state.sockets.remove(&session);
        state.peers.remove(&session);
        result
    }

    fn read_loop(
        self: &Arc<Self>,
        reader: &mut ChannelReader<TcpStream>,
        peer: PublicKey,
        session: SessionId,
        first: Message,
    ) -> Result<(), String> {
        let mut incoming = Assembler::new();
        let mut next = Some(first);
        loop {
            let message = match next.take() {
                Some(message) => message,
                None => {
                    let bytes = reader.receive().map_err(|e| e.to_string())?;
                    Message::decode(&bytes).map_err(|e| e.to_string())?
                }
            };
            match message {
                Message::Input(event) => {
                    let left = self.on_input(peer, session, event);
                    if left && self.clipboard_auto {
                        let _ = self.send_clipboard(peer, session, Sending::OnLeave);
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
                |(session, peer)| match self.send_clipboard(peer, session, Sending::Typed) {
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
        // Like reading, writing needs this session's allow from the laptop's user, not only the
        // paired permission (D-43): no "fill the clipboard and hope they paste" from a PC the
        // user said no to.
        let allowed =
            self.store.allows(&peer, Capability::ClipboardIn) && self.holds_grant(session);
        let refused = if !allowed {
            Some(NoClipboard::NotAllowed)
        } else if self.lock.is_locked() {
            Some(NoClipboard::Locked)
        } else {
            match &self.clipboard {
                None => Some(NoClipboard::Unavailable),
                Some(clipboard) => match lock(clipboard).write(text) {
                    Ok(()) => {
                        self.last_shared.remember(text);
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
        if self.holds_grant(session) {
            let _ = self.send_clipboard(peer, session, Sending::Asked);
        } else {
            self.send_to(
                session,
                &[Control::NoClipboard {
                    reason: NoClipboard::NotAllowed,
                }],
            );
        }
    }

    fn holds_grant(&self, session: SessionId) -> bool {
        self.lock_state().gate.grant_session(Instant::now()) == Some(session)
    }

    /// Send this clipboard to `peer` in `session`, if the rules allow (see `Sending` for who is
    /// told about a refusal). Returns the bytes sent, or why none were.
    fn send_clipboard(
        &self,
        peer: PublicKey,
        session: SessionId,
        how: Sending,
    ) -> Result<usize, NoClipboard> {
        let result = self.read_outgoing(&peer).and_then(|text| {
            // The read can take seconds (the portal waits for the copying program): check again
            // what may have changed meanwhile.
            if self.lock.is_locked() {
                Err(NoClipboard::Locked)
            } else if how != Sending::Typed && !self.holds_grant(session) {
                Err(NoClipboard::NotAllowed)
            } else {
                Ok(text)
            }
        });
        match (&result, how) {
            // Auto mode sends only a new copy (D-47): crossing back without copying anything
            // here leaves the PC's clipboard alone.
            (Ok(text), Sending::OnLeave) if !self.last_shared.is_new(text) => return Ok(0),
            (Ok(text), _) => {
                self.last_shared.remember(text);
                self.send_to(session, &gremlan_clipboard::pieces(text))
            }
            (Err(reason), Sending::Asked) => {
                self.send_to(session, &[Control::NoClipboard { reason: *reason }])
            }
            // The terminal's caller prints the reason for the user; the device learns nothing.
            (Err(_), Sending::Typed) | (Err(NoClipboard::Empty), Sending::OnLeave) => {}
            (Err(reason), Sending::OnLeave) => println!(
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

    /// Queue messages for one session, all under one lock so nothing comes between them.
    fn send_to(&self, session: SessionId, controls: &[Control]) {
        let state = self.lock_state();
        for control in controls {
            queue(&state, session, control.clone());
        }
    }

    fn name_of(&self, peer: &PublicKey) -> String {
        self.store
            .device(peer)
            .map(|device| device.name.clone())
            .unwrap_or_default()
    }

    /// Returns true if this was a `Leave` that was let through (the controller crossed back).
    fn on_input(self: &Arc<Self>, peer: PublicKey, session: SessionId, event: Event) -> bool {
        let mut state = self.lock_state();
        // Read under the lock `kill` takes: once it has released the keys, nothing is injected.
        if self.is_killed() {
            return false;
        }
        let now = Instant::now();
        // The user is answering about another device (D-61): nothing gets through that could
        // type the answer. Giving up control (`Leave`, `ReleaseAll`) still does.
        if state.guarded > 0 && !matches!(event, Event::Leave | Event::ReleaseAll) {
            let holder = state.gate.granted(now).map(|(_, holder, _)| holder);
            if matches!(event, Event::Enter { .. }) && holder == Some(session) {
                queue(&state, session, Control::Asking);
            }
            return false;
        }
        let mut before = state.gate.grant_holder();
        let left = match state.gate.decide(&self.store, peer, session, event, now) {
            Decision::Inject(event) => {
                if let Err(error) = state.injector.inject(event) {
                    eprintln!("could not inject input: {error}");
                }
                event == Event::Leave
            }
            Decision::Accept => false,
            // The grant ran out, noticed by this event before the tick thread (D-58).
            Decision::Refuse {
                reason: Refusal::GrantExpired,
                release_all: release,
            } => {
                if release {
                    release_all(&mut state);
                }
                if self.grant_ran_out(&mut state, session, now) {
                    before = None;
                }
                false
            }
            Decision::Refuse {
                release_all: true, ..
            } => {
                release_all(&mut state);
                false
            }
            // Crossing to this machine while it is locked: tell the PC, which takes input back
            // instead of swallowing it (D-55). Once per crossing: only `Enter` is answered.
            Decision::Refuse {
                reason: Refusal::Locked,
                ..
            } if matches!(event, Event::Enter { .. }) => {
                queue(&state, session, Control::Locked);
                false
            }
            // Crossing again while the user is asked to extend: the PC takes input back again.
            Decision::Refuse {
                reason: Refusal::NoGrant,
                ..
            } if matches!(event, Event::Enter { .. })
                && state
                    .extending
                    .is_some_and(|waiting| waiting.session == session) =>
            {
                queue(&state, session, Control::Extending);
                false
            }
            Decision::Refuse { .. } => false,
        };
        self.after_change(&mut state, before);
        left
    }

    fn on_request(&self, peer: PublicKey, session: SessionId) -> Result<(), String> {
        if self.is_killed() {
            return Err("this machine's kill switch was pressed".into());
        }
        if let Some(reply) = self.already_asked(peer, session) {
            queue(&self.lock_state(), session, reply);
            return Ok(());
        }
        let name = self
            .store
            .device(&peer)
            .map(|device| device.name.clone())
            .unwrap_or_default();
        let paused = {
            let mut refused = lock_any(&self.refused);
            refused.retain(|_, at| at.elapsed() < self.refusal_pause);
            refused.contains_key(&peer)
        };
        let answer = if self.store.allows(&peer, Capability::Input) && !paused {
            // Asked without holding the state lock: the user may take a while.
            let answer = if self.start_guarded() {
                let until = Instant::now() + self.guarded_wait;
                let answer = self.prompt.ask_guarded(&name, &|| Instant::now() < until);
                self.lock_state().guarded -= 1;
                answer
            } else {
                self.prompt.ask(&name)
            };
            if answer.is_none() {
                lock_any(&self.refused).insert(peer, Instant::now());
            }
            answer
        } else {
            None
        };
        let mut state = self.lock_state();
        let before = state.gate.grant_holder();
        let reply = match answer {
            Some(duration) => self.give_grant(&mut state, peer, session, duration, Instant::now()),
            None => Control::Ended,
        };
        self.after_change(&mut state, before);
        queue(&state, session, reply);
        Ok(())
    }

    /// D-61 (Copilot D57-2): a device that holds the grant, or waits for an extension, is not
    /// asked about again: its own keys could answer an ordinary question. Its own session hears
    /// what it already has; another of its connections is refused.
    fn already_asked(&self, peer: PublicKey, session: SessionId) -> Option<Control> {
        let state = self.lock_state();
        if let Some((holder, holder_session, left)) = state.gate.granted(Instant::now()) {
            if holder == peer {
                return Some(if holder_session == session {
                    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
                    Control::Granted {
                        seconds: seconds.clamp(1, u64::from(u32::MAX)) as u32,
                    }
                } else {
                    Control::Ended
                });
            }
        }
        let waiting = state.extending.map(|waiting| waiting.session)?;
        (state.peers.get(&waiting) == Some(&peer)).then(|| {
            if waiting == session {
                Control::Extending
            } else {
                Control::Ended
            }
        })
    }

    /// Before asking about a device: if another one controls this machine (or waits to extend),
    /// pause everyone's input until the answer, release held keys, and tell the controller to
    /// take input back. Returns true if so: the question must then need a code (D-61).
    fn start_guarded(&self) -> bool {
        let mut state = self.lock_state();
        let granted = state.gate.granted(Instant::now());
        if granted.is_none() && state.extending.is_none() {
            return false;
        }
        state.guarded += 1;
        if state.gate.controller().is_some() {
            release_all(&mut state);
        }
        if let Some((_, holder, _)) = granted {
            queue(&state, holder, Control::Asking);
        }
        true
    }

    /// After anything that may change who is in control: tell a session that lost its grant
    /// (expired, replaced, ended), and update the indicator. Leaving by `Leave` keeps the grant,
    /// so it is not told anything and may cross again.
    fn after_change(&self, state: &mut State, before: Option<SessionId>) {
        if let Some(old_session) = before {
            if state.gate.grant_holder() != Some(old_session) {
                queue(state, old_session, Control::Ended);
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

/// When `Receiver::serve_until` stops (D-62).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    /// stop after this long with nobody connected; zero never does
    pub idle: Duration,
    /// stop once the first session has ended and nobody is connected (`receive --once`)
    pub once: bool,
}

/// Why `serve_until` stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// nobody was connected for `Stop::idle`
    Idle,
    /// the first session ended (`Stop::once`)
    Once,
    /// this machine's kill switch was pressed (D-73)
    Killed,
}

/// Whether to stop, given how many paired devices are connected (`open`), since when nobody
/// has been, and whether a session has ended. Never while anyone is connected: a session or a
/// folder transfer in progress always finishes.
pub fn stop_reason(
    stop: Stop,
    open: usize,
    quiet_since: Instant,
    session_ended: bool,
    now: Instant,
) -> Option<Stopped> {
    if open > 0 {
        None
    } else if stop.once && session_ended {
        Some(Stopped::Once)
    } else if !stop.idle.is_zero() && now.saturating_duration_since(quiet_since) >= stop.idle {
        Some(Stopped::Idle)
    } else {
        None
    }
}

/// One open connection from a paired device, counted while it lives (D-62).
struct Open<'a> {
    receiver: &'a Receiver,
    /// it became a session (not a folder connection)
    session: bool,
}

impl<'a> Open<'a> {
    fn new(receiver: &'a Receiver) -> Self {
        receiver.open.fetch_add(1, Ordering::SeqCst);
        Self {
            receiver,
            session: false,
        }
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        // Before lowering `open`, so `serve_until` never sees nobody connected with an old time.
        *lock_any(&self.receiver.quiet_since) = Instant::now();
        if self.session {
            self.receiver.session_ended.store(true, Ordering::SeqCst);
        }
        self.receiver.open.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A fresh code for a question the controlling device must not answer (D-58, D-61), 1000 to
/// 9999. Made when the question is asked, after that device's input was cut off, so it can't
/// have typed it in advance. From the standard library's randomly keyed hasher: not for secrets,
/// but unknowable to another machine.
pub fn fresh_code() -> u16 {
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    hasher.write_u128(since_epoch.as_nanos());
    1000 + (hasher.finish() % 9000) as u16
}

/// One typed answer to a code question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeAnswer {
    /// the code, for this long
    Yes(Duration),
    /// Enter alone, or `n`
    No,
    /// anything else: try again
    Wrong,
}

/// `<code>` allows 1 hour, `<code> <minutes>` that many (1 to `MAX_ANSWER_MINUTES`). Enter
/// alone or `n` is no; anything else is wrong, including a line that only starts or ends right:
/// text the PC typed before the question would be part of the line.
pub fn code_answer(line: &str, code: u16) -> CodeAnswer {
    let line = line.trim();
    if line.is_empty() || line.eq_ignore_ascii_case("n") || line.eq_ignore_ascii_case("no") {
        return CodeAnswer::No;
    }
    let mut words = line.split_whitespace();
    if words.next() != Some(code.to_string().as_str()) {
        return CodeAnswer::Wrong;
    }
    let minutes = match words.next() {
        None => Some(60),
        Some(number) => number
            .parse::<u64>()
            .ok()
            .filter(|minutes| (1..=MAX_ANSWER_MINUTES).contains(minutes)),
    };
    match (minutes, words.next()) {
        (Some(minutes), None) => CodeAnswer::Yes(Duration::from_secs(minutes * 60)),
        _ => CodeAnswer::Wrong,
    }
}

/// Ask for `code` up to `CODE_TRIES` times. `ask` shows the question with the given note in
/// front (empty, or "Wrong code.") and returns the typed line, or `None` if the question was
/// withdrawn. A wrong code asks again; no, the last wrong try or a withdrawal is no.
pub fn ask_with_code(code: u16, mut ask: impl FnMut(&str) -> Option<String>) -> Option<Duration> {
    for tried in 0..CODE_TRIES {
        let note = if tried == 0 { "" } else { "Wrong code. " };
        match code_answer(&ask(note)?, code) {
            CodeAnswer::Yes(duration) => return Some(duration),
            CodeAnswer::No => return None,
            CodeAnswer::Wrong => {}
        }
    }
    None
}

fn lock_any<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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

/// Hand a message to a session's writer thread, never blocking. If its queue is full, the PC has
/// stopped reading: close its socket, so its reader ends and the session is cleaned up.
fn queue(state: &State, session: SessionId, control: Control) {
    if let Some(queue) = state.writers.get(&session) {
        if queue.try_send(control).is_err() {
            if let Some(socket) = state.sockets.get(&session) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}

/// Why the clipboard is being sent, which decides who hears about a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sending {
    /// the shortcut, pressed on the PC's keyboard with the pointer here (`ClipboardRequest`):
    /// the PC gets the reason; needs the grant
    Asked,
    /// auto mode, the PC crossed back: a refusal is printed here; needs the grant
    OnLeave,
    /// the user typed `send`: the caller prints the reason; the device is told nothing
    Typed,
}

fn send(writer: &mut ChannelWriter<TcpStream>, control: Control) -> Result<(), String> {
    let bytes = Message::Control(control)
        .encode()
        .map_err(|e| e.to_string())?;
    writer.send(&bytes).map_err(|e| e.to_string())
}
