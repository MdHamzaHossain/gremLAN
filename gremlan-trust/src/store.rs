//! The devices this machine has paired with, and what each may do here.
//!
//! The store is keyed by the device's public key, the one the Noise handshake authenticated
//! (docs/THREAT_MODEL.md rule 1). It is consulted on every message, so a change to the store a
//! receiver holds takes effect at once (rule 2); `gremlan receive` loads the file when it
//! starts.
//!
//! Text format, one device per line (`#` lines and blank lines are ignored):
//! `<64 hex digits of the key> <capabilities> <name>`, capabilities being `none` or a
//! comma-separated subset of `input,clipboard-in,clipboard-out,folder-read,folder-modify`. Any malformed line rejects the whole file:
//! a half-read trust list could grant something nobody chose.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

use crate::error::StoreError;
use crate::identity::{parse_hex_key, to_hex, PublicKey};

/// Longest device name, in characters.
pub const MAX_NAME_LEN: usize = 64;

/// One thing a paired device may be allowed to do on this machine. Each is granted separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// may control the mouse and keyboard, once the user also gives a time-limited grant
    Input,
    /// may put text into this machine's clipboard (D-36)
    ClipboardIn,
    /// may receive this machine's clipboard (D-36)
    ClipboardOut,
    /// may browse and download from this machine's shared folder (D-44)
    FolderRead,
    /// may also upload, replace and delete in this machine's shared folder; includes read (D-44)
    FolderModify,
}

impl Capability {
    const ALL: [Capability; 5] = [
        Capability::Input,
        Capability::ClipboardIn,
        Capability::ClipboardOut,
        Capability::FolderRead,
        Capability::FolderModify,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::ClipboardIn => "clipboard-in",
            Self::ClipboardOut => "clipboard-out",
            Self::FolderRead => "folder-read",
            Self::FolderModify => "folder-modify",
        }
    }
}

/// The set of capabilities a device has. Empty by default: pairing alone allows nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    input: bool,
    clipboard_in: bool,
    clipboard_out: bool,
    folder_read: bool,
    folder_modify: bool,
}

impl Capabilities {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn with(mut self, capability: Capability) -> Self {
        *self.slot(capability) = true;
        self
    }

    pub fn without(mut self, capability: Capability) -> Self {
        *self.slot(capability) = false;
        self
    }

    pub fn allows(&self, capability: Capability) -> bool {
        match capability {
            // Modify includes read (D-44).
            Capability::FolderRead => self.listed(capability) || self.folder_modify,
            _ => self.listed(capability),
        }
    }

    /// Whether `capability` itself was given (what the file lists), without what it implies.
    fn listed(&self, capability: Capability) -> bool {
        match capability {
            Capability::Input => self.input,
            Capability::ClipboardIn => self.clipboard_in,
            Capability::ClipboardOut => self.clipboard_out,
            Capability::FolderRead => self.folder_read,
            Capability::FolderModify => self.folder_modify,
        }
    }

    fn slot(&mut self, capability: Capability) -> &mut bool {
        match capability {
            Capability::Input => &mut self.input,
            Capability::ClipboardIn => &mut self.clipboard_in,
            Capability::ClipboardOut => &mut self.clipboard_out,
            Capability::FolderRead => &mut self.folder_read,
            Capability::FolderModify => &mut self.folder_modify,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        if text == "none" {
            return Some(Self::none());
        }
        let mut capabilities = Self::none();
        for word in text.split(',') {
            let capability = Capability::ALL.into_iter().find(|c| c.name() == word)?;
            if capabilities.listed(capability) {
                return None; // listed twice
            }
            capabilities = capabilities.with(capability);
        }
        Some(capabilities)
    }
}

impl Display for Capabilities {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = Capability::ALL
            .into_iter()
            .filter(|c| self.listed(*c))
            .map(Capability::name)
            .collect();
        if names.is_empty() {
            f.write_str("none")
        } else {
            f.write_str(&names.join(","))
        }
    }
}

/// A device this machine has paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub name: String,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustStore {
    devices: BTreeMap<PublicKey, PairedDevice>,
}

