//! Tests for the PC's own clipboard rules in `src/controller.rs` (D-36): what the PC takes from
//! the laptop, and what it lets out. Messages are fed in directly; no network needed.

use gremlan::controller::{clipboard_for, FromLaptop, LaptopMessages};
use gremlan_clipboard::{Clipboard, Copied};
use gremlan_proto::{Control, Event, Message, NoClipboard};
use gremlan_trust::{Capabilities, Capability, DeviceKey, PublicKey, TrustStore};

#[derive(Default)]
struct Memory {
    holds: Copied,
    written: Vec<String>,
}

impl Clipboard for Memory {
    fn read(&mut self) -> Result<Copied, String> {
        Ok(self.holds.clone())
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.written.push(text.to_owned());
        Ok(())
    }
}

fn laptop_with(capabilities: &[Capability]) -> (PublicKey, TrustStore) {
    let laptop = DeviceKey::generate().unwrap().public();
    let mut store = TrustStore::new();
    let allowed = capabilities
        .iter()
        .fold(Capabilities::none(), |all, c| all.with(*c));
    store.pair(laptop, "T490s", allowed).unwrap();
    (laptop, store)
}

fn feed(
    messages: &mut LaptopMessages,
    store: &TrustStore,
    clipboard: &mut Memory,
    controls: Vec<Control>,
) -> Vec<FromLaptop> {
    controls
        .into_iter()
        .map(|control| {
            let bytes = Message::Control(control).encode().unwrap();
            messages.on_message(&bytes, store, Some(clipboard)).unwrap()
        })
        .collect()
}

#[test]
fn laptop_text_is_written_when_the_pc_allows_clipboard_in() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardIn]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop);
    let said = feed(
        &mut messages,
        &store,
        &mut clipboard,
        gremlan_clipboard::pieces("hello"),
    );
    assert_eq!(said.last(), Some(&FromLaptop::Clipboard(5)));
    assert_eq!(clipboard.written, ["hello"]);
}

#[test]
fn laptop_text_is_refused_without_clipboard_in() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardOut]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop);
    let said = feed(
        &mut messages,
        &store,
        &mut clipboard,
        gremlan_clipboard::pieces("hello"),
    );
    assert_eq!(
        said.last(),
        Some(&FromLaptop::Refused(NoClipboard::NotAllowed))
    );
    assert!(clipboard.written.is_empty());
}

#[test]
fn input_or_broken_pieces_from_the_laptop_end_the_session() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardIn]);
    let mut messages = LaptopMessages::new(laptop);
    let input = Message::Input(Event::ReleaseAll).encode().unwrap();
    assert!(messages.on_message(&input, &store, None).is_err());
    let piece = Message::Control(Control::ClipboardData {
        bytes: b"x".to_vec(),
    })
    .encode()
    .unwrap();
    assert!(messages.on_message(&piece, &store, None).is_err());
}

#[test]
fn ended_and_refusals_are_reported() {
    let (laptop, store) = laptop_with(&[]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop);
    let said = feed(
        &mut messages,
        &store,
        &mut clipboard,
        vec![
            Control::NoClipboard {
                reason: NoClipboard::Locked,
            },
            Control::Ended,
        ],
    );
    assert_eq!(
        said,
        [
            FromLaptop::NoClipboard(NoClipboard::Locked),
            FromLaptop::Ended
        ]
    );
}

#[test]
fn the_pcs_clipboard_goes_only_to_a_laptop_with_clipboard_out_and_never_if_secret() {
    let mut clipboard = Memory {
        holds: Copied {
            text: Some("from the PC".into()),
            ..Copied::default()
        },
        ..Memory::default()
    };
    let (laptop, store) = laptop_with(&[Capability::ClipboardOut]);
    assert_eq!(
        clipboard_for(&laptop, &store, &mut clipboard, &[]),
        Ok(gremlan_clipboard::pieces("from the PC"))
    );
    let (laptop, store) = laptop_with(&[Capability::ClipboardIn, Capability::Input]);
    assert_eq!(
        clipboard_for(&laptop, &store, &mut clipboard, &[]),
        Err(NoClipboard::NotAllowed)
    );
    let (laptop, store) = laptop_with(&[Capability::ClipboardOut]);
    clipboard.holds.sensitive = true;
    assert_eq!(
        clipboard_for(&laptop, &store, &mut clipboard, &[]),
        Err(NoClipboard::Sensitive)
    );
}
