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
//! - Any error ends the channel: after one failure, nothing more is sent or read.
//!
//! Handshake (Noise XX): `-> e`, `<- e, ee, s, es`, `-> s, se`. Each message is one frame.

use std::io::{Read, Write};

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
    transport: snow::TransportState,
    peer: PublicKey,
    handshake_hash: Vec<u8>,
    /// set after any error; the channel is dead from then on
    failed: bool,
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
        Ok(Self {
            stream,
            transport: handshake.into_transport_mode()?,
            peer,
            handshake_hash,
            failed: false,
        })
    }

    /// The peer's key, as authenticated by the handshake.
    pub fn peer(&self) -> &PublicKey {
        &self.peer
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
        self.check_alive()?;
        if payload.len() > MAX_PAYLOAD_LEN {
            // A local mistake, not the peer's: the channel stays usable.
            return Err(ChannelError::PayloadTooLarge(payload.len()));
        }
        let mut buffer = vec![0u8; payload.len() + TAG_LEN];
        let result = self
            .transport
            .write_message(payload, &mut buffer)
            .map_err(ChannelError::from)
            .and_then(|length| write_frame(&mut self.stream, &buffer[..length]));
        self.fail_on_error(result)
    }

    /// Read and decrypt one message. Any error (closed, bad frame, failed decryption) ends the
    /// channel.
    pub fn receive(&mut self) -> Result<Vec<u8>, ChannelError> {
        self.check_alive()?;
        let result = read_frame(&mut self.stream).and_then(|frame| {
            let mut payload = vec![0u8; frame.len()];
            let length = self.transport.read_message(&frame, &mut payload)?;
            payload.truncate(length);
            Ok(payload)
        });
        self.fail_on_error(result)
    }

    fn check_alive(&self) -> Result<(), ChannelError> {
        if self.failed {
            return Err(ChannelError::Io("channel already failed".into()));
        }
        Ok(())
    }

    fn fail_on_error<T>(&mut self, result: Result<T, ChannelError>) -> Result<T, ChannelError> {
        if result.is_err() {
            self.failed = true;
        }
        result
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
