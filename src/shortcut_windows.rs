//! The receiver's kill switch hotkey on Windows (D-73), with `RegisterHotKey`.
//!
//! Same shape as the Linux `shortcut` module: the trigger is the text `settings::portal_trigger`
//! makes (`CTRL+ALT+SHIFT+K`), `ready` is told once whether the hotkey is bound, and `pressed`
//! runs on every press. Windows lets any program register a hotkey, so there is no dialog; if
//! another program already holds the keys, `ready` says so and the terminal's `kill` still works.

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

/// The id of our one hotkey, for `RegisterHotKey`.
const HOTKEY_ID: i32 = 0x6772;

/// Modifier flags and virtual-key code for a trigger like `CTRL+ALT+SHIFT+K`, or `None` if the
/// text is not one gremLAN makes (a modifier or two, then one letter, digit or F-key).
pub fn parse_trigger(trigger: &str) -> Option<(u32, u32)> {
    let mut modifiers = MOD_NOREPEAT;
    let mut key = None;
    for part in trigger.split('+') {
        match part {
            "CTRL" => modifiers |= MOD_CONTROL,
            "ALT" => modifiers |= MOD_ALT,
            "SHIFT" => modifiers |= MOD_SHIFT,
            "LOGO" => modifiers |= MOD_WIN,
            other if key.is_none() => key = Some(virtual_key(other)?),
            _ => return None,
        }
    }
    // A hotkey with no modifier would take a plain key away from every program.
    let has_modifier = modifiers & (MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN) != 0;
    has_modifier.then_some((modifiers, key?))
}

/// `A`..`Z` and `0`..`9` are their own virtual-key codes; `F1`..`F24` start at 0x70.
fn virtual_key(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    match bytes {
        [one] if one.is_ascii_uppercase() || one.is_ascii_digit() => Some(u32::from(*one)),
        [b'F', ..] => match name[1..].parse::<u32>() {
            Ok(n @ 1..=24) => Some(0x70 + n - 1),
            _ => None,
        },
        _ => None,
    }
}

/// Register the kill switch hotkey and call `pressed` each time it is pressed, on a thread of
/// its own. `ready` is called once, with the keys or with why there is no hotkey.
pub fn watch_kill_switch(
    trigger: Option<String>,
    ready: impl FnOnce(Result<String, String>) + Send + 'static,
    pressed: impl Fn() + Send + 'static,
) {
    let spawned = std::thread::Builder::new()
        .name("gremlan-hotkey".into())
        .spawn(move || {
            let Some(text) = trigger else {
                return ready(Err("these keys can't be a hotkey here".into()));
            };
            let Some((modifiers, key)) = parse_trigger(&text) else {
                return ready(Err(format!("`{text}` can't be a hotkey here")));
            };
            // SAFETY: registers for this thread's message queue, which the loop below reads.
            if unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, modifiers, key) } == 0 {
                return ready(Err("another program already uses those keys".into()));
            }
            ready(Ok(text));
            // SAFETY: `message` is a valid out-pointer; the loop ends when the thread's queue
            // is closed (GetMessageW returns 0 or -1).
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    if message.message == WM_HOTKEY && message.wParam == HOTKEY_ID as usize {
                        pressed();
                    }
                }
                UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
            }
        });
    if let Err(error) = spawned {
        eprintln!("no kill switch hotkey: {error}");
    }
}
