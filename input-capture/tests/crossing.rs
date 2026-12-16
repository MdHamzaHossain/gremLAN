//! Tests for `input-capture/src/crossing.rs`.

use gremlan_proto::{Edge, State};
use input_capture::crossing::{Crossing, Focus, HoldKeys, Rect, Transition};

/// A 1920x1080 PC whose right edge leads to a 1920x1080 laptop.
fn pc_with_laptop_on_the_right() -> Crossing {
    Crossing::new(
        Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        Edge::Right,
    )
    .unwrap()
}

#[test]
fn moving_inside_the_screen_stays_local() {
    let mut crossing = pc_with_laptop_on_the_right();
    assert_eq!(crossing.on_local_position(1918, 500), None);
    assert_eq!(crossing.on_local_position(0, 500), None); // the other edge leads nowhere
    assert_eq!(crossing.focus(), Focus::Local);
}

#[test]
fn touching_the_exit_edge_crosses_and_enters_from_the_opposite_edge() {
    let mut crossing = pc_with_laptop_on_the_right();
    assert_eq!(
        crossing.on_local_position(1919, 500),
        Some(Transition::ToRemote { edge: Edge::Left })
    );
    assert_eq!(crossing.focus(), Focus::Remote);
}

#[test]
fn local_positions_are_ignored_while_remote() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.on_local_position(1919, 500);
    assert_eq!(crossing.on_local_position(1919, 500), None);
}

#[test]
fn pushing_back_past_the_entry_edge_returns_at_the_same_height() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.on_local_position(1919, 540);
    assert_eq!(
        crossing.on_remote_motion(-1.0, 0.0),
        Some(Transition::ToLocal { x: 1918, y: 540 })
    );
    assert_eq!(crossing.focus(), Focus::Local);
}

#[test]
fn moving_away_from_the_entry_edge_stays_remote() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.on_local_position(1919, 540);
    assert_eq!(crossing.on_remote_motion(300.0, 0.0), None);
    assert_eq!(crossing.on_remote_motion(-299.5, 0.0), None);
    // 0.5 px from the edge: one more pixel left goes back.
    assert!(crossing.on_remote_motion(-1.0, 0.0).is_some());
}

#[test]
fn the_estimate_stops_at_the_far_remote_edge() {
    // The remote cursor can't go past its right edge, so a big push right then a small push left
    // must not need the whole distance back.
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.on_local_position(1919, 540);
    assert_eq!(crossing.on_remote_motion(10_000.0, 0.0), None);
    assert_eq!(crossing.on_remote_motion(-1918.0, 0.0), None);
    assert!(crossing.on_remote_motion(-2.0, 0.0).is_some());
}

#[test]
fn hotkey_toggles_both_ways() {
    let mut crossing = pc_with_laptop_on_the_right();
    assert!(matches!(
        crossing.on_hotkey(),
        Some(Transition::ToRemote { edge: Edge::Left })
    ));
    assert_eq!(crossing.focus(), Focus::Remote);
    assert!(matches!(
        crossing.on_hotkey(),
        Some(Transition::ToLocal { .. })
    ));
    assert_eq!(crossing.focus(), Focus::Local);
}

#[test]
fn disconnect_always_brings_input_back() {
    let mut crossing = pc_with_laptop_on_the_right();
    assert_eq!(crossing.on_disconnect(), None);
    crossing.on_local_position(1919, 10);
    assert!(matches!(
        crossing.on_disconnect(),
        Some(Transition::ToLocal { .. })
    ));
    assert_eq!(crossing.focus(), Focus::Local);
}

#[test]
fn returning_lands_inside_the_screen_so_it_does_not_bounce_straight_back() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.on_local_position(1919, 1079);
    let Some(Transition::ToLocal { x, y }) = crossing.on_remote_motion(-5.0, 0.0) else {
        panic!("expected return");
    };
    assert_eq!(crossing.on_local_position(x, y), None);
    assert!((0..1080).contains(&y));
}

#[test]
fn a_monitor_left_of_the_main_one_with_negative_coordinates_works() {
    // Two monitors: -1920..1920 wide. Left edge leads to the laptop.
    let mut crossing = Crossing::new(
        Rect {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        Rect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 768,
        },
        Edge::Left,
    )
    .unwrap();
    assert_eq!(crossing.on_local_position(-1919, 540), None);
    assert_eq!(
        crossing.on_local_position(-1920, 540),
        Some(Transition::ToRemote { edge: Edge::Right })
    );
    // Entered on the laptop's right edge; pushing right goes back.
    assert_eq!(
        crossing.on_remote_motion(1.0, 0.0),
        Some(Transition::ToLocal { x: -1919, y: 540 })
    );
}

