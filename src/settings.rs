//! This machine's settings (D-32, D-34): how its own screen edges cross, the switch hotkey and
//! the kill switch.
//!
//! A text file `settings` in the config folder, one `name = value` per line, `#` for comments:
//!
//! ```text
//! edge = auto                          # cross on touch
//! edge = leftctrl                      # cross only while left Ctrl is held
//! hotkey = leftctrl+leftalt+leftshift+g
//! killswitch = leftctrl+leftalt+leftshift+k
//! ```
//!
//! Keys are physical keys, named as in Linux's input codes (`leftctrl`, `a`, `f5`), or `key<n>`
//! for any code without a name. `ctrl`, `shift`, `alt` and `win` mean the left one. Anything the
//! file doesn't say keeps its default; anything it says wrong is an error, never a guess.
//!
//! Not secret, so not written owner-only like the key, but it lives in the same private folder.

use std::io::Read;
use std::path::{Path, PathBuf};

use gremlan_proto::{KEY_CODES, MAX_EDGE_KEYS};

/// Left Ctrl + left Alt + left Shift + G (G for gremLAN). Four keys, so it's hard to press by
/// accident and unlikely to clash with an app shortcut (D-14).
pub const DEFAULT_HOTKEY: [u16; 4] = [29, 56, 42, 34];

/// Left Ctrl + left Alt + left Shift + K (K for kill): ends control and closes the connection
/// (D-34). Same hand shape as the hotkey, one key over.
pub const DEFAULT_KILL_SWITCH: [u16; 4] = [29, 56, 42, 37];

/// Largest settings file read. A real one is a few hundred bytes.
const MAX_SETTINGS_FILE: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// keys to hold while crossing out of this machine's screen; empty crosses on touch
    pub edge: Vec<u16>,
    /// keys that switch machines from anywhere (used by the controlling machine)
    pub hotkey: Vec<u16>,
    /// keys that end control and close the connection (used by the controlling machine)
    pub kill_switch: Vec<u16>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            edge: Vec::new(),
            hotkey: DEFAULT_HOTKEY.to_vec(),
            kill_switch: DEFAULT_KILL_SWITCH.to_vec(),
        }
    }
}

impl Settings {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut settings = Settings::default();
        let mut seen = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let at = |message: String| format!("settings line {}: {message}", number + 1);
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let (name, value) = line
                .split_once('=')
                .map(|(name, value)| (name.trim(), value.trim()))
                .ok_or_else(|| at("expected `name = value`".into()))?;
            if seen.contains(&name) {
                return Err(at(format!("`{name}` is set twice")));
            }
            seen.push(name);
            match name {
                "edge" => settings.edge = parse_edge(value).map_err(at)?,
                "hotkey" => settings.hotkey = parse_keys(value).map_err(at)?,
                "killswitch" => settings.kill_switch = parse_keys(value).map_err(at)?,
                other => return Err(at(format!("unknown setting `{other}`"))),
            }
        }
        check_shortcuts(&settings.hotkey, &settings.kill_switch)?;
        Ok(settings)
    }

    pub fn to_text(&self) -> String {
        format!(
            "# gremLAN settings. Change them with `gremlan settings`, or edit this file.\n\
             # Keys are physical keys joined by +, e.g. leftctrl+leftshift.\n\
             \n\
             # Crossing out of this machine's screen: auto crosses on touch; keys cross only\n\
             # while all of them are held.\n\
             edge = {}\n\
             \n\
             # Switches machines from anywhere, when this machine controls another.\n\
             hotkey = {}\n\
             \n\
             # Ends control at once and closes the connection, when this machine controls another.\n\
             killswitch = {}\n",
            edge_text(&self.edge),
            key_names(&self.hotkey),
            key_names(&self.kill_switch)
        )
    }
}

pub fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings")
}

