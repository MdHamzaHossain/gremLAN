//! This machine's settings (D-32, D-34, D-36): how its own screen edges cross, the switch
//! hotkey, the kill switch, and the clipboard.
//!
//! A text file `settings` in the config folder, one `name = value` per line, `#` for comments:
//!
//! ```text
//! edge = auto                          # cross on touch
//! edge = leftctrl                      # cross only while left Ctrl is held
//! hotkey = leftctrl+leftalt+leftshift+g
//! killswitch = leftctrl+leftalt+leftshift+k
//! home = leftctrl+leftalt+leftshift+h      # back to this machine in one press
//! clipboard = manual                   # or auto: share on crossing
//! clipboard-shortcut = leftctrl+leftalt+leftshift+c
//! clipboard-ignore = keepass.exe, keepassxc.exe
//! extend-window = 30                   # seconds to extend a grant that ran out; 0 = off
//! notifications = on                   # or off: terminal lines only
//! receive-timeout = 30                 # minutes with nobody connected; 0 = never stop
//! layout = laptop-a@192.0.2.11 right; laptop-b@192.0.2.12 right of laptop-a +100
//! ```
//!
//! Keys are physical keys, named as in Linux's input codes (`leftctrl`, `a`, `f5`), or `key<n>`
//! for any code without a name. `ctrl`, `shift`, `alt` and `win` mean the left one. Anything the
//! file doesn't say keeps its default; anything it says wrong is an error, never a guess.
//!
//! Not secret, so not written owner-only like the key, but it lives in the same private folder.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gremlan_proto::{Edge, KEY_CODES, MAX_EDGE_KEYS};

/// Left Ctrl + left Alt + left Shift + G (G for gremLAN). Four keys, so it's hard to press by
/// accident and unlikely to clash with an app shortcut (D-14).
pub const DEFAULT_HOTKEY: [u16; 4] = [29, 56, 42, 34];

/// Left Ctrl + left Alt + left Shift + K (K for kill): ends control and closes the connection
/// (D-34). Same hand shape as the hotkey, one key over.
pub const DEFAULT_KILL_SWITCH: [u16; 4] = [29, 56, 42, 37];

/// Left Ctrl + left Alt + left Shift + H (H for home): input back to the PC in one press, from
/// any laptop, while the hotkey cycles through them (D-79).
pub const DEFAULT_HOME: [u16; 4] = [29, 56, 42, 35];

/// Left Ctrl + left Alt + left Shift + C: shares the clipboard of the machine the pointer is on
/// (D-36).
pub const DEFAULT_CLIPBOARD_SHORTCUT: [u16; 4] = [29, 56, 42, 46];

/// Password managers whose copies never leave, even unmarked (D-36). A suggestion: the file can
/// change it.
pub const DEFAULT_CLIPBOARD_IGNORE: [&str; 4] = [
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
];

/// How long, after a grant runs out, this machine's user may extend it (D-58, the maintainer's default).
pub const DEFAULT_EXTEND_WINDOW: Duration = Duration::from_secs(30);

/// Longest extend window: the PC waits, connected, all that time.
pub const MAX_EXTEND_WINDOW: Duration = Duration::from_secs(300);

/// How long `gremlan receive` waits with nobody connected before it stops (D-62).
pub const DEFAULT_RECEIVE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Longest receive timeout other than never: a week, in minutes.
pub const MAX_RECEIVE_TIMEOUT_MINUTES: u64 = 7 * 24 * 60;

/// Most apps in the ignore list, and the longest name.
const MAX_IGNORED_APPS: usize = 32;
const MAX_APP_NAME: usize = 260;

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
    /// keys that bring input back to this machine in one press (used by the controlling machine)
    pub home: Vec<u16>,
    /// share the clipboard on every crossing, not only when asked
    pub clipboard_auto: bool,
    /// keys that share the clipboard of the machine the pointer is on
    pub clipboard_shortcut: Vec<u16>,
    /// program file names whose copies never leave this machine
    pub clipboard_ignore: Vec<String>,
    /// the one folder this machine shares (D-44); `None` shares nothing
    pub share: Option<PathBuf>,
    /// after a grant to control this machine runs out, how long its user may extend it (D-58);
    /// zero never asks
    pub extend_window: Duration,
    /// desktop notifications ("Controlled by", warnings); the terminal says it either way
    pub notifications: bool,
    /// answer when another machine looks for this one on the network, while pairing or receiving
    pub discoverable: bool,
    /// Linux: take input although this desktop can't say whether it is locked (`lock.rs`)
    pub unknown_lock_allowed: bool,
    /// the window's colours: `system` follows the desktop, or `light` / `dark`. The terminal
    /// ignores it.
    pub theme: String,
    /// how long `receive` waits with nobody connected before it stops (D-62); zero never stops
    pub receive_timeout: Duration,
    /// where each laptop's screen sits, for controlling several (D-78, D-80); empty: none saved
    pub layout: Vec<Placement>,
}

