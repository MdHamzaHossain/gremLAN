//! The secure channel: a Noise XX handshake, then encrypted, authenticated, length-framed
//! messages over any byte stream (TCP in use, an in-memory pipe in tests).
//!
//! Rules this file keeps (docs/THREAT_MODEL.md T1 to T3, trust-layer rule 1):
//! - The peer is identified **only** by the static key the handshake authenticated; whether to
//!   accept it is asked before any message is exchanged. The initiator asks before it sends its
//!   own static key, so an unknown responder never learns who we are.
//! - Every message after the handshake is encrypted and authenticated with a counter nonce:
//!   a replayed, reordered, altered or old-session message fails to decrypt.
//! - Frames are bounded (`MAX_FRAME_LEN`) and checked before any payload is read.
//! - The protocol version is bound into the handshake (`PROLOGUE`): different versions fail the
//!   handshake instead of misreading each other.
//! - Any error ends the channel: after one failure, nothing more is sent or read, in either
//!   direction, also after `split`.
//!
//! Handshake (Noise XX): `-> e`, `<- e, ee, s, es`, `-> s, se`. Each message is one frame.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::ChannelError;
use crate::identity::{DeviceKey, PublicKey};

/// Noise pattern and ciphers (D-18). Changing any part is a new protocol version.
pub const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

/// Bound into every handshake; peers with a different prologue can't complete it.
pub const PROLOGUE: &[u8] = b"gremLAN protocol 1";

/// Largest frame on the wire, header excluded. Input events are a few bytes; clipboard and files
/// will send chunks of at most this size. Far below Noise's own limit of 65,535.
pub const MAX_FRAME_LEN: usize = 4096;

/// Largest payload per message: a frame minus the 16-byte authentication tag.
pub const MAX_PAYLOAD_LEN: usize = MAX_FRAME_LEN - TAG_LEN;

const TAG_LEN: usize = 16;

/// An established channel to one authenticated peer.
pub struct Channel<S> {
    stream: S,
    peer: PublicKey,
    handshake_hash: Vec<u8>,
    sending: Direction,
    receiving: Direction,
}

/// One direction of a channel: the shared cipher state, this direction's message counter (the
/// Noise nonce), and the failure flag both directions share. Messages must arrive in exactly
/// the order they were sent, so a counter is all the replay protection a stream needs.
struct Direction {
    transport: Arc<snow::StatelessTransportState>,
    nonce: u64,
    failed: Arc<AtomicBool>,
}

impl<S: Read + Write> Channel<S> {
    /// Open a channel as the side that dialled. `accept_peer` is asked about the responder's key
    /// before we reveal ours; returning false aborts.
    pub fn connect(
        mut stream: S,
        key: &DeviceKey,
        accept_peer: impl FnOnce(&PublicKey) -> bool,
    ) -> Result<Self, ChannelError> {
        let mut handshake = builder(key)?.build_initiator()?;
        let mut buffer = vec![0u8; MAX_FRAME_LEN];

        let length = handshake.write_message(&[], &mut buffer)?; // -> e
        write_frame(&mut stream, &buffer[..length])?;

        read_handshake_message(&mut stream, &mut handshake)?; // <- e, ee, s, es
        let peer = remote_static(&handshake)?;
        if !accept_peer(&peer) {
            return Err(refused(&peer));
        }

        let length = handshake.write_message(&[], &mut buffer)?; // -> s, se
        write_frame(&mut stream, &buffer[..length])?;

        Self::finish(stream, handshake, peer)
    }

    /// Open a channel as the side that was dialled. `accept_peer` is asked about the initiator's
    /// key as soon as the handshake has authenticated it; returning false aborts.
    pub fn accept(
        mut stream: S,
        key: &DeviceKey,
        accept_peer: impl FnOnce(&PublicKey) -> bool,
    ) -> Result<Self, ChannelError> {
        let mut handshake = builder(key)?.build_responder()?;
        let mut buffer = vec![0u8; MAX_FRAME_LEN];

        read_handshake_message(&mut stream, &mut handshake)?; // -> e

        let length = handshake.write_message(&[], &mut buffer)?; // <- e, ee, s, es
        write_frame(&mut stream, &buffer[..length])?;

        read_handshake_message(&mut stream, &mut handshake)?; // -> s, se
        let peer = remote_static(&handshake)?;
        if !accept_peer(&peer) {
            return Err(refused(&peer));
        }

        Self::finish(stream, handshake, peer)
    }

