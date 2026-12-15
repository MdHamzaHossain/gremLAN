//! Capture of local keyboard and mouse input, and the decision of when it goes to the other
//! machine.
//!
//! `scancode`, `crossing` and `hotkey` are plain logic, tested on every OS. The Windows hook
//! backend uses them.

pub mod crossing;
mod error;
pub mod hotkey;
pub mod scancode;
#[cfg(windows)]
mod windows;

pub use error::CaptureError;
#[cfg(windows)]
pub use windows::WindowsCapture;
