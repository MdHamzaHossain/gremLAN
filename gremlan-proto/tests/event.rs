//! Tests for `gremlan-proto/src/event.rs`: round trips, boundaries, and every way a message can
//! be malformed. The receiver's promise is "bytes that are not exactly a valid event are refused".

use gremlan_proto::{
    Axis, Edge, Event, ProtocolError, State, BUTTON_CODES, MAX_EVENT_SIZE, MAX_MOTION_DELTA,
    MAX_SCROLL,
};

fn round_trip(event: Event) {
    let bytes = event.encode().expect("valid event encodes");
    assert!(
        bytes.len() <= MAX_EVENT_SIZE,
        "{event:?} is larger than MAX_EVENT_SIZE"
    );
    assert_eq!(
        Event::decode(&bytes),
        Ok(event),
        "{event:?} did not survive a round trip"
    );
}

// ---------------- round trips

#[test]
fn every_event_type_survives_a_round_trip() {
    round_trip(Event::Motion { dx: 3.5, dy: -1.25 });
    round_trip(Event::Button {
        button: 0x110,
        state: State::Pressed,
    });
    round_trip(Event::Scroll {
        axis: Axis::Vertical,
        value: -120,
    });
    round_trip(Event::Key {
        key: 30,
        state: State::Released,
    });
    round_trip(Event::Enter { edge: Edge::Left });
    round_trip(Event::Leave);
    round_trip(Event::ReleaseAll);
}

#[test]
fn every_state_axis_edge_and_button_survives_a_round_trip() {
    for state in [State::Released, State::Pressed] {
        for button in BUTTON_CODES {
            round_trip(Event::Button { button, state });
        }
    }
    for axis in [Axis::Vertical, Axis::Horizontal] {
        round_trip(Event::Scroll { axis, value: 120 });
    }
    for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        round_trip(Event::Enter { edge });
    }
}

#[test]
fn motion_at_exactly_the_limit_is_accepted() {
    round_trip(Event::Motion {
        dx: MAX_MOTION_DELTA,
        dy: -MAX_MOTION_DELTA,
    });
    round_trip(Event::Motion { dx: 0.0, dy: -0.0 });
}

#[test]
fn scroll_at_exactly_the_limit_is_accepted() {
    for value in [MAX_SCROLL, -MAX_SCROLL, 0] {
        round_trip(Event::Scroll {
            axis: Axis::Horizontal,
            value,
        });
    }
}

#[test]
fn first_and_last_key_of_each_allowed_range_are_accepted() {
    for key in [1, 0x63, 0xff] {
        round_trip(Event::Key {
            key,
            state: State::Pressed,
        });
    }
}

#[test]
fn encoding_is_big_endian_and_fixed() {
    // Pins the wire format: if this changes, old and new versions can no longer talk.
    let bytes = Event::Key {
        key: 0x00ab,
        state: State::Pressed,
    }
    .encode()
    .unwrap();
    assert_eq!(bytes, vec![3, 0x00, 0xab, 1]);
}

// ---------------- malformed framing

#[test]
fn an_empty_message_is_refused() {
    assert_eq!(Event::decode(&[]), Err(ProtocolError::Empty));
}

#[test]
fn an_unknown_event_type_is_refused() {
    for event_type in [7u8, 100, 255] {
        assert_eq!(
            Event::decode(&[event_type]),
            Err(ProtocolError::UnknownEventType(event_type))
        );
    }
}

#[test]
fn a_message_one_byte_short_or_long_is_refused_for_every_type() {
    let samples = [
        Event::Motion { dx: 1.0, dy: 1.0 },
        Event::Button {
            button: 0x111,
            state: State::Pressed,
        },
        Event::Scroll {
            axis: Axis::Vertical,
            value: 1,
        },
        Event::Key {
            key: 2,
            state: State::Pressed,
        },
        Event::Enter { edge: Edge::Top },
        Event::Leave,
        Event::ReleaseAll,
    ];
    for event in samples {
        let bytes = event.encode().unwrap();

        let mut long = bytes.clone();
        long.push(0);
        assert!(
            matches!(Event::decode(&long), Err(ProtocolError::WrongLength { .. })),
            "trailing byte accepted for {event:?}"
        );

        if bytes.len() > 1 {
            let short = &bytes[..bytes.len() - 1];
            assert!(
                matches!(Event::decode(short), Err(ProtocolError::WrongLength { .. })),
                "short message accepted for {event:?}"
            );
        }
    }
}

// ---------------- malformed values

fn motion_bytes(dx: f64, dy: f64) -> Vec<u8> {
    let mut bytes = vec![0u8];
    bytes.extend_from_slice(&dx.to_be_bytes());
    bytes.extend_from_slice(&dy.to_be_bytes());
    bytes
}

#[test]
fn motion_that_is_nan_or_infinite_is_refused() {
    for (dx, dy) in [
        (f64::NAN, 0.0),
        (0.0, f64::NAN),
        (f64::INFINITY, 0.0),
        (0.0, f64::NEG_INFINITY),
    ] {
        assert_eq!(
            Event::decode(&motion_bytes(dx, dy)),
            Err(ProtocolError::NotFinite)
        );
    }
}

