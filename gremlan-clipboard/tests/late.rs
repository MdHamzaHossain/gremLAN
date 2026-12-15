//! A clipboard that arrives later (`LateClipboard`): `receive` listens at once while the
//! desktop's dialog waits for an answer (review 2026-12-16, Puku H-2).

use gremlan_clipboard::{Clipboard, Copied, LateClipboard};

struct Memory(Vec<String>);
impl Clipboard for Memory {
    fn read(&mut self) -> Result<Copied, String> {
        Ok(Copied {
            text: self.0.last().cloned(),
            ..Copied::default()
        })
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.0.push(text.to_owned());
        Ok(())
    }
}

#[test]
fn before_it_arrives_reading_and_writing_fail_and_after_they_work() {
    let late = LateClipboard::default();
    let mut handle = late.clone();
    assert!(handle.read().is_err());
    assert!(handle.write("too early").is_err());
    late.arrive(Box::new(Memory(Vec::new())));
    handle.write("hello").unwrap();
    assert_eq!(handle.read().unwrap().text.as_deref(), Some("hello"));
}
