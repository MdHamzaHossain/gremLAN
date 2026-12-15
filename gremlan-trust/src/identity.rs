//! A device's identity: its long-term (static) X25519 key pair, and how its public key is shown
//! to people.

use std::fmt::{self, Debug, Formatter};

use crate::channel::NOISE_PARAMS;
use crate::error::ChannelError;

/// Length of an X25519 key in bytes.
pub const KEY_LEN: usize = 32;

/// A device's public key: what other devices pin when they pair with it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey([u8; KEY_LEN]);

impl PublicKey {
    /// `None` unless `bytes` is exactly one key long.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(bytes.try_into().ok()?))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// The whole key as hex in groups of four, for people to compare. Example:
    /// `3f2a 9c01 ...` (16 groups).
    pub fn fingerprint(&self) -> String {
        let hex: Vec<String> = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        hex.chunks(2)
            .map(|pair| pair.concat())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl Debug for PublicKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.fingerprint())
    }
}

/// This device's own key pair. The private half never leaves this struct except into the Noise
/// handshake, and `Debug` never prints it.
pub struct DeviceKey {
    private: Vec<u8>,
    public: PublicKey,
}

impl DeviceKey {
    /// Rebuild a key pair from its private half (as stored in the key file). The public half is
    /// derived, never read from anywhere, so a file can't pair a private key with a false public
    /// key.
    pub fn from_private(private: &[u8; KEY_LEN]) -> Result<Self, ChannelError> {
        Ok(Self {
            private: private.to_vec(),
            public: derive_public(private)?,
        })
    }

    /// Make a new random key pair (from the OS random source).
    pub fn generate() -> Result<Self, ChannelError> {
        let keypair = snow::Builder::new(NOISE_PARAMS.parse()?).generate_keypair()?;
        let public = PublicKey::from_bytes(&keypair.public).ok_or_else(|| {
            ChannelError::Crypto("generated public key has the wrong length".into())
        })?;
        Ok(Self {
            private: keypair.private,
            public,
        })
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }

    pub(crate) fn private_bytes(&self) -> &[u8] {
        &self.private
    }
}

impl Drop for DeviceKey {
    /// Best effort: overwrite the private key before the memory is freed, so it doesn't linger in
    /// freed memory. (Copies made inside snow during a handshake are snow's to clear.)
    fn drop(&mut self) {
        for byte in self.private.iter_mut() {
            // SAFETY: `byte` is a valid, aligned, exclusive reference into our own Vec.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// The public key of `private`, worked out by running a Noise handshake in memory with a
/// throwaway peer and reading back the static key that peer received. snow exposes no direct
/// "public from private", and this uses exactly the derivation real peers will see.
fn derive_public(private: &[u8; KEY_LEN]) -> Result<PublicKey, ChannelError> {
    let params = || NOISE_PARAMS.parse::<snow::params::NoiseParams>();
    let peer = snow::Builder::new(params()?).generate_keypair()?;
    let mut us = snow::Builder::new(params()?)
        .local_private_key(private)?
        .build_initiator()?;
    let mut them = snow::Builder::new(params()?)
        .local_private_key(&peer.private)?
        .build_responder()?;
    let (mut message, mut payload) = ([0u8; 256], [0u8; 256]);
    let length = us.write_message(&[], &mut message)?;
    them.read_message(&message[..length], &mut payload)?;
    let length = them.write_message(&[], &mut message)?;
    us.read_message(&message[..length], &mut payload)?;
    let length = us.write_message(&[], &mut message)?;
    them.read_message(&message[..length], &mut payload)?;
    them.get_remote_static()
        .and_then(PublicKey::from_bytes)
        .ok_or_else(|| ChannelError::Crypto("could not derive the public key".into()))
}

/// Exactly 64 hex digits (either case) to 32 bytes; anything else is `None`.
pub(crate) fn parse_hex_key(hex: &str) -> Option<[u8; KEY_LEN]> {
    if hex.len() != KEY_LEN * 2 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; KEY_LEN];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Debug for DeviceKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DeviceKey {{ public: {:?}, private: <hidden> }}",
            self.public
        )
    }
}
