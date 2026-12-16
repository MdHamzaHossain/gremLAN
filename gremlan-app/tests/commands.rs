//! The window's commands against a throwaway config folder.

use gremlan_app::{devices_list, settings_get, settings_set};

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gremlan-app-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_fresh_folder_shows_the_defaults_and_a_change_reads_back() {
    let dir = folder("get");
    let before = settings_get(&dir).unwrap();
    assert_eq!(before["hotkey"], "leftctrl+leftalt+leftshift+g");
    assert_eq!(before["clipboard"], "manual");
    assert_eq!(before["layout"], "none");
    assert_eq!(before["theme"], "system");

    assert!(settings_set(&dir, "clipboard", "auto")
        .unwrap()
        .contains("Saved"));
    assert!(settings_set(&dir, "notifications", "off").is_ok());
    assert!(settings_set(&dir, "theme", "dark").is_ok());
    assert!(settings_set(&dir, "layout", "laptop-a@192.0.2.11 right").is_ok());
    let after = settings_get(&dir).unwrap();
    assert_eq!(after["clipboard"], "auto");
    assert_eq!(after["notifications"], "off");
    assert_eq!(after["theme"], "dark");
    assert_eq!(after["layout"], "laptop-a@192.0.2.11 right");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Deny: the same refusals as the terminal, and nothing is saved.
#[test]
fn a_bad_change_is_refused_and_nothing_is_saved() {
    let dir = folder("deny");
    let before = settings_get(&dir).unwrap();
    for (name, value) in [
        ("clipboard", "sometimes"),
        ("extend-window", "99999"),
        ("hotkey", "leftctrl+leftalt+leftshift+k"), // clashes with the kill switch
        ("hotkey", ""),                             // would start recording
        ("home", "record"),                         // recording isn't in the window
        ("volume", "11"),
        ("theme", "blue"),
        ("layout", "all@192.0.2.1 right"),
    ] {
        assert!(settings_set(&dir, name, value).is_err(), "{name} = {value}");
    }
    assert_eq!(settings_get(&dir).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn devices_show_this_device_and_none_paired_at_first() {
    let dir = folder("devices");
    let devices = devices_list(&dir).unwrap();
    assert!(devices.paired.is_empty());
    assert_eq!(devices.this_device.split(' ').count(), 16, "a fingerprint");
    std::fs::remove_dir_all(&dir).unwrap();
}
