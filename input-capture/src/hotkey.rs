//! The switch hotkey: a set of keys that, when all held, moves input to the other machine.
//!
//! Works on evdev codes, so the same hotkey means the same physical keys on every OS.

use std::collections::BTreeSet;

use gremlan_proto::State;

/// Default: left Ctrl + left Alt + left Shift + G (G for gremLAN). Four keys, so it's hard to
/// press by accident and unlikely to clash with an app shortcut. Provisional (D-14).
pub const DEFAULT_KEYS: [u16; 4] = [29, 56, 42, 34];

#[derive(Debug)]
pub struct Hotkey {
    keys: BTreeSet<u16>,
    held: BTreeSet<u16>,
    /// set when the hotkey fired, cleared when one of its keys is released, so holding the keys
    /// (and the OS repeating the last one) fires only once
    fired: bool,
}

impl Hotkey {
    /// `keys` must not be empty; an empty hotkey would fire on every key.
    pub fn new(keys: &[u16]) -> Option<Self> {
        if keys.is_empty() {
            return None;
        }
        Some(Self {
            keys: keys.iter().copied().collect(),
            held: BTreeSet::new(),
            fired: false,
        })
    }

    /// Feed every key event. Returns true exactly once per press of the full combination.
    pub fn on_key(&mut self, key: u16, state: State) -> bool {
        match state {
            State::Pressed => {
                self.held.insert(key);
            }
            State::Released => {
                self.held.remove(&key);
                if self.keys.contains(&key) {
                    self.fired = false;
                }
                return false;
            }
        }
        if self.fired || !self.keys.contains(&key) || !self.keys.is_subset(&self.held) {
            return false;
        }
        self.fired = true;
        true
    }

    /// Forget held keys, for when key-up events may have been missed (focus moved, the machine
    /// slept). Without this a missed release could leave the hotkey half-pressed forever.
    pub fn reset(&mut self) {
        self.held.clear();
        self.fired = false;
    }
}
