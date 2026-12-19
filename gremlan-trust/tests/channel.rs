//! Tests for `gremlan-trust/src/channel.rs`: docs/THREAT_MODEL.md T1 (unpaired), T2 (wrong
//! key), T3 (replay), plus tampering, framing, versions and pairing codes.

mod helpers;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread;

use gremlan_trust::channel::{MAX_FRAME_LEN, MAX_PAYLOAD_LEN, NOISE_PARAMS};
use gremlan_trust::{Channel, ChannelError, DeviceKey};
use helpers::{handshake, paired};

// ---------------- paired devices work

#[test]
fn paired_devices_exchange_messages_both_ways() {
    let mut pair = paired();
    pair.a.send(b"from a").unwrap();
    assert_eq!(pair.b.receive().unwrap(), b"from a");
    pair.b.send(b"from b").unwrap();
    assert_eq!(pair.a.receive().unwrap(), b"from b");
}

#[test]
fn each_side_sees_the_others_key() {
    let a_key = DeviceKey::generate().unwrap();
    let b_key = DeviceKey::generate().unwrap();
    let (a_public, b_public) = (a_key.public(), b_key.public());
    let result = handshake(&a_key, b_key, Some(b_public), Some(a_public));
    assert_eq!(*result.a.unwrap().peer(), b_public);
    assert_eq!(*result.b.unwrap().peer(), a_public);
}

#[test]
fn a_message_of_exactly_the_largest_size_gets_through() {
    let mut pair = paired();
    let payload = vec![7u8; MAX_PAYLOAD_LEN];
    pair.a.send(&payload).unwrap();
    assert_eq!(pair.b.receive().unwrap(), payload);
}

#[test]
fn works_over_real_tcp() {
    let a_key = DeviceKey::generate().unwrap();
    let b_key = DeviceKey::generate().unwrap();
    let (a_public, b_public) = (a_key.public(), b_key.public());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut channel = Channel::accept(stream, &b_key, |peer| *peer == a_public).unwrap();
        let message = channel.receive().unwrap();
        channel.send(&message).unwrap();
    });
    let stream = TcpStream::connect(address).unwrap();
    let mut channel = Channel::connect(stream, &a_key, |peer| *peer == b_public).unwrap();
    channel.send(b"echo").unwrap();
    assert_eq!(channel.receive().unwrap(), b"echo");
    server.join().unwrap();
}

// ---------------- T1, T2: only pinned keys

#[test]
fn an_unpaired_device_is_refused_by_the_receiver() {
    let stranger = DeviceKey::generate().unwrap();
    let laptop = DeviceKey::generate().unwrap();
    let laptop_public = laptop.public();
    // The stranger is happy to talk to the laptop; the laptop has paired with nobody.
    let result = handshake(&stranger, laptop, Some(laptop_public), None);
    let (stranger_side, laptop_side) = (result.a, result.b);
    assert!(matches!(laptop_side, Err(ChannelError::PeerRefused { .. })));
    // Its channel looks open, but the first read fails: the laptop closed without a word.
    if let Ok(mut channel) = stranger_side {
        assert!(channel.receive().is_err());
    }
}

#[test]
fn a_responder_with_the_wrong_key_is_refused_before_we_reveal_ours() {
    // The PC expects the laptop's key; an impostor answers instead.
    let pc = DeviceKey::generate().unwrap();
    let pc_public = pc.public();
    let laptop = DeviceKey::generate().unwrap();
    let impostor = DeviceKey::generate().unwrap();
    let result = handshake(&pc, impostor, Some(laptop.public()), Some(pc_public));
    let (pc_side, impostor_side, pc_log) = (result.a, result.b, result.a_log);
    assert!(matches!(pc_side, Err(ChannelError::PeerRefused { .. })));
    assert!(impostor_side.is_err());
    // The PC sent only its first message (an ephemeral key), never the one carrying its
    // static key: 2-byte header + 32-byte ephemeral key.
    assert_eq!(pc_log.lock().unwrap().len(), 2 + 32);
}

