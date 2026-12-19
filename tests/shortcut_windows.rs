//! The Windows receiver's hotkeys: which trigger texts become a hotkey, and which press runs
//! which action.
#![cfg(windows)]

use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use gremlan::hotkey::Hotkey;
use gremlan::shortcut::{parse_trigger, watch, FIRST_ID};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY};

const WAIT: Duration = Duration::from_secs(5);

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

type Ready = (&'static str, Result<String, String>, u32);

/// A hotkey that reports when it is bound (with its thread) and when it is pressed.
fn reporting(
    id: &'static str,
    keys: &str,
    ready: &Sender<Ready>,
    pressed: &Sender<&'static str>,
) -> Hotkey {
    let (ready, pressed) = (ready.clone(), pressed.clone());
    Hotkey {
        id,
        description: "test",
        trigger: Some(keys.into()),
        // SAFETY: no arguments, always succeeds.
        ready: Box::new(move |bound| {
            let _ = ready.send((id, bound, unsafe { GetCurrentThreadId() }));
        }),
        pressed: Box::new(move || {
            let _ = pressed.send(id);
        }),
    }
}

/// The clipboard hotkey must never disconnect anyone, and the kill switch must never send. The
/// presses are posted to the hotkey thread, so no real key is typed.
#[test]
fn each_hotkey_runs_only_its_own_action() {
    let (ready_tx, ready) = channel();
    let (pressed_tx, pressed) = channel();
    watch(vec![
        reporting("kill", "CTRL+ALT+SHIFT+F22", &ready_tx, &pressed_tx),
        reporting("send", "CTRL+ALT+SHIFT+F23", &ready_tx, &pressed_tx),
    ]);
    let (_, bound, thread) = ready.recv_timeout(WAIT).unwrap();
    assert_eq!(bound, Ok("CTRL+ALT+SHIFT+F22".into()));
    assert!(ready.recv_timeout(WAIT).unwrap().1.is_ok());
    for (id, name) in [(FIRST_ID + 1, "send"), (FIRST_ID, "kill")] {
        // SAFETY: plain numbers; the thread made its queue when it registered.
        unsafe { PostThreadMessageW(thread, WM_HOTKEY, id as usize, 0) };
        assert_eq!(pressed.recv_timeout(WAIT), Ok(name));
        assert!(pressed.recv_timeout(Duration::from_millis(100)).is_err());
    }
}

/// Another program holding the clipboard's keys must not cost the user their kill switch.
#[test]
fn keys_another_program_holds_leave_the_other_hotkey_working() {
    let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
    // SAFETY: registers for this thread, which is released below.
    assert_ne!(
        unsafe { RegisterHotKey(std::ptr::null_mut(), 1, modifiers, 0x87) },
        0
    );
    let (ready_tx, ready) = channel();
    let (pressed_tx, _pressed) = channel();
    watch(vec![
        reporting("send", "CTRL+ALT+SHIFT+F24", &ready_tx, &pressed_tx),
        reporting("kill", "CTRL+ALT+SHIFT+F21", &ready_tx, &pressed_tx),
    ]);
    let (first, second) = (
        ready.recv_timeout(WAIT).unwrap(),
        ready.recv_timeout(WAIT).unwrap(),
    );
    // SAFETY: the one registered above.
    unsafe { UnregisterHotKey(std::ptr::null_mut(), 1) };
    assert!(first.1.is_err(), "{first:?}");
    assert!(second.1.is_ok(), "{second:?}");
}
