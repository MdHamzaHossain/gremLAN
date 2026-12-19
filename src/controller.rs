//! The PC side, before capture starts: connect to a paired laptop, learn its screen size, and
//! ask its user for input control. The capture loop itself is Windows code in `main.rs`.
//!
//! The PC also only talks to a key it pinned when pairing: an impostor at the laptop's address
//! is refused before the PC reveals its own key (`Channel::connect`).
//!
//! The PC's own clipboard rules (D-36) are here too, so they hold whatever the laptop does:
//! laptop text is written only if the PC allows the laptop `clipboard-in` (`LaptopMessages`), and only while the PC is unlocked;
//! the PC's text leaves only to a laptop with `clipboard-out` (`clipboard_for`).
//!
//! Shared folders (D-45): the PC opens every folder connection, since it listens on no port.
//! `ask_folder` opens one to use the laptop's folder (the laptop decides what is allowed);
//! `serve_folder` opens one the laptop may use for the PC's folder, decided here by what the PC
//! allows the laptop (`gremlan_files::Host`).

use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::receiver::LockState;
use gremlan_clipboard::{Assembler, Clipboard, LastShared};
use gremlan_files::{Access, Asker, Host};
use gremlan_proto::{Control, Message, NoClipboard};
use gremlan_trust::{
    Capability, Channel, ChannelReader, ChannelWriter, DeviceKey, PublicKey, TrustStore,
};

/// Longest a send to a controlled laptop may block before that laptop counts as gone. Sends
/// only block once the socket's buffer is full, which a laptop that reads never lets happen.
pub const CONTROL_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long to wait for the laptop to accept the TCP connection.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the laptop's user has to answer "allow?" before the PC gives up.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

/// How often to send `KeepAlive` when there is no input to send. Well under the laptop's
/// `RECEIVE_TIMEOUT` (15 s).
pub const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// A laptop that granted input.
pub struct Granted {
    pub reader: ChannelReader<TcpStream>,
    pub writer: ChannelWriter<TcpStream>,
    pub screen: (u32, u32),
    /// keys the laptop wants held to cross back out of its screen; empty crosses on touch
    pub edge_keys: Vec<u16>,
    pub seconds: u32,
    pub laptop_name: String,
    /// the laptop's key, as the handshake checked it
    pub laptop: PublicKey,
}

