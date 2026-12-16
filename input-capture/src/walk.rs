//! Where the pointer is among several screens (D-78, D-79), and what the capture backend must do
//! when it moves on: the multi-screen counterpart of `crossing`, over a `Layout`.
//!
//! Plain logic with no OS calls, so it is tested everywhere. As in `crossing`, the position on a
//! laptop is an **estimate** (the deltas sent, clamped to that screen), because the laptop can't
//! report its cursor; the home key is the reliable way back.
//!
//! The rules carried over from `crossing`: hold keys (the PC's own to leave the PC, each laptop's
//! `EdgeKeys` to leave that laptop), a paused laptop is not entered (D-58), nothing crosses while
//! the PC is locked and input comes home (D-64), and landing on the PC is one pixel inside its
//! edge so the cursor doesn't cross straight back. New: laptop to laptop (`Step::Switch`), the
//! cycle key, the home key, and a laptop that disconnects is never entered again.

use std::collections::BTreeSet;

use gremlan_proto::{Edge, State};

use crate::crossing::{Crossing, Focus, Transition};
use crate::layout::{Layout, ScreenId, PC};

/// What the capture backend must do after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// start forwarding to `to`: grab local input and send it `Enter { edge }`
    Enter { to: ScreenId, edge: Edge },
    /// forward to another laptop: send `ReleaseAll` and `Leave` to `from`, `Enter { edge }` to `to`
    Switch {
        from: ScreenId,
        to: ScreenId,
        edge: Edge,
    },
    /// stop forwarding: send `ReleaseAll` and `Leave` to `from`, release the grab, and put the
    /// PC's cursor at (x, y)
    Home { from: ScreenId, x: i32, y: i32 },
}

/// Where the pointer is, and what may be entered.
#[derive(Debug)]
pub struct Walk {
    layout: Layout,
    on: ScreenId,
    /// estimated position in the plane, valid while on a laptop
    x: f64,
    y: f64,
    /// keys to hold to leave each screen (index 0: the PC's own); empty crosses on touch
    leave_keys: Vec<BTreeSet<u16>>,
    held: BTreeSet<u16>,
    /// laptops that won't take input for now (grant ran out, locked, being asked): not entered
    paused: Vec<bool>,
    /// laptops whose connection ended: never entered again
    gone: Vec<bool>,
    /// the PC is locked: input stays home
    locked: bool,
}

impl Walk {
    pub fn new(layout: Layout) -> Self {
        let screens = layout.screens().len();
        Self {
            layout,
            on: PC,
            x: 0.0,
            y: 0.0,
            leave_keys: vec![BTreeSet::new(); screens],
            held: BTreeSet::new(),
            paused: vec![false; screens],
            gone: vec![false; screens],
            locked: false,
        }
    }

    /// Keys that must be held to leave `screen` through an edge (the PC's setting for `PC`, the
    /// laptop's `EdgeKeys` for a laptop).
    pub fn set_leave_keys(&mut self, screen: ScreenId, keys: &[u16]) {
        if let Some(set) = self.leave_keys.get_mut(screen) {
            *set = keys.iter().copied().collect();
        }
    }

    /// Feed every key event, wherever it goes, so the hold keys are known.
    pub fn on_key(&mut self, key: u16, state: State) {
        match state {
            State::Pressed => self.held.insert(key),
            State::Released => self.held.remove(&key),
        };
    }

    /// Forget held keys, for when key-up events may have been missed.
    pub fn reset_keys(&mut self) {
        self.held.clear();
    }

