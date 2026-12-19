//! Tests for `src/discovery.rs`, over the loopback interface.

use gremlan::discovery::{announce, find_at, Mode, MAX_NAME_BYTES, QUESTION_BYTES};
use gremlan_trust::DeviceKey;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const WAIT: Duration = Duration::from_millis(600);

fn socket() -> (UdpSocket, SocketAddr) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    (socket, address)
}

#[test]
fn a_listening_machine_is_found_with_its_port_name_and_key() {
    let key = DeviceKey::generate().unwrap().public();
    let other = DeviceKey::generate().unwrap().public();
    let (server, address) = socket();
    let _announcer = announce(server, Mode::Receiving, 5000, "laptop-a", &key).unwrap();
    let found = find_at(address, WAIT).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].address, "127.0.0.1:5000".parse().unwrap());
    assert_eq!(found[0].mode, Mode::Receiving);
    assert_eq!(found[0].name, "laptop-a");
    assert!(found[0].claims(&key));
    assert!(!found[0].claims(&other));
}

#[test]
fn nothing_answers_once_the_machine_stops_listening() {
    let key = DeviceKey::generate().unwrap().public();
    let (server, address) = socket();
    drop(announce(server, Mode::Pairing, 5000, "laptop-a", &key).unwrap());
    assert!(find_at(address, WAIT).unwrap().is_empty());
}

#[test]
fn only_a_full_length_question_is_answered_and_the_answer_is_smaller() {
    let key = DeviceKey::generate().unwrap().public();
    let (server, address) = socket();
    let long = "n".repeat(500);
    let _announcer = announce(server, Mode::Pairing, 5000, &long, &key).unwrap();
    let (asker, _) = socket();
    asker.set_read_timeout(Some(WAIT)).unwrap();
    let mut buffer = [0; 1024];

    asker.send_to(b"gremLAN?1", address).unwrap();
    assert!(
        asker.recv_from(&mut buffer).is_err(),
        "a short question was answered"
    );

    let mut question = [0; QUESTION_BYTES];
    question[..9].copy_from_slice(b"gremLAN?1");
    asker.send_to(&question, address).unwrap();
    let (n, _) = asker.recv_from(&mut buffer).unwrap();
    assert!(n < QUESTION_BYTES, "the answer is {n} bytes");
    assert!(n <= 31 + MAX_NAME_BYTES);
}

#[test]
fn broken_or_hostile_answers_are_ignored() {
    let (liar, address) = socket();
    let thread = std::thread::spawn(move || {
        let mut buffer = [0; 256];
        let (_, from) = liar.recv_from(&mut buffer).unwrap();
        let hint = "0000 0000 0000 0000";
        for answer in [
            b"nonsense".to_vec(),
            b"gremLAN!1".to_vec(),
            [&b"gremLAN!1\x09\x10\x9a"[..], hint.as_bytes(), b"x"].concat(),
            [&b"gremLAN!1\x01\x00\x00"[..], hint.as_bytes(), b"x"].concat(),
            [&b"gremLAN!1\x01\x10\x9a"[..], hint.as_bytes(), b"a\x1b[2Jb"].concat(),
        ] {
            liar.send_to(&answer, from).unwrap();
        }
    });
    assert!(find_at(address, WAIT).unwrap().is_empty());
    thread.join().unwrap();
}
