//! Wire messages between gremLAN machines.
//!
//! This crate only turns messages into bytes and back, and refuses malformed bytes. It does not
//! decide who may send what: that is enforced on the receiving machine by `gremlan-trust`.
//! Replay protection and encryption belong to the secure channel (task 4), not here.

mod error;
mod event;
mod folder;
mod message;

pub use error::ProtocolError;
pub use event::{
    Axis, Edge, Event, State, BUTTON_CODES, KEY_CODES, MAX_EVENT_SIZE, MAX_MOTION_DELTA, MAX_SCROLL,
};
pub use folder::{
    check_file_name, EntryKind, FolderMessage, FolderPath, NoFolder, MAX_FILE_CHUNK,
    MAX_FILE_NAME_BYTES, MAX_PATH_BYTES, MAX_PATH_DEPTH, RESERVED_PREFIX,
};
pub use message::{
    Control, Message, NoClipboard, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_CHUNK, MAX_EDGE_KEYS,
    MAX_GRANT_SECONDS, MAX_NAME_BYTES, MAX_SCREEN_SIDE,
};
