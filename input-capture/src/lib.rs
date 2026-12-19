//! Capture of local keyboard and mouse input, and the decision of when it goes to the other
//! machine.
//!
//! `scancode`, `crossing`, `layout`, `walk`, `hotkey`, `ownership` and `portal_crossing` are plain logic, tested on every OS. The Windows hook
//! backend uses them.

pub mod controls;
pub mod crossing;
mod error;
pub mod hotkey;
pub mod layout;
pub mod ownership;
#[cfg(target_os = "linux")]
mod portal;
pub mod portal_crossing;
#[cfg(windows)]
mod record;
pub mod scancode;
pub mod walk;
#[cfg(windows)]
mod windows;

pub use controls::{Action, Capture, Shortcuts};
pub use error::CaptureError;
#[cfg(target_os = "linux")]
pub use portal::{PortalCapture, ShortcutHandle};
#[cfg(windows)]
pub use record::record_keys;
#[cfg(windows)]
pub use windows::{desktop, is_locked, WindowsCapture};