    fn finish(
        stream: S,
        handshake: snow::HandshakeState,
        peer: PublicKey,
    ) -> Result<Self, ChannelError> {
        let handshake_hash = handshake.get_handshake_hash().to_vec();
        let transport = Arc::new(handshake.into_stateless_transport_mode()?);
        let failed = Arc::new(AtomicBool::new(false));
        Ok(Self {
            stream,
            peer,
            handshake_hash,
            sending: Direction::new(&transport, &failed),
            receiving: Direction::new(&transport, &failed),
        })
    }

    /// The peer's key, as authenticated by the handshake.
    pub fn peer(&self) -> &PublicKey {
        &self.peer
    }

    /// The stream itself, to set its timeouts. On Windows each handle of a socket (each
    /// `try_clone`) keeps its own timeouts, so set them here, on the handle the channel uses,
    /// before `split` (whose halves copy them).
    pub fn get_ref(&self) -> &S {
        &self.stream
    }

    /// Six digits both sides compute from this handshake. Shown on both screens when pairing: a
    /// device in the middle would have a different handshake on each side, so the codes differ.
    pub fn pairing_code(&self) -> String {
        let first = u32::from_be_bytes(
            self.handshake_hash[..4]
                .try_into()
                .expect("a BLAKE2s hash is 32 bytes"),
        );
        format!("{:06}", first % 1_000_000)
    }

    /// Encrypt and send one message.
    pub fn send(&mut self, payload: &[u8]) -> Result<(), ChannelError> {
        self.sending.send(&mut self.stream, payload)
    }

    /// Read and decrypt one message. Any error (closed, bad frame, failed decryption) ends the
    /// channel.
    pub fn receive(&mut self) -> Result<Vec<u8>, ChannelError> {
        self.receiving.receive(&mut self.stream)
    }
}

impl<S: SplitStream> Channel<S> {
    /// Split into a half that reads and a half that writes, for use on two threads (the PC sends
    /// input while listening for the laptop ending the grant). A failure in either half ends
    /// both.
    pub fn split(self) -> Result<Halves<S>, ChannelError> {
        let (reader, writer) = self.stream.split()?;
        Ok((
            ChannelReader {
                stream: reader,
                peer: self.peer,
                receiving: self.receiving,
            },
            ChannelWriter {
                stream: writer,
                peer: self.peer,
                sending: self.sending,
            },
        ))
    }
}

/// What `Channel::split` returns.
pub type Halves<S> = (
    ChannelReader<<S as SplitStream>::Reader>,
    ChannelWriter<<S as SplitStream>::Writer>,
);

/// A byte stream that can be split into a reading and a writing end.
pub trait SplitStream {
    type Reader: Read;
    type Writer: Write;
    fn split(self) -> std::io::Result<(Self::Reader, Self::Writer)>;
}

impl SplitStream for TcpStream {
    type Reader = TcpStream;
    type Writer = TcpStream;
    fn split(self) -> std::io::Result<(TcpStream, TcpStream)> {
        Ok((self.try_clone()?, self))
    }
}

/// The reading half of a split channel.
pub struct ChannelReader<R> {
    stream: R,
    peer: PublicKey,
    receiving: Direction,
}

impl<R: Read> ChannelReader<R> {
    pub fn peer(&self) -> &PublicKey {
        &self.peer
    }

    /// The stream itself (see `Channel::get_ref`).
    pub fn get_ref(&self) -> &R {
        &self.stream
    }

    pub fn receive(&mut self) -> Result<Vec<u8>, ChannelError> {
        self.receiving.receive(&mut self.stream)
    }
}

/// The writing half of a split channel.
pub struct ChannelWriter<W> {
    stream: W,
    peer: PublicKey,
    sending: Direction,
}

impl<W: Write> ChannelWriter<W> {
    pub fn peer(&self) -> &PublicKey {
        &self.peer
    }

    /// The stream itself (see `Channel::get_ref`).
    pub fn get_ref(&self) -> &W {
        &self.stream
    }

    pub fn send(&mut self, payload: &[u8]) -> Result<(), ChannelError> {
        self.sending.send(&mut self.stream, payload)
    }
}

