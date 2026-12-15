//! Messages on a shared-folder connection (D-44, D-45): list, download, upload, make a folder,
//! delete, and the answers.
//!
//! A folder connection starts with `Control::OpenFolder`; after it, only these messages are
//! used. Their type bytes (0x60 and up) don't overlap with input or control messages, so one
//! sent on the wrong connection is refused, not misread.
//!
//! Paths are lists of names, never strings with separators, and every name is checked here
//! (`check_file_name`) when decoded and when encoded: a name that could leave the folder, that
//! Windows can't store, or that gremLAN keeps for itself never reaches either side's disk code.

use crate::error::ProtocolError;

/// Most names in a path: a folder 32 levels down is deep enough for anything shared by hand.
pub const MAX_PATH_DEPTH: usize = 32;

/// Most bytes of names in a path, so any message fits a 4,096-byte channel frame (D-22).
pub const MAX_PATH_BYTES: usize = 1024;

/// Longest name, in bytes of UTF-8: the limit of common file systems (ext4, NTFS in practice).
pub const MAX_FILE_NAME_BYTES: usize = 255;

/// Largest piece of a file in one message: fits a 4,096-byte channel frame, like the clipboard.
pub const MAX_FILE_CHUNK: usize = 4_000;

/// Names starting with this are gremLAN's own (temporary uploads): never listed or uploaded.
pub const RESERVED_PREFIX: &str = ".gremlan-";

const TYPE_LIST: u8 = 0x60;
const TYPE_ENTRY: u8 = 0x61;
const TYPE_LIST_END: u8 = 0x62;
const TYPE_DOWNLOAD: u8 = 0x63;
const TYPE_FILE_START: u8 = 0x64;
const TYPE_FILE_DATA: u8 = 0x65;
const TYPE_UPLOAD: u8 = 0x66;
const TYPE_READY: u8 = 0x67;
const TYPE_DONE: u8 = 0x68;
const TYPE_MAKE_FOLDER: u8 = 0x69;
const TYPE_DELETE: u8 = 0x6a;
const TYPE_REFUSED: u8 = 0x6b;

/// Characters Windows refuses in a name, plus both separators. Refused on every system, so a
/// file uploaded from Linux can always be saved on Windows.
const FORBIDDEN: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Windows device names: a file called `NUL` or `com1.txt` opens a device, not a file.
/// `CONIN$` and `CONOUT$` are the console (review 2026-12-16: writing `CONOUT$` on Windows 11
/// printed to the console and made no file).
const DEVICE_NAMES: [&str; 30] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "COM¹", "COM²", "COM³", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9", "LPT¹", "LPT²", "LPT³", "CONIN$", "CONOUT$",
];

/// Whether `name` may be one name in a shared-folder path.
pub fn check_file_name(name: &str) -> Result<(), ProtocolError> {
    let bad = name.is_empty()
        || name.len() > MAX_FILE_NAME_BYTES
        // also covers `.` and `..`
        || name.ends_with(['.', ' '])
        || name.contains(FORBIDDEN)
        || name.chars().any(char::is_control)
        || name.starts_with(RESERVED_PREFIX)
        || is_device_name(name);
    if bad {
        Err(ProtocolError::InvalidFileName)
    } else {
        Ok(())
    }
}

/// `NUL`, `nul.txt` and `AUX .txt` all name a device on Windows.
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_uppercase();
    DEVICE_NAMES.contains(&stem.as_str())
}

/// A path inside a shared folder: zero names for the folder itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FolderPath(Vec<String>);

impl FolderPath {
    pub fn new(names: Vec<String>) -> Result<Self, ProtocolError> {
        if names.len() > MAX_PATH_DEPTH {
            return Err(ProtocolError::OutOfRange {
                field: "path depth",
                value: names.len() as i64,
            });
        }
        let bytes: usize = names.iter().map(String::len).sum();
        if bytes > MAX_PATH_BYTES {
            return Err(ProtocolError::OutOfRange {
                field: "path bytes",
                value: bytes as i64,
            });
        }
        for name in &names {
            check_file_name(name)?;
        }
        Ok(Self(names))
    }