/// This machine's settings; the defaults if there is no file yet.
pub fn load(dir: &Path) -> Result<Settings, String> {
    let path = settings_path(dir);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Settings::default())
        }
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let mut text = String::new();
    file.take(MAX_SETTINGS_FILE + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if text.len() as u64 > MAX_SETTINGS_FILE {
        return Err(format!("{} is too large", path.display()));
    }
    Settings::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write the settings: to a new file first, then over the old one, so a crash never leaves
/// half a file.
pub fn save(dir: &Path, settings: &Settings) -> Result<(), String> {
    let path = settings_path(dir);
    let temporary = dir.join("settings.tmp");
    std::fs::write(&temporary, settings.to_text())
        .and_then(|()| std::fs::rename(&temporary, &path))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// `auto` or a key combination.
pub fn parse_edge(text: &str) -> Result<Vec<u16>, String> {
    if text.trim().eq_ignore_ascii_case("auto") {
        return Ok(Vec::new());
    }
    parse_keys(text)
}

/// Keys joined by `+`: 1 to `MAX_EDGE_KEYS`, each once.
pub fn parse_keys(text: &str) -> Result<Vec<u16>, String> {
    let keys = text
        .split('+')
        .map(|name| key_code(name.trim()).ok_or_else(|| format!("unknown key `{}`", name.trim())))
        .collect::<Result<Vec<_>, _>>()?;
    check_keys(&keys)?;
    Ok(keys)
}

/// 1 to `MAX_EDGE_KEYS` key codes, each a key (not a mouse button), none twice.
pub fn check_keys(keys: &[u16]) -> Result<(), String> {
    if keys.is_empty() || keys.len() > MAX_EDGE_KEYS {
        return Err(format!("give 1 to {MAX_EDGE_KEYS} keys"));
    }
    for (i, key) in keys.iter().enumerate() {
        if !KEY_CODES.contains(key) {
            return Err(format!("`{key}` is not a keyboard key"));
        }
        if keys[..i].contains(key) {
            return Err(format!("`{}` is given twice", key_name(*key)));
        }
    }
    Ok(())
}

/// The hotkey and the kill switch must not overlap: if one's keys were all inside the other's,
/// pressing the bigger one would fire the smaller one on the way.
pub fn check_shortcuts(hotkey: &[u16], kill_switch: &[u16]) -> Result<(), String> {
    let inside = |a: &[u16], b: &[u16]| a.iter().all(|key| b.contains(key));
    if inside(hotkey, kill_switch) || inside(kill_switch, hotkey) {
        return Err(format!(
            "the hotkey ({}) and the kill switch ({}) must differ by at least one key each",
            key_names(hotkey),
            key_names(kill_switch)
        ));
    }
    Ok(())
}

pub fn edge_text(keys: &[u16]) -> String {
    if keys.is_empty() {
        "auto".into()
    } else {
        key_names(keys)
    }
}

pub fn key_names(keys: &[u16]) -> String {
    keys.iter()
        .map(|&key| key_name(key))
        .collect::<Vec<_>>()
        .join("+")
}

pub fn key_name(key: u16) -> String {
    match NAMES.iter().find(|(_, code)| *code == key) {
        Some((name, _)) => (*name).into(),
        None => format!("key{key}"),
    }
}

fn key_code(name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    if let Some(code) = ALIASES
        .iter()
        .chain(NAMES)
        .find(|(n, _)| *n == name)
        .map(|(_, code)| *code)
    {
        return Some(code);
    }
    let code: u16 = name.strip_prefix("key")?.parse().ok()?;
    KEY_CODES.contains(&code).then_some(code)
}

const ALIASES: &[(&str, u16)] = &[
    ("ctrl", 29),
    ("shift", 42),
    ("alt", 56),
    ("altgr", 100),
    ("win", 125),
    ("super", 125),
    ("meta", 125),
    ("escape", 1),
    ("return", 28),
    ("del", 111),
    ("pgup", 104),
    ("pgdn", 109),
    ("print", 99),
    ("printscreen", 99),
];

/// Linux input-event-codes.h names, lower case, without `KEY_`.
const NAMES: &[(&str, u16)] = &[
    ("esc", 1),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("minus", 12),
    ("equal", 13),
    ("backspace", 14),
    ("tab", 15),
    ("q", 16),
    ("w", 17),
    ("e", 18),
    ("r", 19),
    ("t", 20),
    ("y", 21),
    ("u", 22),
    ("i", 23),
    ("o", 24),
    ("p", 25),
    ("leftbrace", 26),
    ("rightbrace", 27),
    ("enter", 28),
    ("leftctrl", 29),
    ("a", 30),
    ("s", 31),
    ("d", 32),
    ("f", 33),
    ("g", 34),
    ("h", 35),
    ("j", 36),
    ("k", 37),
    ("l", 38),
    ("semicolon", 39),
    ("apostrophe", 40),
    ("grave", 41),
    ("leftshift", 42),
    ("backslash", 43),
    ("z", 44),
    ("x", 45),
    ("c", 46),
    ("v", 47),
    ("b", 48),
    ("n", 49),
    ("m", 50),
    ("comma", 51),
    ("dot", 52),
    ("slash", 53),
    ("rightshift", 54),
    ("kpasterisk", 55),
    ("leftalt", 56),
    ("space", 57),
    ("capslock", 58),
    ("f1", 59),
    ("f2", 60),
    ("f3", 61),
    ("f4", 62),
    ("f5", 63),
    ("f6", 64),
    ("f7", 65),
    ("f8", 66),
    ("f9", 67),
    ("f10", 68),
    ("numlock", 69),
    ("scrolllock", 70),
    ("kp7", 71),
    ("kp8", 72),
    ("kp9", 73),
    ("kpminus", 74),
    ("kp4", 75),
    ("kp5", 76),
    ("kp6", 77),
    ("kpplus", 78),
    ("kp1", 79),
    ("kp2", 80),
    ("kp3", 81),
    ("kp0", 82),
    ("kpdot", 83),
    ("102nd", 86),
    ("f11", 87),
    ("f12", 88),
    ("kpenter", 96),
    ("rightctrl", 97),
    ("kpslash", 98),
    ("sysrq", 99),
    ("rightalt", 100),
    ("home", 102),
    ("up", 103),
    ("pageup", 104),
    ("left", 105),
    ("right", 106),
    ("end", 107),
    ("down", 108),
    ("pagedown", 109),
    ("insert", 110),
    ("delete", 111),
    ("pause", 119),
    ("leftmeta", 125),
    ("rightmeta", 126),
    ("compose", 127),
];
