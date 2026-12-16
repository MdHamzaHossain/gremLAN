//! Turning the translator's evdev writes into Windows input actions, with no OS calls.
//!
//! `Translator` has already made every decision (held keys, SysRq, power keys, fractions), so
//! this only changes vocabulary, and is tested on every OS. `windows.rs` performs the actions.
//!
//! Rules this file keeps:
//! - Keys go by scan code, not by character, so the receiver's own layout gives the letter.
//! - A key with no Windows equivalent, or one never sent (power, sleep, wake), is dropped, and
//!   its release too: nothing is sent that was not pressed.
//! - Pointer movement from one report is added up and made one move, so a diagonal is one step.
//! - Scroll uses the fine-grained value only (120 per notch); the whole-notch copy the Linux
//!   side also gets is ignored, or every notch would scroll twice.

use input_capture::scancode::{evdev_to_windows, WindowsKey};

use crate::translate::{
    RawEvent, EV_KEY, EV_REL, EV_SYN, REL_HWHEEL_HI_RES, REL_WHEEL_HI_RES, REL_X, REL_Y, SYN_REPORT,
};

/// One thing to do on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Key {
        key: WindowsKey,
        up: bool,
    },
    Button {
        button: MouseButton,
        up: bool,
    },
    /// move the pointer by this many pixels from where it is
    MoveBy {
        dx: i32,
        dy: i32,
    },
    /// scroll, in 120ths of a notch; up and right are positive
    Wheel {
        horizontal: bool,
        delta: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// the "back" side button
    Back,
    /// the "forward" side button
    Forward,
}

// evdev button codes (linux/input-event-codes.h)
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;
const BTN_FORWARD: u16 = 0x115;
const BTN_BACK: u16 = 0x116;

fn button(code: u16) -> Option<MouseButton> {
    Some(match code {
        BTN_LEFT => MouseButton::Left,
        BTN_RIGHT => MouseButton::Right,
        BTN_MIDDLE => MouseButton::Middle,
        BTN_SIDE | BTN_BACK => MouseButton::Back,
        BTN_EXTRA | BTN_FORWARD => MouseButton::Forward,
        _ => return None,
    })
}

/// The actions for one batch of writes (what `Translator::translate` returned).
pub fn actions(raw: &[RawEvent]) -> Vec<Action> {
    let mut out = Vec::new();
    let (mut dx, mut dy) = (0i32, 0i32);
    for event in raw {
        match (event.kind, event.code) {
            (EV_KEY, code) => {
                let up = event.value == 0;
                if let Some(button) = button(code) {
                    out.push(Action::Button { button, up });
                } else if let Some(key) = evdev_to_windows(code) {
                    out.push(Action::Key { key, up });
                }
            }
            (EV_REL, REL_X) => dx = dx.saturating_add(event.value),
            (EV_REL, REL_Y) => dy = dy.saturating_add(event.value),
            (EV_REL, REL_WHEEL_HI_RES) => out.push(Action::Wheel {
                horizontal: false,
                delta: event.value,
            }),
            (EV_REL, REL_HWHEEL_HI_RES) => out.push(Action::Wheel {
                horizontal: true,
                delta: event.value,
            }),
            (EV_SYN, SYN_REPORT) if dx != 0 || dy != 0 => {
                out.push(Action::MoveBy { dx, dy });
                (dx, dy) = (0, 0);
            }
            _ => {}
        }
    }
    out
}