/// Most laptops in a saved layout; the same bound as `input_capture::layout::MAX_LAPTOPS`.
pub const MAX_PLACEMENTS: usize = 16;

/// Furthest a screen may be shifted along the edge it sits on, in pixels.
pub const MAX_SHIFT: i32 = 65_536;

/// One laptop in the saved layout (D-80): `laptop-a@192.0.2.11 right of pc +200`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// this layout's own label for the laptop, used by `of` and by commands that name it
    pub name: String,
    /// where to connect: a host name or IP address, with `:port` if not the default
    pub address: String,
    /// the side of `of` it sits on (`Top` is `above`, `Bottom` is `below`)
    pub side: Edge,
    /// an earlier placement's name; `None` is this machine (`pc`)
    pub of: Option<String>,
    /// pixels along that edge from lined up at the top (left, right) or left (above, below)
    pub shift: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            edge: Vec::new(),
            hotkey: DEFAULT_HOTKEY.to_vec(),
            kill_switch: DEFAULT_KILL_SWITCH.to_vec(),
            home: DEFAULT_HOME.to_vec(),
            clipboard_auto: false,
            clipboard_shortcut: DEFAULT_CLIPBOARD_SHORTCUT.to_vec(),
            clipboard_ignore: DEFAULT_CLIPBOARD_IGNORE.map(String::from).to_vec(),
            share: None,
            extend_window: DEFAULT_EXTEND_WINDOW,
            notifications: true,
            discoverable: true,
            unknown_lock_allowed: false,
            theme: "system".into(),
            receive_timeout: DEFAULT_RECEIVE_TIMEOUT,
            layout: Vec::new(),
        }
    }
}