#[test]
fn the_refusal_names_the_key_that_was_seen() {
    let stranger = DeviceKey::generate().unwrap();
    let stranger_fingerprint = stranger.public().fingerprint();
    let laptop = DeviceKey::generate().unwrap();
    let laptop_public = laptop.public();
    let laptop_side = handshake(&stranger, laptop, Some(laptop_public), None).b;
    assert_eq!(
        laptop_side.err(),
        Some(ChannelError::PeerRefused {
            fingerprint: stranger_fingerprint
        })
    );
}

// ---------------- T3: replay, tampering, old sessions

#[test]
fn a_replayed_message_is_rejected() {
    let mut pair = paired();
    let frame = pair.send_from_a(b"press enter");
    assert_eq!(pair.b.receive().unwrap(), b"press enter");
    pair.inject_into_b(frame); // an attacker resends the same bytes
    assert!(matches!(pair.b.receive(), Err(ChannelError::Crypto(_))));
}

#[test]
fn messages_delivered_out_of_order_are_rejected() {
    let mut pair = paired();
    let first = pair.capture_from_a(b"first");
    let second = pair.capture_from_a(b"second");
    pair.inject_into_b(second);
    pair.inject_into_b(first);
    assert!(matches!(pair.b.receive(), Err(ChannelError::Crypto(_))));
}

#[test]
fn messages_held_back_and_delivered_in_order_are_accepted() {
    // The same capture path with nothing changed, so the two tests around it prove the
    // tampering and the reordering are what's refused.
    let mut pair = paired();
    let first = pair.capture_from_a(b"first");
    let second = pair.capture_from_a(b"second");
    pair.inject_into_b(first);
    pair.inject_into_b(second);
    assert_eq!(pair.b.receive().unwrap(), b"first");
    assert_eq!(pair.b.receive().unwrap(), b"second");
}

#[test]
fn a_tampered_message_is_rejected() {
    let mut pair = paired();
    let mut frame = pair.capture_from_a(b"type ls");
    let last = frame.len() - 1;
    frame[last] ^= 0x01; // one bit of the authentication tag
    pair.inject_into_b(frame);
    assert!(matches!(pair.b.receive(), Err(ChannelError::Crypto(_))));
}

#[test]
fn a_tampered_body_is_rejected_too() {
    let mut pair = paired();
    let mut frame = pair.capture_from_a(b"type ls");
    frame[2] ^= 0x01; // first encrypted byte, right after the length header
    pair.inject_into_b(frame);
    assert!(matches!(pair.b.receive(), Err(ChannelError::Crypto(_))));
}

#[test]
fn a_message_from_an_old_session_is_rejected() {
    let mut old = paired();
    let old_frame = old.send_from_a(b"unlock");
    assert_eq!(old.b.receive().unwrap(), b"unlock");

    let mut new = paired();
    new.inject_into_b(old_frame);
    assert!(matches!(new.b.receive(), Err(ChannelError::Crypto(_))));
}

#[test]
fn after_one_failure_the_channel_stays_dead() {
    let mut pair = paired();
    let frame = pair.send_from_a(b"x");
    pair.b.receive().unwrap();
    pair.inject_into_b(frame);
    assert!(pair.b.receive().is_err());
    // A genuine message afterwards is not accepted either.
    pair.a.send(b"genuine").unwrap();
    assert!(pair.b.receive().is_err());
    assert!(pair.b.send(b"reply").is_err());
}

// ---------------- framing

#[test]
fn an_oversized_frame_header_is_refused_without_reading_the_body() {
    let mut pair = paired();
    let length = (MAX_FRAME_LEN + 1) as u16;
    pair.inject_into_b(length.to_be_bytes().to_vec());
    assert_eq!(
        pair.b.receive(),
        Err(ChannelError::BadFrameLength(MAX_FRAME_LEN + 1))
    );
}

#[test]
fn an_empty_frame_is_refused() {
    let mut pair = paired();
    pair.inject_into_b(vec![0, 0]);
    assert_eq!(pair.b.receive(), Err(ChannelError::BadFrameLength(0)));
}

