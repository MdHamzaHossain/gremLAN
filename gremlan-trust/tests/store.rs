//! Tests for `gremlan-trust/src/store.rs`: who is paired and with which capabilities.

use gremlan_trust::store::MAX_NAME_LEN;
use gremlan_trust::{Capabilities, Capability, DeviceKey, PublicKey, StoreError, TrustStore};

fn key() -> PublicKey {
    DeviceKey::generate().unwrap().public()
}

fn hex(key: &PublicKey) -> String {
    key.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn pairing_alone_allows_nothing() {
    let pc = key();
    let mut store = TrustStore::new();
    store.pair(pc, "PC", Capabilities::none()).unwrap();
    assert!(store.is_paired(&pc));
    for capability in [
        Capability::Input,
        Capability::ClipboardIn,
        Capability::ClipboardOut,
        Capability::FolderRead,
        Capability::FolderModify,
    ] {
        assert!(!store.allows(&pc, capability));
    }
}

#[test]
fn each_capability_is_granted_separately() {
    let pc = key();
    let mut store = TrustStore::new();
    store
        .pair(pc, "PC", Capabilities::none().with(Capability::ClipboardIn))
        .unwrap();
    assert!(store.allows(&pc, Capability::ClipboardIn));
    assert!(!store.allows(&pc, Capability::Input));
    assert!(!store.allows(&pc, Capability::FolderRead));
}

/// D-44: modify includes read, read never includes modify.
#[test]
fn folder_modify_includes_read_and_read_alone_does_not_modify() {
    let (reader, changer) = (key(), key());
    let mut store = TrustStore::new();
    let read = Capabilities::none().with(Capability::FolderRead);
    store.pair(reader, "reader", read).unwrap();
    let modify = Capabilities::none().with(Capability::FolderModify);
    store.pair(changer, "changer", modify).unwrap();
    assert!(store.allows(&reader, Capability::FolderRead));
    assert!(!store.allows(&reader, Capability::FolderModify));
    assert!(store.allows(&changer, Capability::FolderRead));
    assert!(store.allows(&changer, Capability::FolderModify));
}

/// The unused `files` word of before D-44 is no longer a permission.
#[test]
fn the_old_files_word_is_refused() {
    let text = format!("{} input,files PC\n", hex(&key()));
    assert!(TrustStore::from_text(&text).is_err());
}

#[test]
fn an_unknown_key_is_allowed_nothing() {
    let store = TrustStore::new();
    assert!(!store.allows(&key(), Capability::Input));
}

#[test]
fn the_list_survives_writing_and_reading_back() {
    let mut store = TrustStore::new();
    store
        .pair(
            key(),
            "the office's PC",
            Capabilities::none().with(Capability::Input),
        )
        .unwrap();
    store
        .pair(
            key(),
            "laptop-a ল্যাপটপ 🐸",
            Capabilities::none()
                .with(Capability::ClipboardIn)
                .with(Capability::FolderModify),
        )
        .unwrap();
    store.pair(key(), "phone", Capabilities::none()).unwrap();
    assert_eq!(TrustStore::from_text(&store.to_text()).unwrap(), store);
}

#[test]
fn a_hand_edited_list_with_comments_and_windows_line_ends_is_read() {
    let pc = key();
    let text = format!("# mine\r\n\r\n{} input,folder-read PC\r\n", hex(&pc));
    let store = TrustStore::from_text(&text).unwrap();
    assert!(store.allows(&pc, Capability::Input));
    assert!(store.allows(&pc, Capability::FolderRead));
    assert!(!store.allows(&pc, Capability::ClipboardIn));
    assert_eq!(store.device(&pc).unwrap().name, "PC");
}

#[test]
fn any_bad_line_rejects_the_whole_list() {
    let good = format!("{} input PC", hex(&key()));
    let other = hex(&key());
    let cases = [
        format!("{} input", other),                   // no name
        format!("{} admin PC2", other),               // unknown capability
        format!("{} input,input PC2", other),         // listed twice
        format!("{} Input PC2", other),               // wrong case
        format!("{} input, files PC2", other),        // space splits the list
        format!("{} input PC2", &other[..62]),        // key too short
        format!("{}00 input PC2", other),             // key too long
        format!("{}zz input PC2", &other[..62]),      // not hex
        format!(" {} input PC2", other),              // leading space
        format!("{} input \u{1b}[2J", other),         // terminal escape in the name
        format!("{} input line\u{2028}break", other), // Unicode line separator
        format!("{} input {}", other, "x".repeat(MAX_NAME_LEN + 1)),
        good.clone(), // same device twice
    ];
    for bad in cases {
        let text = format!("{good}\n{bad}\n");
        match TrustStore::from_text(&text) {
            Err(StoreError::BadLine { line: 2, .. }) => {}
            other => panic!("accepted or wrong error for {bad:?}: {other:?}"),
        }
    }
}

#[test]
fn a_name_of_exactly_the_maximum_length_is_accepted() {
    let mut store = TrustStore::new();
    let name = "ল".repeat(MAX_NAME_LEN); // characters, not bytes
    assert!(store.pair(key(), &name, Capabilities::none()).is_ok());
}

#[test]
fn names_that_could_fake_the_indicator_are_refused_when_pairing() {
    let mut store = TrustStore::new();
    for name in [
        "",
        "   ",
        "PC\nnobody",
        "\u{7}",
        "a\u{85}b",
        "\u{202E}CP", // shows as "PC" reversed: right-to-left override
        "PC\u{2066}x\u{2069}",
        "P\u{200B}C",
        "\u{FEFF}PC",
    ] {
        assert!(
            matches!(
                store.pair(key(), name, Capabilities::none()),
                Err(StoreError::BadName(_))
            ),
            "{name:?}"
        );
    }
}

#[test]
fn unpairing_forgets_the_device() {
    let pc = key();
    let mut store = TrustStore::new();
    store
        .pair(pc, "PC", Capabilities::none().with(Capability::Input))
        .unwrap();
    assert!(store.unpair(&pc));
    assert!(!store.allows(&pc, Capability::Input));
    assert!(!store.unpair(&pc));
}

#[test]
fn setting_capabilities_of_an_unpaired_device_does_nothing() {
    let mut store = TrustStore::new();
    let stranger = key();
    assert!(!store.set_capabilities(&stranger, Capabilities::none().with(Capability::Input)));
    assert!(!store.is_paired(&stranger));
}

#[test]
fn bangla_names_with_joiners_are_accepted() {
    let mut store = TrustStore::new();
    // Bangla uses the zero-width joiner and non-joiner (U+200D, U+200C) in normal spelling.
    for name in ["হামজার ল্যাপটপ", "র\u{200D}্যাব", "ক\u{200C}্ষ"]
    {
        assert!(
            store.pair(key(), name, Capabilities::none()).is_ok(),
            "{name:?}"
        );
    }
}
