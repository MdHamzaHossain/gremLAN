//! The PC side, before capture starts: connect to a paired laptop, learn its screen size, and
//! ask its user for input control. The capture loop itself is Windows code in `main.rs`.
//!
//! The PC also only talks to a key it pinned when pairing: an impostor at the laptop's address
//! is refused before the PC reveals its own key (`Channel::connect`).

use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use gremlan_proto::{Control, Message};
use gremlan_trust::{Channel, ChannelReader, ChannelWriter, DeviceKey, TrustStore};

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
    // From here the reader waits for `Ended` with no time limit; the laptop's side has one.
    stream.set_read_timeout(None).map_err(|e| e.to_string())?;
    let (reader, writer) = channel.split().map_err(|e| e.to_string())?;
    Ok(Granted {
        reader,
        writer,
        screen,
        edge_keys,
        seconds,
        laptop_name,
    })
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
