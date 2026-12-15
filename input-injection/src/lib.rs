//! Injection of received input on this machine.
//!
//! `translate` holds every decision (held keys, release, fractions) and is tested on every OS.
//! The Linux `uinput` backend writes what it returns.

mod error;
pub mod translate;
#[cfg(target_os = "linux")]
mod uinput;

pub use error::InjectionError;
#[cfg(target_os = "linux")]
pub use uinput::{UinputDevice, DEVICE_NAME};
