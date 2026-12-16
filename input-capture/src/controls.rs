//! What a capture backend (the Windows hook, the Linux portal) shares with its owner: the
//! shortcuts it watches for and the actions they ask for.

use crate::hotkey::Hotkey;
use crate::layout::ScreenId;

/// Something the user asked for with a shortcut, for the owner of the capture to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// the clipboard shortcut: share the clipboard of the machine the pointer is on (`PC`: this
    /// one)
    ShareClipboard { screen: ScreenId },
}

/// The shortcuts a capture watches for.
pub struct Shortcuts {
    /// switch machines: back and forth with one laptop, the cycle with several
    pub hotkey: Hotkey,
    /// back to this machine in one press (D-79)
    pub home: Hotkey,
    pub kill: Hotkey,
    pub clipboard: Hotkey,
}
