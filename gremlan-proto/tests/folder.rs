//! Shared-folder messages (D-44, D-45): round trips, and every way a path, name or size can be
//! wrong is refused when decoded (so a host never sees it) and when encoded.

use gremlan_proto::{
    check_file_name, Control, EntryKind, FolderMessage, FolderPath, Message, NoFolder,
    MAX_FILE_CHUNK, MAX_PATH_BYTES, MAX_PATH_DEPTH,
};

fn path(names: &[&str]) -> FolderPath {
    FolderPath::new(names.iter().map(|name| name.to_string()).collect()).unwrap()
}

fn round_trip(message: FolderMessage) {
    let bytes = message.encode().unwrap();
    assert_eq!(FolderMessage::decode(&bytes).unwrap(), message);
}

#[test]
fn every_folder_message_survives_encoding() {
    for message in [
        FolderMessage::List { path: path(&[]) },
        FolderMessage::List {
            path: path(&["notes", "ক্লাস", "🐸 frog"]),
        },
        FolderMessage::Entry {
            name: "report v2.pdf".into(),
            kind: EntryKind::File,
            size: u64::MAX,
            modified: 1_797_000_000,
        },
        FolderMessage::Entry {
            name: "ছবি".into(),
            kind: EntryKind::Folder,
            size: 0,
            modified: 0,
        },
        FolderMessage::ListEnd { more: false },
        FolderMessage::ListEnd { more: true },
        FolderMessage::Download {
            path: path(&["a.txt"]),
        },
        FolderMessage::FileStart { size: 0 },
        FolderMessage::FileStart {
            size: 5_000_000_000,
        },
        FolderMessage::FileData { bytes: vec![0] },
        FolderMessage::FileData {
            bytes: vec![0xff; MAX_FILE_CHUNK],
        },
        FolderMessage::Upload {
            path: path(&["in", "b.bin"]),
            size: 12,
            replace: true,
        },
        FolderMessage::Upload {
            path: path(&["b.bin"]),
            size: 0,
            replace: false,
        },
        FolderMessage::Ready,
        FolderMessage::Done { version: 0 },
        FolderMessage::Done { version: 7 },
        FolderMessage::MakeFolder {
            path: path(&["new"]),
        },
        FolderMessage::Delete {
            path: path(&["old", "x"]),
        },
        FolderMessage::Refused {
            reason: NoFolder::NotAllowed,
        },
        FolderMessage::Refused {
            reason: NoFolder::Failed,
        },
    ] {
        round_trip(message);
    }
}

#[test]
fn the_folder_connection_opener_is_a_control_message() {
    for yours in [true, false] {
        let message = Message::Control(Control::OpenFolder { yours });
        assert_eq!(
            Message::decode(&message.encode().unwrap()).unwrap(),
            message
        );
    }
    assert!(Message::decode(&[0x4c, 2]).is_err());
    assert!(Message::decode(&[0x4c]).is_err());
    assert!(Message::decode(&[0x4c, 1, 0]).is_err());
}

/// Names that could escape the folder, that Windows can't hold, or that gremLAN keeps for itself.
#[test]
fn unsafe_or_unportable_names_are_refused() {
    for name in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "C:",
        "file:stream",
        "a*b",
        "a?b",
        "a\"b",
        "a<b",
        "a>b",
        "a|b",
        "line\nbreak",
        "tab\there",
        "nul\0byte",
        "del\u{7f}",
        "c1\u{85}control",
        "trailing.",
        "trailing ",
        "CON",
        "con",
        "nul.txt",
        "Com1",
        "LPT9.tar.gz",
        "COM¹",
        "AUX .txt",
        ".gremlan-upload-1234",
    ] {
        assert!(check_file_name(name).is_err(), "{name:?} should be refused");
    }
    assert!(check_file_name(&"x".repeat(256)).is_err());
}

#[test]
fn ordinary_names_in_any_language_are_allowed() {
    for name in [
        "a",
        ".bashrc",
        "...hidden",
        "report v2 (final).pdf",
        "ক্লাস নোট.txt",
        "🐸",
        "CONSOLE.txt",
        "com10",
        "nul1",
        ".gremlan",
        &"x".repeat(255),
        &"ব".repeat(85), // 255 bytes of UTF-8
    ] {
        assert!(check_file_name(name).is_ok(), "{name:?} should be allowed");
    }
}

