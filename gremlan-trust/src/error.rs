use std::fmt::{self, Display, Formatter};

/// Why a secure channel failed or a message was refused. Every variant ends the channel: after
/// any of these, nothing more from that peer is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    /// the connection failed or closed
    Io(String),
    /// the handshake or a message failed to decrypt or authenticate (wrong key, tampering,
    /// replay, a different protocol version)
    Crypto(String),
    /// the peer's device key is not one we accept; `fingerprint` is the key we saw
    PeerRefused { fingerprint: String },
    /// a frame header announced 0 bytes, or more than `MAX_FRAME_LEN`
    BadFrameLength(usize),
    /// a payload to send is larger than `MAX_PAYLOAD_LEN`
    PayloadTooLarge(usize),
}

impl Display for ChannelError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(reason) => write!(f, "connection error: `{reason}`"),
            Self::Crypto(reason) => write!(
                f,
                "secure channel error: `{reason}`. The two machines may run different gremLAN \
                 versions (update both), or the data was changed on the way"
            ),
            Self::PeerRefused { fingerprint } => {
                write!(f, "device `{fingerprint}` is not paired with this machine")
            }
            Self::BadFrameLength(length) => write!(f, "invalid frame length: `{length}`"),
            Self::PayloadTooLarge(length) => write!(f, "message too large to send: `{length}`"),
        }
    }
}

impl std::error::Error for ChannelError {}

impl From<std::io::Error> for ChannelError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<snow::Error> for ChannelError {
    fn from(error: snow::Error) -> Self {
        Self::Crypto(error.to_string())
    }
}

/// Why the paired-device list was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// a line of the stored list is malformed; the whole list is refused
    BadLine { line: usize, reason: String },
    /// a device name that can't be shown safely
    BadName(String),
}

impl Display for StoreError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadLine { line, reason } => {
                write!(f, "paired-device list, line {line}: `{reason}`")
            }
            Self::BadName(reason) => write!(f, "invalid device name: `{reason}`"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Why the device key or the paired-device list couldn't be saved or loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// the file doesn't exist yet (first run, or nobody paired)
    NotFound,
    Io {
        path: String,
        reason: String,
    },
    /// someone other than the owner can read or write the file; it is not used
    NotPrivate {
        path: String,
    },
    /// the file is far larger than any real one; it is not read
    TooLarge {
        path: String,
    },
    BadKeyFile(String),
    Store(StoreError),
}

impl Display for FileError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "file not found"),
            Self::Io { path, reason } => write!(f, "`{path}`: `{reason}`"),
            Self::NotPrivate { path } => write!(
                f,
                "`{path}` can be read or changed by other users; refusing to use it. \
                 Delete it and pair again"
            ),
            Self::TooLarge { path } => write!(f, "`{path}` is too large to be a gremLAN file"),
            Self::BadKeyFile(reason) => write!(f, "invalid device key file: `{reason}`"),
            Self::Store(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for FileError {}
