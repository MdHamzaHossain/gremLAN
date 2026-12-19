//! Tests for the PC's own clipboard rules in `src/controller.rs` (D-36): what the PC takes from
//! the laptop, and what it lets out. Messages are fed in directly; no network needed.

use gremlan::controller::{clipboard_for, clipboard_to_send, FromLaptop, LaptopMessages};
use gremlan::receiver::LockState;
use gremlan_clipboard::{Clipboard, Copied, LastShared};
use gremlan_proto::{Control, Event, Message, NoClipboard};
use gremlan_trust::{Capabilities, Capability, DeviceKey, PublicKey, TrustStore};
use std::sync::Arc;

struct Lock(bool);

impl LockState for Lock {
    fn is_locked(&self) -> bool {
        self.0
    }
}

fn unlocked() -> Arc<dyn LockState> {
    Arc::new(Lock(false))
}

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
    store.pair(laptop, "laptop-a", allowed).unwrap();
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
    let mut messages = LaptopMessages::new(laptop, unlocked());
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
fn laptop_text_is_not_written_while_the_pc_is_locked() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardIn]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop, Arc::new(Lock(true)));
    let said = feed(
        &mut messages,
        &store,
        &mut clipboard,
        gremlan_clipboard::pieces("hello"),
    );
    assert_eq!(said.last(), Some(&FromLaptop::Refused(NoClipboard::Locked)));
    assert!(clipboard.written.is_empty());
}

#[test]
fn laptop_text_is_refused_without_clipboard_in() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardOut]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop, unlocked());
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
    let mut messages = LaptopMessages::new(laptop, unlocked());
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
    let mut messages = LaptopMessages::new(laptop, unlocked());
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

/// D-47 (2026-12-16): in auto mode (`only_new`), the PC's clipboard goes only if it is
/// new: not sent before, and not just received from the laptop. The shortcut and `send`
/// always send.
#[test]
fn auto_mode_sends_the_pcs_clipboard_only_when_it_is_new() {
    let (laptop, store) = laptop_with(&[Capability::ClipboardIn, Capability::ClipboardOut]);
    let last = LastShared::default();
    let mut clipboard = Memory::default();
    let hold = |clipboard: &mut Memory, text: &str| {
        clipboard.holds = Copied {
            text: Some(text.into()),
            ..Copied::default()
        }
    };
    hold(&mut clipboard, "a");
    let auto =
        |clipboard: &mut Memory| clipboard_to_send(&laptop, &store, clipboard, &[], &last, true);
    assert_eq!(auto(&mut clipboard), Ok(gremlan_clipboard::pieces("a")));
    assert_eq!(auto(&mut clipboard), Ok(Vec::new()));
    hold(&mut clipboard, "b");
    assert_eq!(auto(&mut clipboard), Ok(gremlan_clipboard::pieces("b")));

    let mut messages = LaptopMessages::new(laptop, unlocked()).with_last_shared(last.clone());
    feed(
        &mut messages,
        &store,
        &mut clipboard,
        gremlan_clipboard::pieces("from the laptop"),
    );
    hold(&mut clipboard, "from the laptop");
    assert_eq!(auto(&mut clipboard), Ok(Vec::new()));
    assert_eq!(
        clipboard_to_send(&laptop, &store, &mut clipboard, &[], &last, false),
        Ok(gremlan_clipboard::pieces("from the laptop"))
    );
}

/// D-55: the laptop's `Locked` reaches the PC's loop, which takes input back.
#[test]
fn the_laptops_locked_notice_is_passed_on() {
    let (laptop, store) = laptop_with(&[Capability::Input]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop, unlocked());
    let said = feed(&mut messages, &store, &mut clipboard, vec![Control::Locked]);
    assert!(matches!(said[..], [FromLaptop::Locked]));
}

/// D-58: the laptop's `Extending` (take input back, its user may extend) and the `Granted` that
/// follows a yes reach the PC's loop; a message only the PC sends is still refused.
#[test]
fn the_laptops_extending_and_new_grant_are_passed_on() {
    let (laptop, store) = laptop_with(&[Capability::Input]);
    let mut clipboard = Memory::default();
    let mut messages = LaptopMessages::new(laptop, unlocked());
    let said = feed(
        &mut messages,
        &store,
        &mut clipboard,
        vec![
            Control::Extending,
            Control::Granted { seconds: 1800 },
            Control::Asking,
        ],
    );
    assert_eq!(
        said,
        [
            FromLaptop::Extending,
            FromLaptop::Granted(1800),
            FromLaptop::Asking
        ]
    );
    let request = Message::Control(Control::RequestInput).encode().unwrap();
    assert!(messages.on_message(&request, &store, None).is_err());
}

/// 2026-12-16: pushing at the edge while the laptop won't take input made the cursor jump.
/// The PC doesn't cross while the laptop's user is asked to extend (until the new grant), nor
/// for a moment after a locked bounce.
#[test]
fn the_pc_pauses_crossing_while_extending_and_briefly_after_a_lock() {
    use gremlan::controller::{CrossingPause, LOCKED_PAUSE};
    let now = std::time::Instant::now();
    let mut pause = CrossingPause::default();
    assert!(!pause.paused(now));
    pause.extending();
    assert!(pause.paused(now + std::time::Duration::from_secs(3600)));
    pause.extended();
    assert!(!pause.paused(now));
    pause.locked(now);
    assert!(pause.paused(now + LOCKED_PAUSE / 2));
    assert!(!pause.paused(now + LOCKED_PAUSE));
}

/// Puku PC-09 (2026-12-16): an extension means the laptop takes input again, so a pause left
/// over from a locked bounce just before ends with it.
#[test]
fn an_extension_also_ends_a_locked_pause() {
    use gremlan::controller::CrossingPause;
    let now = std::time::Instant::now();
    let mut pause = CrossingPause::default();
    pause.locked(now);
    pause.extending();
    pause.extended();
    assert!(!pause.paused(now));
}
