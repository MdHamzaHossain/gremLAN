//! Tests for `gremlan-proto/src/message.rs`: control messages and the shared message type.

use gremlan_proto::{
    Control, Edge, Event, Message, ProtocolError, State, MAX_EDGE_KEYS, MAX_GRANT_SECONDS,
    MAX_SCREEN_SIDE,
};

fn round_trip(message: Message) {
    let bytes = message.encode().unwrap();
    assert_eq!(Message::decode(&bytes).unwrap(), message, "{bytes:?}");
}

#[test]
fn every_control_message_survives_encoding() {
    for control in [
        Control::Hello { name: "PC".into() },
        Control::Hello {
            name: "হামজার ল্যাপটপ 🐸".into(),
        },
        Control::Confirm,
        Control::RequestInput,
        Control::Granted { seconds: 1 },
        Control::Granted {
            seconds: MAX_GRANT_SECONDS,
        },
        Control::Ended,
        Control::KeepAlive,
        Control::Screen {
            width: 1920,
            height: 1080,
        },
        Control::Screen {
            width: 2,
            height: MAX_SCREEN_SIDE,
        },
        Control::EdgeKeys { keys: vec![] },
        Control::EdgeKeys { keys: vec![29] },
        Control::EdgeKeys {
            keys: vec![1, 29, 42, 0xff],
        },
    ] {
        round_trip(Message::Control(control));
    }
}

#[test]
fn input_events_pass_through_unchanged() {
    for event in [
        Event::Key {
            key: 30,
            state: State::Pressed,
        },
        Event::Enter { edge: Edge::Left },
        Event::ReleaseAll,
    ] {
        let bytes = Message::Input(event).encode().unwrap();
        assert_eq!(bytes, event.encode().unwrap());
        round_trip(Message::Input(event));
    }
}

#[test]
fn control_messages_with_wrong_lengths_are_refused() {
    for bytes in [
        vec![0x41, 0],                     // Confirm with a trailing byte
        vec![0x42, 0],                     // RequestInput with a trailing byte
        vec![0x43, 0, 0, 1],               // Granted one byte short
        vec![0x43, 0, 0, 0, 1, 0],         // Granted one byte long
        vec![0x44, 0],                     // Ended with a trailing byte
        vec![0x46, 0],                     // KeepAlive with a trailing byte
        vec![0x45, 0, 0, 7, 128, 0, 0, 4], // Screen one byte short
        vec![0x40],                        // Hello without its length byte
        vec![0x40, 3, b'P', b'C'],         // Hello shorter than it says
        vec![0x40, 1, b'P', b'C'],         // Hello longer than it says
        vec![0x47],                        // EdgeKeys without its count
        vec![0x47, 1, 0],                  // EdgeKeys one byte short
        vec![0x47, 1, 0, 29, 0],           // EdgeKeys one byte long
        vec![0x47, 0, 0],                  // no keys, but a trailing byte
    ] {
        assert!(
            matches!(
                Message::decode(&bytes),
                Err(ProtocolError::WrongLength { .. })
            ),
            "{bytes:?}"
        );
    }
}

#[test]
fn unknown_control_types_are_refused() {
    for message_type in [0x07u8, 0x3f, 0x48, 0x80, 0xff] {
        assert!(
            Message::decode(&[message_type]).is_err(),
            "{message_type:#x}"
        );
    }
}

#[test]
fn names_that_are_empty_or_not_utf8_are_refused() {
    assert_eq!(Message::decode(&[0x40, 0]), Err(ProtocolError::InvalidName));
    assert_eq!(
        Message::decode(&[0x40, 2, 0xc3, 0x28]),
        Err(ProtocolError::InvalidName)
    );
    let too_long = Message::Control(Control::Hello {
        name: "x".repeat(256),
    });
    assert_eq!(too_long.encode(), Err(ProtocolError::InvalidName));
}

#[test]
fn grants_of_zero_or_over_a_day_are_refused() {
    for seconds in [0u32, MAX_GRANT_SECONDS + 1, u32::MAX] {
        let mut bytes = vec![0x43];
        bytes.extend_from_slice(&seconds.to_be_bytes());
        assert!(
            matches!(
                Message::decode(&bytes),
                Err(ProtocolError::OutOfRange { .. })
            ),
            "{seconds}"
        );
        assert!(Message::Control(Control::Granted { seconds })
            .encode()
            .is_err());
    }
}

#[test]
fn impossible_screen_sizes_are_refused() {
    for (width, height) in [
        (0, 1080),
        (1, 1080),
        (1920, 0),
        (MAX_SCREEN_SIDE + 1, 1080),
        (u32::MAX, u32::MAX),
    ] {
        let mut bytes = vec![0x45];
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        assert!(
            matches!(
                Message::decode(&bytes),
                Err(ProtocolError::OutOfRange { .. })
            ),
            "{width}x{height}"
        );
    }
}

#[test]
fn every_short_byte_string_decodes_or_is_refused_without_panicking() {
    for first in 0..=255u8 {
        for length in 0..12 {
            let mut bytes = vec![first];
            bytes.extend((0..length).map(|i| (i * 37 + first as usize) as u8));
            let _ = Message::decode(&bytes);
        }
    }
}

#[test]
fn edge_keys_beyond_the_limit_or_outside_key_codes_or_repeated_are_refused() {
    let five = Control::EdgeKeys {
        keys: vec![1, 2, 3, 4, 5],
    };
    assert_eq!(Message::Control(five).encode(), Err(five_error()));
    assert_eq!(
        Message::decode(&[0x47, 5, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5]),
        Err(five_error())
    );
    // code 0, a mouse button, past the key range
    for key in [0u16, 0x110, 0x100] {
        let bytes = [0x47, 1, (key >> 8) as u8, key as u8];
        assert!(
            matches!(
                Message::decode(&bytes),
                Err(ProtocolError::OutOfRange { field: "key", .. })
            ),
            "{key:#x}"
        );
        assert!(Message::Control(Control::EdgeKeys { keys: vec![key] })
            .encode()
            .is_err());
    }
    assert_eq!(
        Message::decode(&[0x47, 2, 0, 29, 0, 29]),
        Err(ProtocolError::RepeatedKey(29))
    );
    assert_eq!(MAX_EDGE_KEYS, 4);
}

fn five_error() -> ProtocolError {
    ProtocolError::OutOfRange {
        field: "keys",
        value: 5,
    }
}
