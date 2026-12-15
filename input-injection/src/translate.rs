//! Turning received protocol events into raw evdev writes, with no OS calls.
//!
//! All decisions of the injection side live here, so they are tested on every OS. The `uinput`
//! backend only writes what this returns.
//!
//! Rules this file keeps:
//! - Every key and button pressed through us is tracked, and released by `ReleaseAll`, `Leave`
//!   or `release_all()`, so nothing stays held when the controller goes away.
//! - A press of a key already held, or a release of one not held, writes nothing: the kernel
//!   would drop it anyway, and the held set stays true.
//! - Fractions of a pixel and of a scroll notch are carried over, not lost, so slow movement
//!   isn't eaten.
//! - While SysRq (Print Screen) is held, only modifier keys get through. Linux's Magic SysRq
//!   runs Alt+SysRq+<key> in the kernel, below the desktop and even on the lock screen; on Ubuntu
//!   (`kernel.sysrq=176`) Alt+SysRq+B reboots at once. Granting "input" must not grant that.
//!   Alt+Print and Shift+Print screenshots still work.

use std::collections::BTreeSet;

use gremlan_proto::{Axis, Event, State};

// evdev event types and codes (linux/input-event-codes.h)
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const SYN_REPORT: u16 = 0;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

// keys used by the SysRq rule
const KEY_SYSRQ: u16 = 99;
/// left/right Ctrl, Shift, Alt and Meta: none of them is a SysRq command key
const MODIFIERS: [u16; 8] = [29, 97, 42, 54, 56, 100, 125, 126];

/// Scroll units per wheel notch, for the legacy `REL_WHEEL` and `REL_HWHEEL` codes.
const UNITS_PER_NOTCH: i32 = 120;

/// One evdev write: `type`, `code`, `value`, as in `struct input_event`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl RawEvent {
    const fn new(kind: u16, code: u16, value: i32) -> Self {
        Self { kind, code, value }
    }

    const SYNC: RawEvent = RawEvent::new(EV_SYN, SYN_REPORT, 0);
}

#[derive(Debug, Default)]
pub struct Translator {
    /// keys and buttons currently held down through us
    held: BTreeSet<u16>,
    /// motion fractions not yet sent, in pixels
    remainder_x: f64,
    remainder_y: f64,
    /// scroll units not yet sent as whole legacy notches
    notch_remainder_vertical: i32,
    notch_remainder_horizontal: i32,
}

impl Translator {
    pub fn new() -> Self {
        Self::default()
    }

    /// The raw writes for one event, ending with a sync if anything is written. Empty when the
    /// event changes nothing.
    pub fn translate(&mut self, event: Event) -> Vec<RawEvent> {
        let mut out = Vec::new();
        match event {
            Event::Motion { dx, dy } => self.motion(dx, dy, &mut out),
            Event::Button { button, state } => self.press_or_release(button, state, &mut out),
            Event::Key { key, state } => self.press_or_release(key, state, &mut out),
            Event::Scroll { axis, value } => self.scroll(axis, value, &mut out),
            // Entering changes nothing here yet; the cursor arrives by the moves that follow.
            Event::Enter { .. } => {}
            // Leaving releases too, in case the sender's ReleaseAll was lost.
            Event::Leave | Event::ReleaseAll => self.release_into(&mut out),
        }
        if !out.is_empty() {
            out.push(RawEvent::SYNC);
        }
        out
    }

    /// Release everything held, for when the controller disconnects without saying so.
    pub fn release_all(&mut self) -> Vec<RawEvent> {
        self.translate(Event::ReleaseAll)
    }

    /// Keys and buttons currently held, lowest code first.
    pub fn held(&self) -> impl Iterator<Item = u16> + '_ {
        self.held.iter().copied()
    }

    // ---------------- internals

    fn motion(&mut self, dx: f64, dy: f64, out: &mut Vec<RawEvent>) {
        let x = take_whole(&mut self.remainder_x, dx);
        let y = take_whole(&mut self.remainder_y, dy);
        if x != 0 {
            out.push(RawEvent::new(EV_REL, REL_X, x));
        }
        if y != 0 {
            out.push(RawEvent::new(EV_REL, REL_Y, y));
        }
    }

    fn press_or_release(&mut self, code: u16, state: State, out: &mut Vec<RawEvent>) {
        if state == State::Pressed && self.is_blocked_by_sysrq(code) {
            return;
        }
        let changed = match state {
            State::Pressed => self.held.insert(code),
            State::Released => self.held.remove(&code),
        };
        if changed {
            let value = match state {
                State::Pressed => 1,
                State::Released => 0,
            };
            out.push(RawEvent::new(EV_KEY, code, value));
        }
    }

    /// True if pressing `code` now could complete a Magic SysRq command.
    fn is_blocked_by_sysrq(&self, code: u16) -> bool {
        self.held.contains(&KEY_SYSRQ) && code != KEY_SYSRQ && !MODIFIERS.contains(&code)
    }

    fn scroll(&mut self, axis: Axis, value: i32, out: &mut Vec<RawEvent>) {
        if value == 0 {
            return;
        }
        let (hi_res, legacy, remainder) = match axis {
            Axis::Vertical => (
                REL_WHEEL_HI_RES,
                REL_WHEEL,
                &mut self.notch_remainder_vertical,
            ),
            Axis::Horizontal => (
                REL_HWHEEL_HI_RES,
                REL_HWHEEL,
                &mut self.notch_remainder_horizontal,
            ),
        };
        // Real high-resolution mice send both: new apps read the fine value, old ones the notch.
        out.push(RawEvent::new(EV_REL, hi_res, value));
        // `value` is at most MAX_SCROLL (checked by the protocol), so this can't overflow.
        *remainder += value;
        let notches = *remainder / UNITS_PER_NOTCH;
        *remainder -= notches * UNITS_PER_NOTCH;
        if notches != 0 {
            out.push(RawEvent::new(EV_REL, legacy, notches));
        }
    }

    fn release_into(&mut self, out: &mut Vec<RawEvent>) {
        // BTreeSet iterates in order, so the release order is always the same.
        for code in std::mem::take(&mut self.held) {
            out.push(RawEvent::new(EV_KEY, code, 0));
        }
        self.remainder_x = 0.0;
        self.remainder_y = 0.0;
        self.notch_remainder_vertical = 0;
        self.notch_remainder_horizontal = 0;
    }
}

/// Add `delta` to `remainder`, return the whole pixels, keep the fraction.
fn take_whole(remainder: &mut f64, delta: f64) -> i32 {
    let total = *remainder + delta;
    // trunc, not round: the fraction keeps its sign and is never sent twice. The protocol caps
    // delta at MAX_MOTION_DELTA, so this fits in i32.
    let whole = total.trunc();
    *remainder = total - whole;
    whole as i32
}
