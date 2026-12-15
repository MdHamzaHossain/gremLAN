//! Serving this machine's shared folder on one folder connection (D-44, D-45).
//!
//! Every message is checked here, on the host, against what this machine's own trust store
//! gave the asking device: `folder-read` to list and download, `folder-modify` to upload, make
//! folders and delete. A device without the permission is told `NotAllowed` before anything
//! else, so it doesn't even learn whether a folder is shared.
//!
//! One operation at a time. Anything unexpected (a piece of a file nobody announced, an answer
//! only a host sends, more bytes than announced) ends the connection: there is no safe way to
//! guess what the other side meant. An upload cut off for any reason leaves nothing behind
//! (`Upload`'s drop deletes its temporary file).

use std::io::{Read, Write};
use std::sync::Mutex;
use std::time::SystemTime;

use gremlan_proto::{EntryKind, FolderMessage, FolderPath, NoFolder, MAX_FILE_CHUNK};
use gremlan_trust::{Capability, ChannelReader, ChannelWriter, PublicKey, TrustStore};

use crate::{Change, ChangeLog, SharedFolder};

/// Most entries sent for one listing; more are reported with `ListEnd { more: true }`.
pub const MAX_LIST_ENTRIES: usize = 10_000;

/// What one device may do with this machine's shared folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Access {
    pub read: bool,
    pub modify: bool,
}

impl Access {
    /// From this machine's trust store (modify includes read: `TrustStore::allows`).
    pub fn of(store: &TrustStore, device: &PublicKey) -> Self {
        Self {
            read: store.allows(device, Capability::FolderRead),
            modify: store.allows(device, Capability::FolderModify),
        }
    }
}

/// This machine's shared folder and its change log, or nothing shared.
#[derive(Default)]
pub struct Host {
    shared: Option<(SharedFolder, Mutex<ChangeLog>)>,
}

impl Host {
    /// Share nothing: every operation is answered `NotShared` (or `NotAllowed`).
    pub fn none() -> Self {
        Self::default()
    }

    pub fn new(folder: SharedFolder, log: ChangeLog) -> Self {
        Self {
            shared: Some((folder, Mutex::new(log))),
        }
    }

    pub fn folder(&self) -> Option<&SharedFolder> {
        self.shared.as_ref().map(|(folder, _)| folder)
    }

    /// Answer `device`'s requests until the connection ends or goes wrong.
    pub fn serve<R: Read, W: Write>(
        &self,
        reader: &mut ChannelReader<R>,
        writer: &mut ChannelWriter<W>,
        device: &str,
        access: Access,
    ) -> Result<(), String> {
        loop {
            let message = receive(reader)?;
            let needed = match &message {
                FolderMessage::List { .. } | FolderMessage::Download { .. } => access.read,
                FolderMessage::Upload { .. }
                | FolderMessage::MakeFolder { .. }
                | FolderMessage::Delete { .. } => access.modify,
                other => return Err(format!("unexpected folder message: {other:?}")),
            };
            if !needed {
                refuse(writer, NoFolder::NotAllowed)?;
                continue;
            }
            let Some((folder, log)) = &self.shared else {
                refuse(writer, NoFolder::NotShared)?;
                continue;
            };
            match message {
                FolderMessage::List { path } => match folder.list(&path, MAX_LIST_ENTRIES) {
                    Ok((entries, more)) => {
                        for entry in entries {
                            send(
                                writer,
                                FolderMessage::Entry {
                                    name: entry.name,
                                    kind: entry.kind,
                                    size: entry.size,
                                    modified: entry.modified,
                                },
                            )?;
                        }
                        send(writer, FolderMessage::ListEnd { more })?;
                    }
                    Err(reason) => refuse(writer, reason)?,
                },
                FolderMessage::Download { path } => match folder.download(&path) {
                    Ok((file, size)) => {
                        send(writer, FolderMessage::FileStart { size })?;
                        send_file(writer, file, size)?;
                    }
                    Err(reason) => refuse(writer, reason)?,
                },
                FolderMessage::Upload {
                    path,
                    size,
                    replace,
                } => {
                    let mut upload = match folder.upload(&path, size, replace) {
                        Ok(upload) => upload,
                        Err(reason) => {
                            refuse(writer, reason)?;
                            continue;
                        }
                    };
                    send(writer, FolderMessage::Ready)?;
                    while upload.remaining() > 0 {
                        match receive(reader)? {
                            FolderMessage::FileData { bytes } => {
                                if let Err(reason) = upload.write(&bytes) {
                                    // The sender is mid-file; say why, then end the connection.
                                    let _ = refuse(writer, reason);
                                    return Err(format!("upload of {path} failed: {reason:?}"));
                                }
                            }
                            other => return Err(format!("expected file data, got {other:?}")),
                        }
                    }
                    match upload.finish() {
                        Ok(change) => {
                            let version = record(log, device, change, &path);
                            send(writer, FolderMessage::Done { version })?;
                        }
                        Err(reason) => refuse(writer, reason)?,
                    }
                }
                FolderMessage::MakeFolder { path } => match folder.make_folder(&path) {
                    Ok(made) => {
                        if made {
                            record(log, device, Change::MadeFolder, &path);
                        }
                        send(writer, FolderMessage::Done { version: 0 })?;
                    }
                    Err(reason) => refuse(writer, reason)?,
                },
                FolderMessage::Delete { path } => match folder.delete(&path) {
                    Ok(()) => {
                        record(log, device, Change::Deleted, &path);
                        send(writer, FolderMessage::Done { version: 0 })?;
                    }
                    Err(reason) => refuse(writer, reason)?,
                },
                _ => unreachable!("other messages ended the connection above"),
            }
        }
    }
}

