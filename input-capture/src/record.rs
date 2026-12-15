//! Recording a key combination for the settings (`gremlan settings`): press the keys, let go,
//! and the keys that were down are the answer. Windows only (D-32): on Wayland a program can't
//! see key presses outside its own window without extra system access.
//!
//! While recording, key presses are swallowed so the combination doesn't also act on the
//! terminal or another app (Ctrl+Alt+Del still reaches Windows; nothing can stop that). The hook
//! is removed as soon as the keys are let go, or at the time limit, so the keyboard is never
//! held for longer than that.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PeekMessageW, PostQuitMessage, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, MSG,
    PM_NOREMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::error::CaptureError;
use crate::scancode::windows_to_evdev;

#[derive(Default)]
struct Recording {
    held: BTreeSet<u16>,
    /// every key pressed since the first press, in order, each once
    pressed: Vec<u16>,
    done: bool,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

/// Wait up to `limit` for a key combination. `Ok(None)` if nothing was pressed and let go in
/// time. The keys come back in the order they were first pressed, as evdev codes.
pub fn record_keys(limit: Duration) -> Result<Option<Vec<u16>>, CaptureError> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("gremlan-record".into())
        .spawn(move || run(ready_tx, done_tx))
        .map_err(|e| CaptureError::Thread(e.to_string()))?;
    let thread_id = ready_rx
        .recv()
        .map_err(|_| CaptureError::Thread("exited before it was ready".into()))??;
    let keys = done_rx.recv_timeout(limit).ok();
    // SAFETY: plain message post to a thread id we own; harmless if it has already exited.
    unsafe { PostThreadMessageW(thread_id, WM_QUIT, 0, 0) };
    let _ = thread.join();
    Ok(keys)
}

fn run(ready: mpsc::Sender<Result<u32, CaptureError>>, done: mpsc::Sender<Vec<u16>>) {
    RECORDING.with(|r| *r.borrow_mut() = Some(Recording::default()));
    // SAFETY: plain Win32 calls on this thread with valid arguments; `keyboard_proc` has the
    // signature Windows expects.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
        if hook.is_null() {
            let _ = ready.send(Err(CaptureError::HookFailed {
                hook: "keyboard",
                code: GetLastError(),
            }));
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        let _ = ready.send(Ok(GetCurrentThreadId()));
        // Ends on WM_QUIT: posted by `keyboard_proc` when the keys are let go, or by
        // `record_keys` at the time limit.
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
    }
    let recording = RECORDING.with(|r| r.borrow_mut().take());
    if let Some(recording) = recording.filter(|r| r.done) {
        let _ = done.send(recording.pressed);
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL with code >= 0, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.flags & LLKHF_INJECTED == 0 {
            let finished = RECORDING.with(|r| {
                let mut guard = r.try_borrow_mut().ok()?;
                let recording = guard.as_mut()?;
                Some(on_key(recording, wparam as u32, info))
            });
            if finished == Some(true) {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
            // Swallow every real key while recording.
            return 1;
        }
    }
    // SAFETY: forwarding the same arguments Windows gave us.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Returns true when the combination is complete (something was pressed and all is let go).
fn on_key(recording: &mut Recording, message: u32, info: &KBDLLHOOKSTRUCT) -> bool {
    if recording.done {
        return false;
    }
    let extended = info.flags & LLKHF_EXTENDED != 0;
    let Some(key) = windows_to_evdev(info.scanCode as u16, extended, info.vkCode as u16) else {
        return false;
    };
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            recording.held.insert(key);
            if !recording.pressed.contains(&key) {
                recording.pressed.push(key);
            }
            false
        }
        // A key-up with no press seen (the Enter that started the command) is ignored.
        WM_KEYUP | WM_SYSKEYUP if recording.held.remove(&key) => {
            recording.done = recording.held.is_empty();
            recording.done
        }
        _ => false,
    }
}
