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

/// What `control` needs from a running capture, whichever backend it is.
pub trait Capture {
    /// Captured events, in order, each with the screen to send it to.
    fn events(&self) -> &std::sync::mpsc::Receiver<(ScreenId, gremlan_proto::Event)>;
    /// What the user asked for with a shortcut, in order.
    fn actions(&self) -> &std::sync::mpsc::Receiver<Action>;
    /// True once the kill switch was pressed (or capture ended by itself).
    fn kill_switch_pressed(&self) -> bool;
    /// Bring input back to this machine now.
    fn release(&self);
    /// Bring input back here only if it is on `screen` now.
    fn release_from(&self, screen: ScreenId);
    /// Stop or resume crossing to `screen` (its grant ran out, D-58).
    fn pause_screen(&self, screen: ScreenId, paused: bool);
    /// `screen`'s connection ended: input back here, and not entered again.
    fn disconnected(&self, screen: ScreenId);
}
