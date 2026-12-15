//! Shared folders (D-44, D-45): one folder per machine, which paired devices may read or modify
//! by the permission each was given.

mod folder;
mod log;
mod space;

pub use folder::{Change, Entry, SharedFolder, Upload};
pub use log::{utc_time, ChangeLog};
