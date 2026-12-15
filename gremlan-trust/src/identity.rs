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

impl Debug for DeviceKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DeviceKey {{ public: {:?}, private: <hidden> }}",
            self.public
        )
    }
}
