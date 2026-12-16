//! Moving among several screens (D-78, D-79): edges, laptop to laptop, the cycle and home keys,
//! and what must never be entered.

use gremlan_proto::{Edge, State};
use input_capture::crossing::Rect;
use input_capture::layout::{Layout, PC};
use input_capture::walk::{Step, Walk};

fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
    Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

const A: usize = 1;
const B: usize = 2;
const LEFT_CTRL: u16 = 29;

/// PC 1920x1080; laptop A right of it (y 200..968); laptop B right of A (y 0..800).
fn desk() -> Walk {
    let mut layout = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    assert_eq!(layout.add(rect(1920, 200, 1366, 768)), Ok(A));
    assert_eq!(layout.add(rect(3286, 0, 1280, 800)), Ok(B));
    Walk::new(layout)
}

#[test]
fn the_pc_edge_leads_into_the_laptop_touching_it() {
    let mut walk = desk();
    assert_eq!(walk.on_local_position(1000, 500), None);
    assert_eq!(
        walk.on_local_position(1919, 500),
        Some(Step::Enter {
            to: A,
            edge: Edge::Left
        })
    );
    assert_eq!(walk.on(), A);
}

#[test]
fn laptop_to_laptop_and_back_home() {
    let mut walk = desk();
    walk.on_local_position(1919, 500).unwrap();
    // Across A (1366 wide) and out of its right edge into B.
    assert_eq!(
        walk.on_remote_motion(1366.0, 0.0),
        Some(Step::Switch {
            from: A,
            to: B,
            edge: Edge::Left
        })
    );
    // Back left out of B into A, then out of A into the PC, one pixel inside its right edge.
    assert!(matches!(
        walk.on_remote_motion(-1.0, 0.0),
        Some(Step::Switch { from: B, to: A, .. })
    ));
    assert_eq!(
        walk.on_remote_motion(-1366.0, 0.0),
        Some(Step::Home {
            from: A,
            x: 1918,
            y: 500
        })
    );
    assert_eq!(walk.on(), PC);
}

/// Deny: an edge with nothing past it is a wall, on the PC and on a laptop.
#[test]
fn edges_that_lead_nowhere_are_walls() {
    let mut walk = desk();
    assert_eq!(walk.on_local_position(1919, 100), None, "above A");
    assert_eq!(walk.on_local_position(0, 500), None, "left of the PC");
    walk.on_local_position(1919, 500).unwrap();
    assert_eq!(walk.on_remote_motion(0.0, -2000.0), None, "above A");
    assert_eq!(walk.on_remote_motion(0.0, 5000.0), None, "below A");
    assert_eq!(walk.on(), A);
    // The estimate stopped at A's bottom edge: B's rows end at 800, A's at 968, so a move right
    // at A's bottom finds no B and stops too.
    assert_eq!(walk.on_remote_motion(5000.0, 0.0), None);
    assert_eq!(walk.on(), A);
}

/// Each screen's leave keys: the PC's own to leave the PC, a laptop's to leave that laptop.
#[test]
fn leave_keys_are_needed_on_the_screen_being_left() {
    let mut walk = desk();
    walk.set_leave_keys(PC, &[LEFT_CTRL]);
    assert_eq!(walk.on_local_position(1919, 500), None, "PC keys not held");
    walk.on_key(LEFT_CTRL, State::Pressed);
    assert!(walk.on_local_position(1919, 500).is_some());
    walk.on_key(LEFT_CTRL, State::Released);
    walk.set_leave_keys(A, &[LEFT_CTRL]);
    assert_eq!(
        walk.on_remote_motion(-5000.0, 0.0),
        None,
        "A's keys not held"
    );
    assert_eq!(walk.on(), A);
    walk.on_key(LEFT_CTRL, State::Pressed);
    assert!(matches!(
        walk.on_remote_motion(-1.0, 0.0),
        Some(Step::Home { from: A, .. })
    ));
}

#[test]
fn the_cycle_key_goes_through_every_laptop_then_home() {
    let mut walk = desk();
    assert_eq!(
        walk.on_cycle(),
        Some(Step::Enter {
            to: A,
            edge: Edge::Left
        })
    );
    assert!(matches!(
        walk.on_cycle(),
        Some(Step::Switch { from: A, to: B, .. })
    ));
    assert!(matches!(walk.on_cycle(), Some(Step::Home { from: B, .. })));
    assert_eq!(walk.on(), PC);
}

