//! The Windows receiver's kill switch hotkey: which trigger texts become a hotkey.
#![cfg(windows)]

use gremlan::shortcut::parse_trigger;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

#[test]
fn the_default_kill_switch_becomes_ctrl_alt_shift_k() {
    assert_eq!(
        parse_trigger("CTRL+ALT+SHIFT+K"),
        Some((
            MOD_NOREPEAT | MOD_CONTROL | MOD_ALT | MOD_SHIFT,
            u32::from(b'K')
        ))
    );
}

#[test]
fn digits_function_keys_and_the_windows_key_work() {
    assert_eq!(
        parse_trigger("CTRL+7"),
        Some((MOD_NOREPEAT | MOD_CONTROL, u32::from(b'7')))
    );
    assert_eq!(
        parse_trigger("ALT+F4"),
        Some((MOD_NOREPEAT | MOD_ALT, 0x73))
    );
    assert_eq!(
        parse_trigger("LOGO+F24"),
        Some((MOD_NOREPEAT | MOD_WIN, 0x87))
    );
}

/// Deny: a plain key would be taken from every program; two keys, an unknown name, an F-key out
/// of range, and lower case are not what `portal_trigger` makes.
#[test]
fn anything_that_is_not_a_modifier_plus_one_key_is_refused() {
    for bad in [
        "K",
        "",
        "CTRL",
        "CTRL+",
        "CTRL+A+B",
        "CTRL+ctrl",
        "CTRL+k",
        "CTRL+F0",
        "CTRL+F25",
        "CTRL+SPACE",
        "CTRL+Return",
        "SHIFT+SHIFT+Tab",
    ] {
        assert_eq!(parse_trigger(bad), None, "{bad:?}");
    }
}
