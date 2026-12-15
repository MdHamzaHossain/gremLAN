//! The host's shared folder (D-44, D-45): list, download, upload, make folders, delete.
//!
//! Every path arrives as a list of names `gremlan-proto` already checked (no `..`, no
//! separators, nothing Windows can't store). Here each name is walked from the folder down, and
//! anything that is a link (a symlink, or a junction on Windows) counts as "not found": links
//! are never followed, so nothing outside the folder can be reached through one.
//!
//! Uploads go to a hidden temporary file in the target folder and are renamed into place only
//! once complete; dropping an unfinished upload deletes the temporary file.
//!
//! Known limit: between checking a path and opening it, a program on the host itself could swap
//! a folder for a link. That needs someone already running code on the host as this user, which
//! is outside what this protects against (docs/THREAT_MODEL.md).

use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use gremlan_proto::{check_file_name, EntryKind, FolderPath, NoFolder, RESERVED_PREFIX};

/// One thing in a listed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    /// bytes, for a file; 0 for a folder
    pub size: u64,
    /// seconds since 1970, or 0 if the system doesn't say
    pub modified: u64,
}

/// What a finished operation changed, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Uploaded,
    Replaced,
    MadeFolder,
    Deleted,
}

pub struct SharedFolder {
    root: PathBuf,
}

impl SharedFolder {
    /// Share `path`, which must be an existing folder that neither holds nor lies inside
    /// gremLAN's config folder (it has the device key: D-45).
    pub fn open(path: &Path, config_dir: &Path) -> Result<Self, String> {
        let shown = path.display();
        let root = fs::canonicalize(path).map_err(|e| format!("can't share {shown}: {e}"))?;
        if !root.is_dir() {
            return Err(format!("can't share {shown}: it is not a folder"));
        }
        if let Ok(config) = fs::canonicalize(config_dir) {
            if config.starts_with(&root) || root.starts_with(&config) {
                return Err(format!(
                    "can't share {shown}: it holds gremLAN's own settings and key ({})",
                    config_dir.display()
                ));
            }
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Up to `limit` entries of the folder at `path`, and whether there were more. Links, names
    /// another system couldn't store, and gremLAN's temporary files are left out.
    pub fn list(&self, path: &FolderPath, limit: usize) -> Result<(Vec<Entry>, bool), NoFolder> {
        let folder = match self.find(path)? {
            (folder, Some(meta)) if meta.is_dir() => folder,
            (_, Some(_)) => return Err(NoFolder::NotAFolder),
            (_, None) => return Err(NoFolder::NotFound),
        };
        let mut entries = Vec::new();
        for item in fs::read_dir(&folder).map_err(refusal)? {
            let Ok(item) = item else { continue };
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue; // not UTF-8
            };
            if check_file_name(&name).is_err() {
                continue; // includes our temporary files
            }
            let Ok(meta) = item.path().symlink_metadata() else {
                continue;
            };
            let kind = if meta.file_type().is_symlink() {
                continue;
            } else if meta.is_dir() {
                EntryKind::Folder
            } else if meta.is_file() {
                EntryKind::File
            } else {
                continue; // devices, sockets, pipes
            };
            if entries.len() == limit {
                return Ok((entries, true));
            }
            entries.push(Entry {
                name,
                kind,
                size: if kind == EntryKind::File {
                    meta.len()
                } else {
                    0
                },
                modified: modified(&meta),
            });
        }
        Ok((entries, false))
    }

    /// The file at `path`, opened for reading, and its size.
    pub fn download(&self, path: &FolderPath) -> Result<(File, u64), NoFolder> {
        match self.find(path)? {
            (file, Some(meta)) if meta.is_file() => {
                let file = File::open(file).map_err(refusal)?;
                let size = file.metadata().map_err(refusal)?.len();
                Ok((file, size))
            }
            (_, Some(_)) => Err(NoFolder::NotAFile),
            (_, None) => Err(NoFolder::NotFound),
        }
    }

    /// Start putting `size` bytes at `path`. An existing file is replaced only if `replace`; an
    /// existing folder never is.
    pub fn upload(&self, path: &FolderPath, size: u64, replace: bool) -> Result<Upload, NoFolder> {
        let (target, existing) = self.find(path)?;
        check_replace(existing.as_ref(), replace)?;
        let parent = target
            .parent()
            .expect("a path inside the folder has a parent");
        // D-46: refuse at once what the disk can't hold. The new file sits beside the old one
        // until the rename, so a replacement needs the full size too.
        if crate::space::free_bytes(parent).map_err(refusal)? < size {
            return Err(NoFolder::DiskFull);
        }
        let (temp, file) = temp_file(parent, "upload")?;
        Ok(Upload {
            temp,
            file: Some(file),
            target,
            remaining: size,
            replace,
        })
    }

    /// Make the folder at `path`; `Ok(false)` if it was already there.
    pub fn make_folder(&self, path: &FolderPath) -> Result<bool, NoFolder> {
        match self.find(path)? {
            (_, Some(meta)) if meta.is_dir() => Ok(false),
            (_, Some(_)) => Err(NoFolder::Exists),
            (folder, None) => {
                fs::create_dir(folder).map_err(refusal)?;
                Ok(true)
            }
        }
    }

    /// Delete the file at `path`, or the folder and everything in it. Links inside a deleted
    /// folder are removed, never followed (`remove_dir_all` doesn't follow them).
    pub fn delete(&self, path: &FolderPath) -> Result<(), NoFolder> {
        match self.find(path)? {
            (folder, Some(meta)) if meta.is_dir() => fs::remove_dir_all(folder).map_err(refusal),
            (file, Some(_)) => fs::remove_file(file).map_err(refusal),
            (_, None) => Err(NoFolder::NotFound),
        }
    }

    /// Walk `path` from the folder down. Every folder on the way must be a real folder; the last
    /// name may be missing (`None`). A link anywhere is "not found".
    fn find(&self, path: &FolderPath) -> Result<(PathBuf, Option<Metadata>), NoFolder> {
        let mut here = self.root.clone();
        let names = path.names();
        for (i, name) in names.iter().enumerate() {
            here.push(name);
            let last = i + 1 == names.len();
            match here.symlink_metadata() {
                Ok(meta) if meta.file_type().is_symlink() => return Err(NoFolder::NotFound),
                Ok(meta) if last => return Ok((here, Some(meta))),
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(NoFolder::NotAFolder),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return if last {
                        Ok((here, None))
                    } else {
                        Err(NoFolder::NotFound)
                    };
                }
                Err(error) => return Err(refusal(error)),
            }
        }
        let meta = here.symlink_metadata().map_err(refusal)?;
        Ok((here, Some(meta)))
    }
}

