//! Finding machines on the local network, so nobody has to type an IP address.
//!
//! A machine that is pairing or receiving answers a question sent to the whole network. It never
//! announces itself unasked. **An answer only suggests an address**: it proves nothing, and the
//! pinned key and the pairing code still decide who is on the other end.

use gremlan_trust::PublicKey;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// UDP port asked on. Fixed, whatever TCP port the answer names.
pub const DISCOVERY_PORT: u16 = 4250;
/// How long `find` waits for answers.
pub const FIND_WAIT: Duration = Duration::from_secs(2);
/// A question is exactly this long, and an answer is shorter, so answering a forged sender
/// never sends more than was received.
pub const QUESTION_BYTES: usize = 128;
/// The longest name an answer carries.
pub const MAX_NAME_BYTES: usize = 64;
/// The most machines one `find` lists, so a noisy network can't fill memory.
pub const MAX_FOUND: usize = 64;

const QUESTION: &[u8] = b"gremLAN?1";
const ANSWER: &[u8] = b"gremLAN!1";
/// The start of a key's fingerprint: 4 groups of 4 hex digits.
const KEY_HINT_BYTES: usize = 19;
const POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `pair --listen`: waiting to be paired with
    Pairing = 1,
    /// `receive`: waiting to be controlled
    Receiving = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// where to connect: the answer's source address and the TCP port it named
    pub address: SocketAddr,
    pub mode: Mode,
    pub name: String,
    key_hint: String,
}

impl Found {
    /// Whether the answer claims to be the holder of `key`. Only a hint; the handshake proves it.
    pub fn claims(&self, key: &PublicKey) -> bool {
        key.fingerprint().starts_with(&self.key_hint)
    }
}

/// Answers questions until dropped.
pub struct Announcer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Answer on `socket` that this machine is in `mode`, on TCP `port`.
pub fn announce(
    socket: UdpSocket,
    mode: Mode,
    port: u16,
    name: &str,
    key: &PublicKey,
) -> Result<Announcer, String> {
    socket
        .set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    let answer = encode_answer(mode, port, name, key);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("gremlan-discovery".into())
        .spawn({
            let stop = Arc::clone(&stop);
            move || {
                let mut buffer = [0; QUESTION_BYTES + 1];
                while !stop.load(Ordering::SeqCst) {
                    match socket.recv_from(&mut buffer) {
                        Ok((n, from)) if is_question(&buffer[..n]) && is_local(from.ip()) => {
                            let _ = socket.send_to(&answer, from);
                        }
                        Ok(_) => {}
                        // Timeouts, and Windows reporting that an earlier answer bounced.
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(_) => std::thread::sleep(POLL / 4),
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Announcer {
        stop,
        thread: Some(thread),
    })
}

/// Ask everyone on the local network, and collect answers for `wait`.
pub fn find(wait: Duration) -> Result<Vec<Found>, String> {
    let everyone = SocketAddr::from((Ipv4Addr::BROADCAST, DISCOVERY_PORT));
    find_at(everyone, wait)
}

/// `find`, asking at `target`.
pub fn find_at(target: SocketAddr, wait: Duration) -> Result<Vec<Found>, String> {
    // Only a broadcast needs to leave by a chosen card.
    let from = match target.ip() {
        IpAddr::V4(ip) if ip.is_broadcast() => primary_address(),
        _ => Ipv4Addr::UNSPECIFIED.into(),
    };
    let socket = UdpSocket::bind((from, 0)).map_err(|e| format!("cannot look for devices: {e}"))?;
    socket.set_broadcast(true).map_err(|e| e.to_string())?;
    socket
        .set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    let mut question = [0; QUESTION_BYTES];
    question[..QUESTION.len()].copy_from_slice(QUESTION);
    socket
        .send_to(&question, target)
        .map_err(|e| format!("cannot look for devices: {e}"))?;

    let mut found: Vec<Found> = Vec::new();
    let deadline = Instant::now() + wait;
    let mut buffer = [0; QUESTION_BYTES];
    while Instant::now() < deadline && found.len() < MAX_FOUND {
        let Ok((n, from)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        if !is_local(from.ip()) {
            continue;
        }
        if let Some(answer) = decode_answer(&buffer[..n], from.ip()) {
            if !found.contains(&answer) {
                found.push(answer);
            }
        }
    }
    Ok(found)
}

/// The address of the interface used to reach other networks. Asking from it sends the question
/// out of the real network card, not a virtual one. Nothing is sent to find it.
fn primary_address() -> IpAddr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| {
            s.connect((Ipv4Addr::new(192, 0, 2, 1), DISCOVERY_PORT))?;
            s.local_addr()
        })
        .map_or(Ipv4Addr::UNSPECIFIED.into(), |a| a.ip())
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(_) => false,
    }
}

fn is_question(bytes: &[u8]) -> bool {
    bytes.len() == QUESTION_BYTES && bytes.starts_with(QUESTION)
}

/// A name that can be printed: no control or invisible layout characters.
fn printable(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn encode_answer(mode: Mode, port: u16, name: &str, key: &PublicKey) -> Vec<u8> {
    let mut short = String::new();
    for c in name.chars().filter(|c| printable(*c)) {
        if short.len() + c.len_utf8() > MAX_NAME_BYTES {
            break;
        }
        short.push(c);
    }
    let mut bytes = ANSWER.to_vec();
    bytes.push(mode as u8);
    bytes.extend_from_slice(&port.to_be_bytes());
    bytes.extend_from_slice(&key.fingerprint().as_bytes()[..KEY_HINT_BYTES]);
    bytes.extend_from_slice(short.as_bytes());
    bytes
}

/// Strict: anything else is ignored.
fn decode_answer(bytes: &[u8], from: IpAddr) -> Option<Found> {
    let rest = bytes.strip_prefix(ANSWER)?;
    let (&mode, rest) = rest.split_first()?;
    let mode = match mode {
        1 => Mode::Pairing,
        2 => Mode::Receiving,
        _ => return None,
    };
    let (port, rest) = rest.split_first_chunk::<2>()?;
    let port = u16::from_be_bytes(*port);
    let (hint, name) = rest.split_at_checked(KEY_HINT_BYTES)?;
    let hint = std::str::from_utf8(hint).ok()?;
    let name = std::str::from_utf8(name).ok()?;
    let hint_ok = hint.chars().all(|c| c.is_ascii_hexdigit() || c == ' ');
    if port == 0 || !hint_ok || name.len() > MAX_NAME_BYTES || !name.chars().all(printable) {
        return None;
    }
    Some(Found {
        address: SocketAddr::new(from, port),
        mode,
        name: name.to_owned(),
        key_hint: hint.to_owned(),
    })
}
