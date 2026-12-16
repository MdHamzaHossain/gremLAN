//! Which machine a key or button press belongs to, so its release goes to the same place.
//!
//! Plain logic, tested on every OS; the Windows hooks ask it about every key and button.
//!
//! The rule: a press that went to this machine is this machine's until released. While input
//! goes to the remote machine, Windows keeps repeating a key held down here; those repeats are
//! swallowed, not sent, or the remote machine would hold a key it never gets the release for
//! (found by Puku, reviews/puku-injection.md F4 and puku-windows-capture.md W5).
//!
//! A key whose press a shortcut took (the switch hotkey's last key, say) went nowhere, so its
//! repeats and release go nowhere either (D-64: a lone `G released` reached the other side).

use std::collections::BTreeSet;

use gremlan_proto::State;

use crate::crossing::Focus;

/// Where one key or button event goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// let this machine have it
    Local,
    /// send it to the remote machine (and hide it here)
    Remote,
    /// neither: hide it here and don't send it
    Swallow,
}

#[derive(Debug, Default)]
pub struct Ownership {
    /// evdev codes (keys and buttons; their ranges don't overlap) whose press went here
    local: BTreeSet<u16>,
    /// codes whose press a shortcut took: swallowed until released
    taken: BTreeSet<u16>,
    /// codes whose press went to the remote machine and are still held
    remote: BTreeSet<u16>,
}

impl Ownership {
    pub fn new() -> Self {
        Self::default()
    }

    /// A shortcut took this key's press: swallow its repeats and its release.
    pub fn taken(&mut self, code: u16) {
        self.taken.insert(code);
    }

    /// Decide where a key or button event goes, given where input currently goes.
    pub fn route(&mut self, code: u16, state: State, focus: Focus) -> Route {
        if self.taken.contains(&code) {
            if state == State::Released {
                self.taken.remove(&code);
            }
            return Route::Swallow;
        }
        match (focus, state) {
            (Focus::Local, State::Pressed) => {
                self.local.insert(code);
                Route::Local
            }
            (Focus::Local, State::Released) => {
                self.local.remove(&code);
                self.remote.remove(&code);
                Route::Local
            }
            // A repeat of a key held down here before crossing.
            (Focus::Remote, State::Pressed) if self.local.contains(&code) => Route::Swallow,
            (Focus::Remote, State::Pressed) => {
                self.remote.insert(code);
                Route::Remote
            }
            (Focus::Remote, State::Released) if self.local.remove(&code) => Route::Local,
            (Focus::Remote, State::Released) => {
                self.remote.remove(&code);
                Route::Remote
            }
        }
    }

    /// Input moved from one remote machine to another (D-78), which sent the first one
    /// `ReleaseAll`. Keys still held were pressed there: their repeats and releases go nowhere,
    /// or the second machine would type a key it never saw pressed.
    pub fn switched(&mut self) {
        self.taken.append(&mut self.remote);
    }

    /// Forget everything, for when releases may have been missed (sleep, lost hooks).
    pub fn reset(&mut self) {
        self.local.clear();
        self.taken.clear();
        self.remote.clear();
    }
}