    /// The screen input goes to now.
    pub fn on(&self) -> ScreenId {
        self.on
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Don't enter this laptop until unpaused. Doesn't bring input back by itself.
    pub fn set_paused(&mut self, screen: ScreenId, paused: bool) {
        if screen != PC {
            if let Some(flag) = self.paused.get_mut(screen) {
                *flag = paused;
            }
        }
    }

    /// The PC was locked or unlocked: while locked nothing crosses, and input comes home.
    pub fn set_locked(&mut self, locked: bool) -> Option<Step> {
        self.locked = locked;
        if locked {
            return self.go_home_centred();
        }
        None
    }

    /// This laptop's connection ended: it is never entered again, and input comes home if it
    /// was there.
    pub fn on_disconnect(&mut self, screen: ScreenId) -> Option<Step> {
        if screen == PC {
            return None;
        }
        if let Some(flag) = self.gone.get_mut(screen) {
            *flag = true;
        }
        if self.on == screen {
            return self.go_home_centred();
        }
        None
    }

    /// The PC's cursor moved to (x, y). Crosses where it touches an edge that leads to a laptop
    /// that can be entered, with the PC's leave keys held.
    pub fn on_local_position(&mut self, x: i32, y: i32) -> Option<Step> {
        if self.on != PC || self.locked || !self.keys_held(PC) {
            return None;
        }
        let pc = self.layout.rect(PC)?;
        let (edge, along) = if x <= pc.left {
            (Edge::Left, y)
        } else if x >= pc.right - 1 {
            (Edge::Right, y)
        } else if y <= pc.top {
            (Edge::Top, x)
        } else if y >= pc.bottom - 1 {
            (Edge::Bottom, x)
        } else {
            return None;
        };
        let to = self.enterable(PC, edge, along)?;
        Some(self.arrive(to, edge, along, PC))
    }

    /// Input was sent to the current laptop as a move of (dx, dy). Moves on where the estimate
    /// is pushed past an edge that leads somewhere (with that laptop's leave keys held);
    /// otherwise it stops at the edge, as the laptop's cursor does.
    pub fn on_remote_motion(&mut self, dx: f64, dy: f64) -> Option<Step> {
        if self.on == PC {
            return None;
        }
        let here = self.layout.rect(self.on)?;
        let (left, top) = (f64::from(here.left), f64::from(here.top));
        let (right, bottom) = (f64::from(here.right - 1), f64::from(here.bottom - 1));
        let (next_x, next_y) = (self.x + dx, self.y + dy);
        let crossed = if next_x < left {
            Some((Edge::Left, next_y.clamp(top, bottom)))
        } else if next_x > right {
            Some((Edge::Right, next_y.clamp(top, bottom)))
        } else if next_y < top {
            Some((Edge::Top, next_x.clamp(left, right)))
        } else if next_y > bottom {
            Some((Edge::Bottom, next_x.clamp(left, right)))
        } else {
            None
        };
        if let Some((edge, along)) = crossed {
            let along = along.floor() as i32;
            if self.keys_held(self.on) {
                if let Some(to) = self.enterable(self.on, edge, along) {
                    let from = self.on;
                    return Some(self.arrive(to, edge, along, from));
                }
            }
        }
        self.x = next_x.clamp(left, right);
        self.y = next_y.clamp(top, bottom);
        None
    }

    /// The cycle key (D-78): PC, then each laptop that can be entered in layout order, then the
    /// PC again. Nothing while the PC is locked.
    pub fn on_cycle(&mut self) -> Option<Step> {
        if self.locked {
            return None;
        }
        let screens = self.layout.screens().len();
        let next = (self.on + 1..screens).find(|&id| self.can_enter(id));
        match (next, self.on) {
            (Some(to), PC) => {
                let edge = Edge::Left;
                self.centre_on(to);
                self.on = to;
                Some(Step::Enter { to, edge })
            }
            (Some(to), from) => {
                self.centre_on(to);
                self.on = to;
                Some(Step::Switch {
                    from,
                    to,
                    edge: Edge::Left,
                })
            }
            (None, PC) => None,
            (None, _) => self.go_home_centred(),
        }
    }

    /// The home key (D-79): input back to the PC in one press, from any laptop.
    pub fn on_home(&mut self) -> Option<Step> {
        self.go_home_centred()
    }

    // ---------------- internals

    fn keys_held(&self, screen: ScreenId) -> bool {
        self.leave_keys
            .get(screen)
            .is_none_or(|keys| keys.is_subset(&self.held))
    }

    fn can_enter(&self, screen: ScreenId) -> bool {
        screen != PC
            && screen < self.layout.screens().len()
            && !self.paused[screen]
            && !self.gone[screen]
    }

    /// The screen past this edge, if input may go there (the PC always may).
    fn enterable(&self, from: ScreenId, edge: Edge, along: i32) -> Option<ScreenId> {
        let to = self.layout.neighbour(from, edge, along)?;
        (to == PC || self.can_enter(to)).then_some(to)
    }

    /// Move to `to`, arriving through the edge opposite `edge` at `along`.
    fn arrive(&mut self, to: ScreenId, edge: Edge, along: i32, from: ScreenId) -> Step {
        let there = self.layout.rect(to).expect("a neighbour is in the layout");
        // On the PC, land one pixel inside the edge so the cursor doesn't cross straight back.
        let inset = if to == PC { 1 } else { 0 };
        let entry = opposite(edge);
        let (x, y) = match edge {
            Edge::Right => (there.left + inset, along),
            Edge::Left => (there.right - 1 - inset, along),
            Edge::Bottom => (along, there.top + inset),
            Edge::Top => (along, there.bottom - 1 - inset),
        };
        let x = x.clamp(there.left, there.right - 1);
        let y = y.clamp(there.top, there.bottom - 1);
        self.on = to;
        (self.x, self.y) = (f64::from(x), f64::from(y));
        match (from, to) {
            (PC, to) => Step::Enter { to, edge: entry },
            (from, PC) => Step::Home { from, x, y },
            (from, to) => Step::Switch {
                from,
                to,
                edge: entry,
            },
        }
    }

    fn centre_on(&mut self, screen: ScreenId) {
        if let Some(rect) = self.layout.rect(screen) {
            self.x = f64::from((rect.left + rect.right) / 2);
            self.y = f64::from((rect.top + rect.bottom) / 2);
        }
    }

    fn go_home_centred(&mut self) -> Option<Step> {
        if self.on == PC {
            return None;
        }
        let from = self.on;
        let pc = self.layout.rect(PC)?;
        self.on = PC;
        Some(Step::Home {
            from,
            x: (pc.left + pc.right) / 2,
            y: (pc.top + pc.bottom) / 2,
        })
    }
}

/// The capture backend's one view of where input goes: one laptop by `Crossing` (v1's
/// `control <address>`, its edge mapped in proportion), or several by `Walk` (a saved layout).
/// Both speak in `Step`s; with one laptop it is screen 1.
#[derive(Debug)]
pub enum Mover {
    One(Crossing),
    Many(Walk),
}

/// The laptop's screen when there is only one.
pub const ONLY: ScreenId = 1;

impl Mover {
    /// The screen input goes to now.
    pub fn on(&self) -> ScreenId {
        match self {
            Self::One(crossing) if crossing.focus() == Focus::Remote => ONLY,
            Self::One(_) => PC,
            Self::Many(walk) => walk.on(),
        }
    }

