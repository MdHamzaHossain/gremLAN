//! Every message on the channel: an input event, or a control message about pairing, grants and
//! the screen.
//!
//! Input events keep their type bytes (0 to 6, see `event.rs`). Control messages use 0x40 and up,
//! with the same rule: each has one exact length (or, for a name, a length byte that must match
//! the rest), and anything else is refused.
//!
//! Which side may send which message is not decided here: the receiving machine enforces that,
//! and ends the session on any message it didn't expect.

use crate::error::ProtocolError;
use crate::event::{Event, KEY_CODES};

/// Longest device name on the wire, in bytes of UTF-8. The paired-device list allows 64
/// characters; 4 bytes each at most.
pub const MAX_NAME_BYTES: usize = 64 * 4;

/// Longest grant a laptop can announce: 24 hours. Its own limit is lower (8 hours).
pub const MAX_GRANT_SECONDS: u32 = 24 * 60 * 60;

/// Widest or tallest screen announced, in pixels. Matches `input-capture`'s `MAX_SCREEN_SIDE`.
pub const MAX_SCREEN_SIDE: u32 = 65_536;

/// Most keys in an edge rule (and in a hotkey, by the settings file's rule). Four is a big hand.
pub const MAX_EDGE_KEYS: usize = 4;

/// Largest clipboard text, in bytes of UTF-8 (D-36). Bigger copies are refused, never cut.
pub const MAX_CLIPBOARD_BYTES: usize = 60_000;

/// Largest piece of clipboard text in one message: fits a 4,096-byte channel frame (D-22).
pub const MAX_CLIPBOARD_CHUNK: usize = 4_000;

const TYPE_HELLO: u8 = 0x40;
const TYPE_CONFIRM: u8 = 0x41;
const TYPE_REQUEST_INPUT: u8 = 0x42;
const TYPE_GRANTED: u8 = 0x43;
const TYPE_ENDED: u8 = 0x44;
const TYPE_SCREEN: u8 = 0x45;
const TYPE_KEEP_ALIVE: u8 = 0x46;
const TYPE_EDGE_KEYS: u8 = 0x47;
const TYPE_CLIPBOARD_START: u8 = 0x48;
const TYPE_CLIPBOARD_DATA: u8 = 0x49;
const TYPE_CLIPBOARD_REQUEST: u8 = 0x4a;
const TYPE_NO_CLIPBOARD: u8 = 0x4b;
const TYPE_OPEN_FOLDER: u8 = 0x4c;
const TYPE_LOCKED: u8 = 0x4d;
const TYPE_EXTENDING: u8 = 0x4e;
const TYPE_ASKING: u8 = 0x4f;

/// The first control type byte; everything below is an input event.
const FIRST_CONTROL_TYPE: u8 = TYPE_HELLO;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Input(Event),
    Control(Control),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// pairing, both sides: the name this device suggests for itself
    Hello { name: String },
    /// pairing, both sides: this side's user saw the same code on both screens and said yes
    Confirm,
    /// controller to receiver: please ask your user for input control
    RequestInput,
    /// receiver to controller: input granted for this many seconds (1 to `MAX_GRANT_SECONDS`)
    Granted { seconds: u32 },
    /// receiver to controller: input refused, or control has ended (expiry, revoked, unpaired)
    Ended,
    /// receiver to controller: the receiver's screen size, for edge crossing
    Screen { width: u32, height: u32 },
    /// controller to receiver, when idle: "still here". A receiver that hears nothing for a while
    /// ends the session, so a dropped network can't leave a key held or control open.
    KeepAlive,
    /// receiver to controller, after `Screen`: the keys that must all be held to cross back out
    /// of the receiver's screen; none means crossing on touch. The receiver's own setting, so
    /// each machine decides how its own edges behave. At most `MAX_EDGE_KEYS`, each a key code
    /// (`KEY_CODES`), none twice.
    EdgeKeys { keys: Vec<u16> },
    /// either way: clipboard text of `length` bytes follows in `ClipboardData` pieces (1 to
    /// `MAX_CLIPBOARD_BYTES`). Whether it is used is the receiving machine's decision.
    ClipboardStart { length: u32 },
    /// either way: the next piece of the text announced by `ClipboardStart` (1 to
    /// `MAX_CLIPBOARD_CHUNK` bytes; UTF-8 is checked once the text is whole)
    ClipboardData { bytes: Vec<u8> },
    /// either way: please send me your clipboard. Sent when the clipboard shortcut is pressed
    /// with the pointer on the other machine (its keys are read here); there is no command for it
    ClipboardRequest,
    /// either way: no clipboard text was sent, and why
    NoClipboard { reason: NoClipboard },
    /// the first message of a shared-folder connection, from the side that connected (D-45):
    /// `yours` = I will browse your folder; otherwise you will browse mine. After it, only
    /// `FolderMessage`s are used on that connection.
    OpenFolder { yours: bool },
    /// receiver to controller (D-55): this machine is locked, so input is refused; take it
    /// back. The grant stays: after the user unlocks, the controller may cross again.
    Locked,
    /// receiver to controller (D-57, D-58): the grant ran out, so input is refused; take it
    /// back. The connection stays open while the receiver's user may extend it: `Granted`
    /// follows if they do, `Ended` if they don't or the window passes.
    Extending,
    /// receiver to controller (D-61): another device asked for control, and this machine's user
    /// is answering, so input is refused for now; take it back. `Ended` follows if the other
    /// device is allowed; otherwise the controller may cross again.
    Asking,
}

