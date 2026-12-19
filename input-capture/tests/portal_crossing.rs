//! Tests for `input-capture/src/portal_crossing.rs`: capture through the desktop portal (Linux).

use gremlan_proto::{Axis, Edge, Event, State};
use input_capture::crossing::{Focus, Rect};
use input_capture::hotkey::Hotkey;
use input_capture::layout::PC;
use input_capture::portal_crossing::{Command, Input, Out, PortalCrossing};
use input_capture::walk::ONLY;
use input_capture::{Action, Shortcuts};

const CTRL: u32 = 29;
const ALT: u32 = 56;
const SHIFT: u32 = 42;
const KEY_A: u32 = 30;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_K: u32 = 37;
const KEY_C: u32 = 46;
const BTN_LEFT: u32 = 0x110;

const LOCAL: Rect = Rect {
    left: 0,
    top: 0,
    right: 1920,
    bottom: 1080,
};
const REMOTE: Rect = Rect {
    left: 0,
    top: 0,
    right: 1366,
    bottom: 768,
};

fn shortcuts() -> Shortcuts {
    let combo = |last: u32| Hotkey::new(&[29, 56, 42, last as u16]).unwrap();
    Shortcuts {
        hotkey: combo(KEY_G),
        home: combo(KEY_H),
        kill: combo(KEY_K),
        clipboard: combo(KEY_C),
    }
}

fn capture(back_keys: Vec<u16>) -> PortalCrossing {
    PortalCrossing::new(LOCAL, REMOTE, Edge::Right, back_keys, shortcuts()).unwrap()
}

/// A capture whose pointer has just crossed at the middle of the right edge.
fn crossed() -> PortalCrossing {
    let mut c = capture(Vec::new());
    let out = c.on_input(Input::Activated {
        x: 1920.0,
        y: 540.0,
    });
    assert_eq!(out.events, [Event::Enter { edge: Edge::Left }]);
    c
}

fn key(code: u32, pressed: bool) -> Input {
    Input::Key { code, pressed }
}

fn press_all(c: &mut PortalCrossing, codes: &[u32]) -> Vec<Out> {
    codes
        .iter()
        .map(|&code| c.on_input(key(code, true)))
        .collect()
}

fn leave_events() -> [Event; 2] {
    [Event::ReleaseAll, Event::Leave]
}

// ---------------- crossing

#[test]
fn hitting_the_barrier_on_the_exit_edge_crosses() {
    let c = crossed();
    assert_eq!(c.focus(), Focus::Remote);
}

#[test]
fn movement_goes_to_the_laptop_and_pushing_back_returns_one_pixel_inside() {
    let mut c = crossed();
    assert_eq!(
        c.on_input(Input::Motion { dx: 10.0, dy: 0.0 }).events,
        [Event::Motion { dx: 10.0, dy: 0.0 }]
    );
    let back = c.on_input(Input::Motion { dx: -20.0, dy: 0.0 });
    assert_eq!(back.events, leave_events());
    assert_eq!(back.release_at, Some((1918.0, 540.0)));
    assert_eq!(c.focus(), Focus::Local);
}

/// The laptop's own setting: with back keys, pushing against its edge without them stays there.
#[test]
fn the_laptops_back_keys_must_be_held_to_return_by_its_edge() {
    let mut c = capture(vec![CTRL as u16]);
    c.on_input(Input::Activated {
        x: 1920.0,
        y: 540.0,
    });
    let pushed = c.on_input(Input::Motion { dx: -5.0, dy: 0.0 });
    assert_eq!(pushed.release_at, None);
    assert_eq!(c.focus(), Focus::Remote);
    c.on_input(key(CTRL, true));
    let back = c.on_input(Input::Motion { dx: -5.0, dy: 0.0 });
    assert!(back.release_at.is_some());
}

