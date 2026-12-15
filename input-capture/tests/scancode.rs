//! Tests for `input-capture/src/scancode.rs`.

use gremlan_proto::{Event, State};
use input_capture::scancode::windows_to_evdev;

const VK_NONE: u16 = 0;

fn plain(scan: u16) -> Option<u16> {
    windows_to_evdev(scan, false, VK_NONE)
}

fn extended(scan: u16) -> Option<u16> {
    windows_to_evdev(scan, true, VK_NONE)
}

#[test]
fn letters_digits_and_modifiers_keep_their_set_1_number() {
    assert_eq!(plain(0x1e), Some(30)); // A -> KEY_A
    assert_eq!(plain(0x02), Some(2)); // 1 -> KEY_1
    assert_eq!(plain(0x01), Some(1)); // Esc
    assert_eq!(plain(0x1d), Some(29)); // left Ctrl
    assert_eq!(plain(0x2a), Some(42)); // left Shift
    assert_eq!(plain(0x38), Some(56)); // left Alt
    assert_eq!(plain(0x39), Some(57)); // Space
}

#[test]
fn extended_keys_map_to_their_own_codes_not_the_plain_ones() {
    // Same scan code, different key: E0 1D is right Ctrl, 1D is left Ctrl.
    assert_eq!(extended(0x1d), Some(97));
    assert_eq!(extended(0x38), Some(100)); // AltGr
    assert_eq!(extended(0x48), Some(103)); // Up arrow, not keypad 8
    assert_eq!(plain(0x48), Some(72)); // keypad 8
    assert_eq!(extended(0x1c), Some(96)); // keypad Enter
    assert_eq!(extended(0x5b), Some(125)); // left Windows key
}

#[test]
fn pause_and_numlock_are_decided_by_virtual_key() {
    // Both use scan code 0x45; Windows' extended flag can't be trusted to tell them apart.
    assert_eq!(windows_to_evdev(0x45, false, 0x13), Some(119));
    assert_eq!(windows_to_evdev(0x45, true, 0x13), Some(119));
    assert_eq!(windows_to_evdev(0x45, true, 0x90), Some(69));
    assert_eq!(windows_to_evdev(0x45, false, 0x90), Some(69));
}

#[test]
fn function_keys_f11_to_f24_map_across_the_gap() {
    assert_eq!(plain(0x57), Some(87)); // F11
    assert_eq!(plain(0x58), Some(88)); // F12
    assert_eq!(plain(0x64), Some(183)); // F13
    assert_eq!(plain(0x6e), Some(193)); // F23
    assert_eq!(plain(0x76), Some(194)); // F24
}

#[test]
fn fake_shifts_and_unknown_codes_are_dropped() {
    assert_eq!(extended(0x2a), None);
    assert_eq!(extended(0x36), None);
    assert_eq!(plain(0x00), None);
    assert_eq!(plain(0x7f), None);
    assert_eq!(extended(0x01), None);
    assert_eq!(plain(0xffff), None);
}

#[test]
fn every_code_we_produce_is_accepted_by_the_protocol() {
    // Whatever the table returns must survive encode and decode, or real keys would be refused
    // at the receiver.
    for scan in 0..=0x1ffu16 {
        for is_extended in [false, true] {
            if let Some(key) = windows_to_evdev(scan, is_extended, VK_NONE) {
                let event = Event::Key {
                    key,
                    state: State::Pressed,
                };
                let bytes = event
                    .encode()
                    .unwrap_or_else(|e| panic!("scan {scan:#x} -> {key} refused: {e}"));
                assert_eq!(Event::decode(&bytes), Ok(event));
            }
        }
    }
}