impl Settings {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut settings = Settings::default();
        let mut seen = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let at = |message: String| format!("settings line {}: {message}", number + 1);
            // A folder may not hold `#` (`parse_share`), so a `#` on a share line would cut it
            // to a different folder: refused instead (review 2026-12-16, Puku files-4 F-03).
            if line.trim_start().starts_with("share") && line.contains('#') {
                return Err(at("a share line can't hold `#` (or a comment)".into()));
            }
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
                "home" => settings.home = parse_keys(value).map_err(at)?,
                "clipboard" => settings.clipboard_auto = parse_clipboard_mode(value).map_err(at)?,
                "clipboard-shortcut" => {
                    settings.clipboard_shortcut = parse_keys(value).map_err(at)?
                }
                "clipboard-ignore" => settings.clipboard_ignore = parse_apps(value).map_err(at)?,
                "share" => settings.share = parse_share(value).map_err(at)?,
                "receive-timeout" => {
                    settings.receive_timeout = parse_receive_timeout(value).map_err(at)?
                }
                "extend-window" => {
                    settings.extend_window = parse_extend_window(value).map_err(at)?
                }
                "notifications" => settings.notifications = parse_on_off(value).map_err(at)?,
                "discoverable" => settings.discoverable = parse_on_off(value).map_err(at)?,
                "unknown-lock" => {
                    settings.unknown_lock_allowed = parse_unknown_lock(value).map_err(at)?
                }
                "theme" => settings.theme = parse_theme(value).map_err(at)?,
                "layout" => settings.layout = parse_layout(value).map_err(at)?,
                other => return Err(at(format!("unknown setting `{other}`"))),
            }
        }
        settings.check_shortcuts()?;
        Ok(settings)
    }

    /// No shortcut may sit inside another (see `check_shortcuts`).
    pub fn check_shortcuts(&self) -> Result<(), String> {
        check_shortcuts(&[
            ("hotkey", &self.hotkey),
            ("kill switch", &self.kill_switch),
            ("home key", &self.home),
            ("clipboard shortcut", &self.clipboard_shortcut),
        ])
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
             killswitch = {}\n\
             \n\
             # Brings input back to this machine in one press, when it controls others.\n\
             home = {}\n\
             \n\
             # manual: share the clipboard with the shortcut or `send`; auto: also on every crossing.\n\
             clipboard = {}\n\
             # Shares the clipboard of the machine the pointer is on, when this machine controls.\n\
             clipboard-shortcut = {}\n\
             # Programs (file names, comma-separated) whose copies never leave this machine.\n\
             clipboard-ignore = {}\n\
             \n\
             # The one folder paired devices may use, by the access each was given; none shares\n\
             # nothing.\n\
             share = {}\n\
             \n\
             # Seconds this machine's user has to extend control by another machine after it\n\
             # runs out (input comes back here at once); 0 never asks.\n\
             extend-window = {}\n\
             \n\
             # Desktop notifications when this machine is controlled; off leaves the terminal\n\
             # lines only.\n\
             notifications = {}\n\
             \n\
             # Answer when another machine looks for this one on the local network, while pairing\n\
             # or receiving. The answer holds this machine's name.\n\
             discoverable = {}\n\
             \n\
             # Linux desktops that can't say whether the screen is locked: refuse input there, or\n\
             # allow it and accept that a locked screen may be missed.\n\
             unknown-lock = {}\n\
             \n\
             # Minutes gremlan receive waits with nobody connected before it stops; 0 never stops.\n\
             receive-timeout = {}\n\
             \n\
             # The window's colours: system, light or dark. The terminal ignores this.\n\
             theme = {}\n\
             \n\
             # Where each laptop's screen sits, for `gremlan control` with several: entries\n\
             # name@address right|left|above|below [of <earlier name>] [+/-pixels], split by ;\n\
             layout = {}\n",
            edge_text(&self.edge),
            key_names(&self.hotkey),
            key_names(&self.kill_switch),
            key_names(&self.home),
            if self.clipboard_auto { "auto" } else { "manual" },
            key_names(&self.clipboard_shortcut),
            self.clipboard_ignore.join(", "),
            share_text(&self.share),
            self.extend_window.as_secs(),
            if self.notifications { "on" } else { "off" },
            if self.discoverable { "on" } else { "off" },
            unknown_lock_text(self.unknown_lock_allowed),
            self.receive_timeout.as_secs() / 60,
            self.theme,
            layout_text(&self.layout)
        )
    }
}

/// What `change` says for words it doesn't know.
pub const UNKNOWN_CHANGE: &str = "unknown settings command";

