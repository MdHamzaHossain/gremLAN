//! Injection of received input on this machine.
//!
//! `translate` holds every decision (held keys, release, fractions) and is tested on every OS.
//! The Linux `uinput` backend writes what it returns; on Windows, `windows_map` turns it into
//! `SendInput` actions (also tested on every OS) and `windows` performs them.

mod error;
pub mod translate;
#[cfg(target_os = "linux")]
mod uinput;
#[cfg(windows)]
mod windows;
pub mod windows_map;

pub use error::InjectionError;
#[cfg(target_os = "linux")]
pub use uinput::{UinputDevice, DEVICE_NAME};
#[cfg(windows)]
pub use windows::SendInputDevice;
