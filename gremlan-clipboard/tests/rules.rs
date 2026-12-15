//! Tests for `gremlan-clipboard/src/lib.rs`: what may leave, pieces, and putting them together.

use std::time::{Duration, Instant};

use gremlan_clipboard::{outgoing, pieces, Assembler, Copied, MIN_GAP};
use gremlan_proto::{Control, NoClipboard, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_CHUNK};

fn text(text: &str) -> Copied {
    Copied {
        text: Some(text.into()),
        ..Copied::default()
    }
}

fn ignored() -> Vec<String> {
    vec!["KeePass.exe".into()]
}

// ---------------- what may leave

#[test]
fn plain_text_may_leave() {
    assert_eq!(outgoing(&text("hello"), &ignored()), Ok("hello"));
    let exactly = "x".repeat(MAX_CLIPBOARD_BYTES);
    assert!(outgoing(&text(&exactly), &[]).is_ok());
}

#[test]
fn secret_text_never_leaves() {
    let secret = Copied {
        sensitive: true,
        ..text("hunter2")
    };
    assert_eq!(outgoing(&secret, &[]), Err(NoClipboard::Sensitive));
}

#[test]
fn text_from_an_ignored_app_never_leaves_whatever_the_case() {
    let from_keepass = Copied {
        app: Some("keepass.EXE".into()),
        ..text("hunter2")
    };
    assert_eq!(
        outgoing(&from_keepass, &ignored()),
        Err(NoClipboard::Sensitive)
    );
    let from_editor = Copied {
        app: Some("notepad.exe".into()),
        ..text("notes")
    };
    assert_eq!(outgoing(&from_editor, &ignored()), Ok("notes"));
}

#[test]
fn empty_or_non_text_or_too_large_is_refused_not_cut() {
    assert_eq!(outgoing(&Copied::default(), &[]), Err(NoClipboard::Empty));
    assert_eq!(outgoing(&text(""), &[]), Err(NoClipboard::Empty));
    let too_big = "x".repeat(MAX_CLIPBOARD_BYTES + 1);
    assert_eq!(outgoing(&text(&too_big), &[]), Err(NoClipboard::TooLarge));
}

// ---------------- pieces and assembly

fn assemble(messages: &[Control], assembler: &mut Assembler, now: Instant) -> Option<String> {
    let mut done = None;
    for message in messages {
        match message {
            Control::ClipboardStart { length } => assembler.start(*length).unwrap(),
            Control::ClipboardData { bytes } => {
                if let Some(text) = assembler.data(bytes, now).unwrap() {
                    done = Some(text);
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    done
}

#[test]
fn text_survives_pieces_even_split_inside_a_character() {
    // 3-byte characters, so some pieces end in the middle of one.
    let long: String = "ক".repeat(MAX_CLIPBOARD_BYTES / 3);
    let messages = pieces(&long);
    assert_eq!(messages.len(), 1 + long.len().div_ceil(MAX_CLIPBOARD_CHUNK));
    for message in &messages {
        assert!(gremlan_proto::Message::Control(message.clone())
            .encode()
            .is_ok());
    }
    let mut assembler = Assembler::new();
    assert_eq!(
        assemble(&messages, &mut assembler, Instant::now()),
        Some(long)
    );
    assert_eq!(
        assemble(&pieces("hi"), &mut assembler, Instant::now() + MIN_GAP),
        Some("hi".into())
    );
}

#[test]
fn a_piece_without_a_start_or_beyond_the_length_ends_the_session() {
    let mut assembler = Assembler::new();
    assert!(assembler.data(b"x", Instant::now()).is_err());

    let mut assembler = Assembler::new();
    assembler.start(2).unwrap();
    assert!(assembler.data(b"abc", Instant::now()).is_err());
}

#[test]
fn a_second_start_before_the_first_text_is_whole_ends_the_session() {
    let mut assembler = Assembler::new();
    assembler.start(10).unwrap();
    assert!(assembler.start(10).is_err());
}

#[test]
fn text_that_is_not_utf8_ends_the_session() {
    let mut assembler = Assembler::new();
    assembler.start(2).unwrap();
    assert!(assembler.data(&[0xc3, 0x28], Instant::now()).is_err());
}

#[test]
fn texts_closer_than_the_gap_are_dropped() {
    let mut assembler = Assembler::new();
    let start = Instant::now();
    assert!(assemble(&pieces("one"), &mut assembler, start).is_some());
    assert_eq!(
        assemble(
            &pieces("two"),
            &mut assembler,
            start + Duration::from_millis(50)
        ),
        None
    );
    assert!(assemble(
        &pieces("three"),
        &mut assembler,
        start + Duration::from_millis(50) + MIN_GAP
    )
    .is_some());
}
