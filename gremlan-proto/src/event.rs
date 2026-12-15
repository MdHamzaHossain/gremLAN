//! Input events as they travel between machines, and their byte encoding.
//!
//! Layout: one type byte, then fixed-size fields in big-endian (network) order. Every event type
//! has exactly one valid length, so a message that is too short or has trailing bytes is refused.
//! Keys and buttons use Linux evdev codes on the wire (idea from Lan Mouse, see PROVENANCE.md):
//! the receiver can hand them to `uinput` unchanged, and each sender converts once.

use crate::error::ProtocolError;

// ---------------- limits (each one bounds what a sender can make the receiver do)

/// Largest pointer move in one event, in pixels. No real screen is wider; a bigger value is a
/// broken or hostile sender.
pub const MAX_MOTION_DELTA: f64 = 16_384.0;

/// Largest scroll in one event: 100 notches of 120 units (120 per notch, as Windows
/// `WHEEL_DELTA` and Linux `REL_WHEEL_HI_RES` both use).
pub const MAX_SCROLL: i32 = 120 * 100;

/// Mouse buttons accepted, from `BTN_LEFT` (0x110) to `BTN_TASK` (0x117) in
/// linux/input-event-codes.h.
pub const BUTTON_CODES: std::ops::RangeInclusive<u16> = 0x110..=0x117;

/// Keyboard key codes accepted: `KEY_ESC` (1) to 0xff, from linux/input-event-codes.h. Every
/// key a Windows keyboard can produce maps into this range (`input-capture/src/scancode.rs` tops
/// out at 226). Everything above is left out on purpose:
/// - 0x100..=0x15f: mouse, joystick and tablet buttons (they arrive as `Button` events);
/// - 0x160..=0x2ff: rare multimedia keys, gamepad buttons (`BTN_TRIGGER_HAPPY`, D-pad) and unused
///   codes. Advertising gamepad buttons made the kernel register our virtual device as a joystick
///   (seen on both laptops, 2026-12-15), and no sender of ours produces the rest (D-17, D-19).
pub const KEY_CODES: std::ops::RangeInclusive<u16> = 1..=0xff;

/// Size of the largest encoded event (motion: type byte and two f64).
pub const MAX_EVENT_SIZE: usize = 1 + 8 + 8;

// ---------------- types

/// One input event, the same in both directions (D-9: the protocol is direction-neutral).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// relative pointer movement in pixels
    Motion { dx: f64, dy: f64 },
    /// a mouse button changed state; `button` is an evdev code in `BUTTON_CODES`
    Button { button: u16, state: State },
    /// scroll, in 120ths of a notch
    Scroll { axis: Axis, value: i32 },
    /// a keyboard key changed state; `key` is an evdev code in `KEY_CODES`
    Key { key: u16, state: State },
    /// the pointer crossed onto the receiver from this edge of the receiver's screen
    Enter { edge: Edge },
    /// the pointer left the receiver; input goes back to the sender
    Leave,
    /// release every key and button this sender is holding down. Sent on leave and on
    /// disconnect, so a dropped connection never leaves a key stuck.
    ReleaseAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Released,
    Pressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

// ---------------- wire ids (never reorder: they are the protocol)

const TYPE_MOTION: u8 = 0;
const TYPE_BUTTON: u8 = 1;
const TYPE_SCROLL: u8 = 2;
const TYPE_KEY: u8 = 3;
const TYPE_ENTER: u8 = 4;
const TYPE_LEAVE: u8 = 5;
const TYPE_RELEASE_ALL: u8 = 6;

/// Encoded length of each event type, type byte included.
fn length_of(event_type: u8) -> Option<usize> {
    match event_type {
        TYPE_MOTION => Some(1 + 8 + 8),
        TYPE_BUTTON | TYPE_KEY => Some(1 + 2 + 1),
        TYPE_SCROLL => Some(1 + 1 + 4),
        TYPE_ENTER => Some(1 + 1),
        TYPE_LEAVE | TYPE_RELEASE_ALL => Some(1),
        _ => None,
    }
}

// ---------------- encode

