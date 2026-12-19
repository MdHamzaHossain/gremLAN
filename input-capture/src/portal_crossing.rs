//! The decisions of capturing through the desktop's InputCapture portal (Linux, D-89), with no
//! OS calls, so they are tested on every OS. `portal.rs` feeds it and performs what it returns.
//!
//! How the portal differs from the Windows hook: this machine never sees its own pointer. The
//! desktop hands input over only when the pointer pushes against a barrier we placed on the exit
//! edge (`Input::Activated`), and takes it back when we call release, at the position we name.
//! While activated, every key, button, movement and scroll comes to us and none reaches this
//! machine.
//!
//! Rules this file keeps (the same as the Windows hook's):
//! - Activation crosses only through `Crossing`, so pausing, the lock and a gone laptop refuse it;
//!   a refused activation is released at once, one pixel back inside the edge.
//! - The kill switch, switch hotkey, home key and clipboard shortcut are checked in that order,
//!   and the key that completes one is never sent, nor its release.
//! - Leaving always sends `ReleaseAll` then `Leave`, so nothing stays held on the laptop.
//! - A release is sent only for a press that was sent (`sent`): a key held before crossing, or
//!   one that completed a shortcut, is never released on the laptop.
//! - Every value sent is inside the protocol's ranges: movement and scroll are clamped, codes
//!   outside `KEY_CODES` and `BUTTON_CODES` are dropped.
//! - Not available here: the exit keys of this machine's edge (it can't see keys before the
//!   desktop hands them over), and the switch hotkey while input is here (nothing is captured).
//!   The kill switch and the clipboard shortcut do work then: the desktop's own shortcuts see
//!   them and send a `Command`.

use gremlan_proto::{
    Axis, Edge, Event, State, BUTTON_CODES, KEY_CODES, MAX_MOTION_DELTA, MAX_SCROLL,
};

use crate::controls::{Action, Shortcuts};
use crate::crossing::{Crossing, Focus, HoldKeys, Rect, Transition};
use crate::layout::PC;
use crate::walk::ONLY;
use std::collections::BTreeSet;

/// Scroll units (120 per notch) for one pixel of smooth (touchpad) scrolling: a notch is about
/// 15 pixels, as GNOME scrolls.
const UNITS_PER_PIXEL: f64 = 8.0;

/// What the desktop reported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// the pointer hit our barrier at this position: the desktop now gives us input
    Activated {
        x: f64,
        y: f64,
    },
    /// the desktop took input back by itself (the screen locked, the session ended)
    Deactivated,
    Motion {
        dx: f64,
        dy: f64,
    },
    /// an evdev button code
    Button {
        code: u32,
        pressed: bool,
    },
    /// an evdev key code
    Key {
        code: u32,
        pressed: bool,
    },
    /// wheel scroll in 120ths of a notch; down and right are positive, as libei reports
    ScrollDiscrete {
        dx: i32,
        dy: i32,
    },
    /// smooth scroll in pixels; down and right are positive
    ScrollSmooth {
        dx: f64,
        dy: f64,
    },
}

/// What the owner of the capture asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// bring input back here now (connection lost, grant expired)
    Release,
    /// stop or resume crossing (the laptop's grant ran out, D-58); doesn't bring input back
    Pause(bool),
    /// the laptop's connection ended: input back here, and never crossing again
    Gone,
    /// the kill switch pressed while input is here (by the desktop's own shortcut)
    Kill,
    /// the clipboard shortcut pressed while input is here (by the desktop's own shortcut)
    ShareClipboard,
}

/// What to do after an input or a command.
#[derive(Debug, Default, PartialEq)]
pub struct Out {
    /// events for the laptop, in order
    pub events: Vec<Event>,
    /// give input back to the desktop, with its pointer at this position
    pub release_at: Option<(f64, f64)>,
    pub actions: Vec<Action>,
    /// the kill switch was pressed: send `events`, then close the connection
    pub killed: bool,
}

pub struct PortalCrossing {
    crossing: Crossing,
    keys: Shortcuts,
    /// keys and buttons whose press was sent and not yet released
    sent: BTreeSet<u16>,
    exit_edge: Edge,
    gone: bool,
    killed: bool,
    /// smooth scroll not yet sent, in scroll units
    smooth_x: f64,
    smooth_y: f64,
}

