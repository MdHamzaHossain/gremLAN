//! Asking another machine for its shared folder (D-44, D-45): list, download, upload, make a
//! folder, delete.
//!
//! The host decides what is allowed; this side only keeps its own disk safe. A download is
//! written to a hidden temporary file and appears under its name only when complete, never over
//! an existing file (`name (1).ext` instead); a cut-off download leaves nothing behind. A file's
//! name is the one this side asked for; inside a folder downloaded whole, the names are the
//! host's, checked like every name (review 2026-12-16, Puku files-3 F4).
//!
//! After a `Broken` error the connection is in an unknown state: drop the `Asker`.

use std::fmt::{self, Display, Formatter};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use gremlan_proto::{FolderMessage, FolderPath, NoFolder, MAX_FILE_CHUNK};
use gremlan_trust::{ChannelReader, ChannelWriter};

use crate::folder::temp_file;
use crate::host::{receive, send, MAX_LIST_ENTRIES};
use crate::Entry;

/// Most `name (n)` tries when a downloaded name is taken.
const MAX_COPIES: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    /// the host said no, and why
    Refused(NoFolder),
    /// the connection failed or went wrong, or this machine's disk did
    Broken(String),
}

impl Display for AskError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => f.write_str(describe(*reason)),
            Self::Broken(reason) => f.write_str(reason),
        }
    }
}

/// Words for a refusal, for the terminal.
pub fn describe(reason: NoFolder) -> &'static str {
    match reason {
        NoFolder::NotAllowed => "that device hasn't allowed this here",
        NoFolder::NotShared => "that device shares no folder",
        NoFolder::NotFound => "nothing there",
        NoFolder::Exists => "already there (upload --replace to replace a file)",
        NoFolder::NotAFile => "that is a folder",
        NoFolder::NotAFolder => "that is a file",
        NoFolder::DiskFull => "not enough free space there",
        NoFolder::Failed => "it failed on that device",
    }
}

pub struct Asker<R, W> {
    reader: ChannelReader<R>,
    writer: ChannelWriter<W>,
}

impl<R: Read, W: Write> Asker<R, W> {
    pub fn new(reader: ChannelReader<R>, writer: ChannelWriter<W>) -> Self {
        Self { reader, writer }
    }

    /// What is in the folder at `path`, and whether the host had more than it sent. A host that
    /// sends more than `MAX_LIST_ENTRIES` (what a real host stops at) is broken or hostile: the
    /// listing would only grow (review 2026-12-16, Puku files-2 F2).
    pub fn list(&mut self, path: &FolderPath) -> Result<(Vec<Entry>, bool), AskError> {
        self.send(FolderMessage::List { path: path.clone() })?;
        let mut entries = Vec::new();
        loop {
            match self.receive()? {
                FolderMessage::Entry { .. } if entries.len() >= MAX_LIST_ENTRIES => {
                    return Err(AskError::Broken(
                        "the other side listed more entries than it may".into(),
                    ))
                }
                FolderMessage::Entry {
                    name,
                    kind,
                    size,
                    modified,
                } => entries.push(Entry {
                    name,
                    kind,
                    size,
                    modified,
                }),
                FolderMessage::ListEnd { more } => return Ok((entries, more)),
                FolderMessage::Refused { reason } => return Err(AskError::Refused(reason)),
                other => return Err(unexpected(&other)),
            }
        }
    }

    /// Download the file at `path` into `folder`, under its own name (or `name (n)` if taken).
    /// Returns where it was saved.
    pub fn download(&mut self, path: &FolderPath, folder: &Path) -> Result<PathBuf, AskError> {
        let name = path
            .names()
            .last()
            .ok_or_else(|| broken("nothing to download"))?
            .clone();
        self.send(FolderMessage::Download { path: path.clone() })?;
        let size = match self.receive()? {
            FolderMessage::FileStart { size } => size,
            FolderMessage::Refused { reason } => return Err(AskError::Refused(reason)),
            other => return Err(unexpected(&other)),
        };
        let free = crate::space::free_bytes(folder).map_err(|e| broken(&e.to_string()))?;
        if free < size {
            return Err(broken("not enough free space on this machine"));
        }
        let (temp, mut file) =
            temp_file(folder, "download").map_err(|reason| broken(describe(reason)))?;
        let partial = Partial(Some(temp));
        let mut left = size;
        while left > 0 {
            match self.receive()? {
                FolderMessage::FileData { bytes } if bytes.len() as u64 <= left => {
                    file.write_all(&bytes).map_err(|e| broken(&e.to_string()))?;
                    left -= bytes.len() as u64;
                }
                other => return Err(unexpected(&other)),
            }
        }
        file.sync_all().map_err(|e| broken(&e.to_string()))?;
        drop(file);
        // Marked before it has its name, so it never appears unmarked (the mark is part of the
        // file, so the hard link or rename keeps it).
        #[cfg(windows)]
        mark_from_another_computer(partial.0.as_ref().expect("not kept yet"));
        partial.keep_as(folder, &name)
    }

