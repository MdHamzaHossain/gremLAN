//! Tests for `src/pairing.rs` over real TCP on this machine (docs/THREAT_MODEL.md rule 6).

use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use gremlan::pairing::{self, FolderAccess, PairingQuestions};
use gremlan_trust::{Capability, DeviceKey, PublicKey, TrustStore};

/// Answers fixed in advance; records the codes it was shown.
struct Answers {
    codes_match: bool,
    allow_input: bool,
    clipboard_in: bool,
    clipboard_out: bool,
    folder: FolderAccess,
    shown: Arc<Mutex<Vec<(String, String)>>>,
}

impl Answers {
    fn new(codes_match: bool, allow_input: bool) -> Self {
        Self {
            codes_match,
            allow_input,
            clipboard_in: false,
            clipboard_out: false,
            folder: FolderAccess::None,
            shown: Arc::default(),
        }
    }

    fn clipboard(mut self, clipboard_in: bool, clipboard_out: bool) -> Self {
        self.clipboard_in = clipboard_in;
        self.clipboard_out = clipboard_out;
        self
    }

    fn folder(mut self, folder: FolderAccess) -> Self {
        self.folder = folder;
        self
    }
}

impl PairingQuestions for Answers {
    fn codes_match(&self, code: &str, their_name: &str) -> bool {
        self.shown
            .lock()
            .unwrap()
            .push((code.to_owned(), their_name.to_owned()));
        self.codes_match
    }
    fn allow_input(&self, _their_name: &str) -> bool {
        self.allow_input
    }
    fn allow_clipboard_in(&self, _their_name: &str) -> bool {
        self.clipboard_in
    }
    fn folder_access(&self, _their_name: &str) -> FolderAccess {
        self.folder
    }
    fn allow_clipboard_out(&self, _their_name: &str) -> bool {
        self.clipboard_out
    }
}

struct Outcome {
    laptop: Result<pairing::Paired, String>,
    pc: Result<pairing::Paired, String>,
    laptop_store: TrustStore,
    pc_store: TrustStore,
    laptop_key: PublicKey,
    pc_key: PublicKey,
    laptop_shown: Vec<(String, String)>,
    pc_shown: Vec<(String, String)>,
}

fn pair(laptop_answers: Answers, pc_answers: Answers, pc_name: &str) -> Outcome {
    let laptop_key = DeviceKey::generate().unwrap();
    let pc_key = DeviceKey::generate().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let laptop_shown = Arc::clone(&laptop_answers.shown);
    let pc_shown = Arc::clone(&pc_answers.shown);

    let laptop_public = laptop_key.public();
    let laptop_thread = thread::spawn(move || {
        let mut store = TrustStore::new();
        let result = pairing::listen(
            listener,
            &laptop_key,
            "laptop-a",
            &mut store,
            &laptop_answers,
        );
        (result, store)
    });
    let mut pc_store = TrustStore::new();
    let pc = pairing::connect(address, &pc_key, pc_name, &mut pc_store, &pc_answers);
    let (laptop, laptop_store) = laptop_thread.join().unwrap();
    let laptop_shown = laptop_shown.lock().unwrap().clone();
    let pc_shown = pc_shown.lock().unwrap().clone();
    Outcome {
        laptop,
        pc,
        laptop_store,
        pc_store,
        laptop_key: laptop_public,
        pc_key: pc_key.public(),
        laptop_shown,
        pc_shown,
    }
}

#[test]
fn when_both_say_yes_each_saves_the_other_and_the_laptop_grants_input() {
    let outcome = pair(Answers::new(true, true), Answers::new(true, false), "PC");
    assert_eq!(outcome.laptop.unwrap().name, "PC");
    assert_eq!(outcome.pc.unwrap().name, "laptop-a");

    let pc_on_laptop = outcome.laptop_store.device(&outcome.pc_key).unwrap();
    assert_eq!(pc_on_laptop.name, "PC");
    assert!(outcome
        .laptop_store
        .allows(&outcome.pc_key, Capability::Input));

    // The PC's user said no to control: it pins the laptop but lets it do nothing there.
    assert!(outcome.pc_store.is_paired(&outcome.laptop_key));
    assert!(!outcome
        .pc_store
        .allows(&outcome.laptop_key, Capability::Input));
}

#[test]
fn both_screens_show_the_same_code_and_the_other_name() {
    let outcome = pair(Answers::new(true, false), Answers::new(true, false), "PC");
    let (laptop_code, laptop_saw) = &outcome.laptop_shown[0];
    let (pc_code, pc_saw) = &outcome.pc_shown[0];
    assert_eq!(laptop_code, pc_code);
    assert_eq!(laptop_code.len(), 6);
    assert_eq!(laptop_saw, "PC");
    assert_eq!(pc_saw, "laptop-a");
}

#[test]
fn pairing_without_allowing_input_saves_the_device_with_nothing_allowed() {
    let outcome = pair(Answers::new(true, false), Answers::new(true, false), "PC");
    let pc = outcome.pc_key;
    assert!(outcome.laptop_store.is_paired(&pc));
    assert!(!outcome.laptop_store.allows(&pc, Capability::Input));
}

