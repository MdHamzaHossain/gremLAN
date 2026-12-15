//! Tests for `input-injection/src/translate.rs`.

use gremlan_proto::{Axis, Edge, Event, State};
use input_injection::translate::{
    RawEvent, Translator, EV_KEY, EV_REL, EV_SYN, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL,
    REL_WHEEL_HI_RES, REL_X, REL_Y, SYN_REPORT,
};

const KEY_A: u16 = 30;
const KEY_LEFTSHIFT: u16 = 42;
const BTN_LEFT: u16 = 0x110;

fn raw(kind: u16, code: u16, value: i32) -> RawEvent {
    RawEvent { kind, code, value }
}

fn sync() -> RawEvent {
    raw(EV_SYN, SYN_REPORT, 0)
}

fn key(key: u16, state: State) -> Event {
    Event::Key { key, state }
}

// ---------------- motion

#[test]
fn whole_pixel_motion_is_written_then_synced() {
    let mut translator = Translator::new();
    assert_eq!(
        translator.translate(Event::Motion { dx: 5.0, dy: -3.0 }),
        vec![raw(EV_REL, REL_X, 5), raw(EV_REL, REL_Y, -3), sync()]
    );
}

#[test]
fn zero_motion_writes_nothing() {
    let mut translator = Translator::new();
    assert!(translator
        .translate(Event::Motion { dx: 0.0, dy: 0.0 })
        .is_empty());
}

#[test]
fn fractions_of_a_pixel_add_up_instead_of_being_lost() {
    let mut translator = Translator::new();
    assert!(translator
        .translate(Event::Motion { dx: 0.4, dy: 0.0 })
        .is_empty());
    assert!(translator
        .translate(Event::Motion { dx: 0.4, dy: 0.0 })
        .is_empty());
    assert_eq!(
        translator.translate(Event::Motion { dx: 0.4, dy: 0.0 }),
        vec![raw(EV_REL, REL_X, 1), sync()]
    );
}

#[test]
fn negative_fractions_add_up_too() {
    let mut translator = Translator::new();
    translator.translate(Event::Motion { dx: -0.6, dy: 0.0 });
    assert_eq!(
        translator.translate(Event::Motion { dx: -0.6, dy: 0.0 }),
        vec![raw(EV_REL, REL_X, -1), sync()]
    );
}

#[test]
fn the_largest_allowed_motion_fits() {
    let mut translator = Translator::new();
    let max = gremlan_proto::MAX_MOTION_DELTA;
    assert_eq!(
        translator.translate(Event::Motion { dx: max, dy: -max }),
        vec![
            raw(EV_REL, REL_X, max as i32),
            raw(EV_REL, REL_Y, -max as i32),
            sync()
        ]
    );
}

// ---------------- keys and buttons

#[test]
fn a_key_press_and_release_are_written() {
    let mut translator = Translator::new();
    assert_eq!(
        translator.translate(key(KEY_A, State::Pressed)),
        vec![raw(EV_KEY, KEY_A, 1), sync()]
    );
    assert_eq!(
        translator.translate(key(KEY_A, State::Released)),
        vec![raw(EV_KEY, KEY_A, 0), sync()]
    );
}

#[test]
fn a_repeated_press_writes_nothing() {
    // Windows repeats key-down while a key is held; the desktop does its own repeat.
    let mut translator = Translator::new();
    translator.translate(key(KEY_A, State::Pressed));
    assert!(translator.translate(key(KEY_A, State::Pressed)).is_empty());
}

#[test]
fn releasing_a_key_that_is_not_held_writes_nothing() {
    let mut translator = Translator::new();
    assert!(translator.translate(key(KEY_A, State::Released)).is_empty());
}

#[test]
fn buttons_are_written_as_key_events() {
    let mut translator = Translator::new();
    assert_eq!(
        translator.translate(Event::Button {
            button: BTN_LEFT,
            state: State::Pressed
        }),
        vec![raw(EV_KEY, BTN_LEFT, 1), sync()]
    );
}

// ---------------- release

#[test]
fn release_all_releases_every_held_key_and_button_in_code_order() {
    let mut translator = Translator::new();
    translator.translate(key(KEY_LEFTSHIFT, State::Pressed));
    translator.translate(key(KEY_A, State::Pressed));
    translator.translate(Event::Button {
        button: BTN_LEFT,
        state: State::Pressed,
    });
    assert_eq!(
        translator.translate(Event::ReleaseAll),
        vec![
            raw(EV_KEY, KEY_A, 0),
            raw(EV_KEY, KEY_LEFTSHIFT, 0),
            raw(EV_KEY, BTN_LEFT, 0),
            sync()
        ]
    );
    assert_eq!(translator.held().count(), 0);
}

#[test]
fn leave_also_releases_in_case_release_all_was_lost() {
    let mut translator = Translator::new();
    translator.translate(key(KEY_A, State::Pressed));
    assert_eq!(
        translator.translate(Event::Leave),
        vec![raw(EV_KEY, KEY_A, 0), sync()]
    );
}

