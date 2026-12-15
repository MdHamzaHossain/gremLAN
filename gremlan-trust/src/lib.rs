//! Who this machine trusts, and the secure channel to them.
//!
//! `channel` authenticates peers by their pinned device key and encrypts everything after the
//! handshake. Capabilities and input grants (task 4, next) are checked on the receiving machine
//! for every message.

pub mod channel;
mod error;
pub mod identity;

pub use channel::Channel;
pub use error::ChannelError;
pub use identity::{DeviceKey, PublicKey};
