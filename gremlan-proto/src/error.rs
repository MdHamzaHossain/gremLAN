use std::fmt::{self, Display, Formatter};

/// Why a received message was refused. Every variant is a reason to drop the message, never to
/// guess what the sender meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    /// the message had no bytes at all
    Empty,
    /// the first byte is not a known event type
    UnknownEventType(u8),
    /// the message length does not match its event type
    WrongLength {
        event_type: u8,
        expected: usize,
        actual: usize,
    },
    /// a motion delta was NaN or infinite
    NotFinite,
    /// a value was outside the range this protocol allows
    OutOfRange { field: &'static str, value: i64 },
    /// a press/release byte was neither 0 nor 1
    InvalidState(u8),
    /// a screen edge byte was not one of the four edges
    InvalidEdge(u8),
    /// a scroll axis byte was not vertical or horizontal
    InvalidAxis(u8),
    /// a device name was empty, too long or not valid UTF-8
    InvalidName,
    /// a key appeared twice in a list of keys
    RepeatedKey(u16),
    /// a file or folder name that could leave the shared folder, that Windows can't store, or
    /// that gremLAN keeps for itself (`check_file_name`)
    InvalidFileName,
}

impl Display for ProtocolError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty message"),
            Self::UnknownEventType(t) => write!(
                f,
                "unknown message type `{t}`; the other machine may run another gremLAN version \
                 (update both)"
            ),
            Self::WrongLength {
                event_type,
                expected,
                actual,
            } => write!(
                f,
                "event type `{event_type}` must be {expected} bytes, got {actual}"
            ),
            Self::NotFinite => write!(f, "motion delta is not a finite number"),
            Self::OutOfRange { field, value } => write!(f, "`{field}` out of range: `{value}`"),
            Self::InvalidState(s) => write!(f, "invalid key or button state: `{s}`"),
            Self::InvalidEdge(e) => write!(f, "invalid screen edge: `{e}`"),
            Self::InvalidAxis(a) => write!(f, "invalid scroll axis: `{a}`"),
            Self::InvalidName => write!(f, "invalid device name"),
            Self::RepeatedKey(key) => write!(f, "key `{key}` given twice"),
            Self::InvalidFileName => write!(f, "file name not allowed in a shared folder"),
        }
    }
}

impl std::error::Error for ProtocolError {}
