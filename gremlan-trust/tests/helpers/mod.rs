//! An in-memory byte pipe for channel tests. Each end records everything it writes and the test
//! can inject raw bytes into either end, to replay or tamper with frames exactly.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const READ_TIMEOUT: Duration = Duration::from_secs(2);

use gremlan_trust::{Channel, ChannelError, DeviceKey, PublicKey, SplitStream};

pub struct PipeEnd {
    incoming: Receiver<Vec<u8>>,
    pending: VecDeque<u8>,
    outgoing: Sender<Vec<u8>>,
    /// every byte this end wrote, in order
    pub written: Arc<Mutex<Vec<u8>>>,
    /// while true, writes are recorded but not delivered: a frame the test can hold back,
    /// alter or reorder before injecting it
    pub muted: Arc<AtomicBool>,
}

impl Read for PipeEnd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            // Like a socket with a read timeout: the test's injection handles keep the pipe open,
            // so a peer that gave up shows as a timeout rather than a hang.
            match self.incoming.recv_timeout(READ_TIMEOUT) {
                Ok(chunk) => self.pending.extend(chunk),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "pipe read timed out",
                    ))
                }
            }
        }
        let count = buf.len().min(self.pending.len());
        for (slot, byte) in buf.iter_mut().zip(self.pending.drain(..count)) {
            *slot = byte;
        }
        Ok(count)
    }
}

impl Write for PipeEnd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.lock().unwrap().extend_from_slice(buf);
        if !self.muted.load(Ordering::SeqCst) {
            // A closed peer is not an error here; reads on that side see end of stream.
            let _ = self.outgoing.send(buf.to_vec());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Handles the test keeps: inject raw bytes into an end's incoming side.
pub struct Wire {
    pub into_a: Sender<Vec<u8>>,
    pub into_b: Sender<Vec<u8>>,
}

pub fn pipe() -> (PipeEnd, PipeEnd, Wire) {
    let (to_a, from_b_for_a) = mpsc::channel();
    let (to_b, from_a_for_b) = mpsc::channel();
    let a = PipeEnd {
        incoming: from_b_for_a,
        pending: VecDeque::new(),
        outgoing: to_b.clone(),
        written: Arc::default(),
        muted: Arc::default(),
    };
    let b = PipeEnd {
        incoming: from_a_for_b,
        pending: VecDeque::new(),
        outgoing: to_a.clone(),
        written: Arc::default(),
        muted: Arc::default(),
    };
    (
        a,
        b,
        Wire {
            into_a: to_a,
            into_b: to_b,
        },
    )
}

/// Both results of a handshake, and every byte `a` wrote during it.
pub struct Handshake {
    pub a: Result<Channel<PipeEnd>, ChannelError>,
    pub b: Result<Channel<PipeEnd>, ChannelError>,
    pub a_log: Arc<Mutex<Vec<u8>>>,
}

/// Run a handshake: `a` connects, `b` accepts, each accepting only `a_accepts` / `b_accepts`.
pub fn handshake(
    a_key: &DeviceKey,
    b_key: DeviceKey,
    a_accepts: Option<PublicKey>,
    b_accepts: Option<PublicKey>,
) -> Handshake {
    let (a_end, b_end, _wire) = pipe();
    let a_log = a_end.written.clone();
    let b_thread =
        thread::spawn(move || Channel::accept(b_end, &b_key, |peer| Some(*peer) == b_accepts));
    let a = Channel::connect(a_end, a_key, |peer| Some(*peer) == a_accepts);
    let b = b_thread.join().unwrap();
    Handshake { a, b, a_log }
}

/// Two devices that have paired with each other, with a working channel, and the test's
/// handles on the wire between them.
pub struct Paired {
    pub a: Channel<PipeEnd>,
    pub b: Channel<PipeEnd>,
    pub wire: Wire,
    a_log: Arc<Mutex<Vec<u8>>>,
    a_muted: Arc<AtomicBool>,
}

impl Paired {
    /// Send from `a` and return the frame's bytes, delivered to `b` as normal.
    pub fn send_from_a(&mut self, payload: &[u8]) -> Vec<u8> {
        let a = &mut self.a;
        bytes_written_by(&self.a_log, || a.send(payload).unwrap())
    }

    /// Send from `a` but hold the frame back: `b` never gets it unless the test injects it.
    pub fn capture_from_a(&mut self, payload: &[u8]) -> Vec<u8> {
        self.a_muted.store(true, Ordering::SeqCst);
        let frame = self.send_from_a(payload);
        self.a_muted.store(false, Ordering::SeqCst);
        frame
    }

    /// Put raw bytes on the wire towards `b`.
    pub fn inject_into_b(&self, bytes: Vec<u8>) {
        self.wire.into_b.send(bytes).unwrap();
    }
}

pub fn paired() -> Paired {
    let a_key = DeviceKey::generate().unwrap();
    let b_key = DeviceKey::generate().unwrap();
    let (a_public, b_public) = (a_key.public(), b_key.public());

    let (a_end, b_end, wire) = pipe();
    let a_log = a_end.written.clone();
    let a_muted = a_end.muted.clone();
    let b_thread = thread::spawn(move || Channel::accept(b_end, &b_key, |peer| *peer == a_public));
    let a = Channel::connect(a_end, &a_key, |peer| *peer == b_public).unwrap();
    let b = b_thread.join().unwrap().unwrap();
    Paired {
        a,
        b,
        wire,
        a_log,
        a_muted,
    }
}

/// The bytes `log` gained while `f` ran.
pub fn bytes_written_by(log: &Arc<Mutex<Vec<u8>>>, f: impl FnOnce()) -> Vec<u8> {
    let start = log.lock().unwrap().len();
    f();
    log.lock().unwrap()[start..].to_vec()
}

/// The two ends of a split `PipeEnd`.
pub struct PipeReader(PipeEnd);
pub struct PipeWriter {
    outgoing: Sender<Vec<u8>>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.lock().unwrap().extend_from_slice(buf);
        let _ = self.outgoing.send(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SplitStream for PipeEnd {
    type Reader = PipeReader;
    type Writer = PipeWriter;
    fn split(self) -> io::Result<(PipeReader, PipeWriter)> {
        let writer = PipeWriter {
            outgoing: self.outgoing.clone(),
            written: self.written.clone(),
        };
        Ok((PipeReader(self), writer))
    }
}