/// The home key: one press from any laptop; nothing to do on the PC.
#[test]
fn the_home_key_comes_back_in_one_press() {
    let mut walk = desk();
    assert_eq!(walk.on_home(), None);
    walk.on_cycle();
    walk.on_cycle();
    assert_eq!(walk.on(), B);
    assert!(matches!(walk.on_home(), Some(Step::Home { from: B, .. })));
    assert_eq!(walk.on(), PC);
}

/// Deny: a paused laptop (grant ran out, locked, being asked) is not entered by edge or cycle,
/// and the walk through it to the next one stops at the wall.
#[test]
fn a_paused_laptop_is_never_entered() {
    let mut walk = desk();
    walk.set_paused(A, true);
    assert_eq!(walk.on_local_position(1919, 500), None);
    assert!(matches!(walk.on_cycle(), Some(Step::Enter { to: B, .. })));
    // From B, leaving left would reach A: paused, so it's a wall.
    assert_eq!(walk.on_remote_motion(-5000.0, 0.0), None);
    assert_eq!(walk.on(), B);
    walk.set_paused(A, false);
    assert!(matches!(
        walk.on_remote_motion(-1.0, 0.0),
        Some(Step::Switch { from: B, to: A, .. })
    ));
}

/// Deny: a laptop whose connection ended brings input home and is never entered again.
#[test]
fn a_disconnected_laptop_brings_input_home_and_stays_out() {
    let mut walk = desk();
    walk.on_local_position(1919, 500).unwrap();
    assert!(matches!(
        walk.on_disconnect(A),
        Some(Step::Home { from: A, .. })
    ));
    assert_eq!(walk.on_local_position(1919, 500), None);
    assert!(matches!(walk.on_cycle(), Some(Step::Enter { to: B, .. })));
    assert_eq!(walk.on_disconnect(A), None, "already out");
}

/// D-64 carried over: the locked PC brings input home and nothing crosses until unlocked.
#[test]
fn while_the_pc_is_locked_nothing_crosses() {
    let mut walk = desk();
    walk.on_cycle();
    assert!(matches!(
        walk.set_locked(true),
        Some(Step::Home { from: A, .. })
    ));
    assert_eq!(walk.on_local_position(1919, 500), None);
    assert_eq!(walk.on_cycle(), None);
    assert_eq!(walk.set_locked(false), None);
    assert!(walk.on_local_position(1919, 500).is_some());
}

/// One laptop (`control <address>`) keeps v1's `Crossing` behaviour, spoken as steps for screen 1.
#[test]
fn one_laptop_is_crossing_as_steps() {
    use input_capture::crossing::Crossing;
    use input_capture::walk::{Mover, ONLY};

    let crossing = Crossing::new(rect(0, 0, 1920, 1080), rect(0, 0, 1366, 768), Edge::Right);
    let mut mover = Mover::One(crossing.unwrap());
    assert_eq!(mover.on(), PC);
    assert_eq!(
        mover.on_local_position(1919, 540),
        Some(Step::Enter {
            to: ONLY,
            edge: Edge::Left
        })
    );
    assert_eq!(mover.on(), ONLY);
    // Home from screen 1, at the proportional height (v1 maps the edge in proportion).
    assert!(matches!(
        mover.on_home(),
        Some(Step::Home {
            from: ONLY,
            x: 1918,
            ..
        })
    ));
    assert!(matches!(
        mover.on_switch(),
        Some(Step::Enter { to: ONLY, .. })
    ));
    assert_eq!(mover.on_disconnect(2), None, "no screen 2");
    assert!(matches!(
        mover.on_disconnect(ONLY),
        Some(Step::Home { from: ONLY, .. })
    ));
    mover.set_paused(ONLY, true);
    assert_eq!(mover.on_local_position(1919, 540), None);
}

/// Several laptops: the switch key is the cycle, the home key goes home.
#[test]
fn many_laptops_switch_by_cycling() {
    use input_capture::walk::Mover;

    let mut mover = Mover::Many(desk());
    assert!(matches!(mover.on_switch(), Some(Step::Enter { to: A, .. })));
    assert!(matches!(
        mover.on_switch(),
        Some(Step::Switch { to: B, .. })
    ));
    assert!(matches!(mover.on_home(), Some(Step::Home { from: B, .. })));
}
