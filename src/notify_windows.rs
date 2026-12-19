//! Desktop notifications on Windows: an icon near the clock that shows a message.
//!
//! Windows ties the icon to a window, and a window to the thread that made it, so one thread
//! owns both for as long as the `Notifier` lives. The window is message-only: it is never seen,
//! and other programs' broadcasts never wait for it.

use std::sync::mpsc;

use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, LoadIconW, HWND_MESSAGE, IDI_APPLICATION,
};

/// Our one icon's id on our window.
const ICON_ID: u32 = 1;

struct Note {
    summary: String,
    body: String,
    shown: mpsc::Sender<Result<(), String>>,
}

/// Shows notifications, each replacing the last. Dropping it removes the icon.
pub struct Notifier(mpsc::Sender<Note>);

impl Notifier {
    pub fn start() -> Self {
        let (notes, queue) = mpsc::channel();
        std::thread::spawn(move || run(&queue));
        Self(notes)
    }

    /// Show `summary` and `body`. Failure is reported, never fatal: the terminal says the same.
    pub fn notify(&self, summary: &str, body: &str) -> Result<(), String> {
        let (shown, answer) = mpsc::channel();
        self.0
            .send(Note {
                summary: summary.to_owned(),
                body: body.to_owned(),
                shown,
            })
            .map_err(|_| "notifications are off")?;
        answer.recv().map_err(|_| "notifications are off")?
    }
}

fn run(queue: &mpsc::Receiver<Note>) {
    // Nothing is made until the first note, so `receive` shows no icon before it is needed.
    let Ok(mut note) = queue.recv() else {
        return;
    };
    let class = wide::<7>("STATIC");
    // SAFETY: a predefined class with NUL-terminated names; no menu, module or data needed.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if window.is_null() {
        let _ = note.shown.send(Err("no window for the icon".into()));
        return;
    }
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        // SAFETY: a stock icon, shared by Windows: nothing to free.
        hIcon: unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) },
        szTip: wide("gremLAN"),
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    let mut added = false;
    loop {
        icon.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
        icon.szInfoTitle = wide(&note.summary);
        icon.szInfo = wide(&note.body);
        // SAFETY: `icon` is fully set, and its window belongs to this thread. Adding again covers
        // the taskbar restarting, which forgets every icon.
        let done = unsafe {
            (added && Shell_NotifyIconW(NIM_MODIFY, &icon) != 0)
                || Shell_NotifyIconW(NIM_ADD, &icon) != 0
        };
        added = done;
        let _ = note.shown.send(if done {
            Ok(())
        } else {
            Err("Windows did not take the notification".into())
        });
        match queue.recv() {
            Ok(next) => note = next,
            Err(_) => break,
        }
    }
    // SAFETY: the icon and window made above, on this thread.
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &icon);
        DestroyWindow(window);
    }
}

/// `text` as NUL-terminated UTF-16, cut to fit without splitting a character.
pub fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    let mut at = 0;
    for c in text.chars() {
        if at + c.len_utf16() >= N {
            break;
        }
        at += c.encode_utf16(&mut out[at..]).len();
    }
    out
}