#[test]
fn motion_just_past_the_limit_is_refused() {
    let past = MAX_MOTION_DELTA + 0.5;
    for (dx, dy) in [(past, 0.0), (0.0, -past), (f64::MAX, 0.0)] {
        assert!(matches!(
            Event::decode(&motion_bytes(dx, dy)),
            Err(ProtocolError::OutOfRange { .. })
        ));
    }
}

#[test]
fn a_button_outside_the_mouse_button_range_is_refused() {
    for button in [0u16, 0x10f, 0x118, 30, u16::MAX] {
        let [high, low] = button.to_be_bytes();
        assert!(
            matches!(
                Event::decode(&[1, high, low, 1]),
                Err(ProtocolError::OutOfRange {
                    field: "button",
                    ..
                })
            ),
            "button {button:#x} accepted"
        );
    }
}

#[test]
fn a_mouse_button_sent_as_a_key_is_refused() {
    // BTN_LEFT and friends are inside KEY_MAX, but must come as Button events.
    for key in [0x100u16, 0x110, 0x117, 0x15f] {
        let [high, low] = key.to_be_bytes();
        assert!(
            matches!(
                Event::decode(&[3, high, low, 1]),
                Err(ProtocolError::OutOfRange { field: "key", .. })
            ),
            "key {key:#x} accepted"
        );
    }
}

#[test]
fn a_gamepad_button_or_code_above_0xff_sent_as_a_key_is_refused() {
    // D-pad and BTN_TRIGGER_HAPPY made our device look like a joystick; nothing we send needs the
    // rest of 0x160 and up.
    for key in [0x160u16, 0x220, 0x223, 0x230, 0x2c0, 0x2e7, 0x2ff] {
        let [high, low] = key.to_be_bytes();
        assert!(
            matches!(
                Event::decode(&[3, high, low, 1]),
                Err(ProtocolError::OutOfRange { field: "key", .. })
            ),
            "key {key:#x} accepted"
        );
    }
}

#[test]
fn a_key_outside_the_evdev_range_is_refused() {
    for key in [0u16, 0x300, u16::MAX] {
        let [high, low] = key.to_be_bytes();
        assert!(matches!(
            Event::decode(&[3, high, low, 0]),
            Err(ProtocolError::OutOfRange { field: "key", .. })
        ));
    }
}

#[test]
fn a_state_other_than_pressed_or_released_is_refused() {
    assert_eq!(
        Event::decode(&[3, 0, 30, 2]),
        Err(ProtocolError::InvalidState(2))
    );
    assert_eq!(
        Event::decode(&[1, 0x01, 0x10, 255]),
        Err(ProtocolError::InvalidState(255))
    );
}

#[test]
fn an_unknown_axis_or_edge_is_refused() {
    assert_eq!(
        Event::decode(&[2, 2, 0, 0, 0, 120]),
        Err(ProtocolError::InvalidAxis(2))
    );
    assert_eq!(Event::decode(&[4, 4]), Err(ProtocolError::InvalidEdge(4)));
}

#[test]
fn scroll_just_past_the_limit_is_refused() {
    for value in [MAX_SCROLL + 1, -MAX_SCROLL - 1, i32::MIN, i32::MAX] {
        let mut bytes = vec![2u8, 0];
        bytes.extend_from_slice(&value.to_be_bytes());
        assert!(matches!(
            Event::decode(&bytes),
            Err(ProtocolError::OutOfRange {
                field: "scroll",
                ..
            })
        ));
    }
}

// ---------------- the sender refuses too

#[test]
fn encode_refuses_an_invalid_event() {
    assert_eq!(
        Event::Motion {
            dx: f64::NAN,
            dy: 0.0
        }
        .encode(),
        Err(ProtocolError::NotFinite)
    );
    assert!(Event::Key {
        key: 0x110,
        state: State::Pressed
    }
    .encode()
    .is_err());
}

// ---------------- never panics

#[test]
fn decode_never_panics_on_any_one_or_two_byte_input() {
    for first in 0..=255u8 {
        let _ = Event::decode(&[first]);
        for second in 0..=255u8 {
            let _ = Event::decode(&[first, second]);
        }
    }
}

#[test]
fn decode_never_panics_on_random_input_and_accepts_only_valid_events() {
    // Fixed-seed generator (xorshift), so a failure always reproduces.
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..200_000 {
        let length = (next() % (MAX_EVENT_SIZE as u64 + 3)) as usize;
        let mut bytes: Vec<u8> = (0..length).map(|_| next() as u8).collect();
        // Bias the first byte to real types so value checks get exercised, not only framing.
        if let Some(first) = bytes.first_mut() {
            *first %= 8;
        }
        if let Ok(event) = Event::decode(&bytes) {
            // Anything accepted must re-encode to the very same bytes.
            assert_eq!(event.encode().unwrap(), bytes, "accepted {bytes:?}");
        }
    }
}