#[test]
fn a_frame_cut_short_is_an_error_not_a_hang() {
    let mut pair = paired();
    pair.inject_into_b(vec![0, 50, 1, 2, 3]); // says 50 bytes, sends 3
    assert!(matches!(pair.b.receive(), Err(ChannelError::Io(_))));
}

#[test]
fn a_payload_over_the_limit_is_refused_by_the_sender_and_the_channel_survives() {
    let mut pair = paired();
    assert_eq!(
        pair.a.send(&vec![0u8; MAX_PAYLOAD_LEN + 1]),
        Err(ChannelError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1))
    );
    pair.a.send(b"still fine").unwrap();
    assert_eq!(pair.b.receive().unwrap(), b"still fine");
}

#[test]
fn garbage_instead_of_a_handshake_is_refused() {
    let laptop = DeviceKey::generate().unwrap();
    let (mut attacker, laptop_end, _wire) = helpers::pipe();
    // A first message of the right size (any 32 bytes pass as an ephemeral key), then a third
    // message that is not a valid Noise message at all.
    attacker.write_all(&[0, 32]).unwrap();
    attacker.write_all(&[0xAB; 32]).unwrap();
    attacker.write_all(&[0, 3, 1, 2, 3]).unwrap();
    assert!(Channel::accept(laptop_end, &laptop, |_| true).is_err());
}

// ---------------- versions

#[test]
fn a_peer_speaking_another_protocol_version_cant_complete_the_handshake() {
    let laptop = DeviceKey::generate().unwrap();
    let (mut old_pc, laptop_end, _wire) = helpers::pipe();
    let laptop_thread = thread::spawn(move || Channel::accept(laptop_end, &laptop, |_| true));

    // A PC built for "protocol 0": same ciphers, different prologue.
    let builder = snow::Builder::new(NOISE_PARAMS.parse().unwrap());
    let keypair = builder.generate_keypair().unwrap();
    let mut handshake = snow::Builder::new(NOISE_PARAMS.parse().unwrap())
        .local_private_key(&keypair.private)
        .unwrap()
        .prologue(b"gremLAN protocol 0")
        .unwrap()
        .build_initiator()
        .unwrap();
    let mut buffer = vec![0u8; 1024];
    let length = handshake.write_message(&[], &mut buffer).unwrap();
    old_pc.write_all(&(length as u16).to_be_bytes()).unwrap();
    old_pc.write_all(&buffer[..length]).unwrap();
    // Reading the laptop's reply fails: the transcripts differ.
    let mut reply = [0u8; 2];
    std::io::Read::read_exact(&mut old_pc, &mut reply).unwrap();
    let mut body = vec![0u8; usize::from(u16::from_be_bytes(reply))];
    std::io::Read::read_exact(&mut old_pc, &mut body).unwrap();
    let mut payload = vec![0u8; 1024];
    assert!(handshake.read_message(&body, &mut payload).is_err());
    drop(old_pc);
    assert!(laptop_thread.join().unwrap().is_err());
}

/// The side that connects is the one that notices, so its error says what to do about it.
#[test]
fn connecting_to_another_protocol_version_says_to_update_both() {
    let (pc_end, mut new_laptop, _wire) = helpers::pipe();
    let laptop_thread = thread::spawn(move || {
        let builder = snow::Builder::new(NOISE_PARAMS.parse().unwrap());
        let keypair = builder.generate_keypair().unwrap();
        let mut handshake = snow::Builder::new(NOISE_PARAMS.parse().unwrap())
            .local_private_key(&keypair.private)
            .unwrap()
            .prologue(b"gremLAN protocol 2")
            .unwrap()
            .build_responder()
            .unwrap();
        let mut length = [0u8; 2];
        std::io::Read::read_exact(&mut new_laptop, &mut length).unwrap();
        let mut first = vec![0u8; usize::from(u16::from_be_bytes(length))];
        std::io::Read::read_exact(&mut new_laptop, &mut first).unwrap();
        let mut buffer = vec![0u8; 1024];
        handshake.read_message(&first, &mut buffer).unwrap();
        let length = handshake.write_message(&[], &mut buffer).unwrap();
        new_laptop
            .write_all(&(length as u16).to_be_bytes())
            .unwrap();
        new_laptop.write_all(&buffer[..length]).unwrap();
        new_laptop
    });
    let pc = DeviceKey::generate().unwrap();
    let error = Channel::connect(pc_end, &pc, |_| true).err().unwrap();
    assert!(error.to_string().contains("update both"), "{error}");
    drop(laptop_thread.join().unwrap());
}