#[test]
fn different_screen_sizes_keep_the_position_in_proportion() {
    let mut crossing = Crossing::new(
        Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        },
        Rect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 768,
        },
        Edge::Right,
    )
    .unwrap();
    crossing.on_local_position(2559, 720); // halfway down
                                           // Halfway down there, then straight back: lands exactly where it left.
    assert_eq!(
        crossing.on_remote_motion(-1.0, 0.0),
        Some(Transition::ToLocal { x: 2558, y: 720 })
    );
}

// ---------------- screen sizes that can't be real are refused
// The remote size will come over the network, so it must not be able to panic or overflow the
// sender (found by Puku, reviews/puku-proto-decoder.md P1, P2, P5).

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn an_empty_or_inside_out_screen_is_refused() {
    let good = rect(0, 0, 1920, 1080);
    for bad in [
        rect(0, 0, 0, 0),
        rect(0, 0, 1, 1080),
        rect(0, 0, 1920, 1),
        rect(100, 0, 50, 1080),
        rect(0, 500, 1920, 100),
    ] {
        assert!(
            Crossing::new(good, bad, Edge::Right).is_none(),
            "remote {bad:?}"
        );
        assert!(
            Crossing::new(bad, good, Edge::Right).is_none(),
            "local {bad:?}"
        );
    }
}

#[test]
fn a_screen_with_extreme_coordinates_is_refused() {
    let good = rect(0, 0, 1920, 1080);
    for bad in [
        rect(i32::MIN, 0, i32::MAX, 1080),
        rect(0, 0, i32::MAX, 1080),
        rect(i32::MAX - 10, 0, i32::MAX, 1080),
        rect(0, i32::MIN, 1920, 0),
    ] {
        assert!(
            Crossing::new(good, bad, Edge::Right).is_none(),
            "remote {bad:?}"
        );
        assert!(
            Crossing::new(bad, good, Edge::Right).is_none(),
            "local {bad:?}"
        );
    }
}

#[test]
fn the_smallest_and_largest_allowed_screens_work_both_ways() {
    let mut small = Crossing::new(rect(0, 0, 1920, 1080), rect(0, 0, 2, 2), Edge::Right).unwrap();
    small.on_local_position(1919, 0);
    assert_eq!(small.on_remote_motion(1.0, 1.0), None);
    assert!(small.on_remote_motion(-5.0, 0.0).is_some());

    let max = input_capture::crossing::MAX_SCREEN_SIDE;
    let mut large =
        Crossing::new(rect(-max, -max, 0, 0), rect(0, 0, max, max), Edge::Left).unwrap();
    large.on_local_position(-max, -1);
    assert_eq!(large.on_remote_motion(-1.0, 0.0), None);
    assert!(large.on_remote_motion(10.0, 0.0).is_some());
}

// ---------------- hold keys (D-32)

const LEFT_CTRL: u16 = 29;
const LEFT_SHIFT: u16 = 42;
const G: u16 = 34;

fn with_hold(exit: &[u16], back: &[u16]) -> Crossing {
    pc_with_laptop_on_the_right().with_hold_keys(&HoldKeys {
        exit: exit.to_vec(),
        back: back.to_vec(),
    })
}

#[test]
fn an_edge_that_needs_keys_does_not_cross_without_them() {
    let mut crossing = with_hold(&[LEFT_CTRL, LEFT_SHIFT], &[]);
    assert_eq!(crossing.on_local_position(1919, 500), None);
    crossing.on_key(LEFT_CTRL, State::Pressed); // only one of the two
    assert_eq!(crossing.on_local_position(1919, 500), None);
    assert_eq!(crossing.focus(), Focus::Local);
}

#[test]
fn an_edge_that_needs_keys_crosses_while_all_are_held_with_others() {
    let mut crossing = with_hold(&[LEFT_CTRL, LEFT_SHIFT], &[]);
    crossing.on_key(LEFT_SHIFT, State::Pressed);
    crossing.on_key(G, State::Pressed); // an extra key doesn't stop it
    crossing.on_key(LEFT_CTRL, State::Pressed);
    assert_eq!(
        crossing.on_local_position(1919, 500),
        Some(Transition::ToRemote { edge: Edge::Left })
    );
}

#[test]
fn releasing_a_hold_key_stops_crossing_again() {
    let mut crossing = with_hold(&[LEFT_CTRL], &[]);
    crossing.on_key(LEFT_CTRL, State::Pressed);
    crossing.on_key(LEFT_CTRL, State::Released);
    assert_eq!(crossing.on_local_position(1919, 500), None);
}