/// Deny: activation anywhere but the exit edge, or while paused or gone, is handed straight
/// back one pixel inside, and nothing is sent.
#[test]
fn a_refused_activation_is_released_at_once_and_sends_nothing() {
    let mut off_edge = capture(Vec::new());
    let out = off_edge.on_input(Input::Activated { x: 900.0, y: 540.0 });
    assert_eq!(out.events, []);
    assert_eq!(out.release_at, Some((899.0, 540.0)));

    let mut paused = capture(Vec::new());
    paused.on_command(Command::Pause(true));
    let out = paused.on_input(Input::Activated { x: 1920.0, y: 10.0 });
    assert_eq!(
        (out.events.len(), out.release_at),
        (0, Some((1919.0, 10.0)))
    );
    paused.on_command(Command::Pause(false));
    let out = paused.on_input(Input::Activated { x: 1920.0, y: 10.0 });
    assert_eq!(out.events, [Event::Enter { edge: Edge::Left }]);

    let mut gone = capture(Vec::new());
    gone.on_command(Command::Gone);
    let out = gone.on_input(Input::Activated { x: 1920.0, y: 10.0 });
    assert_eq!((out.events.len(), gone.focus()), (0, Focus::Local));

    let mut nonsense = capture(Vec::new());
    let out = nonsense.on_input(Input::Activated {
        x: f64::NAN,
        y: 10.0,
    });
    assert_eq!((out.events.len(), nonsense.focus()), (0, Focus::Local));
}

#[test]
fn nothing_is_sent_while_input_is_here() {
    let mut c = capture(Vec::new());
    for input in [
        Input::Motion { dx: 5.0, dy: 5.0 },
        key(KEY_A, true),
        Input::Button {
            code: BTN_LEFT,
            pressed: true,
        },
        Input::ScrollDiscrete { dx: 0, dy: 120 },
    ] {
        assert_eq!(c.on_input(input), Out::default(), "{input:?}");
    }
}

// ---------------- keys and buttons

#[test]
fn keys_and_buttons_pressed_there_are_sent_and_released_there() {
    let mut c = crossed();
    assert_eq!(
        c.on_input(key(KEY_A, true)).events,
        [Event::Key {
            key: KEY_A as u16,
            state: State::Pressed
        }]
    );
    assert_eq!(
        c.on_input(key(KEY_A, false)).events,
        [Event::Key {
            key: KEY_A as u16,
            state: State::Released
        }]
    );
    assert_eq!(
        c.on_input(Input::Button {
            code: BTN_LEFT,
            pressed: true
        })
        .events,
        [Event::Button {
            button: BTN_LEFT as u16,
            state: State::Pressed
        }]
    );
}

/// A key held before crossing went to this machine; its release must not reach the laptop.
#[test]
fn the_release_of_a_key_pressed_before_crossing_is_not_sent() {
    let mut c = crossed();
    assert_eq!(c.on_input(key(KEY_A, false)).events, []);
}

/// Deny: codes outside the protocol's ranges are dropped, never sent to be refused there.
#[test]
fn codes_outside_the_protocol_ranges_are_dropped() {
    let mut c = crossed();
    for input in [
        key(0x100, true),
        key(0x1_0001, true),
        key(0, true),
        Input::Button {
            code: 0x118,
            pressed: true,
        },
        Input::Button {
            code: 0x1_0110,
            pressed: true,
        },
    ] {
        assert_eq!(c.on_input(input).events, [], "{input:?}");
    }
}

#[test]
fn huge_or_broken_movement_is_clamped_or_dropped() {
    let mut c = crossed();
    assert_eq!(
        c.on_input(Input::Motion {
            dx: 1e9,
            dy: f64::NAN
        })
        .events,
        [Event::Motion {
            dx: 16_384.0,
            dy: 0.0
        }]
    );
}

// ---------------- shortcuts

#[test]
fn the_switch_hotkey_comes_back_and_its_last_key_is_never_sent() {
    let mut c = crossed();
    let outs = press_all(&mut c, &[CTRL, ALT, SHIFT]);
    assert!(
        outs.iter().all(|o| o.events.len() == 1),
        "modifiers go to the laptop"
    );
    let back = c.on_input(key(KEY_G, true));
    assert_eq!(back.events, leave_events());
    assert!(back.release_at.is_some());
    assert_eq!(c.on_input(key(KEY_G, false)), Out::default());
}