/// Log a change and show it on this machine's terminal. A log that can't be written doesn't
/// undo the change; it is reported here, and the version is given as 0.
fn record(log: &Mutex<ChangeLog>, device: &str, change: Change, path: &FolderPath) -> u32 {
    let mut log = log.lock().unwrap_or_else(|p| p.into_inner());
    let version = log
        .record(device, change, path, SystemTime::now())
        .unwrap_or_else(|error| {
            eprintln!("could not write the shared-folder log: {error}");
            0
        });
    let what = match change {
        Change::Uploaded => "uploaded",
        Change::Replaced => "replaced",
        Change::MadeFolder => "made the folder",
        Change::Deleted => "deleted",
    };
    if version == 0 {
        println!("Shared folder: {device} {what} {path}");
    } else {
        println!("Shared folder: {device} {what} {path} (version {version})");
    }
    version
}

/// Send exactly `size` bytes of `file`. A file that got shorter meanwhile ends the connection
/// (the other side then deletes what it got).
fn send_file<W: Write>(
    writer: &mut ChannelWriter<W>,
    mut file: std::fs::File,
    size: u64,
) -> Result<(), String> {
    let mut buffer = vec![0u8; MAX_FILE_CHUNK];
    let mut left = size;
    while left > 0 {
        let want = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let got = file.read(&mut buffer[..want]).map_err(|e| e.to_string())?;
        if got == 0 {
            return Err("the file got shorter while it was sent".into());
        }
        send(
            writer,
            FolderMessage::FileData {
                bytes: buffer[..got].to_vec(),
            },
        )?;
        left -= got as u64;
    }
    Ok(())
}

pub(crate) fn receive<R: Read>(reader: &mut ChannelReader<R>) -> Result<FolderMessage, String> {
    let bytes = reader.receive().map_err(|e| e.to_string())?;
    FolderMessage::decode(&bytes).map_err(|e| e.to_string())
}

pub(crate) fn send<W: Write>(
    writer: &mut ChannelWriter<W>,
    message: FolderMessage,
) -> Result<(), String> {
    let bytes = message.encode().map_err(|e| e.to_string())?;
    writer.send(&bytes).map_err(|e| e.to_string())
}

fn refuse<W: Write>(writer: &mut ChannelWriter<W>, reason: NoFolder) -> Result<(), String> {
    send(writer, FolderMessage::Refused { reason })
}

/// For listings shown to a user: `File` / `Folder`.
pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Folder => "folder",
    }
}
