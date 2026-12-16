//! What the window can ask for. Each function is a thin call into the `gremlan` core, the same
//! one the terminal commands use (D-42, D-77): the window decides nothing and enforces nothing.
//! They take the config folder as an argument so tests need no window.

use std::path::Path;

use gremlan::{config, settings};
use serde::Serialize;
use serde_json::{json, Value};

/// Every setting as the text the settings file and the terminal use, by its name.
pub fn settings_get(dir: &Path) -> Result<Value, String> {
    let s = settings::load(dir)?;
    Ok(json!({
        "edge": settings::edge_text(&s.edge),
        "hotkey": settings::key_names(&s.hotkey),
        "killswitch": settings::key_names(&s.kill_switch),
        "home": settings::key_names(&s.home),
        "clipboard": if s.clipboard_auto { "auto" } else { "manual" },
        "clipboard-shortcut": settings::key_names(&s.clipboard_shortcut),
        "clipboard-ignore": s.clipboard_ignore.join(", "),
        "share": settings::share_text(&s.share),
        "notifications": if s.notifications { "on" } else { "off" },
        "theme": s.theme,
        "extend-window": s.extend_window.as_secs().to_string(),
        "receive-timeout": (s.receive_timeout.as_secs() / 60).to_string(),
        "layout": settings::layout_text(&s.layout),
    }))
}

/// Change one setting, as `gremlan settings <name> <value>` does. Returns what to tell the user.
/// Keys are typed (`leftctrl+leftalt+leftshift+g`): recording is not in the window yet, and a key
/// setting with no value would start it, so an empty value is refused here.
pub fn settings_set(dir: &Path, name: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() && name != "clipboard-ignore" {
        return Err("give a value".into());
    }
    let mut args = vec![name.to_owned()];
    if !value.is_empty() {
        args.extend(value.split(' ').map(String::from));
    }
    let mut current = settings::load(dir)?;
    let mut record = || Err::<Vec<u16>, _>("recording keys isn't in the window yet".to_owned());
    match settings::change(dir, &mut current, &args, &mut record) {
        Ok(Some(note)) => Ok(note.to_owned()),
        Ok(None) => Ok(String::new()),
        Err(error) if error == settings::UNKNOWN_CHANGE => Err(format!("no setting called {name}")),
        Err(error) => Err(error),
    }
}

#[derive(Serialize)]
pub struct Device {
    pub name: String,
    pub may: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
pub struct Devices {
    pub this_device: String,
    pub folder: String,
    pub paired: Vec<Device>,
}

/// This device's key and the paired devices, as `gremlan devices` shows them.
pub fn devices_list(dir: &Path) -> Result<Devices, String> {
    let key = config::load_or_create_key(dir)?;
    let store = config::load_store(dir)?;
    Ok(Devices {
        this_device: key.public().fingerprint(),
        folder: dir.display().to_string(),
        paired: store
            .devices()
            .map(|(key, device)| Device {
                name: device.name.clone(),
                may: device.capabilities.to_string(),
                fingerprint: key.fingerprint(),
            })
            .collect(),
    })
}
