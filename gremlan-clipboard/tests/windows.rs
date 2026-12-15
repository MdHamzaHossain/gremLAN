//! The Windows clipboard backend against this PC's real clipboard. Ignored by default because it
//! changes the clipboard; run with `cargo test -p gremlan-clipboard --test windows -- --ignored`.
//! It puts the text that was there back at the end (anything that wasn't text is lost).
#![cfg(windows)]

use gremlan_clipboard::{outgoing, windows_testing, Clipboard, WindowsClipboard};
use gremlan_proto::{NoClipboard, MAX_CLIPBOARD_BYTES};

#[test]
#[ignore = "changes this PC's real clipboard"]
fn text_round_trips_secret_marks_are_seen_and_big_text_is_refused() {
    let mut clipboard = WindowsClipboard;
    let before = clipboard.read().unwrap().text;

    let text = "gremLAN test ক 🐸\r\nline two";
    clipboard.write(text).unwrap();
    let read = clipboard.read().unwrap();
    assert_eq!(read.text.as_deref(), Some(text));
    assert!(!read.sensitive);

    for (mark, value) in [
        ("ExcludeClipboardContentFromMonitorProcessing", 1),
        ("Clipboard Viewer Ignore", 1),
        ("CanIncludeInClipboardHistory", 0),
        ("CanUploadToCloudClipboard", 0),
    ] {
        windows_testing::write_with_mark("hunter2", mark, value).unwrap();
        let read = clipboard.read().unwrap();
        assert_eq!(read.text.as_deref(), Some("hunter2"), "{mark}");
        assert!(read.sensitive, "{mark} = {value} should count as secret");
        assert_eq!(outgoing(&read, &[]), Err(NoClipboard::Sensitive));
    }
    // A mark whose value can't be read as a DWORD still counts as secret (fail closed; review
    // 2026-12-16, Puku P4/P6).
    windows_testing::write_with_raw_mark("hunter2", "CanIncludeInClipboardHistory", &[0, 0])
        .unwrap();
    assert!(clipboard.read().unwrap().sensitive);
    // "may go in history" is not a secret mark
    windows_testing::write_with_mark("fine", "CanIncludeInClipboardHistory", 1).unwrap();
    assert!(!clipboard.read().unwrap().sensitive);

    clipboard
        .write(&"x".repeat(MAX_CLIPBOARD_BYTES + 1000))
        .unwrap();
    let read = clipboard.read().unwrap();
    assert_eq!(
        read.text.as_ref().map(String::len),
        Some(MAX_CLIPBOARD_BYTES + 1)
    );
    assert_eq!(outgoing(&read, &[]), Err(NoClipboard::TooLarge));

    if let Some(before) = before {
        clipboard.write(&before).unwrap();
    }
}
