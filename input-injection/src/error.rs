use std::fmt::{self, Display, Formatter};

/// Why injection failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectionError {
    /// `/dev/uinput` could not be opened (missing, or no permission)
    Open(String),
    /// the kernel refused a setup call
    Setup { call: &'static str, reason: String },
    /// writing an event failed
    Write(String),
}

impl Display for InjectionError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(reason) => write!(
                f,
                "cannot open /dev/uinput: `{reason}` (is the udev rule installed and are you \
                 logged in at this machine?)"
            ),
            Self::Setup { call, reason } => write!(f, "uinput setup failed in {call}: `{reason}`"),
            Self::Write(reason) => write!(f, "cannot write to uinput: `{reason}`"),
        }
    }
}

impl std::error::Error for InjectionError {}
