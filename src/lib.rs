//! gremLAN: the commands that join the crates together (pairing, receiving input on the laptop,
//! controlling it from the PC). The rules live in the crates; this only wires them.

pub mod config;
pub mod controller;
#[cfg(target_os = "linux")]
pub mod desktop;
pub mod discovery;
pub mod folder_commands;
pub mod hotkey;
pub mod lock;
pub mod multi;
#[cfg(windows)]
#[path = "notify_windows.rs"]
pub mod notify;
pub mod pairing;
pub mod receiver;
pub mod settings;
#[cfg(target_os = "linux")]
pub mod shortcut;
#[cfg(windows)]
#[path = "shortcut_windows.rs"]
pub mod shortcut;
