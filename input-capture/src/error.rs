use std::fmt::{self, Display, Formatter};

/// Why input capture could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// Windows refused to install a hook; `code` is from `GetLastError`
    HookFailed { hook: &'static str, code: u32 },
    /// the capture thread could not be started or stopped before reporting back
    Thread(String),
}

impl Display for CaptureError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::HookFailed { hook, code } => {
                write!(
                    f,
                    "could not install the {hook} hook: Windows error `{code}`"
                )
            }
            Self::Thread(reason) => write!(f, "capture thread failed: `{reason}`"),
        }
    }
}

impl std::error::Error for CaptureError {}
