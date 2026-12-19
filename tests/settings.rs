//! Tests for `src/settings.rs`: the settings file and key names.

use std::time::Duration;

use gremlan::settings::{self, Settings, DEFAULT_HOTKEY, DEFAULT_KILL_SWITCH};

#[test]
fn an_empty_file_gives_the_defaults() {
    let defaults = Settings::from_text("# nothing\n\n").unwrap();
    assert_eq!(defaults, Settings::default());
    assert!(defaults.edge.is_empty(), "auto by default");
    assert_eq!(defaults.hotkey, DEFAULT_HOTKEY);
    assert_eq!(defaults.kill_switch, DEFAULT_KILL_SWITCH);
    assert_eq!(
        settings::key_names(&defaults.kill_switch),
        "leftctrl+leftalt+leftshift+k"
    );
}

#[test]
fn settings_survive_saving_and_loading() {
    for settings in [
        Settings::default(),
        Settings {
            edge: vec![29],
            hotkey: vec![97, 34],
            ..Settings::default()
        },
        Settings {
            edge: vec![29, 42, 56, 125],
            hotkey: vec![200],
            ..Settings::default()
        },
    ] {
        assert_eq!(Settings::from_text(&settings.to_text()).unwrap(), settings);
    }
}

#[test]
fn the_written_file_reads_as_names() {
    let text = Settings {
        edge: vec![29, 42],
        hotkey: DEFAULT_HOTKEY.to_vec(),
        ..Settings::default()
    }
    .to_text();
    assert!(text.contains("edge = leftctrl+leftshift\n"), "{text}");
    assert!(
        text.contains("hotkey = leftctrl+leftalt+leftshift+g\n"),
        "{text}"
    );
    assert!(Settings::default().to_text().contains("edge = auto\n"));
}

#[test]
fn names_aliases_case_spaces_and_numbered_keys_are_understood() {
    let settings =
        Settings::from_text("edge =  Ctrl + SHIFT   # comment\r\nhotkey = win+altgr+key200+f12\n")
            .unwrap();
    assert_eq!(settings.edge, [29, 42]);
    assert_eq!(settings.hotkey, [125, 100, 200, 88]);
    assert_eq!(settings::parse_edge("AUTO").unwrap(), Vec::<u16>::new());
    assert_eq!(settings::key_names(&[200, 30]), "key200+a");
}

#[test]
fn anything_wrong_is_an_error_not_a_guess() {
    for text in [
        "edge = ctrll",             // unknown key
        "edge =",                   // empty
        "hotkey = auto",            // a hotkey must have keys
        "edge = a+b+c+d+e",         // more than four
        "edge = ctrl+leftctrl",     // the same key twice
        "edge = key0",              // not a key code
        "edge = key256",            // past the key range (mouse buttons, joysticks)
        "edge = key272",            // BTN_LEFT
        "edge = auto\nedge = ctrl", // set twice
        "edges = auto",             // unknown setting
        "edge auto",                // no `=`
        "hotkey = ctrl++g",         // empty name between +
    ] {
        assert!(Settings::from_text(text).is_err(), "{text:?} was accepted");
    }
}

#[test]
fn errors_name_the_line() {
    let error = Settings::from_text("# ok\nedge = nope\n").unwrap_err();
    assert!(error.contains("line 2"), "{error}");
    assert!(error.contains("nope"), "{error}");
}

