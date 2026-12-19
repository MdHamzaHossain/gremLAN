//! This machine's own hotkeys on Windows (kill switch D-73, clipboard D-98), with
//! `RegisterHotKey`.
//!
//! Same shape as the Linux `shortcut` module: the trigger is the text `settings::portal_trigger`
//! makes (`CTRL+ALT+SHIFT+K`), `ready` is told once whether the hotkey is bound, and `pressed`
//! runs on every press. Windows lets any program register a hotkey, so there is no dialog; if
//! another program already holds the keys, `ready` says so, the other hotkeys still work, and so
//! do the terminal's commands.

use crate::hotkey::Hotkey;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

/// The id of the first hotkey, for `RegisterHotKey`; the next ones count up from it.
pub const FIRST_ID: i32 = 0x6772;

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

/// Register `hotkeys` and call each one's `pressed` when it is pressed, on one thread of their
/// own. Each `ready` is called once, with the keys or with why there is no hotkey.
pub fn watch(hotkeys: Vec<Hotkey>) {
    let spawned = std::thread::Builder::new()
        .name("gremlan-hotkey".into())
        .spawn(move || {
            let mut bound = Vec::new();
            for (id, hotkey) in (FIRST_ID..).zip(hotkeys) {
                let result = register(id, hotkey.trigger);
                if result.is_ok() {
                    bound.push((id, hotkey.pressed));
                }
                (hotkey.ready)(result);
            }
            if bound.is_empty() {
                return;
            }
            // SAFETY: `message` is a valid out-pointer; the loop ends when the thread's queue
            // is closed (GetMessageW returns 0 or -1).
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    if message.message != WM_HOTKEY {
                        continue;
                    }
                    for (id, pressed) in &bound {
                        if message.wParam == *id as usize {
                            pressed();
                        }
                    }
                }
                for (id, _) in &bound {
                    UnregisterHotKey(std::ptr::null_mut(), *id);
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("no hotkeys: {error}");
    }
}

/// Register one hotkey for this thread's message queue; gives back the keys.
fn register(id: i32, trigger: Option<String>) -> Result<String, String> {
    let text = trigger.ok_or("these keys can't be a hotkey here")?;
    let (modifiers, key) =
        parse_trigger(&text).ok_or_else(|| format!("`{text}` can't be a hotkey here"))?;
    // SAFETY: no pointers; `watch` reads this thread's queue.
    if unsafe { RegisterHotKey(std::ptr::null_mut(), id, modifiers, key) } == 0 {
        return Err("another program already uses those keys".into());
    }
    Ok(text)
}