#[test]
fn paths_too_deep_or_too_long_are_refused() {
    let deep: Vec<String> = (0..MAX_PATH_DEPTH).map(|i| i.to_string()).collect();
    assert!(FolderPath::new(deep.clone()).is_ok());
    let mut deeper = deep;
    deeper.push("x".into());
    assert!(FolderPath::new(deeper).is_err());
    let long = vec!["x".repeat(255); MAX_PATH_BYTES / 255 + 1];
    assert!(FolderPath::new(long).is_err());
    assert!(FolderPath::new(vec!["ok".into(), "..".into()]).is_err());
}

/// A path is checked when decoded too: a hand-made message with `..` never reaches the host.
#[test]
fn a_hand_made_path_with_dot_dot_is_refused_when_decoded() {
    let good = FolderMessage::Download {
        path: path(&["ab"]),
    }
    .encode()
    .unwrap();
    let mut bad = good.clone();
    let at = bad.len() - 2;
    bad[at..].copy_from_slice(b"..");
    assert!(FolderMessage::decode(&good).is_ok());
    assert!(FolderMessage::decode(&bad).is_err());
}

/// These act on something inside the folder, never on the folder itself.
#[test]
fn operations_on_the_folder_root_are_refused() {
    for message in [
        FolderMessage::Download { path: path(&[]) },
        FolderMessage::Upload {
            path: path(&[]),
            size: 1,
            replace: true,
        },
        FolderMessage::MakeFolder { path: path(&[]) },
        FolderMessage::Delete { path: path(&[]) },
    ] {
        assert!(message.encode().is_err(), "{message:?}");
    }
}

#[test]
fn wrong_lengths_unknown_types_and_bad_bytes_are_refused() {
    assert!(FolderMessage::decode(&[]).is_err());
    assert!(FolderMessage::decode(&[0x40]).is_err()); // a control type, not a folder one
    assert!(FolderMessage::decode(&[0x7f]).is_err());
    assert!(FolderMessage::decode(&[0x67, 0]).is_err()); // Ready has no body
    assert!(FolderMessage::decode(&[0x62, 2]).is_err()); // ListEnd's flag is 0 or 1
    assert!(FolderMessage::decode(&[0x65]).is_err()); // empty piece
    let mut too_big = vec![0x65];
    too_big.extend(vec![0; MAX_FILE_CHUNK + 1]);
    assert!(FolderMessage::decode(&too_big).is_err());
    for reason in [0u8, 99, 0xff] {
        assert!(FolderMessage::decode(&[0x6b, reason]).is_err(), "{reason}");
    }
    // a path claiming more names than it holds
    assert!(FolderMessage::decode(&[0x60, 3, 1, b'a']).is_err());
    // an entry whose kind is neither file nor folder
    let mut entry = FolderMessage::Entry {
        name: "a".into(),
        kind: EntryKind::File,
        size: 1,
        modified: 1,
    }
    .encode()
    .unwrap();
    entry[1] = 9;
    assert!(FolderMessage::decode(&entry).is_err());
}

#[test]
fn every_short_byte_string_decodes_or_is_refused_without_panicking() {
    for first in 0x5c..=0x70u8 {
        for second in 0..=255u8 {
            for length in 1..=12 {
                let mut bytes = vec![first, second];
                bytes.resize(length + 1, second.wrapping_mul(7));
                let _ = FolderMessage::decode(&bytes);
            }
        }
    }
}

/// Hamza, 2026-12-16: a hand-made message with a path too deep or too long is refused when the
/// host decodes it, whatever the sender's own checks did.
#[test]
fn a_hand_made_path_too_deep_or_too_long_is_refused_when_decoded() {
    let kind = FolderMessage::Download { path: path(&["a"]) }
        .encode()
        .unwrap()[0];
    let message = |names: &[String]| {
        let mut bytes = vec![kind, names.len() as u8];
        for name in names {
            bytes.push(name.len() as u8);
            bytes.extend_from_slice(name.as_bytes());
        }
        bytes
    };
    let at_limit = vec!["x".repeat(255); 4]; // 1020 bytes
    assert!(FolderMessage::decode(&message(&at_limit)).is_ok());
    let too_long = vec![
        "x".repeat(255),
        "x".repeat(255),
        "x".repeat(255),
        "x".repeat(255),
        "xxxxx".into(),
    ];
    assert!(FolderMessage::decode(&message(&too_long)).is_err());
    let too_deep = vec!["a".to_string(); MAX_PATH_DEPTH + 1];
    assert!(FolderMessage::decode(&message(&too_deep)).is_err());
}

/// Puku files-1 F3, files-2 F6: Windows opens the console for these names (checked on Windows
/// 11: writing `CONOUT$` printed to the console and made no file).
#[test]
fn console_device_names_are_refused() {
    for name in ["CONIN$", "conout$", "CONOUT$.txt"] {
        assert!(check_file_name(name).is_err(), "{name:?} should be refused");
    }
}
