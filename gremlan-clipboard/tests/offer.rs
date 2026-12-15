//! What a Linux clipboard offer means (`gremlan-clipboard/src/offer.rs`).

use gremlan_clipboard::offer::{is_secret, text_format};

fn offered(formats: &[&str]) -> Vec<String> {
    formats.iter().map(|f| f.to_string()).collect()
}

#[test]
fn the_best_text_format_is_chosen() {
    let firefox = offered(&["text/html", "text/plain", "text/plain;charset=utf-8"]);
    assert_eq!(text_format(&firefox), Some("text/plain;charset=utf-8"));
    let x11 = offered(&["TARGETS", "STRING", "UTF8_STRING"]);
    assert_eq!(text_format(&x11), Some("UTF8_STRING"));
    assert_eq!(text_format(&offered(&["text/plain"])), Some("text/plain"));
}

#[test]
fn a_copy_with_no_text_has_no_text_format() {
    assert_eq!(text_format(&offered(&["image/png", "STRING"])), None);
    assert_eq!(text_format(&[]), None);
}

#[test]
fn a_password_managers_mark_makes_a_copy_secret() {
    let keepassxc = offered(&["text/plain", "x-kde-passwordManagerHint"]);
    assert!(is_secret(&keepassxc));
    assert!(is_secret(&offered(&["X-KDE-PASSWORDMANAGERHINT"])));
    assert!(!is_secret(&offered(&[
        "text/plain;charset=utf-8",
        "text/html"
    ])));
}

/// Review 2026-12-16 (Puku M-1): the portal reads the format by the exact name the owner offered.
#[test]
fn the_format_is_read_with_the_owners_spelling() {
    let offered = offered(&["text/plain;charset=UTF-8"]);
    assert_eq!(text_format(&offered), Some("text/plain;charset=UTF-8"));
}

/// Review 2026-12-16 (Puku M-2): a paste of our text is answered only for a text format.
#[test]
fn only_text_formats_are_served() {
    use gremlan_clipboard::offer::is_text_format;
    assert!(is_text_format("text/plain;charset=utf-8"));
    assert!(is_text_format("UTF8_STRING"));
    assert!(!is_text_format("image/png"));
    assert!(!is_text_format("x-kde-passwordManagerHint"));
}
