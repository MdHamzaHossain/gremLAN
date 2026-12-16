//! Deciding when input moves to the other machine and back: by screen edge or by hotkey.
//!
//! Plain logic with no OS calls, so it is tested everywhere. The Windows backend feeds it cursor
//! positions, motion and keys, and acts on the `Transition` it returns.
//!
//! Return by edge needs care: on GNOME Wayland the receiver cannot report where its cursor is,
//! so this side **estimates** the remote cursor by adding up the deltas it sent, clamped to the
//! remote screen size. Pointer acceleration on the receiver makes the estimate drift, so the
//! hotkey is always there as the reliable way back.
//!
//! An edge can also ask for keys to be held while crossing (`HoldKeys`), so the pointer doesn't
//! cross by accident. Each machine chooses for its own screen: the PC for leaving the PC, the
//! laptop for leaving the laptop (it sends its choice, `Control::EdgeKeys`). Idea from Mouse
//! Without Borders' "Easy Mouse" option (PROVENANCE.md).

use std::collections::BTreeSet;

use gremlan_proto::{Edge, State};

/// Widest or tallest screen area accepted, in pixels. Eight 8K screens side by side are 61,440
/// wide. Bounding the size keeps every sum in this file far from i32 overflow.
pub const MAX_SCREEN_SIDE: i32 = 65_536;

/// Furthest a screen edge may be from 0. Windows places monitors around the main one, so left and
/// top can be negative, but never this far.
pub const MAX_SCREEN_OFFSET: i32 = 1 << 20;

/// A screen area in pixels: left and top inclusive, right and bottom exclusive. Windows may give
/// negative left or top when a monitor sits left of or above the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// At least 2 pixels each way (so a cursor can be one pixel inside an edge), at most
    /// `MAX_SCREEN_SIDE`, and not placed absurdly far from 0.
    pub(crate) fn is_plausible(&self) -> bool {
        let offset = -MAX_SCREEN_OFFSET..=MAX_SCREEN_OFFSET;
        let side = 2..=MAX_SCREEN_SIDE;
        offset.contains(&self.left)
            && offset.contains(&self.top)
            && offset.contains(&self.right)
            && offset.contains(&self.bottom)
            && side.contains(&(self.right - self.left))
            && side.contains(&(self.bottom - self.top))
    }

    /// Distance from the first to the last pixel column (width - 1, at least 1). Scaling by this
    /// in both directions maps first to first and last to last, so a round trip doesn't drift.
    fn span_x(&self) -> f64 {
        f64::from(self.right - self.left - 1).max(1.0)
    }

    fn span_y(&self) -> f64 {
        f64::from(self.bottom - self.top - 1).max(1.0)
    }
}

/// Keys that must all be held for the pointer to cross an edge; empty crosses on touch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HoldKeys {
    /// to leave this machine's screen (this machine's own setting)
    pub exit: Vec<u16>,
    /// to leave the remote screen and come back (the remote machine's setting)
    pub back: Vec<u16>,
}

/// What the capture backend must do after an event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transition {
    /// start forwarding: grab local input and send `Enter { edge }`
    ToRemote { edge: Edge },
    /// stop forwarding: send `ReleaseAll` and `Leave`, release the grab, and put the local
    /// cursor at (x, y)
    ToLocal { x: i32, y: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Local,
    Remote,
}

/// Where the pointer is: on this machine, or on the one remote machine (v1: one direction,
/// one remote, D-9).
#[derive(Debug)]
pub struct Crossing {
    local: Rect,
    remote: Rect,
    /// the edge of the **local** screen that leads to the remote one
    exit_edge: Edge,
    focus: Focus,
    /// estimated remote cursor position, valid while focus is Remote
    remote_x: f64,
    remote_y: f64,
    exit_keys: BTreeSet<u16>,
    back_keys: BTreeSet<u16>,
    /// keys held right now, on either machine
    held: BTreeSet<u16>,
    /// the remote machine won't take input for now (its grant ran out, D-58): don't cross
    paused: bool,
    /// this machine is locked (D-64): input stays here, whoever is at it
    locked: bool,
}

impl Crossing {
    /// `local` is the whole local desktop, `remote` the remote screen size (left and top 0),
    /// `exit_edge` the local edge that leads to the remote machine. `None` if either screen
    /// can't be real (see `Rect::is_plausible`), since the remote size comes from the network.
    pub fn new(local: Rect, remote: Rect, exit_edge: Edge) -> Option<Self> {
        if !local.is_plausible() || !remote.is_plausible() {
            return None;
        }
        Some(Self {
            local,
            remote,
            exit_edge,
            focus: Focus::Local,
            remote_x: 0.0,
            remote_y: 0.0,
            exit_keys: BTreeSet::new(),
            back_keys: BTreeSet::new(),
            held: BTreeSet::new(),
            paused: false,
            locked: false,
        })
    }

    /// Cross only while these keys are held (see `HoldKeys`). Without this, edges cross on touch.
    pub fn with_hold_keys(mut self, hold: &HoldKeys) -> Self {
        self.exit_keys = hold.exit.iter().copied().collect();
        self.back_keys = hold.back.iter().copied().collect();
        self
    }

    /// Feed every key event, wherever it goes, so the hold keys are known.
    pub fn on_key(&mut self, key: u16, state: State) {
        match state {
            State::Pressed => self.held.insert(key),
            State::Released => self.held.remove(&key),
        };
    }