/// Connect, check the laptop's key, read its screen size and edge keys, and ask for input.
pub fn request_control(
    address: SocketAddr,
    key: &DeviceKey,
    store: &TrustStore,
) -> Result<Granted, String> {
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|e| format!("cannot reach {address}: {e}"))?;
    stream
        .set_read_timeout(Some(ANSWER_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut channel = Channel::connect(
        stream.try_clone().map_err(|e| e.to_string())?,
        key,
        |peer| store.is_paired(peer),
    )
    .map_err(|e| e.to_string())?;
    let laptop = *channel.peer();
    let laptop_name = store
        .device(channel.peer())
        .map(|device| device.name.clone())
        .unwrap_or_default();

    let screen = match receive_control(&mut channel)? {
        Control::Screen { width, height } => (width, height),
        other => return Err(format!("expected the screen size, got {other:?}")),
    };
    let edge_keys = match receive_control(&mut channel)? {
        Control::EdgeKeys { keys } => keys,
        other => return Err(format!("expected the edge keys, got {other:?}")),
    };
    send_control(&mut channel, Control::RequestInput)?;
    let seconds = match receive_control(&mut channel)? {
        Control::Granted { seconds } => seconds,
        Control::Ended => return Err(format!("{laptop_name} refused input")),
        other => return Err(format!("expected an answer, got {other:?}")),
    };
    let (reader, writer) = channel.split().map_err(|e| e.to_string())?;
    // Set on each half's own handle: on Windows each handle of a socket keeps its own timeouts.
    // The reader waits for `Ended` with no time limit (the laptop's side has one). A laptop that
    // stops reading (its `receive` suspended, the machine hung) fills the buffer: a send then
    // fails instead of blocking `control` for every laptop.
    reader
        .get_ref()
        .set_read_timeout(None)
        .map_err(|e| e.to_string())?;
    writer
        .get_ref()
        .set_write_timeout(Some(CONTROL_WRITE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    Ok(Granted {
        reader,
        writer,
        screen,
        edge_keys,
        seconds,
        laptop_name,
        laptop,
    })
}

/// Run `work` and keep the session alive meanwhile. Starting capture on Linux waits for someone to
/// answer the desktop's dialog, and the laptop ends a session that says nothing for 15 s. `every`
/// is `KEEP_ALIVE`, shorter in tests.
pub fn keep_alive_while<T: Send>(
    writer: &mut ChannelWriter<TcpStream>,
    every: Duration,
    work: impl FnOnce() -> T + Send,
) -> T {
    std::thread::scope(|scope| {
        let working = scope.spawn(work);
        let mut last = Instant::now();
        while !working.is_finished() {
            std::thread::sleep(Duration::from_millis(50));
            if last.elapsed() >= every {
                last = Instant::now();
                // A connection that failed is noticed by the loop that comes next.
                if let Ok(bytes) = Message::Control(Control::KeepAlive).encode() {
                    let _ = writer.send(&bytes);
                }
            }
        }
        working
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// What a message from the laptop meant, for the PC's reader thread.
#[derive(Debug, PartialEq, Eq)]
pub enum FromLaptop {
    /// control is over
    Ended,
    /// the laptop is locked: take input back here; control may resume after it unlocks (D-55)
    Locked,
    /// the grant ran out: take input back here; the laptop's user may extend it (D-58)
    Extending,
    /// another device asked the laptop for control: take input back while its user answers
    /// (D-61); `Ended` follows if that device is allowed
    Asking,
    /// the laptop's user extended control, for this many seconds: the PC may cross again
    Granted(u32),
    /// laptop text was written to the PC's clipboard (bytes)
    Clipboard(usize),
    /// laptop text arrived and was not used, and why
    Refused(NoClipboard),
    /// the laptop answered that it sent no clipboard, and why
    NoClipboard(NoClipboard),
    /// nothing to do
    Nothing,
}

/// How long the PC doesn't cross after a locked laptop sent input back (D-55). The PC can't
/// know when the laptop unlocks; without a pause, pushing at the edge crossed and bounced over
/// and over, the cursor jumping between the screen's middle and the edge (2026-12-16).
pub const LOCKED_PAUSE: Duration = Duration::from_secs(2);

/// When the PC should not cross to the laptop: while the laptop's user is asked to extend
/// (until `Granted`, D-58), and for `LOCKED_PAUSE` after the laptop said it is locked.
#[derive(Debug, Default)]
pub struct CrossingPause {
    extending: bool,
    locked_until: Option<Instant>,
}

impl CrossingPause {
    pub fn locked(&mut self, now: Instant) {
        self.locked_until = Some(now + LOCKED_PAUSE);
    }

    pub fn extending(&mut self) {
        self.extending = true;
    }

    /// The laptop takes input again: this also ends a pause left over from a locked bounce.
    pub fn extended(&mut self) {
        self.extending = false;
        self.locked_until = None;
    }

    pub fn paused(&self, now: Instant) -> bool {
        self.extending || self.locked_until.is_some_and(|until| now < until)
    }
}

/// Reads the laptop's messages on the PC.
pub struct LaptopMessages {
    laptop: PublicKey,
    incoming: Assembler,
    last: LastShared,
    lock: Arc<dyn LockState>,
}

impl LaptopMessages {
    pub fn new(laptop: PublicKey, lock: Arc<dyn LockState>) -> Self {
        Self {
            laptop,
            lock,
            incoming: Assembler::new(),
            last: LastShared::default(),
        }
    }

    /// Note text written from the laptop here, so auto mode doesn't send it back (D-47).
    pub fn with_last_shared(mut self, last: LastShared) -> Self {
        self.last = last;
        self
    }

    /// An error means the laptop broke the protocol: the PC ends the session.
    pub fn on_message(
        &mut self,
        bytes: &[u8],
        store: &TrustStore,
        clipboard: Option<&mut (dyn Clipboard + '_)>,
    ) -> Result<FromLaptop, String> {
        let control = match Message::decode(bytes).map_err(|e| e.to_string())? {
            Message::Control(control) => control,
            Message::Input(event) => return Err(format!("the laptop sent input: {event:?}")),
        };
        Ok(match control {
            Control::Ended => FromLaptop::Ended,
            Control::Locked => FromLaptop::Locked,
            Control::Extending => FromLaptop::Extending,
            Control::Asking => FromLaptop::Asking,
            Control::Granted { seconds } => FromLaptop::Granted(seconds),
            Control::ClipboardStart { length } => {
                self.incoming.start(length)?;
                FromLaptop::Nothing
            }
            Control::ClipboardData { bytes } => {
                match self.incoming.data(&bytes, Instant::now())? {
                    None => FromLaptop::Nothing,
                    Some(_) if !store.allows(&self.laptop, Capability::ClipboardIn) => {
                        FromLaptop::Refused(NoClipboard::NotAllowed)
                    }
                    // A locked PC's clipboard is left alone, whatever the laptop sends.
                    Some(_) if self.lock.is_locked() => FromLaptop::Refused(NoClipboard::Locked),
                    Some(text) => match clipboard.map(|c| c.write(&text)) {
                        Some(Ok(())) => {
                            self.last.remember(&text);
                            FromLaptop::Clipboard(text.len())
                        }
                        Some(Err(error)) => {
                            eprintln!("could not write the clipboard: {error}");
                            FromLaptop::Refused(NoClipboard::Unavailable)
                        }
                        None => FromLaptop::Refused(NoClipboard::Unavailable),
                    },
                }
            }
            Control::NoClipboard { reason } => FromLaptop::NoClipboard(reason),
            // v1: the PC's clipboard is never read on the laptop's request.
            Control::ClipboardRequest | Control::KeepAlive => FromLaptop::Nothing,
            other => return Err(format!("unexpected message from the laptop: {other:?}")),
        })
    }
}

/// The messages that send the PC's clipboard to `laptop`, or why it may not go.
pub fn clipboard_for(
    laptop: &PublicKey,
    store: &TrustStore,
    clipboard: &mut dyn Clipboard,
    ignored_apps: &[String],
) -> Result<Vec<Control>, NoClipboard> {
    clipboard_to_send(
        laptop,
        store,
        clipboard,
        ignored_apps,
        &LastShared::default(),
        false,
    )
}

/// `clipboard_for`, noting what is sent in `last`. With `only_new` (auto mode, D-47), text that
/// is the same as what last crossed either way gives no messages (`Ok` and empty).
pub fn clipboard_to_send(
    laptop: &PublicKey,
    store: &TrustStore,
    clipboard: &mut dyn Clipboard,
    ignored_apps: &[String],
    last: &LastShared,
    only_new: bool,
) -> Result<Vec<Control>, NoClipboard> {
    if !store.allows(laptop, Capability::ClipboardOut) {
        return Err(NoClipboard::NotAllowed);
    }
    let copied = clipboard.read().map_err(|error| {
        eprintln!("could not read the clipboard: {error}");
        NoClipboard::Unavailable
    })?;
    let text = gremlan_clipboard::outgoing(&copied, ignored_apps)?;
    if only_new && !last.is_new(text) {
        return Ok(Vec::new());
    }
    last.remember(text);
    Ok(gremlan_clipboard::pieces(text))
}

/// How long the PC waits for each answer when it uses the laptop's folder.
pub const FOLDER_ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// Open a connection for using the laptop's shared folder.
pub fn ask_folder(
    address: SocketAddr,
    key: &DeviceKey,
    store: &TrustStore,
) -> Result<Asker<TcpStream, TcpStream>, String> {
    ask_folder_cancellable(address, key, store).map(|(asker, _)| asker)
}

/// `ask_folder`, plus the connection's socket: shutting it down from another thread cancels
/// whatever the asker is doing (the terminal's `cancel`).
pub fn ask_folder_cancellable(
    address: SocketAddr,
    key: &DeviceKey,
    store: &TrustStore,
) -> Result<(Asker<TcpStream, TcpStream>, TcpStream), String> {
    let (channel, _, socket) = open_folder(address, key, store, true, Some(FOLDER_ANSWER_TIMEOUT))?;
    let (reader, writer) = channel.split().map_err(|e| e.to_string())?;
    Ok((Asker::new(reader, writer), socket))
}

/// Offer the PC's shared folder to the laptop, and answer its requests until the connection
/// ends. Each request is checked against what this PC's store allows the laptop.
pub fn serve_folder(
    address: SocketAddr,
    key: &DeviceKey,
    store: &TrustStore,
    host: &Host,
) -> Result<(), String> {
    // Waits for the laptop's user with no time limit; ended by the connection closing.
    let (channel, laptop, _) = open_folder(address, key, store, false, None)?;
    let name = store
        .device(&laptop)
        .map(|device| device.name.clone())
        .unwrap_or_default();
    let (mut reader, mut writer) = channel.split().map_err(|e| e.to_string())?;
    host.serve(&mut reader, &mut writer, &name, Access::of(store, &laptop))
}

/// Connect, check the laptop's key, read past its greeting, and say this is a folder
/// connection (`yours`: the PC will use the laptop's folder).
fn open_folder(
    address: SocketAddr,
    key: &DeviceKey,
    store: &TrustStore,
    yours: bool,
    answer_timeout: Option<Duration>,
) -> Result<(Channel<TcpStream>, PublicKey, TcpStream), String> {
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|e| format!("cannot reach {address}: {e}"))?;
    stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut channel = Channel::connect(
        stream.try_clone().map_err(|e| e.to_string())?,
        key,
        |peer| store.is_paired(peer),
    )
    .map_err(|e| e.to_string())?;
    let laptop = *channel.peer();
    for expected in ["the screen size", "the edge keys"] {
        match receive_control(&mut channel)? {
            Control::Screen { .. } | Control::EdgeKeys { .. } => {}
            other => return Err(format!("expected {expected}, got {other:?}")),
        }
    }
    send_control(&mut channel, Control::OpenFolder { yours })?;
    // On the channel's own handle, which `split` copies (see `Channel::get_ref`).
    channel
        .get_ref()
        .set_read_timeout(answer_timeout)
        .map_err(|e| e.to_string())?;
    Ok((channel, laptop, stream))
}

fn receive_control(channel: &mut Channel<TcpStream>) -> Result<Control, String> {
    let bytes = channel.receive().map_err(|e| e.to_string())?;
    match Message::decode(&bytes).map_err(|e| e.to_string())? {
        Message::Control(control) => Ok(control),
        Message::Input(event) => Err(format!("unexpected input from the laptop: {event:?}")),
    }
}

fn send_control(channel: &mut Channel<TcpStream>, control: Control) -> Result<(), String> {
    let bytes = Message::Control(control)
        .encode()
        .map_err(|e| e.to_string())?;
    channel.send(&bytes).map_err(|e| e.to_string())
}