#[test]
fn the_home_key_also_comes_back() {
    let mut c = crossed();
    press_all(&mut c, &[CTRL, ALT, SHIFT]);
    assert_eq!(c.on_input(key(KEY_H, true)).events, leave_events());
}

#[test]
fn the_clipboard_shortcut_asks_for_the_laptops_clipboard_and_its_key_is_not_sent() {
    let mut c = crossed();
    press_all(&mut c, &[CTRL, ALT, SHIFT]);
    let out = c.on_input(key(KEY_C, true));
    assert_eq!(out.actions, [Action::ShareClipboard { screen: ONLY }]);
    assert_eq!(out.events, []);
    assert_eq!(c.focus(), Focus::Remote);
}

/// The kill switch: input back, the laptop told to let go, and no crossing afterwards.
#[test]
fn the_kill_switch_comes_back_for_good() {
    let mut c = crossed();
    press_all(&mut c, &[CTRL, ALT, SHIFT]);
    let out = c.on_input(key(KEY_K, true));
    assert!(out.killed);
    assert_eq!(out.events, leave_events());
    assert!(out.release_at.is_some());
    let again = c.on_input(Input::Activated {
        x: 1920.0,
        y: 540.0,
    });
    assert_eq!((again.events.len(), c.focus()), (0, Focus::Local));
    assert!(again.release_at.is_some());
}

#[test]
fn the_kill_switch_from_the_desktop_shortcut_works_while_input_is_here_too() {
    let mut c = capture(Vec::new());
    let out = c.on_command(Command::Kill);
    assert!(out.killed);
    assert_eq!(out.events, []);
    let refused = c.on_input(Input::Activated {
        x: 1920.0,
        y: 540.0,
    });
    assert_eq!(refused.events, []);
}

/// With input here nothing is captured, so the desktop's own shortcut reports the press.
#[test]
fn the_clipboard_shortcut_from_the_desktop_sends_this_clipboard_while_input_is_here() {
    let mut c = capture(Vec::new());
    let out = c.on_command(Command::ShareClipboard);
    assert_eq!(out.actions, [Action::ShareClipboard { screen: PC }]);
    assert_eq!((out.events.len(), out.release_at), (0, None));
}

/// On the laptop the captured keys ask for the laptop's clipboard. If the desktop reports the
/// same press, this machine's clipboard must not go out as well.
#[test]
fn the_clipboard_shortcut_from_the_desktop_does_nothing_while_input_is_on_the_laptop() {
    let mut c = crossed();
    assert_eq!(c.on_command(Command::ShareClipboard), Out::default());
    assert_eq!(c.focus(), Focus::Remote);
    c.on_command(Command::Release);
    assert_eq!(
        c.on_command(Command::ShareClipboard).actions,
        [Action::ShareClipboard { screen: PC }]
    );
}

#[test]
fn no_clipboard_goes_out_after_the_kill_switch_or_the_laptop_leaving() {
    for end in [Command::Kill, Command::Gone] {
        let mut c = capture(Vec::new());
        c.on_command(end);
        assert_eq!(c.on_command(Command::ShareClipboard), Out::default());
    }
}

// ---------------- scroll

/// libei reports down as positive; the protocol (like Linux REL_WHEEL) has up positive.
#[test]
fn wheel_scroll_is_sent_with_up_and_right_positive() {
    let mut c = crossed();
    assert_eq!(
        c.on_input(Input::ScrollDiscrete { dx: 0, dy: 120 }).events,
        [Event::Scroll {
            axis: Axis::Vertical,
            value: -120
        }]
    );
    assert_eq!(
        c.on_input(Input::ScrollDiscrete { dx: -120, dy: 0 }).events,
        [Event::Scroll {
            axis: Axis::Horizontal,
            value: -120
        }]
    );
}