    /// Forget held keys, for when key-up events may have been missed (as `Hotkey::reset`).
    pub fn reset_keys(&mut self) {
        self.held.clear();
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    /// Stop crossing to the remote machine (neither by edge nor hotkey) until unpaused: it would
    /// only send input back at once, and the cursor would jump between the parking spot and the
    /// edge for as long as the user pushes. Doesn't bring input back by itself (`on_disconnect`).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// This machine was locked or unlocked (D-64). Windows' lock screen still feeds the mouse
    /// hook, so while locked input comes back here (the returned transition, if it was remote)
    /// and nothing crosses, by edge or hotkey. Separate from `set_paused`: lifting one leaves
    /// the other.
    pub fn set_locked(&mut self, locked: bool) -> Option<Transition> {
        self.locked = locked;
        if locked && self.focus == Focus::Remote {
            return Some(self.leave_remote());
        }
        None
    }

    /// The local cursor moved to (x, y). Crosses when it touches the exit edge (with the exit
    /// keys held, if there are any).
    pub fn on_local_position(&mut self, x: i32, y: i32) -> Option<Transition> {
        if self.focus != Focus::Local
            || self.paused
            || self.locked
            || !self.touches_exit_edge(x, y)
            || !self.exit_keys.is_subset(&self.held)
        {
            return None;
        }
        Some(self.enter_remote(x, y))
    }

    /// Input was sent to the remote machine as a move of (dx, dy). Comes back when the estimated
    /// remote cursor is pushed past the edge it entered by (with the back keys held, if any;
    /// without them it stops at that edge, as the remote cursor does).
    pub fn on_remote_motion(&mut self, dx: f64, dy: f64) -> Option<Transition> {
        if self.focus != Focus::Remote {
            return None;
        }
        let next_x = self.remote_x + dx;
        let next_y = self.remote_y + dy;
        let pushed_back = match entry_edge(self.exit_edge) {
            Edge::Left => next_x < f64::from(self.remote.left),
            Edge::Right => next_x >= f64::from(self.remote.right),
            Edge::Top => next_y < f64::from(self.remote.top),
            Edge::Bottom => next_y >= f64::from(self.remote.bottom),
        };
        if pushed_back && self.back_keys.is_subset(&self.held) {
            return Some(self.leave_remote());
        }
        // The remote cursor stops at its screen edges, so the estimate does too.
        self.remote_x = next_x.clamp(
            f64::from(self.remote.left),
            f64::from(self.remote.right - 1),
        );
        self.remote_y = next_y.clamp(
            f64::from(self.remote.top),
            f64::from(self.remote.bottom - 1),
        );
        None
    }

    /// The switch hotkey was pressed: go to the other side (not to the remote one while paused).
    /// To remote, the cursor enters at the middle of the entry edge, since there is no local
    /// position to carry over.
    pub fn on_hotkey(&mut self) -> Option<Transition> {
        match self.focus {
            Focus::Local if self.paused || self.locked => None,
            Focus::Local => {
                let x = (self.local.left + self.local.right) / 2;
                let y = (self.local.top + self.local.bottom) / 2;
                Some(self.enter_remote(x, y))
            }
            Focus::Remote => Some(self.leave_remote()),
        }
    }

    /// The connection dropped or the grant expired: input must come back here at once.
    /// Returns `None` if it already was local.
    pub fn on_disconnect(&mut self) -> Option<Transition> {
        if self.focus == Focus::Local {
            return None;
        }
        Some(self.leave_remote())
    }

    // ---------------- internals

    fn touches_exit_edge(&self, x: i32, y: i32) -> bool {
        match self.exit_edge {
            Edge::Left => x <= self.local.left,
            Edge::Right => x >= self.local.right - 1,
            Edge::Top => y <= self.local.top,
            Edge::Bottom => y >= self.local.bottom - 1,
        }
    }

    fn enter_remote(&mut self, x: i32, y: i32) -> Transition {
        // Keep the position along the edge in proportion: halfway down here is halfway down there.
        let along_x = (f64::from(x - self.local.left) / self.local.span_x()).clamp(0.0, 1.0);
        let along_y = (f64::from(y - self.local.top) / self.local.span_y()).clamp(0.0, 1.0);
        let edge = entry_edge(self.exit_edge);
        let (rx, ry) = (self.remote.span_x(), self.remote.span_y());
        let (x0, y0) = (f64::from(self.remote.left), f64::from(self.remote.top));
        (self.remote_x, self.remote_y) = match edge {
            Edge::Left => (x0, y0 + along_y * ry),
            Edge::Right => (x0 + rx, y0 + along_y * ry),
            Edge::Top => (x0 + along_x * rx, y0),
            Edge::Bottom => (x0 + along_x * rx, y0 + ry),
        };
        self.focus = Focus::Remote;
        Transition::ToRemote { edge }
    }

    fn leave_remote(&mut self) -> Transition {
        let along_x = (self.remote_x - f64::from(self.remote.left)) / self.remote.span_x();
        let along_y = (self.remote_y - f64::from(self.remote.top)) / self.remote.span_y();
        let x = self.local.left + (along_x * self.local.span_x()).round() as i32;
        let y = self.local.top + (along_y * self.local.span_y()).round() as i32;
        // Land one pixel inside the exit edge, so the cursor doesn't cross straight back.
        let (x, y) = match self.exit_edge {
            Edge::Left => (self.local.left + 1, y),
            Edge::Right => (self.local.right - 2, y),
            Edge::Top => (x, self.local.top + 1),
            Edge::Bottom => (x, self.local.bottom - 2),
        };
        self.focus = Focus::Local;
        Transition::ToLocal { x, y }
    }
}

/// The remote edge the pointer arrives through: leaving here on the right means arriving there
/// on the left.
fn entry_edge(exit_edge: Edge) -> Edge {
    match exit_edge {
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        Edge::Top => Edge::Bottom,
        Edge::Bottom => Edge::Top,
    }
}
