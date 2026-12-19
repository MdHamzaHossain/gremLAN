//! Pairing two devices (docs/THREAT_MODEL.md rule 6).
//!
//! One side listens (`gremlan pair --listen`, on the laptop), the other connects. In pairing mode
//! both accept any key for this one connection, then:
//! 1. each sends `Hello` with the name it suggests for itself;
//! 2. both screens show the 6-digit code from the handshake (`Channel::pairing_code`), and each
//!    user is asked whether the two codes match. A device in the middle would cause different
//!    codes;
//! 3. each side that says yes sends `Confirm`, then waits for the other's `Confirm`;
//! 4. only when both said yes is the other device saved, with what this side's user allowed:
//!    input, clipboard each way (D-36) and the shared folder (D-44). Both sides are asked all of
//!    it: any machine can control any other (D-87), but only where its own user said so.
//!
//! One attempt per run: any "no", mismatch, timeout or error saves nothing. The listener takes
//! exactly one connection and closes.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use gremlan_proto::{Control, Message};
use gremlan_trust::{Capabilities, Capability, Channel, DeviceKey, PublicKey, TrustStore};

/// How long the listener waits for the other device, and each side for the other's answers.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);

/// The questions pairing asks this machine's user.
pub trait PairingQuestions {
    /// Show `code` and the other device's suggested name; true if the user says the code on the
    /// other screen is the same.
    fn codes_match(&self, code: &str, their_name: &str) -> bool;
    /// May this device control this machine's mouse and keyboard?
    fn allow_input(&self, their_name: &str) -> bool;
    /// May this device put text into this machine's clipboard?
    fn allow_clipboard_in(&self, their_name: &str) -> bool;
    /// May this device receive this machine's clipboard?
    fn allow_clipboard_out(&self, their_name: &str) -> bool;
    /// What may this device do with this machine's shared folder (D-44)?
    fn folder_access(&self, their_name: &str) -> FolderAccess;
}

/// Access to this machine's shared folder, as asked at pairing (D-44).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderAccess {
    None,
    /// browse and download
    Read,
    /// also upload, replace and delete
    Modify,
}

/// A finished pairing: the other device, as now saved in `store`.
#[derive(Debug)]
pub struct Paired {
    pub key: PublicKey,
    pub name: String,
}

/// Wait for one device to connect, and pair with it.
pub fn listen(
    listener: TcpListener,
    key: &DeviceKey,
    my_name: &str,
    store: &mut TrustStore,
    questions: &dyn PairingQuestions,
) -> Result<Paired, String> {
    let stream = accept_one(&listener, PAIRING_TIMEOUT)?;
    drop(listener); // exactly one attempt
    stream
        .set_read_timeout(Some(PAIRING_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let channel = Channel::accept(stream, key, |_| true).map_err(|e| e.to_string())?;
    exchange(channel, my_name, store, questions)
}

/// Connect to a device that is listening for pairing.
pub fn connect(
    address: SocketAddr,
    key: &DeviceKey,
    my_name: &str,
    store: &mut TrustStore,
    questions: &dyn PairingQuestions,
) -> Result<Paired, String> {
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|e| format!("cannot reach {address}: {e}"))?;
    stream
        .set_read_timeout(Some(PAIRING_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let channel = Channel::connect(stream, key, |_| true).map_err(|e| e.to_string())?;
    exchange(channel, my_name, store, questions)
}

fn exchange<S: Read + Write>(
    mut channel: Channel<S>,
    my_name: &str,
    store: &mut TrustStore,
    questions: &dyn PairingQuestions,
) -> Result<Paired, String> {
    let peer = *channel.peer();
    send(
        &mut channel,
        Control::Hello {
            name: my_name.to_owned(),
        },
    )?;
    let their_name = match receive(&mut channel)? {
        Control::Hello { name } => name,
        other => return Err(format!("expected the other device's name, got {other:?}")),
    };
    // Check the name before showing it: the paired-device list refuses names that could fake
    // the indicator (D-24).
    let mut updated = store.clone();
    updated
        .pair(peer, &their_name, Capabilities::none())
        .map_err(|e| e.to_string())?;

    if !questions.codes_match(&channel.pairing_code(), &their_name) {
        return Err("codes not confirmed; nothing saved".into());
    }
    send(&mut channel, Control::Confirm)?;
    match receive(&mut channel)? {
        Control::Confirm => {}
        other => return Err(format!("the other device did not confirm: {other:?}")),
    }

    let mut capabilities = Capabilities::none();
    if questions.allow_input(&their_name) {
        capabilities = capabilities.with(Capability::Input);
    }
    if questions.allow_clipboard_in(&their_name) {
        capabilities = capabilities.with(Capability::ClipboardIn);
    }
    if questions.allow_clipboard_out(&their_name) {
        capabilities = capabilities.with(Capability::ClipboardOut);
    }
    match questions.folder_access(&their_name) {
        FolderAccess::None => {}
        FolderAccess::Read => capabilities = capabilities.with(Capability::FolderRead),
        FolderAccess::Modify => capabilities = capabilities.with(Capability::FolderModify),
    }
    updated.set_capabilities(&peer, capabilities);
    *store = updated;
    Ok(Paired {
        key: peer,
        name: their_name,
    })
}

fn accept_one(listener: &TcpListener, timeout: Duration) -> Result<TcpStream, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).map_err(|e| e.to_string())?;
                return Ok(stream);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("no device connected in time".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn send<S: Read + Write>(channel: &mut Channel<S>, control: Control) -> Result<(), String> {
    let bytes = Message::Control(control)
        .encode()
        .map_err(|e| e.to_string())?;
    channel.send(&bytes).map_err(|e| e.to_string())
}

fn receive<S: Read + Write>(channel: &mut Channel<S>) -> Result<Control, String> {
    let bytes = channel.receive().map_err(|e| e.to_string())?;
    match Message::decode(&bytes).map_err(|e| e.to_string())? {
        Message::Control(control) => Ok(control),
        Message::Input(_) => Err("unexpected input while pairing".into()),
    }
}
