//! Tests for the lock rule in `src/lock.rs`: when "unlocked" may be believed.

use gremlan::lock::{is_silent_locker, verdict, DesktopLock::*, Verdict, SILENT_LOCKERS};

#[test]
fn a_desktop_that_reports_its_lock_is_believed() {
    for allow in [false, true] {
        assert_eq!(verdict(false, UsesHint, false, allow), Verdict::Unlocked);
        assert_eq!(verdict(false, Says(false), false, allow), Verdict::Unlocked);
    }
}

#[test]
fn a_desktop_that_cannot_say_counts_as_locked_until_its_user_accepts_that() {
    assert_eq!(verdict(false, Unknown, false, false), Verdict::CannotTell);
    assert_eq!(verdict(false, Unknown, false, true), Verdict::Unlocked);
}

#[test]
fn anyone_saying_locked_wins_even_where_the_user_accepted_the_risk() {
    for allow in [false, true] {
        for desktop in [UsesHint, Says(false), Says(true), Unknown] {
            assert_eq!(verdict(true, desktop, false, allow), Verdict::Locked);
            assert_eq!(verdict(false, desktop, true, allow), Verdict::Locked);
        }
        assert_eq!(verdict(false, Says(true), false, allow), Verdict::Locked);
    }
}

#[test]
fn silent_lockers_are_known_by_their_exact_process_name() {
    for name in SILENT_LOCKERS {
        assert!(is_silent_locker(&format!("{name}\n")));
        assert!(
            name.len() <= 15,
            "the kernel cuts process names at 15 bytes"
        );
    }
    for name in ["", "sway", "swaylockd", "my-i3lock", "xscreensaver"] {
        assert!(!is_silent_locker(name), "{name}");
    }
}