/// Change one setting by name, as `gremlan settings <name> <value...>` does, and save it. The
/// terminal and the window both call this, so they can't disagree about what a value means.
/// `args` empty changes nothing (`Ok(None)`). Otherwise `Ok(Some(note))`: what to tell the user.
/// Key settings with no value, or `record`, call `record` to read the keys (Windows only).
pub fn change(
    dir: &Path,
    current: &mut Settings,
    args: &[String],
    record: &mut dyn FnMut() -> Result<Vec<u16>, String>,
) -> Result<Option<&'static str>, String> {
    const SAVED: &str = "Saved.";
    const AT_START: &str = "Saved. It takes effect when gremlan receive next starts.";
    let note = match args {
        [] => return Ok(None),
        [name, mode] if name == "clipboard" => {
            current.clipboard_auto = parse_clipboard_mode(mode)?;
            SAVED
        }
        [name, folder @ ..] if name == "share" && !folder.is_empty() => {
            // Unquoted spaces arrive as separate words.
            let share = parse_share(&folder.join(" "))?;
            if let Some(path) = &share {
                gremlan_files::SharedFolder::open(path, dir)?;
            }
            current.share = share;
            "Saved. It takes effect when gremlan receive or control next starts."
        }
        [name, value] if name == "theme" => {
            current.theme = parse_theme(value)?;
            SAVED
        }
        [name, value] if name == "unknown-lock" => {
            current.unknown_lock_allowed = parse_unknown_lock(value)?;
            "Saved. It takes effect when gremlan receive or control next starts."
        }
        [name, value] if name == "discoverable" => {
            current.discoverable = parse_on_off(value)?;
            "Saved. It takes effect when gremlan receive or pair --listen next starts."
        }
        [name, value] if name == "notifications" => {
            current.notifications = parse_on_off(value)?;
            AT_START
        }
        [name, minutes] if name == "receive-timeout" => {
            current.receive_timeout = parse_receive_timeout(minutes)?;
            AT_START
        }
        [name, seconds] if name == "extend-window" => {
            current.extend_window = parse_extend_window(seconds)?;
            AT_START
        }
        [name, entries @ ..] if name == "layout" && !entries.is_empty() => {
            current.layout = parse_layout(&entries.join(" "))?;
            SAVED
        }
        [name, apps @ ..] if name == "clipboard-ignore" => {
            current.clipboard_ignore = parse_apps(&apps.join(" "))?;
            SAVED
        }
        [name, rest @ ..]
            if rest.len() <= 1
                && matches!(
                    name.as_str(),
                    "edge" | "hotkey" | "killswitch" | "home" | "clipboard-shortcut"
                ) =>
        {
            let keys = match rest.first().map(String::as_str) {
                None | Some("record") => record()?,
                Some(text) if name == "edge" => parse_edge(text)?,
                Some(text) => parse_keys(text)?,
            };
            let mut changed = current.clone();
            match name.as_str() {
                "edge" => changed.edge = keys,
                "hotkey" => changed.hotkey = keys,
                "killswitch" => changed.kill_switch = keys,
                "home" => changed.home = keys,
                _ => changed.clipboard_shortcut = keys,
            }
            changed.check_shortcuts()?;
            *current = changed;
            SAVED
        }
        _ => return Err(UNKNOWN_CHANGE.into()),
    };
    save(dir, current)?;
    Ok(Some(note))
}

/// `none`, or the shared folder's path.
pub fn unknown_lock_text(allowed: bool) -> &'static str {
    if allowed {
        "allow"
    } else {
        "refuse"
    }
}

fn parse_unknown_lock(text: &str) -> Result<bool, String> {
    match text.trim().to_lowercase().as_str() {
        "allow" => Ok(true),
        "refuse" => Ok(false),
        other => Err(format!("must be refuse or allow, not `{other}`")),
    }
}

pub fn share_text(share: &Option<PathBuf>) -> String {
    share
        .as_ref()
        .map_or_else(|| "none".to_owned(), |path| path.display().to_string())
}

/// The `share` setting: `none`, or a full path to a folder. A path this file can't hold (`#`
/// starts a comment, a line break ends the line, spaces at either end are trimmed) is refused,
/// never read back as a different folder. Whether the folder exists is checked when sharing
/// starts.
pub fn parse_share(text: &str) -> Result<Option<PathBuf>, String> {
    if text == "none" {
        return Ok(None);
    }
    if text.contains('#') || text.chars().any(char::is_control) || text.trim() != text {
        return Err(format!(
            "{text:?} has a character a settings file can't hold; rename the folder"
        ));
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err(format!("give the shared folder's full path, not `{text}`"));
    }
    Ok(Some(path))
}

/// The `layout` setting (D-80): `none`, or placements split by `;`, each
/// `name@address side [of name] [shift]`. Every `of` names an earlier entry (so there is no
/// loop), names are unique, and sizes come from each laptop when it connects.
pub fn parse_layout(text: &str) -> Result<Vec<Placement>, String> {
    if text.trim() == "none" {
        return Ok(Vec::new());
    }
    let mut placements: Vec<Placement> = Vec::new();
    for entry in text.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        if placements.len() == MAX_PLACEMENTS {
            return Err(format!("at most {MAX_PLACEMENTS} laptops in a layout"));
        }
        let placement = parse_placement(entry)?;
        if placements.iter().any(|p| p.name == placement.name) {
            return Err(format!("`{}` is in the layout twice", placement.name));
        }
        if let Some(of) = &placement.of {
            if !placements.iter().any(|p| &p.name == of) {
                return Err(format!(
                    "`{entry}`: `{of}` must be an earlier entry in the layout (or `pc`)"
                ));
            }
        }
        placements.push(placement);
    }
    Ok(placements)
}

