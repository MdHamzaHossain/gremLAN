//! Wire messages between gremLAN machines.
//!
//! This crate only turns events into bytes and back, and refuses malformed bytes. It does not
//! decide who may send what: that is enforced on the receiving machine by `gremlan-trust`.
//! Replay protection and encryption belong to the secure channel (task 4), not here.

mod error;
mod event;

pub use error::ProtocolError;
pub use event::{
    Axis, Edge, Event, State, BUTTON_CODES, KEY_CODES, MAX_EVENT_SIZE, MAX_MOTION_DELTA, MAX_SCROLL,
};