// ---------------- pairing codes

#[test]
fn both_sides_show_the_same_six_digit_pairing_code() {
    let pair = paired();
    let code = pair.a.pairing_code();
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|c| c.is_ascii_digit()));
    assert_eq!(code, pair.b.pairing_code());
}

#[test]
fn every_session_has_its_own_pairing_code() {
    // Fresh ephemeral keys each time: a code can't be reused or predicted.
    let codes: std::collections::BTreeSet<String> =
        (0..20).map(|_| paired().a.pairing_code()).collect();
    assert!(codes.len() >= 19, "codes repeated: {codes:?}");
}

#[test]
fn a_device_key_never_prints_its_private_half() {
    let key = DeviceKey::generate().unwrap();
    let printed = format!("{key:?}");
    assert!(printed.contains("<hidden>"));
    assert!(printed.contains(&key.public().fingerprint()));
}

#[test]
fn a_fingerprint_is_the_whole_key_in_groups_of_four_hex_digits() {
    let key = DeviceKey::generate().unwrap();
    let fingerprint = key.public().fingerprint();
    let groups: Vec<&str> = fingerprint.split(' ').collect();
    assert_eq!(groups.len(), 16);
    assert!(groups.iter().all(|g| g.len() == 4));
}

// ---------------- split into a reading and a writing half

#[test]
fn split_halves_continue_the_same_session_in_both_directions() {
    let mut pair = paired();
    pair.a.send(b"before split").unwrap();
    assert_eq!(pair.b.receive().unwrap(), b"before split");
    pair.b.send(b"reply before split").unwrap();

    let (mut a_reader, mut a_writer) = pair.a.split().unwrap();
    assert_eq!(a_reader.receive().unwrap(), b"reply before split");
    a_writer.send(b"after split").unwrap();
    assert_eq!(pair.b.receive().unwrap(), b"after split");
    pair.b.send(b"reply after split").unwrap();
    assert_eq!(a_reader.receive().unwrap(), b"reply after split");
}

#[test]
fn a_replay_into_a_split_reader_is_rejected_and_ends_both_halves() {
    let mut pair = paired();
    let frame = pair.send_from_a(b"one");
    let (mut b_reader, mut b_writer) = pair.b.split().unwrap();
    assert_eq!(b_reader.receive().unwrap(), b"one");
    b_writer.send(b"ok").unwrap();
    pair.wire.into_b.send(frame).unwrap();
    assert!(matches!(b_reader.receive(), Err(ChannelError::Crypto(_))));
    assert!(b_writer.send(b"more").is_err());
}

#[test]
fn split_halves_work_on_two_threads_over_tcp() {
    let a_key = DeviceKey::generate().unwrap();
    let b_key = DeviceKey::generate().unwrap();
    let (a_public, b_public) = (a_key.public(), b_key.public());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let laptop = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut channel = Channel::accept(stream, &b_key, |peer| *peer == a_public).unwrap();
        for i in 0..100u8 {
            assert_eq!(channel.receive().unwrap(), [i]);
        }
        channel.send(b"grant ended").unwrap();
    });
    let stream = TcpStream::connect(address).unwrap();
    let channel = Channel::connect(stream, &a_key, |peer| *peer == b_public).unwrap();
    let (mut reader, mut writer) = channel.split().unwrap();
    let listening = thread::spawn(move || reader.receive().unwrap());
    for i in 0..100u8 {
        writer.send(&[i]).unwrap();
    }
    assert_eq!(listening.join().unwrap(), b"grant ended");
    laptop.join().unwrap();
}
