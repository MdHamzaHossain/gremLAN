//! Tests for `input-capture/src/crossing.rs`.

use gremlan_proto::Edge;
use input_capture::crossing::{Crossing, Focus, Rect, Transition};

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
        Transition::ToRemote { edge: Edge::Left }
    ));
    assert_eq!(crossing.focus(), Focus::Remote);
    assert!(matches!(crossing.on_hotkey(), Transition::ToLocal { .. }));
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
    );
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
    );
    crossing.on_local_position(2559, 720); // halfway down
                                           // Halfway down there, then straight back: lands exactly where it left.
    assert_eq!(
        crossing.on_remote_motion(-1.0, 0.0),
        Some(Transition::ToLocal { x: 2558, y: 720 })
    );
}