impl Direction {
    fn new(transport: &Arc<snow::StatelessTransportState>, failed: &Arc<AtomicBool>) -> Self {
        Self {
            transport: Arc::clone(transport),
            nonce: 0,
            failed: Arc::clone(failed),
        }
    }

    fn send(&mut self, stream: &mut impl Write, payload: &[u8]) -> Result<(), ChannelError> {
        self.check_alive()?;
        if payload.len() > MAX_PAYLOAD_LEN {
            // A local mistake, not the peer's: the channel stays usable.
            return Err(ChannelError::PayloadTooLarge(payload.len()));
        }
        let mut buffer = vec![0u8; payload.len() + TAG_LEN];
        let result = self
            .transport
            .write_message(self.nonce, payload, &mut buffer)
            .map_err(ChannelError::from)
            .and_then(|length| write_frame(stream, &buffer[..length]));
        self.advance(result)
    }

    fn receive(&mut self, stream: &mut impl Read) -> Result<Vec<u8>, ChannelError> {
        self.check_alive()?;
        let result = read_frame(stream).and_then(|frame| {
            let mut payload = vec![0u8; frame.len()];
            let length = self
                .transport
                .read_message(self.nonce, &frame, &mut payload)?;
            payload.truncate(length);
            Ok(payload)
        });
        self.advance(result)
    }

    fn check_alive(&self) -> Result<(), ChannelError> {
        if self.failed.load(Ordering::SeqCst) {
            return Err(ChannelError::Io("channel already failed".into()));
        }
        // Never reached in practice (2^64 messages), but a reused nonce would break the cipher.
        if self.nonce == u64::MAX {
            self.failed.store(true, Ordering::SeqCst);
            return Err(ChannelError::Crypto("message counter exhausted".into()));
        }
        Ok(())
    }

    /// Count the message on success; on any error, end the channel in both directions.
    fn advance<T>(&mut self, result: Result<T, ChannelError>) -> Result<T, ChannelError> {
        match result {
            Ok(value) => {
                self.nonce += 1;
                Ok(value)
            }
            Err(error) => {
                self.failed.store(true, Ordering::SeqCst);
                Err(error)
            }
        }
    }
}

// ---------------- handshake helpers

fn builder(key: &DeviceKey) -> Result<snow::Builder<'_>, ChannelError> {
    Ok(snow::Builder::new(NOISE_PARAMS.parse()?)
        .local_private_key(key.private_bytes())?
        .prologue(PROLOGUE)?)
}

/// Read one handshake message. XX carries no payload in our use, so any payload is refused.
fn read_handshake_message(
    stream: &mut impl Read,
    handshake: &mut snow::HandshakeState,
) -> Result<(), ChannelError> {
    let frame = read_frame(stream)?;
    let mut payload = vec![0u8; frame.len()];
    let length = handshake.read_message(&frame, &mut payload)?;
    if length != 0 {
        return Err(ChannelError::Crypto("unexpected handshake payload".into()));
    }
    Ok(())
}

fn remote_static(handshake: &snow::HandshakeState) -> Result<PublicKey, ChannelError> {
    handshake
        .get_remote_static()
        .and_then(PublicKey::from_bytes)
        .ok_or_else(|| ChannelError::Crypto("handshake gave no peer key".into()))
}

fn refused(peer: &PublicKey) -> ChannelError {
    ChannelError::PeerRefused {
        fingerprint: peer.fingerprint(),
    }
}

// ---------------- framing: u16 big-endian length, then that many bytes

fn write_frame(stream: &mut impl Write, frame: &[u8]) -> Result<(), ChannelError> {
    // Callers only build frames up to MAX_FRAME_LEN, which fits in u16.
    let length =
        u16::try_from(frame.len()).map_err(|_| ChannelError::BadFrameLength(frame.len()))?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(frame)?;
    stream.flush()?;
    Ok(())
}

fn read_frame(stream: &mut impl Read) -> Result<Vec<u8>, ChannelError> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let length = usize::from(u16::from_be_bytes(header));
    // Checked before allocating or reading anything the peer chose.
    if length == 0 || length > MAX_FRAME_LEN {
        return Err(ChannelError::BadFrameLength(length));
    }
    let mut frame = vec![0u8; length];
    stream.read_exact(&mut frame)?;
    Ok(frame)
}