impl PortalCrossing {
    /// `local` is this desktop (the portal's zones), `remote` the laptop's screen, `exit_edge`
    /// this desktop's edge that leads to it, `back_keys` the laptop's own setting for leaving
    /// it (empty: on touch). `None` if a screen is implausible.
    pub fn new(
        local: Rect,
        remote: Rect,
        exit_edge: Edge,
        back_keys: Vec<u16>,
        keys: Shortcuts,
    ) -> Option<Self> {
        let crossing = Crossing::new(local, remote, exit_edge)?.with_hold_keys(&HoldKeys {
            exit: Vec::new(),
            back: back_keys,
        });
        Some(Self {
            crossing,
            keys,
            sent: BTreeSet::new(),
            exit_edge,
            gone: false,
            killed: false,
            smooth_x: 0.0,
            smooth_y: 0.0,
        })
    }

    pub fn focus(&self) -> Focus {
        self.crossing.focus()
    }

    pub fn on_input(&mut self, input: Input) -> Out {
        let mut out = Out::default();
        match input {
            Input::Activated { x, y } => self.activated(x, y, &mut out),
            Input::Deactivated => {
                // The desktop already took input back: nowhere to release to.
                if let Some(Transition::ToLocal { .. }) = self.crossing.on_disconnect() {
                    self.leave(None, &mut out);
                }
            }
            _ if self.focus() == Focus::Local || self.killed => {}
            Input::Motion { dx, dy } => {
                let dx = clamp_motion(dx);
                let dy = clamp_motion(dy);
                match self.crossing.on_remote_motion(dx, dy) {
                    Some(Transition::ToLocal { x, y }) => self.leave(Some(at(x, y)), &mut out),
                    _ => out.events.push(Event::Motion { dx, dy }),
                }
            }
            Input::Key { code, pressed } => self.key(code, pressed, &mut out),
            Input::Button { code, pressed } => {
                if let Some(button) = code_in(code, BUTTON_CODES.contains(&(code as u16))) {
                    let state = state_of(pressed);
                    if self.forward(button, state) {
                        out.events.push(Event::Button { button, state });
                    }
                }
            }
            Input::ScrollDiscrete { dx, dy } => {
                scroll(&mut out, Axis::Vertical, dy.saturating_neg());
                scroll(&mut out, Axis::Horizontal, dx);
            }
            Input::ScrollSmooth { dx, dy } => {
                let vertical = take_units(&mut self.smooth_y, -dy);
                let horizontal = take_units(&mut self.smooth_x, dx);
                scroll(&mut out, Axis::Vertical, vertical);
                scroll(&mut out, Axis::Horizontal, horizontal);
            }
        }
        out
    }

    pub fn on_command(&mut self, command: Command) -> Out {
        let mut out = Out::default();
        match command {
            Command::Pause(paused) => self.crossing.set_paused(paused),
            // With input on the laptop the captured keys already answer the shortcut (`key`): if
            // the desktop reports that press too, it must not also send this clipboard.
            Command::ShareClipboard => {
                if self.focus() == Focus::Local && !self.gone && !self.killed {
                    out.actions.push(Action::ShareClipboard { screen: PC });
                }
            }
            Command::Release | Command::Gone | Command::Kill => {
                match command {
                    Command::Gone => self.gone = true,
                    Command::Kill => {
                        self.killed = true;
                        out.killed = true;
                    }
                    _ => {}
                }
                if let Some(Transition::ToLocal { x, y }) = self.crossing.on_disconnect() {
                    self.leave(Some(at(x, y)), &mut out);
                }
            }
        }
        out
    }

    // ---------------- internals

    fn activated(&mut self, x: f64, y: f64, out: &mut Out) {
        if self.focus() == Focus::Remote {
            return;
        }
        let refused = self.gone || self.killed || !x.is_finite() || !y.is_finite();
        let crossed = if refused {
            None
        } else {
            self.crossing
                .on_local_position(x.round() as i32, y.round() as i32)
        };
        match crossed {
            Some(Transition::ToRemote { edge }) => {
                self.sent.clear();
                self.reset_hotkeys();
                out.events.push(Event::Enter { edge });
            }
            // Paused, locked, gone, or not on the exit edge: hand input straight back.
            _ => out.release_at = Some(self.inside(x, y)),
        }
    }

    fn key(&mut self, code: u32, pressed: bool, out: &mut Out) {
        let Some(key) = code_in(code, KEY_CODES.contains(&(code as u16))) else {
            return;
        };
        let state = state_of(pressed);
        self.crossing.on_key(key, state);
        if self.keys.kill.on_key(key, state) {
            self.killed = true;
            out.killed = true;
            if let Some(Transition::ToLocal { x, y }) = self.crossing.on_disconnect() {
                self.leave(Some(at(x, y)), out);
            }
            return;
        }
        if self.keys.clipboard.on_key(key, state) {
            out.actions.push(Action::ShareClipboard { screen: ONLY });
            return;
        }
        // With one laptop, the switch hotkey and the home key both bring input back here.
        let switch = self.keys.hotkey.on_key(key, state);
        if switch || self.keys.home.on_key(key, state) {
            if let Some(Transition::ToLocal { x, y }) = self.crossing.on_hotkey() {
                self.leave(Some(at(x, y)), out);
            }
            return;
        }
        if self.forward(key, state) {
            out.events.push(Event::Key { key, state });
        }
    }

