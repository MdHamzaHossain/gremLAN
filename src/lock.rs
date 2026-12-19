//! Is this Linux machine locked? The rule, apart from how the facts are read (`desktop.rs`).
//!
//! logind's `LockedHint` says "unlocked" both when the screen is open and when the locker never
//! reports anything. So "unlocked" is believed only on a desktop known to report its lock. Any
//! other counts as locked, unless this machine's user accepted that (`unknown-lock = allow`).

/// What the desktop itself says, read over D-Bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopLock {
    /// it keeps logind's hint right (GNOME)
    UsesHint,
    /// it was asked directly: is the screen locked?
    Says(bool),
    /// nobody here can say
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Unlocked,
    Locked,
    /// counts as locked: this desktop can't say, and its user hasn't accepted that
    CannotTell,
}

/// Screen lockers that tell nobody. Their process runs only while the screen is locked.
pub const SILENT_LOCKERS: [&str; 8] = [
    "swaylock",
    "hyprlock",
    "gtklock",
    "waylock",
    "i3lock",
    "slock",
    "xsecurelock",
    "physlock",
];

/// `hint` is logind's `LockedHint`. Any "locked" wins, whoever says it.
pub fn verdict(
    hint: bool,
    desktop: DesktopLock,
    locker_running: bool,
    allow_unknown: bool,
) -> Verdict {
    match desktop {
        _ if hint || locker_running => Verdict::Locked,
        DesktopLock::Says(true) => Verdict::Locked,
        DesktopLock::UsesHint | DesktopLock::Says(false) => Verdict::Unlocked,
        DesktopLock::Unknown if allow_unknown => Verdict::Unlocked,
        DesktopLock::Unknown => Verdict::CannotTell,
    }
}

/// Whether `name`, a process name as `/proc/<pid>/comm` gives it, is a silent locker.
pub fn is_silent_locker(name: &str) -> bool {
    SILENT_LOCKERS.contains(&name.trim_end())
}