    /// The shared folder itself.
    pub fn root() -> Self {
        Self(Vec::new())
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Display for FolderPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.join("/"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File = 1,
    Folder = 2,
}

/// Why a folder operation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoFolder {
    /// the asking device lacks folder-read (or folder-modify, for a change)
    NotAllowed = 1,
    /// this machine shares no folder
    NotShared = 2,
    /// nothing there (links count as nothing: they are never followed)
    NotFound = 3,
    /// something is already there, and the upload didn't ask to replace it
    Exists = 4,
    /// a folder where a file was expected
    NotAFile = 5,
    /// a file where a folder was expected
    NotAFolder = 6,
    /// the disk filled up; the partial file was deleted
    DiskFull = 7,
    /// any other failure on the host's disk
    Failed = 8,
}

impl NoFolder {
    const ALL: [NoFolder; 8] = [
        Self::NotAllowed,
        Self::NotShared,
        Self::NotFound,
        Self::Exists,
        Self::NotAFile,
        Self::NotAFolder,
        Self::DiskFull,
        Self::Failed,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderMessage {
    /// asker: what is in this folder?
    List { path: FolderPath },
    /// host: one thing in the listed folder. `modified` is seconds since 1970 (0 if unknown).
    Entry {
        name: String,
        kind: EntryKind,
        size: u64,
        modified: u64,
    },
    /// host: the listing is complete (`more`: there were more entries than the host sends)
    ListEnd { more: bool },
    /// asker: send me this file
    Download { path: FolderPath },
    /// host, answering `Download`: `size` bytes of `FileData` follow
    FileStart { size: u64 },
    /// either side: the next piece of the file being sent
    FileData { bytes: Vec<u8> },
    /// asker: I want to put `size` bytes here; `replace` an existing file?
    Upload {
        path: FolderPath,
        size: u64,
        replace: bool,
    },
    /// host, answering `Upload`: send the pieces
    Ready,
    /// host: done. For an upload, the file's version number in the host's log; else 0.
    Done { version: u32 },
    /// asker: make this folder
    MakeFolder { path: FolderPath },
    /// asker: delete this file, or this folder and everything in it
    Delete { path: FolderPath },
    /// host: not done, and why
    Refused { reason: NoFolder },
}

impl FolderMessage {
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let mut out = Vec::new();
        match self {
            Self::List { path } => {
                out.push(TYPE_LIST);
                put_path(&mut out, path);
            }
            Self::Entry {
                name,
                kind,
                size,
                modified,
            } => {
                out.push(TYPE_ENTRY);
                out.push(*kind as u8);
                out.extend_from_slice(&size.to_be_bytes());
                out.extend_from_slice(&modified.to_be_bytes());
                put_name(&mut out, name);
            }
            Self::ListEnd { more } => {
                out.push(TYPE_LIST_END);
                out.push(u8::from(*more));
            }
            Self::Download { path } => {
                out.push(TYPE_DOWNLOAD);
                put_path(&mut out, path);
            }
            Self::FileStart { size } => {
                out.push(TYPE_FILE_START);
                out.extend_from_slice(&size.to_be_bytes());
            }
            Self::FileData { bytes } => {
                out.push(TYPE_FILE_DATA);
                out.extend_from_slice(bytes);
            }
            Self::Upload {
                path,
                size,
                replace,
            } => {
                out.push(TYPE_UPLOAD);
                out.extend_from_slice(&size.to_be_bytes());
                out.push(u8::from(*replace));
                put_path(&mut out, path);
            }
            Self::Ready => out.push(TYPE_READY),
            Self::Done { version } => {
                out.push(TYPE_DONE);
                out.extend_from_slice(&version.to_be_bytes());
            }
            Self::MakeFolder { path } => {
                out.push(TYPE_MAKE_FOLDER);
                put_path(&mut out, path);
            }
            Self::Delete { path } => {
                out.push(TYPE_DELETE);
                put_path(&mut out, path);
            }
            Self::Refused { reason } => {
                out.push(TYPE_REFUSED);
                out.push(*reason as u8);
            }
        }
        Ok(out)
    }

    /// Decode one message. Never panics, whatever the bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let message_type = *bytes.first().ok_or(ProtocolError::Empty)?;
        let mut body = Body {
            bytes,
            at: 1,
            message_type,
        };
        let message = match message_type {
            TYPE_LIST => Self::List { path: body.path()? },
            TYPE_ENTRY => {
                let kind = match body.byte()? {
                    1 => EntryKind::File,
                    2 => EntryKind::Folder,
                    other => {
                        return Err(ProtocolError::OutOfRange {
                            field: "kind",
                            value: i64::from(other),
                        })
                    }
                };
                Self::Entry {
                    kind,
                    size: body.u64()?,
                    modified: body.u64()?,
                    name: body.name()?,
                }
            }
            TYPE_LIST_END => Self::ListEnd { more: body.flag()? },
            TYPE_DOWNLOAD => Self::Download { path: body.path()? },
            TYPE_FILE_START => Self::FileStart { size: body.u64()? },
            // Any length from one byte up; `validate` bounds it.
            TYPE_FILE_DATA => Self::FileData {
                bytes: body.rest().to_vec(),
            },
            TYPE_UPLOAD => Self::Upload {
                size: body.u64()?,
                replace: body.flag()?,
                path: body.path()?,
            },
            TYPE_READY => Self::Ready,
            TYPE_DONE => Self::Done {
                version: u32::from_be_bytes(body.take(4)?.try_into().expect("took 4")),
            },
            TYPE_MAKE_FOLDER => Self::MakeFolder { path: body.path()? },
            TYPE_DELETE => Self::Delete { path: body.path()? },
            TYPE_REFUSED => {
                let byte = body.byte()?;
                let reason = NoFolder::ALL
                    .into_iter()
                    .find(|reason| *reason as u8 == byte)
                    .ok_or(ProtocolError::OutOfRange {
                        field: "reason",
                        value: i64::from(byte),
                    })?;
                Self::Refused { reason }
            }
            other => return Err(ProtocolError::UnknownEventType(other)),
        };
        body.finish()?;
        message.validate()?;
        Ok(message)
    }

    fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            // `FolderPath::new` checked the names; these act on something inside the folder.
            Self::Download { path }
            | Self::Upload { path, .. }
            | Self::MakeFolder { path }
            | Self::Delete { path } => {
                if path.is_root() {
                    return Err(ProtocolError::OutOfRange {
                        field: "path depth",
                        value: 0,
                    });
                }
            }
            Self::Entry { name, .. } => check_file_name(name)?,
            Self::FileData { bytes } => {
                if !(1..=MAX_FILE_CHUNK).contains(&bytes.len()) {
                    return Err(ProtocolError::OutOfRange {
                        field: "piece",
                        value: bytes.len() as i64,
                    });
                }
            }
            Self::List { .. }
            | Self::ListEnd { .. }
            | Self::FileStart { .. }
            | Self::Ready
            | Self::Done { .. }
            | Self::Refused { .. } => {}
        }
        Ok(())
    }
}

fn put_name(out: &mut Vec<u8>, name: &str) {
    out.push(name.len() as u8); // checked: at most 255 bytes
    out.extend_from_slice(name.as_bytes());
}

fn put_path(out: &mut Vec<u8>, path: &FolderPath) {
    out.push(path.0.len() as u8); // checked: at most MAX_PATH_DEPTH
    for name in &path.0 {
        put_name(out, name);
    }
}

/// Reads a message body front to back; running out, or bytes left over, is an error.
struct Body<'b> {
    bytes: &'b [u8],
    at: usize,
    message_type: u8,
}

impl<'b> Body<'b> {
    fn take(&mut self, count: usize) -> Result<&'b [u8], ProtocolError> {
        let end = self.at + count;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(ProtocolError::WrongLength {
                event_type: self.message_type,
                expected: end,
                actual: self.bytes.len(),
            })?;
        self.at = end;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    fn flag(&mut self) -> Result<bool, ProtocolError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(ProtocolError::InvalidState(other)),
        }
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_be_bytes(
            self.take(8)?.try_into().expect("took 8"),
        ))
    }

    fn name(&mut self) -> Result<String, ProtocolError> {
        let length = usize::from(self.byte()?);
        let name =
            std::str::from_utf8(self.take(length)?).map_err(|_| ProtocolError::InvalidFileName)?;
        check_file_name(name)?;
        Ok(name.to_owned())
    }

    fn path(&mut self) -> Result<FolderPath, ProtocolError> {
        let count = usize::from(self.byte()?);
        if count > MAX_PATH_DEPTH {
            return Err(ProtocolError::OutOfRange {
                field: "path depth",
                value: count as i64,
            });
        }
        let names = (0..count)
            .map(|_| self.name())
            .collect::<Result<Vec<_>, _>>()?;
        FolderPath::new(names)
    }

    fn rest(&mut self) -> &'b [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    fn finish(&self) -> Result<(), ProtocolError> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(ProtocolError::WrongLength {
                event_type: self.message_type,
                expected: self.at,
                actual: self.bytes.len(),
            })
        }
    }
}
