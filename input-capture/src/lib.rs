//! Capture of local keyboard and mouse input, and the decision of when it goes to the other
//! machine.
//!
//! `scancode`, `crossing`, `layout`, `walk`, `hotkey` and `ownership` are plain logic, tested on every OS. The Windows hook
//! backend uses them.

pub mod crossing;
mod error;
pub mod hotkey;
pub mod layout;
pub mod ownership;
#[cfg(windows)]
mod record;
pub mod scancode;
pub mod walk;
#[cfg(windows)]
mod windows;

pub use error::CaptureError;
#[cfg(windows)]
pub use record::record_keys;
#[cfg(windows)]
pub use windows::{desktop, is_locked, Action, Shortcuts, WindowsCapture};
