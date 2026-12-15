//! Shared folders (D-44, D-45): one folder per machine, which paired devices may read or modify
//! by the permission each was given. `Host` serves this machine's folder on a folder
//! connection; `Asker` uses another machine's.

mod asker;
mod folder;
mod host;
mod log;
mod space;

pub use asker::{describe, new_folder, AskError, Asker};
pub use folder::{Change, Entry, SharedFolder, Upload};
pub use host::{kind_name, Access, Host, MAX_LIST_ENTRIES};
pub use log::{utc_time, ChangeLog};