impl TrustStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pair with a device, or rename it and replace its capabilities if already paired.
    pub fn pair(
        &mut self,
        key: PublicKey,
        name: &str,
        capabilities: Capabilities,
    ) -> Result<(), StoreError> {
        check_name(name).map_err(StoreError::BadName)?;
        self.devices.insert(
            key,
            PairedDevice {
                name: name.to_owned(),
                capabilities,
            },
        );
        Ok(())
    }

    /// Forget a device. Returns whether it was paired.
    pub fn unpair(&mut self, key: &PublicKey) -> bool {
        self.devices.remove(key).is_some()
    }

    /// Change what a paired device may do. Returns false if it isn't paired.
    pub fn set_capabilities(&mut self, key: &PublicKey, capabilities: Capabilities) -> bool {
        match self.devices.get_mut(key) {
            Some(device) => {
                device.capabilities = capabilities;
                true
            }
            None => false,
        }
    }

    pub fn device(&self, key: &PublicKey) -> Option<&PairedDevice> {
        self.devices.get(key)
    }

    pub fn is_paired(&self, key: &PublicKey) -> bool {
        self.devices.contains_key(key)
    }

    /// Whether `key` is paired and has `capability`. False for any unknown key.
    pub fn allows(&self, key: &PublicKey, capability: Capability) -> bool {
        self.device(key)
            .is_some_and(|device| device.capabilities.allows(capability))
    }

    pub fn devices(&self) -> impl Iterator<Item = (&PublicKey, &PairedDevice)> {
        self.devices.iter()
    }

    pub fn to_text(&self) -> String {
        let mut text = String::from(
            "# gremLAN paired devices. One per line: key, capabilities, name.\n\
             # Capabilities: none, or any of input,clipboard-in,clipboard-out,folder-read,folder-modify, by commas.\n",
        );
        for (key, device) in &self.devices {
            let hex = to_hex(key.as_bytes());
            text.push_str(&format!("{hex} {} {}\n", device.capabilities, device.name));
        }
        text
    }

    /// Read a store written by `to_text` (or by hand). Fails on the first bad line.
    pub fn from_text(text: &str) -> Result<Self, StoreError> {
        let mut store = Self::new();
        for (index, line) in text.lines().enumerate() {
            let line_number = index + 1;
            let bad = |reason: &str| StoreError::BadLine {
                line: line_number,
                reason: reason.to_owned(),
            };
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let mut fields = line.splitn(3, ' ');
            let (Some(key), Some(capabilities), Some(name)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err(bad("expected: key capabilities name"));
            };
            let key = parse_key(key).ok_or_else(|| bad("key must be 64 hex digits"))?;
            let capabilities =
                Capabilities::parse(capabilities).ok_or_else(|| bad("unknown capability list"))?;
            check_name(name).map_err(|reason| bad(&reason))?;
            if store.is_paired(&key) {
                return Err(bad("device listed twice"));
            }
            store.pair(key, name, capabilities)?;
        }
        Ok(store)
    }
}

fn parse_key(hex: &str) -> Option<PublicKey> {
    PublicKey::from_bytes(&parse_hex_key(hex)?)
}

/// Invisible characters that change how text is laid out: line and paragraph separators,
/// direction marks and overrides (which can make a name display as different text), and
/// zero-width spaces. Zero-width joiner and non-joiner (U+200C, U+200D) are allowed: Bangla
/// spelling uses them.
const LAYOUT_CHARS: [std::ops::RangeInclusive<char>; 7] = [
    '\u{061C}'..='\u{061C}',
    '\u{200B}'..='\u{200B}',
    '\u{200E}'..='\u{200F}',
    '\u{2028}'..='\u{202E}',
    '\u{2060}'..='\u{2064}',
    '\u{2066}'..='\u{2069}',
    '\u{FEFF}'..='\u{FEFF}',
];

/// Names are shown on screen ("controlled by <name>"), so no control or layout characters (which
/// could fake a second line, hide text or reverse it), not blank, and not too long.
fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("name is empty".into());
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(format!("name is longer than {MAX_NAME_LEN} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("name contains a control character".into());
    }
    if name
        .chars()
        .any(|c| LAYOUT_CHARS.iter().any(|range| range.contains(&c)))
    {
        return Err("name contains an invisible layout character".into());
    }
    Ok(())
}