fn parse_placement(entry: &str) -> Result<Placement, String> {
    let usage =
        || format!("`{entry}`: give `name@address right|left|above|below [of <name>] [+/-pixels]`");
    let mut words = entry.split_whitespace();
    let (name, address) = words
        .next()
        .and_then(|w| w.split_once('@'))
        .ok_or_else(usage)?;
    check_layout_name(name)?;
    let address_ok = (1..=253).contains(&address.len())
        && address
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c));
    if !address_ok {
        return Err(format!(
            "`{entry}`: `{address}` is not a host name or address"
        ));
    }
    let side = match words.next() {
        Some("right") => Edge::Right,
        Some("left") => Edge::Left,
        Some("above") => Edge::Top,
        Some("below") => Edge::Bottom,
        _ => return Err(usage()),
    };
    let mut rest: Vec<&str> = words.collect();
    let mut of = None;
    if rest.first() == Some(&"of") {
        let target = rest.get(1).ok_or_else(usage)?;
        if *target != "pc" {
            check_layout_name(target)?;
            if *target == name {
                return Err(format!("`{entry}`: a screen can't sit beside itself"));
            }
            of = Some((*target).to_owned());
        }
        rest.drain(..2);
    }
    let shift = match rest.as_slice() {
        [] => 0,
        [n] if n.starts_with(['+', '-']) => n
            .parse::<i32>()
            .ok()
            .filter(|n| n.abs() <= MAX_SHIFT)
            .ok_or_else(|| format!("`{entry}`: the shift is whole pixels up to {MAX_SHIFT}"))?,
        _ => return Err(usage()),
    };
    Ok(Placement {
        name: name.to_owned(),
        address: address.to_owned(),
        side,
        of,
        shift,
    })
}

/// A layout name: 1 to 32 letters, digits, `-`, `_` or `.`; `pc` means this machine and `all`
/// every laptop.
fn check_layout_name(name: &str) -> Result<(), String> {
    let ok = (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if !ok {
        return Err(format!(
            "`{name}`: a layout name is 1 to 32 letters, digits, `-`, `_` or `.`"
        ));
    }
    if name.eq_ignore_ascii_case("pc") {
        return Err("`pc` means this machine; give the laptop another name".into());
    }
    if name.eq_ignore_ascii_case("all") {
        return Err("`all` means every laptop (D-82); give the laptop another name".into());
    }
    Ok(())
}

/// The `layout` setting as the file holds it.
pub fn layout_text(layout: &[Placement]) -> String {
    if layout.is_empty() {
        return "none".into();
    }
    let entries: Vec<String> = layout
        .iter()
        .map(|p| {
            let side = match p.side {
                Edge::Right => "right",
                Edge::Left => "left",
                Edge::Top => "above",
                Edge::Bottom => "below",
            };
            let mut text = format!("{}@{} {side}", p.name, p.address);
            if let Some(of) = &p.of {
                text += &format!(" of {of}");
            }
            if p.shift != 0 {
                text += &format!(" {:+}", p.shift);
            }
            text
        })
        .collect();
    entries.join("; ")
}

/// The `theme` setting: `system`, `light` or `dark`.
pub fn parse_theme(text: &str) -> Result<String, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        theme @ ("system" | "light" | "dark") => Ok(theme.to_owned()),
        other => Err(format!("give `system`, `light` or `dark`, not `{other}`")),
    }
}

/// `on` (true) or `off` (false).
pub fn parse_on_off(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" => Ok(true),
        "off" => Ok(false),
        other => Err(format!("give `on` or `off`, not `{other}`")),
    }
}

/// The `extend-window` setting: whole seconds, 0 (or `off`) to `MAX_EXTEND_WINDOW`.
pub fn parse_extend_window(text: &str) -> Result<Duration, String> {
    let text = text.trim();
    let seconds = if text.eq_ignore_ascii_case("off") {
        0
    } else {
        text.parse::<u64>()
            .map_err(|_| format!("extend-window is a number of seconds (or off), not `{text}`"))?
    };
    let window = Duration::from_secs(seconds);
    if window > MAX_EXTEND_WINDOW {
        return Err(format!(
            "extend-window is at most {} seconds",
            MAX_EXTEND_WINDOW.as_secs()
        ));
    }
    Ok(window)
}