#[test]
fn release_all_with_nothing_held_writes_nothing() {
    let mut translator = Translator::new();
    assert!(translator.release_all().is_empty());
    assert!(translator.translate(Event::Leave).is_empty());
}

#[test]
fn a_disconnect_mid_drag_releases_the_button() {
    // The controller pressed the button, dragged, and vanished.
    let mut translator = Translator::new();
    translator.translate(Event::Button {
        button: BTN_LEFT,
        state: State::Pressed,
    });
    translator.translate(Event::Motion { dx: 50.0, dy: 0.0 });
    assert_eq!(
        translator.release_all(),
        vec![raw(EV_KEY, BTN_LEFT, 0), sync()]
    );
}

#[test]
fn enter_writes_nothing() {
    let mut translator = Translator::new();
    assert!(translator
        .translate(Event::Enter { edge: Edge::Left })
        .is_empty());
}

// ---------------- scroll

#[test]
fn one_notch_writes_hi_res_and_legacy_values() {
    let mut translator = Translator::new();
    assert_eq!(
        translator.translate(Event::Scroll {
            axis: Axis::Vertical,
            value: 120
        }),
        vec![
            raw(EV_REL, REL_WHEEL_HI_RES, 120),
            raw(EV_REL, REL_WHEEL, 1),
            sync()
        ]
    );
    assert_eq!(
        translator.translate(Event::Scroll {
            axis: Axis::Horizontal,
            value: -120
        }),
        vec![
            raw(EV_REL, REL_HWHEEL_HI_RES, -120),
            raw(EV_REL, REL_HWHEEL, -1),
            sync()
        ]
    );
}

#[test]
fn fine_scrolling_adds_up_to_a_legacy_notch() {
    let mut translator = Translator::new();
    let fine = Event::Scroll {
        axis: Axis::Vertical,
        value: 40,
    };
    assert_eq!(
        translator.translate(fine),
        vec![raw(EV_REL, REL_WHEEL_HI_RES, 40), sync()]
    );
    translator.translate(fine);
    assert_eq!(
        translator.translate(fine),
        vec![
            raw(EV_REL, REL_WHEEL_HI_RES, 40),
            raw(EV_REL, REL_WHEEL, 1),
            sync()
        ]
    );
}

#[test]
fn zero_scroll_writes_nothing() {
    let mut translator = Translator::new();
    assert!(translator
        .translate(Event::Scroll {
            axis: Axis::Vertical,
            value: 0
        })
        .is_empty());
}

#[test]
fn the_largest_allowed_scroll_fits() {
    let mut translator = Translator::new();
    let out = translator.translate(Event::Scroll {
        axis: Axis::Vertical,
        value: gremlan_proto::MAX_SCROLL,
    });
    assert_eq!(out[1], raw(EV_REL, REL_WHEEL, 100));
}

// ---------------- Magic SysRq (security rule: input must not reach kernel commands)

const KEY_SYSRQ: u16 = 99;
const KEY_LEFTALT: u16 = 56;
const KEY_B: u16 = 48;

#[test]
fn alt_and_print_screen_still_reach_the_desktop() {
    // GNOME's window screenshot.
    let mut translator = Translator::new();
    assert!(!translator
        .translate(key(KEY_LEFTALT, State::Pressed))
        .is_empty());
    assert_eq!(
        translator.translate(key(KEY_SYSRQ, State::Pressed)),
        vec![raw(EV_KEY, KEY_SYSRQ, 1), sync()]
    );
}

#[test]
fn alt_sysrq_b_never_sends_the_b() {
    // On Ubuntu's default kernel.sysrq=176 this would reboot the laptop at once.
    let mut translator = Translator::new();
    translator.translate(key(KEY_LEFTALT, State::Pressed));
    translator.translate(key(KEY_SYSRQ, State::Pressed));
    assert!(translator.translate(key(KEY_B, State::Pressed)).is_empty());
    // Its release writes nothing either, since the press never happened.
    assert!(translator.translate(key(KEY_B, State::Released)).is_empty());
}

#[test]
fn a_command_key_is_blocked_even_if_alt_comes_after_sysrq() {
    let mut translator = Translator::new();
    translator.translate(key(KEY_SYSRQ, State::Pressed));
    translator.translate(key(KEY_LEFTALT, State::Pressed));
    assert!(translator.translate(key(KEY_B, State::Pressed)).is_empty());
}

#[test]
fn keys_work_again_once_sysrq_is_released() {
    let mut translator = Translator::new();
    translator.translate(key(KEY_SYSRQ, State::Pressed));
    translator.translate(key(KEY_SYSRQ, State::Released));
    assert_eq!(
        translator.translate(key(KEY_B, State::Pressed)),
        vec![raw(EV_KEY, KEY_B, 1), sync()]
    );
}

#[test]
fn a_key_held_before_sysrq_is_still_released_normally() {
    let mut translator = Translator::new();
    translator.translate(key(KEY_B, State::Pressed));
    translator.translate(key(KEY_SYSRQ, State::Pressed));
    assert_eq!(
        translator.translate(key(KEY_B, State::Released)),
        vec![raw(EV_KEY, KEY_B, 0), sync()]
    );
}