#[test]
fn coming_back_follows_the_remote_machines_keys_not_this_ones() {
    // This PC crosses on touch; the laptop wants Ctrl to leave it.
    let mut crossing = with_hold(&[], &[LEFT_CTRL]);
    assert!(crossing.on_local_position(1919, 540).is_some());
    // Without Ctrl the estimate stops at the laptop's edge, like its cursor.
    assert_eq!(crossing.on_remote_motion(-50.0, 0.0), None);
    assert_eq!(crossing.focus(), Focus::Remote);
    crossing.on_key(LEFT_CTRL, State::Pressed);
    assert_eq!(
        crossing.on_remote_motion(-1.0, 0.0),
        Some(Transition::ToLocal { x: 1918, y: 540 })
    );
}

#[test]
fn an_auto_remote_returns_on_touch_even_if_this_machine_needs_keys() {
    let mut crossing = with_hold(&[LEFT_CTRL], &[]);
    crossing.on_key(LEFT_CTRL, State::Pressed);
    assert!(crossing.on_local_position(1919, 540).is_some());
    crossing.on_key(LEFT_CTRL, State::Released);
    assert!(crossing.on_remote_motion(-1.0, 0.0).is_some());
}

#[test]
fn reset_forgets_held_keys() {
    let mut crossing = with_hold(&[LEFT_CTRL], &[]);
    crossing.on_key(LEFT_CTRL, State::Pressed);
    crossing.reset_keys();
    assert_eq!(crossing.on_local_position(1919, 500), None);
}

#[test]
fn the_hotkey_crosses_whatever_the_hold_keys() {
    let mut crossing = with_hold(&[LEFT_CTRL], &[LEFT_CTRL]);
    assert!(matches!(
        crossing.on_hotkey(),
        Some(Transition::ToRemote { .. })
    ));
    assert!(matches!(
        crossing.on_hotkey(),
        Some(Transition::ToLocal { .. })
    ));
}

/// D-58, found by Hamza 2026-12-16: while the laptop's user is asked to extend, every push at
/// the edge crossed, was sent back, and the cursor jumped between the screen's middle and the
/// edge. Paused, neither the edge nor the hotkey crosses; unpaused, both do again.
#[test]
fn a_paused_crossing_stays_here_until_unpaused() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.set_paused(true);
    assert_eq!(crossing.on_local_position(1919, 500), None);
    assert_eq!(crossing.on_hotkey(), None);
    assert_eq!(crossing.focus(), Focus::Local);
    crossing.set_paused(false);
    assert!(matches!(
        crossing.on_local_position(1919, 500),
        Some(Transition::ToRemote { .. })
    ));
    // pausing doesn't trap input on the remote side: the hotkey still comes back
    crossing.set_paused(true);
    assert!(matches!(
        crossing.on_hotkey(),
        Some(Transition::ToLocal { .. })
    ));
}

/// D-64: the PC's mouse hook still sees the mouse on Windows' lock screen (Hamza's test). While
/// the PC is locked, input comes back here and nothing crosses, by edge or hotkey.
#[test]
fn a_locked_pc_brings_input_back_and_stays_here_until_unlocked() {
    let mut crossing = pc_with_laptop_on_the_right();
    assert!(crossing.on_hotkey().is_some());
    assert_eq!(crossing.focus(), Focus::Remote);
    assert!(matches!(
        crossing.set_locked(true),
        Some(Transition::ToLocal { .. })
    ));
    assert_eq!(crossing.focus(), Focus::Local);
    assert_eq!(crossing.on_local_position(1919, 500), None);
    assert_eq!(crossing.on_hotkey(), None);
    assert_eq!(crossing.set_locked(true), None, "already here");
    assert_eq!(crossing.set_locked(false), None);
    assert!(crossing.on_hotkey().is_some(), "unlocked: crosses again");
}

/// The lock and the laptop's pause (D-59) are separate: lifting one leaves the other.
#[test]
fn unlocking_does_not_lift_the_laptops_pause_nor_the_other_way() {
    let mut crossing = pc_with_laptop_on_the_right();
    crossing.set_paused(true);
    crossing.set_locked(true);
    crossing.set_locked(false);
    assert_eq!(crossing.on_hotkey(), None, "still paused by the laptop");
    crossing.set_locked(true);
    crossing.set_paused(false);
    assert_eq!(crossing.on_local_position(1919, 500), None, "still locked");
    crossing.set_locked(false);
    assert!(crossing.on_local_position(1919, 500).is_some());
}