    pub fn on_key(&mut self, key: u16, state: State) {
        match self {
            Self::One(crossing) => crossing.on_key(key, state),
            Self::Many(walk) => walk.on_key(key, state),
        }
    }

    pub fn reset_keys(&mut self) {
        match self {
            Self::One(crossing) => crossing.reset_keys(),
            Self::Many(walk) => walk.reset_keys(),
        }
    }

    pub fn on_local_position(&mut self, x: i32, y: i32) -> Option<Step> {
        match self {
            Self::One(crossing) => crossing.on_local_position(x, y).map(one),
            Self::Many(walk) => walk.on_local_position(x, y),
        }
    }

    pub fn on_remote_motion(&mut self, dx: f64, dy: f64) -> Option<Step> {
        match self {
            Self::One(crossing) => crossing.on_remote_motion(dx, dy).map(one),
            Self::Many(walk) => walk.on_remote_motion(dx, dy),
        }
    }

    /// The switch hotkey: back and forth with one laptop, the cycle with several (D-78).
    pub fn on_switch(&mut self) -> Option<Step> {
        match self {
            Self::One(crossing) => crossing.on_hotkey().map(one),
            Self::Many(walk) => walk.on_cycle(),
        }
    }

    /// The home key (D-79), and any time input must come back here (release, kill switch).
    pub fn on_home(&mut self) -> Option<Step> {
        match self {
            Self::One(crossing) => crossing.on_disconnect().map(one),
            Self::Many(walk) => walk.on_home(),
        }
    }

    pub fn set_locked(&mut self, locked: bool) -> Option<Step> {
        match self {
            Self::One(crossing) => crossing.set_locked(locked).map(one),
            Self::Many(walk) => walk.set_locked(locked),
        }
    }

    pub fn set_paused(&mut self, screen: ScreenId, paused: bool) {
        match self {
            Self::One(crossing) if screen == ONLY => crossing.set_paused(paused),
            Self::One(_) => {}
            Self::Many(walk) => walk.set_paused(screen, paused),
        }
    }

    /// This laptop's connection ended: input comes home if it was there.
    pub fn on_disconnect(&mut self, screen: ScreenId) -> Option<Step> {
        match self {
            Self::One(crossing) if screen == ONLY => crossing.on_disconnect().map(one),
            Self::One(_) => None,
            Self::Many(walk) => walk.on_disconnect(screen),
        }
    }
}

/// A one-laptop `Transition` as a `Step` (the laptop is screen `ONLY`).
fn one(transition: Transition) -> Step {
    match transition {
        Transition::ToRemote { edge } => Step::Enter { to: ONLY, edge },
        Transition::ToLocal { x, y } => Step::Home { from: ONLY, x, y },
    }
}

/// The edge of the next screen the pointer arrives through: leaving to the right means arriving
/// on the left.
fn opposite(edge: Edge) -> Edge {
    match edge {
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        Edge::Top => Edge::Bottom,
        Edge::Bottom => Edge::Top,
    }
}
