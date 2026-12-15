//! Who this machine trusts, and the secure channel to them.
//!
//! `channel` authenticates peers by their pinned device key and encrypts everything after the
//! handshake. `store` lists the paired devices and their capabilities. `gate` decides, on the
//! receiving machine, whether each input event may be injected. `files` keeps the device key and
//! the list on disk, readable only by their owner.

pub mod channel;
mod error;
pub mod files;
pub mod gate;
pub mod identity;
pub mod store;

pub use channel::{Channel, ChannelReader, ChannelWriter, SplitStream};
pub use error::{ChannelError, FileError, StoreError};
pub use gate::{Decision, InputGate, Refusal, SessionId};
pub use identity::{DeviceKey, PublicKey};
pub use store::{Capabilities, Capability, TrustStore};
