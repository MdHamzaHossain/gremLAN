//! Windows backend: performs what `windows_map` returns, with `SendInput` and `SetCursorPos`.
//!
//! Known limits (Windows, not us):
//! - Windows blocks injecting into a window that runs as administrator, and into the lock
//!   screen and UAC prompts, unless the receiver runs as administrator too (UIPI).
//! - Ctrl+Alt+Del can't be injected; Windows reserves it.

use std::mem::size_of;

use gremlan_proto::Event;
use input_capture::scancode::WindowsKey;
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SetCursorPos, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, XBUTTON1, XBUTTON2,
};

use crate::error::InjectionError;
use crate::translate::Translator;
use crate::windows_map::{actions, Action, MouseButton};

/// Injects input on this Windows desktop. Like the Linux device, it releases what it holds on
/// `release_all`, which the receiver calls when the controller goes away.
pub struct SendInputDevice {
    translator: Translator,
}

impl SendInputDevice {
    pub fn create() -> Result<Self, InjectionError> {
        Ok(Self {
            translator: Translator::new(),
        })
    }

    /// Inject one received event.
    pub fn inject(&mut self, event: Event) -> Result<(), InjectionError> {
        let raw = self.translator.translate(event);
        perform(&actions(&raw))
    }

    /// Release every held key and button (controller gone, grant expired).
    pub fn release_all(&mut self) -> Result<(), InjectionError> {
        let raw = self.translator.release_all();
        perform(&actions(&raw))
    }
}

fn perform(list: &[Action]) -> Result<(), InjectionError> {
    // Coordinates must be real pixels, not scaled ones, for the pointer to land where it should.
    // SAFETY: plain call; the old context is put back below.
    let before =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut result = Ok(());
    for action in list {
        result = match *action {
            Action::MoveBy { dx, dy } => move_by(dx, dy),
            other => send(&input_for(other)),
        };
        if result.is_err() {
            break;
        }
    }
    if !before.is_null() {
        // SAFETY: restores the context returned above.
        unsafe { SetThreadDpiAwarenessContext(before) };
    }
    result
}

/// Move the pointer by exact pixels, kept inside the desktop. `SendInput`'s relative move would
/// pass through the user's pointer acceleration, so the sender's pixels would not be ours.
fn move_by(dx: i32, dy: i32) -> Result<(), InjectionError> {
    let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: `at` is a valid out-pointer for the call.
    if unsafe { GetCursorPos(&mut at) } == 0 {
        return Err(InjectionError::Write("GetCursorPos failed".into()));
    }
    // SAFETY: plain calls with constant indexes.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let x = at.x.saturating_add(dx).clamp(left, left + width - 1);
    let y = at.y.saturating_add(dy).clamp(top, top + height - 1);
    // SAFETY: plain call.
    if unsafe { SetCursorPos(x, y) } == 0 {
        return Err(InjectionError::Write("SetCursorPos failed".into()));
    }
    Ok(())
}

fn input_for(action: Action) -> INPUT {
    match action {
        Action::Key { key, up } => {
            let (vk, scan, mut flags) = match key {
                WindowsKey::Scan { scan, extended } => (
                    0,
                    scan,
                    KEYEVENTF_SCANCODE | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 },
                ),
                WindowsKey::Virtual(vk) => (vk, 0, 0),
            };
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }
        Action::Button { button, up } => {
            let (flags, data) = match (button, up) {
                (MouseButton::Left, false) => (MOUSEEVENTF_LEFTDOWN, 0),
                (MouseButton::Left, true) => (MOUSEEVENTF_LEFTUP, 0),
                (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTDOWN, 0),
                (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTUP, 0),
                (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEUP, 0),
                (MouseButton::Back, false) => (MOUSEEVENTF_XDOWN, XBUTTON1),
                (MouseButton::Back, true) => (MOUSEEVENTF_XUP, XBUTTON1),
                (MouseButton::Forward, false) => (MOUSEEVENTF_XDOWN, XBUTTON2),
                (MouseButton::Forward, true) => (MOUSEEVENTF_XUP, XBUTTON2),
            };
            mouse(flags, data as u32)
        }
        Action::Wheel { horizontal, delta } => mouse(
            if horizontal {
                MOUSEEVENTF_HWHEEL
            } else {
                MOUSEEVENTF_WHEEL
            },
            delta as u32,
        ),
        // Handled by `move_by`; never reaches here.
        Action::MoveBy { .. } => mouse(0, 0),
    }
}

fn mouse(flags: u32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(input: &INPUT) -> Result<(), InjectionError> {
    // SAFETY: one fully initialised INPUT, with its real size.
    let sent = unsafe { SendInput(1, input, size_of::<INPUT>() as i32) };
    if sent == 1 {
        Ok(())
    } else {
        Err(InjectionError::Write(
            "SendInput was refused (a window running as administrator, or the lock screen)".into(),
        ))
    }
}
