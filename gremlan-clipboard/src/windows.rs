//! The Windows clipboard (D-36), through the Win32 clipboard functions. Text is
//! `CF_UNICODETEXT`.
//!
//! A copy counts as secret if it carries a "keep this out of history" mark that password managers
//! set. Three are Microsoft's ("Cloud Clipboard and Clipboard History Formats",
//! learn.microsoft.com/windows/win32/dataxchg/clipboard-formats):
//! `ExcludeClipboardContentFromMonitorProcessing` (present at all), `CanIncludeInClipboardHistory`
//! and `CanUploadToCloudClipboard` (a DWORD set to 0). The fourth, `Clipboard Viewer Ignore`
//! (present at all), is an older convention clipboard managers honour; the idea of honouring all
//! four comes from CopyQ's security notes. A program that sets none of them is still caught by the
//! ignore list, or not at all: these marks are a courtesy, not a guarantee.

use std::path::Path;
use std::time::Duration;

use gremlan_proto::MAX_CLIPBOARD_BYTES;
use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

use crate::{Clipboard, Copied};

/// Another program may hold the clipboard open for a moment; try this often before giving up.
const OPEN_TRIES: u32 = 10;
const OPEN_WAIT: Duration = Duration::from_millis(10);

/// Marks that make a copy secret whenever they are present.
pub const SECRET_IF_PRESENT: [&str; 2] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
];

/// Marks that make a copy secret when they hold the number 0.
pub const SECRET_IF_ZERO: [&str; 2] = ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

#[derive(Debug, Default)]
pub struct WindowsClipboard;

impl Clipboard for WindowsClipboard {
    fn read(&mut self) -> Result<Copied, String> {
        let _open = Open::new()?;
        Ok(Copied {
            sensitive: is_marked_secret(),
            app: owner_app(),
            text: unicode_text(),
        })
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let _open = Open::new()?;
        // SAFETY: the clipboard is open on this thread (`_open`). The memory is allocated,
        // filled while locked, unlocked, and then owned by the clipboard if `SetClipboardData`
        // succeeds, or freed here if it fails.
        unsafe {
            if EmptyClipboard() == 0 {
                return Err("could not empty the clipboard".into());
            }
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if memory.is_null() {
                return Err("out of memory for the clipboard".into());
            }
            let target = GlobalLock(memory).cast::<u16>();
            if target.is_null() {
                GlobalFree(memory);
                return Err("could not lock clipboard memory".into());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            GlobalUnlock(memory);
            if SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null() {
                GlobalFree(memory);
                return Err("could not set the clipboard".into());
            }
        }
        Ok(())
    }
}

/// The clipboard, open on this thread until dropped.
struct Open;

impl Open {
    fn new() -> Result<Self, String> {
        for _ in 0..OPEN_TRIES {
            // SAFETY: plain call; a null owner is allowed.
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            std::thread::sleep(OPEN_WAIT);
        }
        Err("another program is holding the clipboard".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by `Open::new` on this thread.
        unsafe { CloseClipboard() };
    }
}

fn format_id(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated. Registering an existing name returns its id.
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

fn is_available(format: u32) -> bool {
    // SAFETY: plain call.
    format != 0 && unsafe { IsClipboardFormatAvailable(format) } != 0
}

/// Run `f` on the clipboard data of `format`, locked. `None` if it isn't there.
fn with_data<T>(format: u32, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
    // SAFETY: the clipboard is open (callers hold `Open`). The handle belongs to the clipboard
    // and is only read while locked; `GlobalSize` bounds the slice.
    unsafe {
        let handle: HANDLE = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let data = GlobalLock(handle).cast::<u8>();
        if data.is_null() {
            return None;
        }
        let result = f(std::slice::from_raw_parts(data, GlobalSize(handle)));
        GlobalUnlock(handle);
        Some(result)
    }
}

fn is_marked_secret() -> bool {
    if SECRET_IF_PRESENT
        .iter()
        .any(|name| is_available(format_id(name)))
    {
        return true;
    }
    SECRET_IF_ZERO.iter().any(|name| {
        let format = format_id(name);
        // Fail closed: a mark that is there but can't be read as a DWORD counts as secret
        // (review 2026-12-16, Puku P4/P6). Only a readable non-zero value means "not secret".
        is_available(format)
            && with_data(format, |bytes| match bytes.get(..4) {
                Some(value) => value == [0, 0, 0, 0],
                None => true,
            })
            .unwrap_or(true)
    })
}

/// The text, if there is any. At most `MAX_CLIPBOARD_BYTES + 1` UTF-16 units are read, so
/// `outgoing` sees a too-large text as too large without this machine copying megabytes first.
/// (Each unit is at least one UTF-8 byte, so a cut text is always over the limit: possibly far
/// over, for text outside the Basic Multilingual Plane; it is refused either way.)
fn unicode_text() -> Option<String> {
    let format = u32::from(CF_UNICODETEXT);
    if !is_available(format) {
        return None;
    }
    with_data(format, |bytes| {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|&unit| unit != 0)
            // Each UTF-16 unit is at least one byte of UTF-8.
            .take(MAX_CLIPBOARD_BYTES + 1)
            .collect();
        String::from_utf16_lossy(&units)
    })
}

/// The file name of the program that owns the clipboard, e.g. `KeePass.exe`.
fn owner_app() -> Option<String> {
    // SAFETY: plain calls; the process handle is closed before returning.
    unsafe {
        let window = GetClipboardOwner();
        if window.is_null() {
            return None;
        }
        let mut process_id = 0;
        GetWindowThreadProcessId(window, &mut process_id);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..size as usize]);
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }
}

/// Test helpers, public so the integration tests can plant a secret mark.
#[doc(hidden)]
pub mod testing {
    use super::*;

    /// Put `text` on the clipboard with the mark `mark` holding the number `value`.
    pub fn write_with_mark(text: &str, mark: &str, value: u32) -> Result<(), String> {
        write_with_raw_mark(text, mark, &value.to_le_bytes())
    }

    /// Put `text` on the clipboard with the mark `mark` holding exactly `bytes`.
    pub fn write_with_raw_mark(text: &str, mark: &str, bytes: &[u8]) -> Result<(), String> {
        WindowsClipboard.write(text)?;
        let _open = Open::new()?;
        // SAFETY: as in `write`: allocated, filled while locked, handed to the clipboard or
        // freed.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let target = GlobalLock(memory).cast::<u8>();
            if memory.is_null() || target.is_null() {
                return Err("out of memory".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            GlobalUnlock(memory);
            if SetClipboardData(format_id(mark), memory).is_null() {
                GlobalFree(memory);
                return Err("could not set the mark".into());
            }
        }
        Ok(())
    }
}
