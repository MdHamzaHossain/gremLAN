//! Pairing from the window, between two of them on this machine over real TCP.

use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gremlan::config;
use gremlan_app::pair::{Pairing, Question};
use gremlan_trust::Capability;

struct Side {
    pairing: Pairing,
    dir: PathBuf,
}

impl Side {
    fn new(test: &str, side: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("gremlan-pair-{test}-{side}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            pairing: Pairing::default(),
            dir,
        }
    }

    fn question(&self, kind: &str) -> Question {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let view = self.pairing.view();
            if let Some(question) = view.question {
                assert_eq!(question.kind, kind);
                return question;
            }
            assert!(view.busy, "ended before `{kind}`: {view:?}");
            assert!(Instant::now() < deadline, "never asked `{kind}`");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn answer(&self, kind: &str, value: &str) {
        let id = self.question(kind).id;
        self.pairing.answer(id, value).unwrap();
    }

    fn wait_until_over(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.pairing.view().busy {
            assert!(Instant::now() < deadline, "still pairing");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn paired_with_anyone(&self) -> bool {
        config::load_store(&self.dir)
            .unwrap()
            .devices()
            .next()
            .is_some()
    }

    fn allows(&self, capability: Capability) -> bool {
        let store = config::load_store(&self.dir).unwrap();
        let allowed = store
            .devices()
            .any(|(_, device)| device.capabilities.allows(capability));
        allowed
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Two windows that have reached the code question.
fn two(test: &str) -> (Side, Side) {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (listening, connecting) = (Side::new(test, "a"), Side::new(test, "b"));
    listening
        .pairing
        .listen(&listening.dir, (Ipv4Addr::LOCALHOST, port).into())
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    connecting
        .pairing
        .connect(&connecting.dir, "127.0.0.1", port)
        .unwrap();
    (listening, connecting)
}

#[test]
fn both_show_one_code_and_each_saves_only_what_it_allowed() {
    let (a, b) = two("allow");
    let (code_a, code_b) = (a.question("code"), b.question("code"));
    assert_eq!(code_a.code.len(), 6);
    assert_eq!(code_a.code, code_b.code);
    a.answer("code", "yes");
    b.answer("code", "yes");
    a.answer("input", "yes");
    a.answer("clipboard-in", "no");
    a.answer("clipboard-out", "yes");
    a.answer("folder", "read");
    b.answer("input", "no");
    b.answer("clipboard-in", "yes");
    b.answer("clipboard-out", "no");
    b.answer("folder", "none");
    a.wait_until_over();
    b.wait_until_over();
    assert!(a.pairing.view().paired.is_some(), "{:?}", a.pairing.view());
    assert!(a.allows(Capability::Input) && a.allows(Capability::ClipboardOut));
    assert!(a.allows(Capability::FolderRead) && !a.allows(Capability::FolderModify));
    assert!(!a.allows(Capability::ClipboardIn));
    assert!(b.allows(Capability::ClipboardIn) && !b.allows(Capability::Input));
}

/// Deny: codes that differ on one screen save nothing on either side.
#[test]
fn saying_the_codes_differ_saves_nothing_anywhere() {
    let (a, b) = two("differ");
    b.answer("code", "yes");
    a.answer("code", "no");
    a.wait_until_over();
    b.wait_until_over();
    assert!(a.pairing.view().error.is_some() && b.pairing.view().error.is_some());
    assert!(!a.paired_with_anyone() && !b.paired_with_anyone());
}

/// Deny: a second click on "same code" must not allow control, the question that comes next.
#[test]
fn an_old_answer_never_answers_the_next_question() {
    let (a, b) = two("stale");
    let code = a.question("code").id;
    a.pairing.answer(code, "yes").unwrap();
    b.answer("code", "yes");
    let input = a.question("input");
    assert!(a.pairing.answer(code, "yes").is_err());
    assert_eq!(a.question("input"), input, "still asked");
    // Only a plain yes allows.
    a.answer("input", "y");
    a.answer("clipboard-in", "");
    a.answer("clipboard-out", "YES");
    a.answer("folder", "write");
    a.wait_until_over();
    assert!(a.paired_with_anyone());
    for capability in [
        Capability::Input,
        Capability::ClipboardIn,
        Capability::ClipboardOut,
        Capability::FolderRead,
        Capability::FolderModify,
    ] {
        assert!(!a.allows(capability), "{capability:?}");
    }
}

#[test]
fn only_one_pairing_at_a_time_and_an_address_is_needed() {
    let side = Side::new("busy", "a");
    assert!(side.pairing.connect(&side.dir, "  ", 1).is_err());
    assert!(!side.pairing.view().busy);
    let here = (Ipv4Addr::LOCALHOST, 0).into();
    side.pairing.listen(&side.dir, here).unwrap();
    assert!(side.pairing.listen(&side.dir, here).is_err());
}