/// Touchpad scrolling arrives in pixels; small amounts add up instead of being lost.
#[test]
fn smooth_scroll_adds_up_to_whole_units() {
    let mut c = crossed();
    let total: i32 = (0..15)
        .flat_map(|_| c.on_input(Input::ScrollSmooth { dx: 0.0, dy: -1.0 }).events)
        .map(|e| match e {
            Event::Scroll {
                axis: Axis::Vertical,
                value,
            } => value,
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(total, 120, "15 pixels up is one notch up");
}

#[test]
fn a_free_spinning_wheel_is_clamped_to_the_protocol_limit() {
    let mut c = crossed();
    assert_eq!(
        c.on_input(Input::ScrollDiscrete {
            dx: 0,
            dy: i32::MIN
        })
        .events,
        [Event::Scroll {
            axis: Axis::Vertical,
            value: 12_000
        }]
    );
}

// ---------------- the owner and the desktop taking input back

#[test]
fn release_and_gone_bring_input_back_and_do_nothing_when_it_is_here() {
    let mut c = crossed();
    let out = c.on_command(Command::Release);
    assert_eq!(out.events, leave_events());
    assert!(out.release_at.is_some());
    assert_eq!(c.on_command(Command::Release), Out::default());

    let mut g = crossed();
    assert_eq!(g.on_command(Command::Gone).events, leave_events());
}

/// The desktop ended capture itself (the screen locked): tell the laptop, nothing to release.
#[test]
fn the_desktop_taking_input_back_tells_the_laptop() {
    let mut c = crossed();
    let out = c.on_input(Input::Deactivated);
    assert_eq!(out.events, leave_events());
    assert_eq!(out.release_at, None);
    assert_eq!(c.on_input(Input::Deactivated), Out::default());
}

/// Keys held on the laptop when input came back are released there by `ReleaseAll`, and their
/// later releases are not sent again after crossing anew.
#[test]
fn keys_held_when_leaving_are_not_released_twice() {
    let mut c = crossed();
    c.on_input(key(KEY_A, true));
    c.on_command(Command::Release);
    c.on_input(Input::Activated {
        x: 1920.0,
        y: 540.0,
    });
    assert_eq!(c.on_input(key(KEY_A, false)).events, []);
}

// ---------------- barrier placement

use input_capture::portal_crossing::edge_barriers;

const LAPTOP_PANEL: Rect = Rect {
    left: 0,
    top: 0,
    right: 1536,
    bottom: 864,
};
const MONITOR: Rect = Rect {
    left: 1536,
    top: 0,
    right: 3456,
    bottom: 1080,
};

/// The spike's own layout (D-89): the panel's right side touches the monitor, so only the
/// monitor's right side gets a barrier.
#[test]
fn a_side_between_two_monitors_gets_no_barrier() {
    let (desktop, barriers) = edge_barriers(&[LAPTOP_PANEL, MONITOR], Edge::Right).unwrap();
    assert_eq!(
        desktop,
        Rect {
            left: 0,
            top: 0,
            right: 3456,
            bottom: 1080
        }
    );
    assert_eq!(barriers, [[3456, 0, 3456, 1079]]);
    let (_, left) = edge_barriers(&[LAPTOP_PANEL, MONITOR], Edge::Left).unwrap();
    assert_eq!(left, [[0, 0, 0, 863]]);
}

#[test]
fn a_top_edge_spans_every_monitor_on_it() {
    let (_, top) = edge_barriers(&[LAPTOP_PANEL, MONITOR], Edge::Top).unwrap();
    assert_eq!(top, [[0, 0, 1535, 0], [1536, 0, 3455, 0]]);
    // The panel is shorter, so only the monitor reaches the bottom of the desktop.
    let (_, bottom) = edge_barriers(&[LAPTOP_PANEL, MONITOR], Edge::Bottom).unwrap();
    assert_eq!(bottom, [[1536, 1080, 3455, 1080]]);
}

#[test]
fn one_screen_gets_one_barrier_and_no_screens_give_none() {
    assert_eq!(
        edge_barriers(&[LOCAL], Edge::Right),
        Some((LOCAL, vec![[1920, 0, 1920, 1079]]))
    );
    assert_eq!(edge_barriers(&[], Edge::Right), None);
    let empty = Rect {
        left: 5,
        top: 5,
        right: 5,
        bottom: 9,
    };
    assert_eq!(edge_barriers(&[empty], Edge::Right), None);
}
