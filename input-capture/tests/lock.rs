//! D-64: reading whether this PC is locked. Run from the logged-in, unlocked session (as
//! `cargo test` is when typed at the PC).

#[cfg(windows)]
#[test]
fn this_unlocked_session_reads_as_unlocked() {
    assert!(
        !input_capture::is_locked(),
        "run from an unlocked desktop session"
    );
}