#[test]
fn if_the_laptop_user_says_the_codes_differ_nothing_is_saved_on_either_side() {
    let outcome = pair(Answers::new(false, true), Answers::new(true, false), "PC");
    assert!(outcome.laptop.is_err());
    assert!(outcome.pc.is_err());
    assert_eq!(outcome.laptop_store, TrustStore::new());
    assert_eq!(outcome.pc_store, TrustStore::new());
}

#[test]
fn if_the_pc_user_says_the_codes_differ_nothing_is_saved_on_either_side() {
    let outcome = pair(Answers::new(true, true), Answers::new(false, false), "PC");
    assert!(outcome.laptop.is_err());
    assert!(outcome.pc.is_err());
    assert_eq!(outcome.laptop_store, TrustStore::new());
    assert_eq!(outcome.pc_store, TrustStore::new());
}

#[test]
fn a_name_that_could_fake_the_indicator_is_refused_before_any_question() {
    let outcome = pair(
        Answers::new(true, true),
        Answers::new(true, false),
        "\u{202E}CP", // displays as "PC" reversed
    );
    assert!(outcome.laptop.is_err());
    assert!(outcome.laptop_shown.is_empty(), "the code was shown anyway");
    assert_eq!(outcome.laptop_store, TrustStore::new());
}

#[test]
fn a_peer_that_answers_anything_but_confirm_gets_nothing_saved() {
    use gremlan_proto::{Control, Message};
    use gremlan_trust::Channel;
    use std::net::TcpStream;

    let laptop_key = DeviceKey::generate().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let laptop = thread::spawn(move || {
        let mut store = TrustStore::new();
        let answers = Answers::new(true, true);
        let result = pairing::listen(listener, &laptop_key, "laptop-a", &mut store, &answers);
        (result, store)
    });

    // A peer that follows the protocol up to the code, then says something else and stays.
    let stream = TcpStream::connect(address).unwrap();
    let key = DeviceKey::generate().unwrap();
    let mut channel = Channel::connect(stream, &key, |_| true).unwrap();
    let hello = Message::Control(Control::Hello { name: "PC".into() });
    channel.send(&hello.encode().unwrap()).unwrap();
    channel.receive().unwrap(); // their Hello
    channel.receive().unwrap(); // their Confirm
    channel
        .send(&Message::Control(Control::Ended).encode().unwrap())
        .unwrap();

    let (result, store) = laptop.join().unwrap();
    assert!(result.is_err());
    assert_eq!(store, TrustStore::new());
    drop(channel);
}

#[test]
fn each_side_chooses_clipboard_each_way() {
    // The laptop takes text from the PC but keeps its own; the PC shares both ways.
    let laptop = Answers::new(true, true).clipboard(true, false);
    let pc = Answers::new(true, false).clipboard(true, true);
    let outcome = pair(laptop, pc, "PC");
    let (laptop_store, pc_key) = (&outcome.laptop_store, &outcome.pc_key);
    assert!(laptop_store.allows(pc_key, Capability::ClipboardIn));
    assert!(!laptop_store.allows(pc_key, Capability::ClipboardOut));
    let (pc_store, laptop_key) = (&outcome.pc_store, &outcome.laptop_key);
    assert!(pc_store.allows(laptop_key, Capability::ClipboardIn));
    assert!(pc_store.allows(laptop_key, Capability::ClipboardOut));
}

/// D-87: whichever side listened, each user decides about their own machine alone, so two
/// machines can control each other, or only one way, with one pairing.
#[test]
fn each_side_decides_about_control_of_its_own_machine() {
    for (laptop_says, pc_says) in [(true, true), (true, false), (false, true), (false, false)] {
        let outcome = pair(
            Answers::new(true, laptop_says),
            Answers::new(true, pc_says),
            "PC",
        );
        let pc_may = outcome
            .laptop_store
            .allows(&outcome.pc_key, Capability::Input);
        let laptop_may = outcome
            .pc_store
            .allows(&outcome.laptop_key, Capability::Input);
        assert_eq!((pc_may, laptop_may), (laptop_says, pc_says));
    }
}

#[test]
fn saying_no_to_the_clipboard_saves_no_clipboard_permission() {
    let outcome = pair(Answers::new(true, true), Answers::new(true, false), "PC");
    let laptop_store = &outcome.laptop_store;
    assert!(!laptop_store.allows(&outcome.pc_key, Capability::ClipboardIn));
    assert!(!laptop_store.allows(&outcome.pc_key, Capability::ClipboardOut));
}

/// D-44: each side decides access to its own shared folder: none, read or modify.
#[test]
fn each_side_chooses_access_to_its_own_shared_folder() {
    let laptop = Answers::new(true, true).folder(FolderAccess::Modify);
    let pc = Answers::new(true, true).folder(FolderAccess::Read);
    let outcome = pair(laptop, pc, "PC");
    let (laptop_store, pc_key) = (&outcome.laptop_store, &outcome.pc_key);
    assert!(laptop_store.allows(pc_key, Capability::FolderModify));
    let (pc_store, laptop_key) = (&outcome.pc_store, &outcome.laptop_key);
    assert!(pc_store.allows(laptop_key, Capability::FolderRead));
    assert!(!pc_store.allows(laptop_key, Capability::FolderModify));
    let none = pair(Answers::new(true, true), Answers::new(true, true), "PC");
    assert!(!none
        .laptop_store
        .allows(&none.pc_key, Capability::FolderRead));
    assert!(!none
        .pc_store
        .allows(&none.laptop_key, Capability::FolderRead));
}