    fn leave(&mut self, release_at: Option<(f64, f64)>, out: &mut Out) {
        out.events.push(Event::ReleaseAll);
        out.events.push(Event::Leave);
        out.release_at = release_at;
        self.sent.clear();
        self.reset_hotkeys();
        self.smooth_x = 0.0;
        self.smooth_y = 0.0;
    }

    /// Whether to send this key or button: every press, and a release only of a press sent.
    fn forward(&mut self, code: u16, state: State) -> bool {
        match state {
            State::Pressed => {
                self.sent.insert(code);
                true
            }
            State::Released => self.sent.remove(&code),
        }
    }

    fn reset_hotkeys(&mut self) {
        self.keys.hotkey.reset();
        self.keys.home.reset();
        self.keys.kill.reset();
        self.keys.clipboard.reset();
    }

    /// One pixel back inside the exit edge, so the pointer doesn't hit the barrier again at once.
    fn inside(&self, x: f64, y: f64) -> (f64, f64) {
        match self.exit_edge {
            Edge::Left => (x + 1.0, y),
            Edge::Right => (x - 1.0, y),
            Edge::Top => (x, y + 1.0),
            Edge::Bottom => (x, y - 1.0),
        }
    }
}

fn at(x: i32, y: i32) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

fn state_of(pressed: bool) -> State {
    if pressed {
        State::Pressed
    } else {
        State::Released
    }
}

/// `code` as a u16 if it fits and `allowed` says it is in its range.
fn code_in(code: u32, allowed: bool) -> Option<u16> {
    u16::try_from(code).ok().filter(|_| allowed)
}

fn clamp_motion(delta: f64) -> f64 {
    if delta.is_finite() {
        delta.clamp(-MAX_MOTION_DELTA, MAX_MOTION_DELTA)
    } else {
        0.0
    }
}

/// Whole scroll units from `pixels` plus what was left over, keeping the new remainder.
fn take_units(remainder: &mut f64, pixels: f64) -> i32 {
    if !pixels.is_finite() {
        return 0;
    }
    let total = (*remainder + pixels * UNITS_PER_PIXEL)
        .clamp(-f64::from(MAX_SCROLL), f64::from(MAX_SCROLL));
    let whole = total.trunc();
    *remainder = total - whole;
    whole as i32
}

fn scroll(out: &mut Out, axis: Axis, value: i32) {
    if value != 0 {
        out.events.push(Event::Scroll {
            axis,
            value: value.clamp(-MAX_SCROLL, MAX_SCROLL),
        });
    }
}

/// Where to put the barriers for `exit_edge`, given the desktop's monitors (the portal's zones):
/// the whole desktop's bounding box, and one barrier `[x1, y1, x2, y2]` (inclusive) along each
/// monitor's side that lies on that outer edge. A side between two monitors gets none: the
/// desktop refuses those (D-89). `None` with no usable monitor.
pub fn edge_barriers(monitors: &[Rect], exit_edge: Edge) -> Option<(Rect, Vec<[i32; 4]>)> {
    let usable: Vec<&Rect> = monitors
        .iter()
        .filter(|m| m.right > m.left && m.bottom > m.top)
        .collect();
    let desktop = Rect {
        left: usable.iter().map(|m| m.left).min()?,
        top: usable.iter().map(|m| m.top).min()?,
        right: usable.iter().map(|m| m.right).max()?,
        bottom: usable.iter().map(|m| m.bottom).max()?,
    };
    let barriers = usable
        .iter()
        .filter_map(|m| match exit_edge {
            Edge::Right if m.right == desktop.right => {
                Some([m.right, m.top, m.right, m.bottom - 1])
            }
            Edge::Left if m.left == desktop.left => Some([m.left, m.top, m.left, m.bottom - 1]),
            Edge::Top if m.top == desktop.top => Some([m.left, m.top, m.right - 1, m.top]),
            Edge::Bottom if m.bottom == desktop.bottom => {
                Some([m.left, m.bottom, m.right - 1, m.bottom])
            }
            _ => None,
        })
        .collect();
    Some((desktop, barriers))
}