#[test]
fn load_without_a_file_gives_defaults_and_save_then_load_round_trips() {
    let dir = std::env::temp_dir().join(format!("gremlan-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _ = std::fs::remove_file(settings::settings_path(&dir));
    assert_eq!(settings::load(&dir).unwrap(), Settings::default());
    let changed = Settings {
        edge: vec![29],
        hotkey: vec![125, 34],
        ..Settings::default()
    };
    settings::save(&dir, &changed).unwrap();
    assert_eq!(settings::load(&dir).unwrap(), changed);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_huge_settings_file_is_refused() {
    let dir = std::env::temp_dir().join(format!("gremlan-settings-big-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(settings::settings_path(&dir), "#".repeat(64 * 1024 + 1)).unwrap();
    assert!(settings::load(&dir).unwrap_err().contains("too large"));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---------------- kill switch (D-34)

#[test]
fn the_kill_switch_is_saved_and_read_like_the_hotkey() {
    let settings = Settings::from_text("killswitch = ctrl+alt+shift+esc").unwrap();
    assert_eq!(settings.kill_switch, [29, 56, 42, 1]);
    assert_eq!(Settings::from_text(&settings.to_text()).unwrap(), settings);
    assert!(settings
        .to_text()
        .contains("killswitch = leftctrl+leftalt+leftshift+esc\n"));
}

#[test]
fn a_kill_switch_overlapping_the_hotkey_is_refused() {
    for text in [
        // the same keys
        "hotkey = ctrl+alt+shift+k",
        // the hotkey fits inside the kill switch: pressing the kill switch would switch first
        "hotkey = ctrl+alt+shift",
        // the kill switch fits inside the hotkey
        "killswitch = ctrl+alt\nhotkey = ctrl+alt+g",
    ] {
        let error = Settings::from_text(text).unwrap_err();
        assert!(error.contains("must differ"), "{text:?}: {error}");
    }
    // Sharing some keys is fine, as the defaults do.
    assert!(Settings::default().check_shortcuts().is_ok());
}

#[test]
fn the_clipboard_settings_default_to_manual_with_password_managers_ignored() {
    let defaults = Settings::default();
    assert!(!defaults.clipboard_auto);
    assert_eq!(
        settings::key_names(&defaults.clipboard_shortcut),
        "leftctrl+leftalt+leftshift+c"
    );
    assert!(defaults
        .clipboard_ignore
        .contains(&"keepassxc.exe".to_string()));
    // and they survive being written and read back
    assert_eq!(Settings::from_text(&defaults.to_text()).unwrap(), defaults);
}

#[test]
fn the_clipboard_settings_are_read_from_the_file() {
    let settings = Settings::from_text(
        "clipboard = auto\nclipboard-shortcut = ctrl+alt+v\nclipboard-ignore = KeePass.exe ,  pass\n",
    )
    .unwrap();
    assert!(settings.clipboard_auto);
    assert_eq!(settings.clipboard_shortcut, [29, 56, 47]);
    assert_eq!(settings.clipboard_ignore, ["KeePass.exe", "pass"]);
    let none = Settings::from_text("clipboard-ignore =").unwrap();
    assert!(none.clipboard_ignore.is_empty());
}

#[test]
fn wrong_clipboard_settings_are_refused() {
    for text in [
        "clipboard = sometimes",
        "clipboard-ignore = C:\\Program Files\\KeePass\\KeePass.exe",
        "clipboard-shortcut = ctrl+alt+shift+k", // the kill switch
        "clipboard-shortcut = ctrl+alt+shift",   // inside the hotkey
        // the hotkey only (the kill switch moved away), so every pair is checked, not just one
        "killswitch = ctrl+alt+k\nclipboard-shortcut = ctrl+alt+shift+g",
    ] {
        assert!(
            Settings::from_text(text).is_err(),
            "{text:?} should be refused"
        );
    }
    let many = format!("clipboard-ignore = {}", vec!["a.exe"; 33].join(","));
    assert!(Settings::from_text(&many).is_err());
}

/// Review 2026-12-16 (Puku F5): a program name that would change the file's meaning when saved
/// is refused. `#` starts a comment, so `keep#ass.exe` would read back as `keep` and stop
/// protecting anything; a line break would make the file unreadable.
#[test]
fn an_ignored_app_name_that_would_change_the_file_is_refused() {
    for name in [
        "keep#ass.exe",
        "keep\nass.exe",
        "keep\rass.exe",
        "keep\tass.exe",
    ] {
        assert!(
            settings::parse_apps(name).is_err(),
            "{name:?} should be refused"
        );
    }
    let ok = Settings {
        clipboard_ignore: settings::parse_apps("KeePass.exe, my app.exe").unwrap(),
        ..Settings::default()
    };
    assert_eq!(Settings::from_text(&ok.to_text()).unwrap(), ok);
}

/// D-44: the shared folder is a setting, `none` by default; a path the file can't hold is
/// refused rather than read back as something else.
#[test]
fn the_shared_folder_setting_reads_back_and_refuses_what_the_file_cant_hold() {
    assert_eq!(Settings::default().share, None);
    let shared = if cfg!(windows) {
        r"D:\Shared Stuff\ক্লাস"
    } else {
        "/home/me/Shared Stuff/ক্লাস"
    };
    let with_share = Settings {
        share: Some(settings::parse_share(shared).unwrap().unwrap()),
        ..Settings::default()
    };
    assert_eq!(
        Settings::from_text(&with_share.to_text()).unwrap(),
        with_share
    );
    assert_eq!(settings::parse_share("none").unwrap(), None);
    for bad in ["relative/folder", "/a#b", "/a\nb", "C:relative"] {
        assert!(settings::parse_share(bad).is_err(), "{bad:?}");
    }
    assert!(Settings::from_text("share = none\n")
        .unwrap()
        .share
        .is_none());
}

/// Puku files-4 F-03: a hand-written `share` with `#` in it is refused, not cut at the `#`
/// (which shared a different folder).
#[test]
fn a_share_line_with_a_hash_is_refused_not_cut_short() {
    assert!(Settings::from_text("share = C:\\work#2\n").is_err());
    assert!(Settings::from_text("share = /home/me/secret # notes\n").is_err());
    assert!(Settings::from_text("# share = /x\n").is_ok());
}

/// D-58 (2026-12-16): the window to extend a grant that ran out is this machine's own
/// setting, 30 s unless the file says otherwise; 0 or `off` never asks.
#[test]
fn the_extend_window_defaults_to_30_seconds_and_reads_back() {
    assert_eq!(Settings::default().extend_window, Duration::from_secs(30));
    for (text, seconds) in [("45", 45), ("0", 0), ("off", 0), ("300", 300)] {
        let settings = Settings::from_text(&format!("extend-window = {text}")).unwrap();
        assert_eq!(
            settings.extend_window,
            Duration::from_secs(seconds),
            "{text}"
        );
        assert_eq!(Settings::from_text(&settings.to_text()).unwrap(), settings);
    }
    for wrong in ["301", "-1", "30s", "", "1.5", "lots"] {
        assert!(
            Settings::from_text(&format!("extend-window = {wrong}")).is_err(),
            "{wrong}"
        );
    }
}

/// 2026-12-16: notifications can be turned off; on by default.
#[test]
fn notifications_default_to_on_and_can_be_turned_off() {
    assert!(Settings::default().notifications);
    let off = Settings::from_text("notifications = off").unwrap();
    assert!(!off.notifications);
    assert_eq!(Settings::from_text(&off.to_text()).unwrap(), off);
    assert!(
        Settings::from_text("notifications = ON")
            .unwrap()
            .notifications
    );
    for wrong in ["", "no", "0", "maybe"] {
        assert!(
            Settings::from_text(&format!("notifications = {wrong}")).is_err(),
            "{wrong}"
        );
    }
}

/// 2026-12-16 (D-62): how long `receive` waits with nobody connected before it stops;
/// 0 (or `never`) waits for ever. Minutes; 30 by default.
#[test]
fn the_receive_timeout_defaults_to_30_minutes_and_zero_is_never() {
    assert_eq!(
        Settings::default().receive_timeout,
        Duration::from_secs(30 * 60)
    );
    for (text, minutes) in [
        ("5", 5),
        ("0", 0),
        ("never", 0),
        ("Never", 0),
        ("10080", 10080),
    ] {
        let settings = Settings::from_text(&format!("receive-timeout = {text}")).unwrap();
        assert_eq!(
            settings.receive_timeout,
            Duration::from_secs(minutes * 60),
            "{text}"
        );
        assert_eq!(Settings::from_text(&settings.to_text()).unwrap(), settings);
    }
    for wrong in ["10081", "-1", "30m", "", "1.5", "off-ish"] {
        assert!(
            Settings::from_text(&format!("receive-timeout = {wrong}")).is_err(),
            "{wrong}"
        );
    }
}

/// D-73: the kill switch's keys as the desktop portal's trigger text; anything it can't name
/// gets no preferred trigger (the desktop asks the user instead), never a wrong one.
#[test]
fn the_kill_switch_keys_become_a_portal_trigger() {
    use gremlan::settings::{parse_keys, portal_trigger, DEFAULT_KILL_SWITCH};

    assert_eq!(
        portal_trigger(&DEFAULT_KILL_SWITCH).as_deref(),
        Some("CTRL+ALT+SHIFT+k")
    );
    let trigger = |text: &str| portal_trigger(&parse_keys(text).unwrap());
    assert_eq!(trigger("rightctrl+f12").as_deref(), Some("CTRL+F12"));
    assert_eq!(
        trigger("leftmeta+leftshift+esc").as_deref(),
        Some("SHIFT+LOGO+Escape")
    );
    assert_eq!(
        trigger("leftctrl+leftalt+space").as_deref(),
        Some("CTRL+ALT+space")
    );
    assert_eq!(
        trigger("leftctrl+leftalt"),
        None,
        "no key besides modifiers"
    );
    assert_eq!(trigger("leftctrl+a+b"), None, "two keys");
    assert_eq!(trigger("leftctrl+semicolon"), None, "a key this can't name");
}

/// D-79: the home key defaults to Ctrl+Alt+Shift+H, reads back, and (deny) may not clash with the
/// other shortcuts, since one press must do one thing.
#[test]
fn the_home_key_defaults_to_h_and_may_not_clash() {
    use gremlan::settings::DEFAULT_HOME;

    assert_eq!(Settings::from_text("").unwrap().home, DEFAULT_HOME);
    let changed = Settings::from_text("home = leftctrl+f9").unwrap();
    assert_eq!(changed.home, settings::parse_keys("leftctrl+f9").unwrap());
    assert_eq!(
        Settings::from_text(&changed.to_text()).unwrap().home,
        changed.home
    );
    for clash in [
        "home = leftctrl+leftalt+leftshift+g",
        "home = leftctrl+leftalt+leftshift+k",
        "home = leftctrl+leftalt+leftshift",
    ] {
        let error = Settings::from_text(clash).unwrap_err();
        assert!(error.contains("must differ"), "{clash}: {error}");
    }
}

/// D-80: the layout's text form reads back as written, beside the PC or an earlier laptop.
#[test]
fn the_layout_reads_back_beside_the_pc_or_an_earlier_laptop() {
    use gremlan::settings::{layout_text, parse_layout, Placement};
    use gremlan_proto::Edge;

    assert!(Settings::from_text("").unwrap().layout.is_empty());
    let text = "laptop-a@192.0.2.11 right; laptop-b@192.0.2.12:4251 right of laptop-a +100; \
                laptop-c@laptop-c.local below of pc -200";
    let layout = parse_layout(text).unwrap();
    assert_eq!(
        layout[1],
        Placement {
            name: "laptop-b".into(),
            address: "192.0.2.12:4251".into(),
            side: Edge::Right,
            of: Some("laptop-a".into()),
            shift: 100,
        }
    );
    assert_eq!(layout[2].of, None, "`of pc` is this machine");
    assert_eq!(layout[2].side, Edge::Bottom);
    assert_eq!(layout[2].shift, -200);
    let saved = Settings::from_text(&format!("layout = {text}")).unwrap();
    assert_eq!(saved.layout, layout);
    assert_eq!(
        Settings::from_text(&saved.to_text()).unwrap().layout,
        layout
    );
    assert_eq!(
        layout_text(&layout),
        "laptop-a@192.0.2.11 right; laptop-b@192.0.2.12:4251 right of laptop-a +100; \
         laptop-c@laptop-c.local below -200"
    );
    assert!(parse_layout("none").unwrap().is_empty());
}

/// Deny: a layout that can't mean one thing is refused, never guessed.
#[test]
fn a_layout_that_is_unclear_is_refused() {
    use gremlan::settings::parse_layout;

    let sixteen: Vec<String> = (0..16).map(|n| format!("l{n}@192.0.2.{n} right")).collect();
    assert!(parse_layout(&sixteen.join("; ")).is_ok());
    for bad in [
        "laptop-a right",                                                   // no address
        "laptop-a@192.0.2.11",                                              // no side
        "laptop-a@192.0.2.11 beside",                                       // not a side
        "laptop-a@192.0.2.11 right of",                                     // of nothing
        "laptop-b@192.0.2.12 right of laptop-a",                            // not an earlier entry
        "laptop-b@192.0.2.12 right of laptop-a; laptop-a@192.0.2.11 right", // later, not earlier
        "laptop-a@192.0.2.11 right of laptop-a",                            // beside itself
        "laptop-a@192.0.2.11 right; laptop-a@192.0.2.12 left",              // twice
        "pc@192.0.2.11 right",                                              // the PC's name
        "all@192.0.2.11 right",                                             // every laptop (D-82)
        "laptop a@192.0.2.11 right",                                        // a space in the name
        "laptop-a@192.0.2.11/x right",                                      // not an address
        "laptop-a@192.0.2.11 right 100",                                    // shift without a sign
        "laptop-a@192.0.2.11 right +99999",                                 // shift too far
        "laptop-a@192.0.2.11 right +1 +2",                                  // extra words
    ] {
        assert!(parse_layout(bad).is_err(), "{bad} should be refused");
    }
    let seventeen = format!("{}; l16@192.0.2.16 right", sixteen.join("; "));
    assert!(parse_layout(&seventeen).is_err(), "17 laptops");
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

fn no_recording() -> Result<Vec<u16>, String> {
    Err("not recording in a test".into())
}

/// The terminal and the window both change settings through `settings::change`: a good change is
/// saved and read back; a bad one, or one that clashes, changes nothing, in memory or on disk.
#[test]
fn change_saves_a_good_value_and_leaves_everything_alone_on_a_bad_one() {
    let dir = std::env::temp_dir().join(format!("gremlan-change-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut current = Settings::default();

    let note = settings::change(
        &dir,
        &mut current,
        &words("notifications off"),
        &mut no_recording,
    );
    assert!(note.unwrap().unwrap().contains("Saved"));
    assert!(!current.notifications);
    assert!(
        !settings::load(&dir).unwrap().notifications,
        "saved to disk"
    );

    assert_eq!(
        settings::change(&dir, &mut current, &[], &mut no_recording),
        Ok(None),
        "nothing to change"
    );
    let keys = settings::change(
        &dir,
        &mut current,
        &words("home leftctrl+f9"),
        &mut no_recording,
    );
    assert!(keys.is_ok());
    assert_eq!(current.home, settings::parse_keys("leftctrl+f9").unwrap());

    let before = current.clone();
    for bad in [
        "notifications maybe",
        "extend-window 99999",
        "hotkey leftctrl+leftalt+leftshift+k", // clashes with the kill switch
        "layout nobody@192.0.2.1 sideways",
        "clipboard sometimes",
    ] {
        assert!(
            settings::change(&dir, &mut current, &words(bad), &mut no_recording).is_err(),
            "{bad}"
        );
        assert_eq!(current, before, "{bad} changed the settings");
    }
    assert_eq!(
        settings::load(&dir).unwrap(),
        before,
        "nothing bad was saved"
    );
    let unknown = settings::change(&dir, &mut current, &words("volume 11"), &mut no_recording);
    assert_eq!(unknown, Err(settings::UNKNOWN_CHANGE.to_string()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A key setting with no value reads the keys by recording (Windows only), and a failed
/// recording changes nothing.
#[test]
fn change_records_keys_when_none_are_given() {
    let dir = std::env::temp_dir().join(format!("gremlan-record-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut current = Settings::default();
    let mut press = || Ok(vec![29, 61]);
    assert!(settings::change(&dir, &mut current, &words("killswitch record"), &mut press).is_ok());
    assert_eq!(current.kill_switch, vec![29, 61]);
    let before = current.clone();
    assert!(settings::change(&dir, &mut current, &words("home"), &mut no_recording).is_err());
    assert_eq!(current, before);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The window's theme is a setting like the rest (the terminal ignores it): system by default,
/// reads back, and anything else is refused.
#[test]
fn the_theme_defaults_to_system_and_only_takes_three_values() {
    assert_eq!(Settings::from_text("").unwrap().theme, "system");
    for good in ["system", "light", "dark", "Dark"] {
        let theme = Settings::from_text(&format!("theme = {good}"))
            .unwrap()
            .theme;
        assert_eq!(theme, good.to_ascii_lowercase());
        assert_eq!(
            Settings::from_text(&format!("theme = {theme}"))
                .unwrap()
                .theme,
            theme
        );
    }
    let dark = Settings::from_text("theme = dark").unwrap();
    assert_eq!(Settings::from_text(&dark.to_text()).unwrap().theme, "dark");
    for bad in ["theme = blue", "theme =", "theme = dark light"] {
        assert!(Settings::from_text(bad).is_err(), "{bad}");
    }
}

#[test]
fn discovery_defaults_to_on_and_can_be_turned_off() {
    assert!(Settings::default().discoverable);
    assert!(
        !Settings::from_text("discoverable = off")
            .unwrap()
            .discoverable
    );
    assert!(Settings::from_text("discoverable = maybe").is_err());
    assert!(
        !Settings::from_text(
            &Settings {
                discoverable: false,
                ..Settings::default()
            }
            .to_text()
        )
        .unwrap()
        .discoverable
    );
}

#[test]
fn an_unknown_lock_is_refused_unless_the_user_allows_it() {
    assert!(!Settings::default().unknown_lock_allowed);
    let allowed = Settings::from_text("unknown-lock = allow").unwrap();
    assert!(allowed.unknown_lock_allowed);
    assert_eq!(Settings::from_text(&allowed.to_text()).unwrap(), allowed);
    for wrong in ["on", "yes", "", "allowed"] {
        assert!(Settings::from_text(&format!("unknown-lock = {wrong}")).is_err());
    }
}
