//! Clipboard sharing (D-36): what text may leave this machine, how it is cut into pieces for the
//! channel, and how pieces are put back together. Plain logic, tested on every OS; the OS
//! clipboards plug in through `Clipboard`.
//!
//! Who may send or receive is not decided here: the trust store's `clipboard-in` and
//! `clipboard-out` capabilities are checked by the machine that gives or takes the text.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gremlan_proto::{Control, NoClipboard, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_CHUNK};

pub mod offer;
pub mod pipe;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
pub use portal::{PortalClipboard, Started};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{testing as windows_testing, WindowsClipboard};

/// Least time between two clipboard texts taken from one sender. Faster ones are dropped, so a
/// device can't keep overwriting the clipboard while someone is trying to paste.
pub const MIN_GAP: Duration = Duration::from_millis(200);

/// What the clipboard holds right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    /// the text, if the clipboard holds text
    pub text: Option<String>,
    /// a password manager marked it as secret (Windows' exclusion formats, KDE's
    /// `x-kde-passwordManagerHint`)
    pub sensitive: bool,
    /// the program that put it there, if the OS says (Windows only)
    pub app: Option<String>,
}

/// This machine's clipboard.
pub trait Clipboard: Send {
    fn read(&mut self) -> Result<Copied, String>;
    fn write(&mut self, text: &str) -> Result<(), String>;
}

/// What last crossed between the machines, either way (D-47): auto mode sends only text that
/// is new, so crossing back without copying anything leaves the other clipboard alone, and
/// text that just arrived is never sent straight back. Only a fingerprint is kept, never the
/// text. Clones share it.
#[derive(Clone, Default)]
pub struct LastShared(Arc<Mutex<Option<u64>>>);

impl LastShared {
    /// Note that `text` just crossed (sent or received).
    pub fn remember(&self, text: &str) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(fingerprint(text));
    }

    /// Whether `text` differs from what last crossed.
    pub fn is_new(&self, text: &str) -> bool {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) != Some(fingerprint(text))
    }
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A clipboard that arrives later: until `arrive`, reading and writing fail (and the rules turn
/// that into "unavailable"). Lets `receive` listen at once while the desktop's dialog waits for
/// an answer. Clones share the one slot.
#[derive(Clone, Default)]
pub struct LateClipboard(Arc<Mutex<Option<Box<dyn Clipboard>>>>);

impl LateClipboard {
    pub fn arrive(&self, clipboard: Box<dyn Clipboard>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(clipboard);
    }

    fn with<T>(
        &self,
        f: impl FnOnce(&mut dyn Clipboard) -> Result<T, String>,
    ) -> Result<T, String> {
        match self.0.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            Some(clipboard) => f(clipboard.as_mut()),
            None => Err("the clipboard is not set up yet".into()),
        }
    }
}

impl Clipboard for LateClipboard {
    fn read(&mut self) -> Result<Copied, String> {
        self.with(|clipboard| clipboard.read())
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.with(|clipboard| clipboard.write(text))
    }
}

/// The text that may leave this machine, or why none may. `ignored_apps` are program file names
/// (`keepass.exe`), compared without case.
pub fn outgoing<'c>(copied: &'c Copied, ignored_apps: &[String]) -> Result<&'c str, NoClipboard> {
    if copied.sensitive {
        return Err(NoClipboard::Sensitive);
    }
    if let Some(app) = &copied.app {
        if ignored_apps
            .iter()
            .any(|ignored| ignored.eq_ignore_ascii_case(app))
        {
            return Err(NoClipboard::Sensitive);
        }
    }
    let text = copied.text.as_deref().unwrap_or_default();
    if text.is_empty() {
        return Err(NoClipboard::Empty);
    }
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(NoClipboard::TooLarge);
    }
    Ok(text)
}

/// The messages that carry `text`: a `ClipboardStart`, then `ClipboardData` pieces. `text` must
/// already have passed `outgoing` (1 to `MAX_CLIPBOARD_BYTES`).
pub fn pieces(text: &str) -> Vec<Control> {
    let mut messages = vec![Control::ClipboardStart {
        length: text.len() as u32,
    }];
    messages.extend(text.as_bytes().chunks(MAX_CLIPBOARD_CHUNK).map(|piece| {
        Control::ClipboardData {
            bytes: piece.to_vec(),
        }
    }));
    messages
}

/// Puts one sender's pieces back together. Any break in the rules is an error, and the caller
/// ends the session: a sender that can't follow them is broken or hostile.
#[derive(Debug, Default)]
pub struct Assembler {
    expected: Option<usize>,
    buffer: Vec<u8>,
    last_done: Option<Instant>,
}

impl Assembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// `ClipboardStart` arrived. Refused while another text is still arriving.
    pub fn start(&mut self, length: u32) -> Result<(), String> {
        if self.expected.is_some() {
            return Err("clipboard text started twice".into());
        }
        let length = length as usize;
        if !(1..=MAX_CLIPBOARD_BYTES).contains(&length) {
            return Err(format!("clipboard text of {length} bytes"));
        }
        self.expected = Some(length);
        self.buffer = Vec::with_capacity(length);
        Ok(())
    }

    /// `ClipboardData` arrived. Returns the text when it is whole, unless it came within
    /// `MIN_GAP` of the last one (then `None`, dropped).
    pub fn data(&mut self, bytes: &[u8], now: Instant) -> Result<Option<String>, String> {
        let expected = self.expected.ok_or("clipboard piece without a start")?;
        if self.buffer.len() + bytes.len() > expected {
            return Err("clipboard text longer than announced".into());
        }
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() < expected {
            return Ok(None);
        }
        self.expected = None;
        let text = String::from_utf8(std::mem::take(&mut self.buffer))
            .map_err(|_| "clipboard text is not UTF-8")?;
        let too_soon = self
            .last_done
            .is_some_and(|last| now.saturating_duration_since(last) < MIN_GAP);
        self.last_done = Some(now);
        Ok((!too_soon).then_some(text))
    }
}

/// Words for a refusal, for the terminal.
pub fn describe(reason: NoClipboard) -> &'static str {
    match reason {
        NoClipboard::NotAllowed => "not allowed by that machine's pairing, or not built there yet (a Windows receiver has no clipboard)",
        NoClipboard::Empty => "the clipboard is empty (or holds no text)",
        NoClipboard::Sensitive => "it looks like a password (marked secret or from an ignored app)",
        NoClipboard::TooLarge => "it is over 60 KB",
        NoClipboard::Unavailable => "the clipboard could not be read",
        NoClipboard::Locked => "that machine is locked",
    }
}
