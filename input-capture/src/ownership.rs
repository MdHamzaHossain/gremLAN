//! Which machine a key or button press belongs to, so its release goes to the same place.
//!
//! Plain logic, tested on every OS; the Windows hooks ask it about every key and button.
//!
//! The rule: a press that went to this machine is this machine's until released. While input
//! goes to the remote machine, Windows keeps repeating a key held down here; those repeats are
//! swallowed, not sent, or the remote machine would hold a key it never gets the release for
//! (found by Puku, reviews/puku-injection.md F4 and puku-windows-capture.md W5).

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
}

impl Ownership {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decide where a key or button event goes, given where input currently goes.
    pub fn route(&mut self, code: u16, state: State, focus: Focus) -> Route {
        match (focus, state) {
            (Focus::Local, State::Pressed) => {
                self.local.insert(code);
                Route::Local
            }
            (Focus::Local, State::Released) => {
                self.local.remove(&code);
                Route::Local
            }
            // A repeat of a key held down here before crossing.
            (Focus::Remote, State::Pressed) if self.local.contains(&code) => Route::Swallow,
            (Focus::Remote, State::Pressed) => Route::Remote,
            (Focus::Remote, State::Released) if self.local.remove(&code) => Route::Local,
            (Focus::Remote, State::Released) => Route::Remote,
        }
    }

    /// Forget everything, for when releases may have been missed (sleep, lost hooks).
    pub fn reset(&mut self) {
        self.local.clear();
    }
}