impl Event {
    /// Encode this event. The sender checks the same limits as the receiver, so a bug on our
    /// side fails here instead of being sent; the receiver still checks everything again.
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let mut out = Vec::with_capacity(MAX_EVENT_SIZE);
        match *self {
            Event::Motion { dx, dy } => {
                out.push(TYPE_MOTION);
                out.extend_from_slice(&dx.to_be_bytes());
                out.extend_from_slice(&dy.to_be_bytes());
            }
            Event::Button { button, state } => {
                out.push(TYPE_BUTTON);
                out.extend_from_slice(&button.to_be_bytes());
                out.push(state_to_byte(state));
            }
            Event::Scroll { axis, value } => {
                out.push(TYPE_SCROLL);
                out.push(axis_to_byte(axis));
                out.extend_from_slice(&value.to_be_bytes());
            }
            Event::Key { key, state } => {
                out.push(TYPE_KEY);
                out.extend_from_slice(&key.to_be_bytes());
                out.push(state_to_byte(state));
            }
            Event::Enter { edge } => {
                out.push(TYPE_ENTER);
                out.push(edge_to_byte(edge));
            }
            Event::Leave => out.push(TYPE_LEAVE),
            Event::ReleaseAll => out.push(TYPE_RELEASE_ALL),
        }
        Ok(out)
    }

    // ---------------- decode

    /// Decode one event. Refuses anything that is not exactly a valid event: unknown type,
    /// wrong length, out-of-range values. Never panics, whatever the bytes.
    pub fn decode(bytes: &[u8]) -> Result<Event, ProtocolError> {
        let event_type = *bytes.first().ok_or(ProtocolError::Empty)?;
        let expected = length_of(event_type).ok_or(ProtocolError::UnknownEventType(event_type))?;
        if bytes.len() != expected {
            return Err(ProtocolError::WrongLength {
                event_type,
                expected,
                actual: bytes.len(),
            });
        }
        let body = &bytes[1..];

        let event = match event_type {
            TYPE_MOTION => Event::Motion {
                dx: f64::from_be_bytes(body[0..8].try_into().expect("length checked")),
                dy: f64::from_be_bytes(body[8..16].try_into().expect("length checked")),
            },
            TYPE_BUTTON => Event::Button {
                button: u16::from_be_bytes([body[0], body[1]]),
                state: state_from_byte(body[2])?,
            },
            TYPE_SCROLL => Event::Scroll {
                axis: axis_from_byte(body[0])?,
                value: i32::from_be_bytes(body[1..5].try_into().expect("length checked")),
            },
            TYPE_KEY => Event::Key {
                key: u16::from_be_bytes([body[0], body[1]]),
                state: state_from_byte(body[2])?,
            },
            TYPE_ENTER => Event::Enter {
                edge: edge_from_byte(body[0])?,
            },
            TYPE_LEAVE => Event::Leave,
            TYPE_RELEASE_ALL => Event::ReleaseAll,
            _ => unreachable!("length_of accepted only known types"),
        };
        event.validate()?;
        Ok(event)
    }

    // ---------------- validation (one place, used by encode, decode and the injector)

    /// Check every limit of this event. `decode` always calls it; code that builds events itself
    /// (not from bytes) calls it before acting on one.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        match *self {
            Event::Motion { dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return Err(ProtocolError::NotFinite);
                }
                check_motion("dx", dx)?;
                check_motion("dy", dy)?;
            }
            Event::Button { button, .. } => {
                if !BUTTON_CODES.contains(&button) {
                    return Err(ProtocolError::OutOfRange {
                        field: "button",
                        value: button.into(),
                    });
                }
            }
            Event::Scroll { value, .. } => {
                if !(-MAX_SCROLL..=MAX_SCROLL).contains(&value) {
                    return Err(ProtocolError::OutOfRange {
                        field: "scroll",
                        value: value.into(),
                    });
                }
            }
            Event::Key { key, .. } => {
                if !KEY_CODES.contains(&key) {
                    return Err(ProtocolError::OutOfRange {
                        field: "key",
                        value: key.into(),
                    });
                }
            }
            Event::Enter { .. } | Event::Leave | Event::ReleaseAll => {}
        }
        Ok(())
    }
}

fn check_motion(field: &'static str, value: f64) -> Result<(), ProtocolError> {
    if value.abs() > MAX_MOTION_DELTA {
        // Truncation is fine here: the value is only reported, and anything this large is
        // refused whatever its fraction.
        return Err(ProtocolError::OutOfRange {
            field,
            value: value as i64,
        });
    }
    Ok(())
}

// ---------------- small byte conversions

fn state_to_byte(state: State) -> u8 {
    match state {
        State::Released => 0,
        State::Pressed => 1,
    }
}

fn state_from_byte(byte: u8) -> Result<State, ProtocolError> {
    match byte {
        0 => Ok(State::Released),
        1 => Ok(State::Pressed),
        other => Err(ProtocolError::InvalidState(other)),
    }
}

fn axis_to_byte(axis: Axis) -> u8 {
    match axis {
        Axis::Vertical => 0,
        Axis::Horizontal => 1,
    }
}

fn axis_from_byte(byte: u8) -> Result<Axis, ProtocolError> {
    match byte {
        0 => Ok(Axis::Vertical),
        1 => Ok(Axis::Horizontal),
        other => Err(ProtocolError::InvalidAxis(other)),
    }
}

fn edge_to_byte(edge: Edge) -> u8 {
    match edge {
        Edge::Left => 0,
        Edge::Right => 1,
        Edge::Top => 2,
        Edge::Bottom => 3,
    }
}

fn edge_from_byte(byte: u8) -> Result<Edge, ProtocolError> {
    match byte {
        0 => Ok(Edge::Left),
        1 => Ok(Edge::Right),
        2 => Ok(Edge::Top),
        3 => Ok(Edge::Bottom),
        other => Err(ProtocolError::InvalidEdge(other)),
    }
}
