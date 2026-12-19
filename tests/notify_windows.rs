//! Windows notifications: text is cut to what Windows takes, and a real one is accepted.
#![cfg(windows)]

use gremlan::notify::{wide, Notifier};

#[test]
fn text_is_cut_to_fit_and_always_ends_in_nul() {
    assert_eq!(wide::<4>("ab"), [97, 98, 0, 0]);
    assert_eq!(wide::<4>("abcdef"), [97, 98, 99, 0]);
    assert_eq!(wide::<1>("abc"), [0]);
}

/// A character of two units is kept whole or left out, never cut in half.
#[test]
fn a_wide_character_is_never_split() {
    assert_eq!(wide::<4>("ab🐸"), [97, 98, 0, 0]);
    assert_eq!(wide::<5>("ab🐸"), [97, 98, 0xD83D, 0xDC38, 0]);
}

/// Shows two real notifications: `cargo test --test notify_windows -- --ignored`.
#[test]
#[ignore = "shows notifications on this screen"]
fn windows_takes_a_notification_and_its_replacement() {
    let notifier = Notifier::start();
    notifier.notify("Controlled by DESK-PC", "A test.").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    notifier.notify("Control ended", "A test.").unwrap();
}