/// An upload in progress. Dropped before `finish`, its temporary file is deleted.
pub struct Upload {
    temp: PathBuf,
    file: Option<File>,
    target: PathBuf,
    remaining: u64,
    replace: bool,
}

impl Upload {
    pub fn remaining(&self) -> u64 {
        self.remaining
    }

    /// The next piece. More bytes than announced is refused.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), NoFolder> {
        if bytes.len() as u64 > self.remaining {
            return Err(NoFolder::Failed);
        }
        let file = self.file.as_mut().ok_or(NoFolder::Failed)?;
        file.write_all(bytes).map_err(refusal)?;
        self.remaining -= bytes.len() as u64;
        Ok(())
    }

    /// Put the complete file in place. Fewer bytes than announced is refused.
    pub fn finish(mut self) -> Result<Change, NoFolder> {
        if self.remaining != 0 {
            return Err(NoFolder::Failed);
        }
        let file = self.file.take().ok_or(NoFolder::Failed)?;
        file.sync_all().map_err(refusal)?;
        drop(file);
        // Checked again: the host may have changed the folder while the bytes came in.
        let existing = match self.target.symlink_metadata() {
            Ok(meta) => Some(meta),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(refusal(error)),
        };
        check_replace(existing.as_ref(), self.replace)?;
        fs::rename(&self.temp, &self.target).map_err(refusal)?;
        Ok(if existing.is_some() {
            Change::Replaced
        } else {
            Change::Uploaded
        })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        self.file.take();
        // After a successful rename there is nothing at `temp` any more.
        let _ = fs::remove_file(&self.temp);
    }
}

fn check_replace(existing: Option<&Metadata>, replace: bool) -> Result<(), NoFolder> {
    match existing {
        None => Ok(()),
        Some(meta) if meta.file_type().is_symlink() => Err(NoFolder::NotFound),
        Some(meta) if meta.is_dir() => Err(NoFolder::NotAFile),
        Some(_) if replace => Ok(()),
        Some(_) => Err(NoFolder::Exists),
    }
}

/// A new hidden file in `folder` that nobody else is using (`create_new` never opens an
/// existing file or follows a link).
/// `kind` is `upload` on a host, `download` on the asking side.
pub(crate) fn temp_file(folder: &Path, kind: &str) -> Result<(PathBuf, File), NoFolder> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{RESERVED_PREFIX}{kind}-{}-{number}", std::process::id());
        let path = folder.join(name);
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(refusal(error)),
        }
    }
}

fn modified(meta: &Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

/// The reason to give the other side for a disk error. The details stay on the host.
pub(crate) fn refusal(error: io::Error) -> NoFolder {
    match error.kind() {
        ErrorKind::NotFound => NoFolder::NotFound,
        ErrorKind::AlreadyExists => NoFolder::Exists,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => NoFolder::DiskFull,
        ErrorKind::NotADirectory => NoFolder::NotAFolder,
        ErrorKind::IsADirectory => NoFolder::NotAFile,
        _ => NoFolder::Failed,
    }
}