/// Why no clipboard text was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoClipboard {
    /// the asking device may not receive this clipboard
    NotAllowed = 1,
    /// the clipboard is empty or holds no text
    Empty = 2,
    /// a password manager marked it secret, or it came from a suppressed app
    Sensitive = 3,
    /// over `MAX_CLIPBOARD_BYTES`
    TooLarge = 4,
    /// the clipboard could not be read
    Unavailable = 5,
    /// the machine is locked
    Locked = 6,
}

impl NoClipboard {
    const ALL: [NoClipboard; 6] = [
        Self::NotAllowed,
        Self::Empty,
        Self::Sensitive,
        Self::TooLarge,
        Self::Unavailable,
        Self::Locked,
    ];

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| *reason as u8 == byte)
    }
}

impl Message {
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        match self {
            Message::Input(event) => event.encode(),
            Message::Control(control) => {
                control.validate()?;
                let mut out = Vec::new();
                match control {
                    Control::Hello { name } => {
                        out.push(TYPE_HELLO);
                        out.push(name.len() as u8); // validated: at most 255 bytes
                        out.extend_from_slice(name.as_bytes());
                    }
                    Control::Confirm => out.push(TYPE_CONFIRM),
                    Control::RequestInput => out.push(TYPE_REQUEST_INPUT),
                    Control::Granted { seconds } => {
                        out.push(TYPE_GRANTED);
                        out.extend_from_slice(&seconds.to_be_bytes());
                    }
                    Control::Ended => out.push(TYPE_ENDED),
                    Control::KeepAlive => out.push(TYPE_KEEP_ALIVE),
                    Control::Screen { width, height } => {
                        out.push(TYPE_SCREEN);
                        out.extend_from_slice(&width.to_be_bytes());
                        out.extend_from_slice(&height.to_be_bytes());
                    }
                    Control::ClipboardStart { length } => {
                        out.push(TYPE_CLIPBOARD_START);
                        out.extend_from_slice(&length.to_be_bytes());
                    }
                    Control::ClipboardData { bytes } => {
                        out.push(TYPE_CLIPBOARD_DATA);
                        out.extend_from_slice(bytes);
                    }
                    Control::ClipboardRequest => out.push(TYPE_CLIPBOARD_REQUEST),
                    Control::NoClipboard { reason } => {
                        out.push(TYPE_NO_CLIPBOARD);
                        out.push(*reason as u8);
                    }
                    Control::Locked => out.push(TYPE_LOCKED),
                    Control::Extending => out.push(TYPE_EXTENDING),
                    Control::Asking => out.push(TYPE_ASKING),
                    Control::OpenFolder { yours } => {
                        out.push(TYPE_OPEN_FOLDER);
                        out.push(u8::from(*yours));
                    }
                    Control::EdgeKeys { keys } => {
                        out.push(TYPE_EDGE_KEYS);
                        out.push(keys.len() as u8); // validated: at most MAX_EDGE_KEYS
                        for key in keys {
                            out.extend_from_slice(&key.to_be_bytes());
                        }
                    }
                }
                Ok(out)
            }
        }
    }

    /// Decode one message. Never panics, whatever the bytes.
    pub fn decode(bytes: &[u8]) -> Result<Message, ProtocolError> {
        let message_type = *bytes.first().ok_or(ProtocolError::Empty)?;
        if message_type < FIRST_CONTROL_TYPE {
            return Event::decode(bytes).map(Message::Input);
        }
        let body = &bytes[1..];
        let exact = |expected: usize| {
            if bytes.len() == expected {
                Ok(())
            } else {
                Err(ProtocolError::WrongLength {
                    event_type: message_type,
                    expected,
                    actual: bytes.len(),
                })
            }
        };
        let control = match message_type {
            TYPE_HELLO => {
                let length = usize::from(*body.first().ok_or(ProtocolError::WrongLength {
                    event_type: message_type,
                    expected: 2,
                    actual: bytes.len(),
                })?);
                exact(2 + length)?;
                let name = std::str::from_utf8(&body[1..])
                    .map_err(|_| ProtocolError::InvalidName)?
                    .to_owned();
                Control::Hello { name }
            }
            TYPE_CONFIRM => {
                exact(1)?;
                Control::Confirm
            }
            TYPE_REQUEST_INPUT => {
                exact(1)?;
                Control::RequestInput
            }
            TYPE_GRANTED => {
                exact(5)?;
                Control::Granted {
                    seconds: u32::from_be_bytes(body[..4].try_into().expect("length checked")),
                }
            }
            TYPE_ENDED => {
                exact(1)?;
                Control::Ended
            }
            TYPE_KEEP_ALIVE => {
                exact(1)?;
                Control::KeepAlive
            }
            TYPE_SCREEN => {
                exact(9)?;
                Control::Screen {
                    width: u32::from_be_bytes(body[..4].try_into().expect("length checked")),
                    height: u32::from_be_bytes(body[4..8].try_into().expect("length checked")),
                }
            }
            TYPE_EDGE_KEYS => {
                let count = usize::from(*body.first().ok_or(ProtocolError::WrongLength {
                    event_type: message_type,
                    expected: 2,
                    actual: bytes.len(),
                })?);
                if count > MAX_EDGE_KEYS {
                    return Err(ProtocolError::OutOfRange {
                        field: "keys",
                        value: count as i64,
                    });
                }
                exact(2 + 2 * count)?;
                Control::EdgeKeys {
                    keys: body[1..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| u16::from_be_bytes(*pair))
                        .collect(),
                }
            }
            TYPE_CLIPBOARD_START => {
                exact(5)?;
                Control::ClipboardStart {
                    length: u32::from_be_bytes(body[..4].try_into().expect("length checked")),
                }
            }
            // Any length from 1 byte of text up; `validate` bounds it.
            TYPE_CLIPBOARD_DATA => Control::ClipboardData {
                bytes: body.to_vec(),
            },
            TYPE_CLIPBOARD_REQUEST => {
                exact(1)?;
                Control::ClipboardRequest
            }
            TYPE_NO_CLIPBOARD => {
                exact(2)?;
                Control::NoClipboard {
                    reason: NoClipboard::from_byte(body[0]).ok_or(ProtocolError::OutOfRange {
                        field: "reason",
                        value: i64::from(body[0]),
                    })?,
                }
            }
            TYPE_OPEN_FOLDER => {
                exact(2)?;
                Control::OpenFolder {
                    yours: match body[0] {
                        0 => false,
                        1 => true,
                        other => return Err(ProtocolError::InvalidState(other)),
                    },
                }
            }
            TYPE_LOCKED => {
                exact(1)?;
                Control::Locked
            }
            TYPE_EXTENDING => {
                exact(1)?;
                Control::Extending
            }
            TYPE_ASKING => {
                exact(1)?;
                Control::Asking
            }
            other => return Err(ProtocolError::UnknownEventType(other)),
        };
        control.validate()?;
        Ok(Message::Control(control))
    }
}

