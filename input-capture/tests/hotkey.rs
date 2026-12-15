//! Tests for `input-capture/src/hotkey.rs`.

use gremlan_proto::State::{Pressed, Released};
use input_capture::hotkey::{Hotkey, DEFAULT_KEYS};

const CTRL: u16 = 29;
const ALT: u16 = 56;
const SHIFT: u16 = 42;
const G: u16 = 34;
const A: u16 = 30;

fn default_hotkey() -> Hotkey {
    Hotkey::new(&DEFAULT_KEYS).unwrap()
}

#[test]
fn fires_when_the_last_key_of_the_combination_is_pressed() {
    let mut hotkey = default_hotkey();
    assert!(!hotkey.on_key(CTRL, Pressed));
    assert!(!hotkey.on_key(ALT, Pressed));
    assert!(!hotkey.on_key(SHIFT, Pressed));
    assert!(hotkey.on_key(G, Pressed));
}

#[test]
fn order_of_presses_does_not_matter() {
    let mut hotkey = default_hotkey();
    for key in [G, SHIFT, CTRL] {
        assert!(!hotkey.on_key(key, Pressed));
    }
    assert!(hotkey.on_key(ALT, Pressed));
}

#[test]
fn does_not_fire_with_one_key_missing() {
    let mut hotkey = default_hotkey();
    for key in [CTRL, ALT, G] {
        assert!(!hotkey.on_key(key, Pressed));
    }
}

#[test]
fn key_repeat_while_held_fires_only_once() {
    let mut hotkey = default_hotkey();
    for key in [CTRL, ALT, SHIFT] {
        hotkey.on_key(key, Pressed);
    }
    assert!(hotkey.on_key(G, Pressed));
    // Windows repeats the last key while it's held.
    for _ in 0..20 {
        assert!(!hotkey.on_key(G, Pressed));
    }
}

#[test]
fn fires_again_after_one_key_is_released_and_pressed() {
    let mut hotkey = default_hotkey();
    for key in [CTRL, ALT, SHIFT] {
        hotkey.on_key(key, Pressed);
    }
    assert!(hotkey.on_key(G, Pressed));
    assert!(!hotkey.on_key(G, Released));
    assert!(hotkey.on_key(G, Pressed));
}

#[test]
fn an_unrelated_key_press_does_not_fire_it_even_when_the_combination_is_held() {
    let mut hotkey = default_hotkey();
    for key in [CTRL, ALT, SHIFT] {
        hotkey.on_key(key, Pressed);
    }
    assert!(hotkey.on_key(G, Pressed));
    hotkey.on_key(G, Released);
    for key in [CTRL, ALT, SHIFT] {
        hotkey.on_key(key, Pressed);
    }
    // Releasing G re-armed it, but only a hotkey key may fire it, not A.
    assert!(!hotkey.on_key(A, Pressed));
}

#[test]
fn a_missed_release_is_cleared_by_reset() {
    let mut hotkey = default_hotkey();
    // Ctrl, Alt and Shift went down, then their releases were lost (machine slept).
    for key in [CTRL, ALT, SHIFT] {
        hotkey.on_key(key, Pressed);
    }
    hotkey.reset();
    // Now G alone must not fire.
    assert!(!hotkey.on_key(G, Pressed));
}

#[test]
fn an_empty_hotkey_is_refused() {
    assert!(Hotkey::new(&[]).is_none());
}