    /// Upload the local file `local` to `path`; `replace` an existing file there. Returns the
    /// file's version number in the host's log.
    pub fn upload(
        &mut self,
        local: &Path,
        path: &FolderPath,
        replace: bool,
    ) -> Result<u32, AskError> {
        let mut file =
            File::open(local).map_err(|e| broken(&format!("{}: {e}", local.display())))?;
        let meta = file.metadata().map_err(|e| broken(&e.to_string()))?;
        if !meta.is_file() {
            return Err(broken(&format!("{} is not a file", local.display())));
        }
        let size = meta.len();
        self.send(FolderMessage::Upload {
            path: path.clone(),
            size,
            replace,
        })?;
        match self.receive()? {
            FolderMessage::Ready => {}
            FolderMessage::Refused { reason } => return Err(AskError::Refused(reason)),
            other => return Err(unexpected(&other)),
        }
        let mut buffer = vec![0u8; MAX_FILE_CHUNK];
        let mut left = size;
        while left > 0 {
            let want = buffer
                .len()
                .min(usize::try_from(left).unwrap_or(usize::MAX));
            let got = file
                .read(&mut buffer[..want])
                .map_err(|e| broken(&e.to_string()))?;
            if got == 0 {
                return Err(broken("the file got shorter while it was sent"));
            }
            let piece = FolderMessage::FileData {
                bytes: buffer[..got].to_vec(),
            };
            if let Err(error) = self.send(piece) {
                // The host may have said why before closing (disk full): read it if so.
                return Err(match self.receive() {
                    Ok(FolderMessage::Refused { reason }) => AskError::Refused(reason),
                    _ => error,
                });
            }
            left -= got as u64;
        }
        match self.receive()? {
            FolderMessage::Done { version } => Ok(version),
            FolderMessage::Refused { reason } => Err(AskError::Refused(reason)),
            other => Err(unexpected(&other)),
        }
    }

    pub fn make_folder(&mut self, path: &FolderPath) -> Result<(), AskError> {
        self.send(FolderMessage::MakeFolder { path: path.clone() })?;
        self.done()
    }

    /// Delete the file at `path`, or the folder and everything in it.
    pub fn delete(&mut self, path: &FolderPath) -> Result<(), AskError> {
        self.send(FolderMessage::Delete { path: path.clone() })?;
        self.done()
    }

    fn done(&mut self) -> Result<(), AskError> {
        match self.receive()? {
            FolderMessage::Done { .. } => Ok(()),
            FolderMessage::Refused { reason } => Err(AskError::Refused(reason)),
            other => Err(unexpected(&other)),
        }
    }

    fn send(&mut self, message: FolderMessage) -> Result<(), AskError> {
        send(&mut self.writer, message).map_err(|e| broken(&e))
    }

    fn receive(&mut self) -> Result<FolderMessage, AskError> {
        receive(&mut self.reader).map_err(|e| broken(&e))
    }
}

/// A download's temporary file, deleted unless kept.
struct Partial(Option<PathBuf>);

impl Partial {
    /// Give the complete file its name in `folder`, never replacing anything there.
    fn keep_as(mut self, folder: &Path, name: &str) -> Result<PathBuf, AskError> {
        let temp = self.0.as_ref().expect("kept once").clone();
        for copy in 0..MAX_COPIES {
            let target = folder.join(copy_name(name, copy));
            // A hard link fails if the name is taken, with no gap between check and use. Some
            // disks (FAT, exFAT) have no hard links: there, check and rename.
            match fs::hard_link(&temp, &target) {
                Ok(()) => return Ok(target),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) if target.symlink_metadata().is_ok() => continue,
                Err(_) => {
                    fs::rename(&temp, &target).map_err(|e| broken(&e.to_string()))?;
                    self.0 = None;
                    return Ok(target);
                }
            }
        }
        Err(broken(&format!("too many copies of {name} here already")))
    }
}

/// D-53: mark a downloaded file the way a browser does (the `Zone.Identifier` stream, zone 3:
/// "Internet"), so Windows warns before running it and Office opens it in Protected View. A disk
/// without streams (FAT, exFAT) can't hold the mark; the file is kept unmarked, as Windows itself
/// does there.
#[cfg(windows)]
fn mark_from_another_computer(file: &Path) {
    let mut stream = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let _ = fs::write(&stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(temp) = self.0.take() {
            let _ = fs::remove_file(temp);
        }
    }
}

/// Make a new folder called `name` in `folder`, or `name (1)`... if taken: a downloaded folder
/// never merges into one already there. `create_dir` fails if the name exists, so there is no
/// gap between checking and making.
pub fn new_folder(folder: &Path, name: &str) -> Result<PathBuf, AskError> {
    for copy in 0..MAX_COPIES {
        let target = folder.join(copy_name(name, copy));
        match fs::create_dir(&target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(broken(&format!("{}: {error}", target.display()))),
        }
    }
    Err(broken(&format!("too many copies of {name} here already")))
}

/// `report.pdf`, `report (1).pdf`, `report (2).pdf`... (`.bashrc` → `.bashrc (1)`).
fn copy_name(name: &str, copy: u32) -> String {
    if copy == 0 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({copy}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({copy})"),
    }
}

fn broken(reason: &str) -> AskError {
    AskError::Broken(reason.to_owned())
}

fn unexpected(message: &FolderMessage) -> AskError {
    broken(&format!("unexpected answer: {message:?}"))
}
