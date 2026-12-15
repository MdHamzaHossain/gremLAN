//! Tests for `input-capture/src/ownership.rs`.

use gremlan_proto::State::{Pressed, Released};
use input_capture::crossing::Focus::{Local, Remote};
use input_capture::ownership::{Ownership, Route};

const SHIFT: u16 = 42;
const A: u16 = 30;
const BTN_LEFT: u16 = 0x110;

#[test]
fn keys_typed_here_stay_here() {
    let mut ownership = Ownership::new();
    assert_eq!(ownership.route(A, Pressed, Local), Route::Local);
    assert_eq!(ownership.route(A, Released, Local), Route::Local);
}

#[test]
fn keys_typed_while_remote_go_remote() {
    let mut ownership = Ownership::new();
    assert_eq!(ownership.route(A, Pressed, Remote), Route::Remote);
    assert_eq!(ownership.route(A, Released, Remote), Route::Remote);
}

#[test]
fn a_key_held_while_crossing_is_released_here() {
    let mut ownership = Ownership::new();
    ownership.route(SHIFT, Pressed, Local);
    assert_eq!(ownership.route(SHIFT, Released, Remote), Route::Local);
}

#[test]
fn repeats_of_a_key_held_while_crossing_are_not_sent() {
    // Shift held, cursor crosses, Windows keeps repeating Shift. Sending those repeats would
    // leave Shift held on the laptop, because the release comes back here.
    let mut ownership = Ownership::new();
    ownership.route(SHIFT, Pressed, Local);
    for _ in 0..10 {
        assert_eq!(ownership.route(SHIFT, Pressed, Remote), Route::Swallow);
    }
    assert_eq!(ownership.route(SHIFT, Released, Remote), Route::Local);
}

#[test]
fn after_the_held_key_is_released_it_goes_remote_again() {
    let mut ownership = Ownership::new();
    ownership.route(A, Pressed, Local);
    ownership.route(A, Released, Remote);
    assert_eq!(ownership.route(A, Pressed, Remote), Route::Remote);
    assert_eq!(ownership.route(A, Released, Remote), Route::Remote);
}

#[test]
fn a_drag_across_the_edge_releases_the_button_here() {
    let mut ownership = Ownership::new();
    ownership.route(BTN_LEFT, Pressed, Local);
    assert_eq!(ownership.route(BTN_LEFT, Released, Remote), Route::Local);
}

#[test]
fn reset_forgets_held_keys() {
    let mut ownership = Ownership::new();
    ownership.route(A, Pressed, Local);
    ownership.reset();
    assert_eq!(ownership.route(A, Pressed, Remote), Route::Remote);
}