impl Control {
    fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Control::Hello { name } => {
                if name.is_empty() || name.len() > MAX_NAME_BYTES.min(255) {
                    return Err(ProtocolError::InvalidName);
                }
            }
            Control::Granted { seconds } => {
                if !(1..=MAX_GRANT_SECONDS).contains(seconds) {
                    return Err(ProtocolError::OutOfRange {
                        field: "seconds",
                        value: i64::from(*seconds),
                    });
                }
            }
            Control::Screen { width, height } => {
                for (field, value) in [("width", *width), ("height", *height)] {
                    if !(2..=MAX_SCREEN_SIDE).contains(&value) {
                        return Err(ProtocolError::OutOfRange {
                            field,
                            value: i64::from(value),
                        });
                    }
                }
            }
            Control::EdgeKeys { keys } => {
                if keys.len() > MAX_EDGE_KEYS {
                    return Err(ProtocolError::OutOfRange {
                        field: "keys",
                        value: keys.len() as i64,
                    });
                }
                for (i, key) in keys.iter().enumerate() {
                    if !KEY_CODES.contains(key) {
                        return Err(ProtocolError::OutOfRange {
                            field: "key",
                            value: i64::from(*key),
                        });
                    }
                    if keys[..i].contains(key) {
                        return Err(ProtocolError::RepeatedKey(*key));
                    }
                }
            }
            Control::ClipboardStart { length } => {
                if !(1..=MAX_CLIPBOARD_BYTES as u32).contains(length) {
                    return Err(ProtocolError::OutOfRange {
                        field: "length",
                        value: i64::from(*length),
                    });
                }
            }
            Control::ClipboardData { bytes } => {
                if !(1..=MAX_CLIPBOARD_CHUNK).contains(&bytes.len()) {
                    return Err(ProtocolError::OutOfRange {
                        field: "piece",
                        value: bytes.len() as i64,
                    });
                }
            }
            Control::Confirm
            | Control::RequestInput
            | Control::Ended
            | Control::KeepAlive
            | Control::ClipboardRequest
            | Control::NoClipboard { .. }
            | Control::OpenFolder { .. }
            | Control::Locked
            | Control::Extending
            | Control::Asking => {}
        }
        Ok(())
    }
}