/// The `receive-timeout` setting: whole minutes, 0 (or `never`) to
/// `MAX_RECEIVE_TIMEOUT_MINUTES`; zero never stops.
pub fn parse_receive_timeout(text: &str) -> Result<Duration, String> {
    let text = text.trim();
    let minutes = if text.eq_ignore_ascii_case("never") {
        0
    } else {
        text.parse::<u64>().map_err(|_| {
            format!("receive-timeout is a number of minutes (0 or never: no limit), not `{text}`")
        })?
    };
    if minutes > MAX_RECEIVE_TIMEOUT_MINUTES {
        return Err(format!(
            "receive-timeout is at most {MAX_RECEIVE_TIMEOUT_MINUTES} minutes (a week); 0 never stops"
        ));
    }
    Ok(Duration::from_secs(minutes * 60))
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

/// No two shortcuts may overlap: if one's keys were all inside the other's, pressing the bigger
/// one would fire the smaller one on the way.
pub fn check_shortcuts(shortcuts: &[(&str, &[u16])]) -> Result<(), String> {
    let inside = |a: &[u16], b: &[u16]| a.iter().all(|key| b.contains(key));
    for (i, (name_a, a)) in shortcuts.iter().enumerate() {
        for (name_b, b) in &shortcuts[i + 1..] {
            if inside(a, b) || inside(b, a) {
                return Err(format!(
                    "the {name_a} ({}) and the {name_b} ({}) must differ by at least one key each",
                    key_names(a),
                    key_names(b)
                ));
            }
        }
    }
    Ok(())
}

/// `manual` (false) or `auto` (true).
pub fn parse_clipboard_mode(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "manual" => Ok(false),
        "auto" => Ok(true),
        other => Err(format!("clipboard is `manual` or `auto`, not `{other}`")),
    }
}

/// Program file names, comma-separated, e.g. `keepass.exe, keepassxc`. Empty means none.
pub fn parse_apps(text: &str) -> Result<Vec<String>, String> {
    let apps: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
        .collect();
    if apps.len() > MAX_IGNORED_APPS {
        return Err(format!("at most {MAX_IGNORED_APPS} programs"));
    }
    for app in &apps {
        if app.len() > MAX_APP_NAME || app.contains(['/', '\\']) {
            return Err(format!(
                "`{app}` should be a program's file name, without a folder"
            ));
        }
        // `#` starts a comment and a control character can end the line: either would change
        // what the file says when it is read back (review 2026-12-16, Puku F5).
        if app.contains('#') || app.chars().any(char::is_control) {
            return Err(format!(
                "{app:?} has a character a settings file can't hold"
            ));
        }
    }
    Ok(apps)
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

/// The keys as a desktop shortcut trigger for the global shortcuts portal, such as
/// `CTRL+ALT+SHIFT+k` (the XDG shortcuts format: modifiers, then one key by its keysym name).
/// `None` if the keys aren't modifiers plus exactly one key this knows the keysym of; the
/// desktop then lets the user choose (D-73).
pub fn portal_trigger(keys: &[u16]) -> Option<String> {
    const MODIFIERS: [(&str, [u16; 2]); 4] = [
        ("CTRL", [29, 97]),
        ("ALT", [56, 100]),
        ("SHIFT", [42, 54]),
        ("LOGO", [125, 126]),
    ];
    let is_modifier = |key: &u16| MODIFIERS.iter().any(|(_, codes)| codes.contains(key));
    let mut others = keys.iter().filter(|key| !is_modifier(key));
    let (Some(&key), None) = (others.next(), others.next()) else {
        return None;
    };
    let name = key_name(key);
    let keysym = match name.as_str() {
        one if one.len() == 1 && one.chars().all(|c| c.is_ascii_alphanumeric()) => one.to_owned(),
        function if function.starts_with('f') && function[1..].parse::<u8>().is_ok() => {
            function.to_ascii_uppercase()
        }
        "space" => "space".to_owned(),
        "enter" => "Return".to_owned(),
        "esc" => "Escape".to_owned(),
        "tab" => "Tab".to_owned(),
        "backspace" => "BackSpace".to_owned(),
        "delete" => "Delete".to_owned(),
        _ => return None,
    };
    let mut parts: Vec<String> = MODIFIERS
        .iter()
        .filter(|(_, codes)| keys.iter().any(|key| codes.contains(key)))
        .map(|(name, _)| (*name).to_owned())
        .collect();
    parts.push(keysym);
    Some(parts.join("+"))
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
