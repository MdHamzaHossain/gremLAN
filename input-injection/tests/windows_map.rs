//! Tests for `input-injection/src/windows_map.rs`: the translator's output, as Windows actions.

use gremlan_proto::{Axis, Event, State};
use input_capture::scancode::WindowsKey;
use input_injection::translate::Translator;
use input_injection::windows_map::{actions, Action, MouseButton};

const KEY_A: u16 = 30;
const KEY_POWER: u16 = 116;
const KEY_WAKEUP: u16 = 143;
const BTN_LEFT: u16 = 0x110;
const BTN_SIDE: u16 = 0x113;

fn run(events: &[Event]) -> Vec<Action> {
    let mut translator = Translator::new();
    events
        .iter()
        .flat_map(|event| actions(&translator.translate(*event)))
        .collect()
}

#[test]
fn a_key_press_and_release_are_the_same_scan_code_down_then_up() {
    let a = WindowsKey::Scan {
        scan: 0x1e,
        extended: false,
    };
    assert_eq!(
        run(&[
            Event::Key {
                key: KEY_A,
                state: State::Pressed
            },
            Event::Key {
                key: KEY_A,
                state: State::Released
            },
        ]),
        [
            Action::Key { key: a, up: false },
            Action::Key { key: a, up: true }
        ]
    );
}

#[test]
fn buttons_map_and_the_two_side_button_names_each_give_one_windows_button() {
    let press = |button| Event::Button {
        button,
        state: State::Pressed,
    };
    assert_eq!(
        run(&[press(BTN_LEFT)]),
        [Action::Button {
            button: MouseButton::Left,
            up: false
        }]
    );
    assert_eq!(
        run(&[press(BTN_SIDE)]),
        [Action::Button {
            button: MouseButton::Back,
            up: false
        }]
    );
    // 0x117 (BTN_TASK) has no Windows button: nothing is sent, and its release neither.
    assert_eq!(run(&[press(0x117)]), []);
}

#[test]
fn one_report_of_motion_is_one_move() {
    assert_eq!(
        run(&[Event::Motion { dx: 5.0, dy: -3.0 }]),
        [Action::MoveBy { dx: 5, dy: -3 }]
    );
}

/// Fractions are carried by the translator, so slow movement still arrives.
#[test]
fn slow_motion_adds_up_across_events() {
    let moves = run(&[Event::Motion { dx: 0.4, dy: 0.0 }; 5]);
    let total: i32 = moves
        .iter()
        .map(|a| match a {
            Action::MoveBy { dx, .. } => *dx,
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(total, 2);
}

/// Each notch is one wheel action of 120, not two (the whole-notch copy is ignored).
#[test]
fn a_notch_scrolls_once_and_the_fine_values_pass_through() {
    assert_eq!(
        run(&[Event::Scroll {
            axis: Axis::Vertical,
            value: 120
        }]),
        [Action::Wheel {
            horizontal: false,
            delta: 120
        }]
    );
    assert_eq!(
        run(&[Event::Scroll {
            axis: Axis::Horizontal,
            value: -30
        }]),
        [Action::Wheel {
            horizontal: true,
            delta: -30
        }]
    );
}

/// Deny: power and wake keys, and a release of something never pressed, send nothing.
#[test]
fn keys_that_must_never_be_sent_send_nothing() {
    for key in [KEY_POWER, KEY_WAKEUP] {
        assert_eq!(
            run(&[Event::Key {
                key,
                state: State::Pressed
            }]),
            [],
            "key {key}"
        );
        assert_eq!(
            run(&[Event::Key {
                key,
                state: State::Released
            }]),
            [],
            "key {key}"
        );
    }
}

/// Leaving or releasing everything lifts every held key, so nothing stays down on Windows.
#[test]
fn leaving_releases_what_is_held() {
    let a = WindowsKey::Scan {
        scan: 0x1e,
        extended: false,
    };
    assert_eq!(
        run(&[
            Event::Key {
                key: KEY_A,
                state: State::Pressed
            },
            Event::ReleaseAll
        ]),
        [
            Action::Key { key: a, up: false },
            Action::Key { key: a, up: true }
        ]
    );
}
