//! The folder commands typed in `gremlan receive` and `gremlan control` (D-44): `ls`,
//! `download`, `upload [--replace]`, `mkdir`, `delete`, `cancel`.
//!
//! These only ask; the machine whose folder it is decides what is allowed (`gremlan_files::Host`).
//! This side keeps its own disk safe: downloads never replace anything here, and uploading a
//! folder skips links (what a link points to is never sent).
//!
//! Paths on the other machine are typed with `/` or `\`; paths with spaces go in double quotes.

use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gremlan_files::{kind_name, new_folder, AskError, Asker};
use gremlan_proto::{check_file_name, EntryKind, FolderPath, NoFolder};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderCommand {
    /// `ls [path]`
    List(FolderPath),
    /// `download <path> [local folder]`; `None`: the Downloads folder
    Download {
        remote: FolderPath,
        into: Option<PathBuf>,
    },
    /// `upload [--replace] <local file or folder> [there]`, like `cp` (D-48): `there` an
    /// existing folder (or `None`: the top) gets it inside; otherwise `there` is its new path,
    /// and missing folders on the way are made.
    Upload {
        local: PathBuf,
        there: Option<FolderPath>,
        replace: bool,
    },
    /// `mkdir <path>`: and every missing folder on the way
    MakeFolder(FolderPath),
    /// `delete <path>`: a file, or a folder and everything in it
    Delete(FolderPath),
    /// `cancel`: stop the transfer running now
    Cancel,
}

/// The commands, for the terminal's help line.
pub const HELP: &str = "folders: ls [path], download <path> [here], upload [--replace] <file or \
                        folder> [folder or new path there], mkdir <path>, delete <path>, cancel";

/// Read a typed line. `None`: not a folder command (something else may be); `Some(Err)`: a
/// folder command typed wrong, and what is wrong.
pub fn parse(line: &str) -> Option<Result<FolderCommand, String>> {
    let first = line.split_whitespace().next()?.to_ascii_lowercase();
    if !matches!(
        first.as_str(),
        "ls" | "download" | "upload" | "mkdir" | "delete" | "cancel"
    ) {
        return None;
    }
    Some(parse_words(&first, line))
}

fn parse_words(command: &str, line: &str) -> Result<FolderCommand, String> {
    let words = words(line)?;
    let args = &words[1..];
    let usage = |text: &str| Err(format!("usage: {text}"));
    match (command, args) {
        ("ls", []) => Ok(FolderCommand::List(FolderPath::root())),
        ("ls", [path]) => Ok(FolderCommand::List(remote_path(path)?)),
        ("ls", _) => usage("ls [path] (quote a path with spaces)"),
        ("download", [path]) => Ok(FolderCommand::Download {
            remote: remote_item(path)?,
            into: None,
        }),
        ("download", [path, into]) => Ok(FolderCommand::Download {
            remote: remote_item(path)?,
            into: Some(PathBuf::from(into)),
        }),
        ("download", _) => usage("download <path there> [folder here]"),
        ("upload", args) => {
            let (replace, args) = match args {
                [flag, rest @ ..] if flag == "--replace" => (true, rest),
                [flag, ..] if flag.starts_with("--") => {
                    return usage("upload [--replace] <file or folder here> [path there]")
                }
                _ => (false, args),
            };
            let (local, there) = match args {
                [local] => (local, None),
                [local, there] => (local, Some(remote_path(there)?)),
                _ => return usage("upload [--replace] <file or folder here> [path there]"),
            };
            Ok(FolderCommand::Upload {
                local: PathBuf::from(local),
                there,
                replace,
            })
        }
        ("mkdir", [path]) => Ok(FolderCommand::MakeFolder(remote_item(path)?)),
        ("mkdir", _) => usage("mkdir <path there>"),
        ("delete", [path]) => Ok(FolderCommand::Delete(remote_item(path)?)),
        ("delete", _) => usage("delete <path there>"),
        ("cancel", []) => Ok(FolderCommand::Cancel),
        _ => usage("cancel"),
    }
}

/// Split a line into words; `"..."` keeps spaces (no escapes, so Windows paths type as they
/// are).
pub fn words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if started {
        words.push(current);
    }
    Ok(words)
}

/// A path in the other machine's shared folder, typed with `/` or `\`; empty or `/` is the
/// folder itself.
pub fn remote_path(text: &str) -> Result<FolderPath, String> {
    let names: Vec<String> = text
        .split(['/', '\\'])
        .filter(|name| !name.is_empty())
        .map(String::from)
        .collect();
    FolderPath::new(names).map_err(|e| format!("`{text}`: {e}"))
}

/// Like `remote_path`, but something inside the folder, not the folder itself.
fn remote_item(text: &str) -> Result<FolderPath, String> {
    let path = remote_path(text)?;
    if path.is_root() {
        return Err("give a file or folder inside the shared folder".into());
    }
    Ok(path)
}

/// Run one command (not `cancel`: the caller handles that). `downloads` is where `download`
/// saves without a folder given. Each line to show is given to `say`.
pub fn run<R: Read, W: Write>(
    asker: &mut Asker<R, W>,
    command: &FolderCommand,
    downloads: &Path,
    say: &mut dyn FnMut(String),
) -> Result<(), AskError> {
    match command {
        FolderCommand::List(path) => {
            let (mut entries, more) = asker.list(path)?;
            entries.sort_by(|a, b| {
                (a.kind != EntryKind::Folder, a.name.to_lowercase())
                    .cmp(&(b.kind != EntryKind::Folder, b.name.to_lowercase()))
            });
            if entries.is_empty() {
                say("(empty)".into());
            }
            for entry in entries {
                match entry.kind {
                    EntryKind::Folder => {
                        say(format!("{:>10}  {}/", kind_name(entry.kind), entry.name))
                    }
                    EntryKind::File => {
                        say(format!("{:>10}  {}", size_text(entry.size), entry.name))
                    }
                }
            }
            if more {
                say("(more entries than shown)".into());
            }
            Ok(())
        }
        FolderCommand::Download { remote, into } => {
            let into = into.as_deref().unwrap_or(downloads);
            if !into.is_dir() {
                return Err(local(&format!("{} is not a folder here", into.display())));
            }
            match asker.download(remote, into) {
                Ok(saved) => {
                    say(format!("Saved {}", saved.display()));
                    Ok(())
                }
                Err(AskError::Refused(NoFolder::NotAFile)) => {
                    let name = remote.names().last().expect("not the root");
                    let folder = new_folder(into, name)?;
                    let count = download_tree(asker, remote, &folder, say)?;
                    say(format!("Saved {count} files in {}", folder.display()));
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        FolderCommand::Upload {
            local: path,
            there,
            replace,
        } => {
            let target = upload_target(asker, path, there.as_ref())?;
            let count = upload_any(asker, path, &target, *replace, say)?;
            if count != 1 || path.is_dir() {
                say(format!("Uploaded {count} files"));
            }
            Ok(())
        }
        FolderCommand::MakeFolder(path) => {
            // Every folder on the way, like `mkdir -p`; the host checks and logs each one, and
            // one already there is fine.
            make_folders(asker, path, path.names().len())?;
            say(format!("Made the folder {path}"));
            Ok(())
        }
        FolderCommand::Delete(path) => {
            asker.delete(path)?;
            say(format!("Deleted {path}"));
            Ok(())
        }
        FolderCommand::Cancel => Ok(()),
    }
}

/// Download the folder `remote` into the new local folder `here`; returns the files saved.
fn download_tree<R: Read, W: Write>(
    asker: &mut Asker<R, W>,
    remote: &FolderPath,
    here: &Path,
    say: &mut dyn FnMut(String),
) -> Result<usize, AskError> {
    let (entries, more) = asker.list(remote)?;
    if more {
        say(format!(
            "{remote}: more entries than the other side lists; some not downloaded"
        ));
    }
    let mut count = 0;
    for entry in entries {
        // a name that fits there can still make a path too long or deep to ask for
        let Ok(child) = join(remote, &entry.name) else {
            say(format!(
                "skipped {remote}/{} (its path is too long or too deep to ask for)",
                entry.name
            ));
            continue;
        };
        match entry.kind {
            EntryKind::File => {
                asker.download(&child, here)?;
                count += 1;
            }
            EntryKind::Folder => {
                let folder = new_folder(here, &entry.name)?;
                count += download_tree(asker, &child, &folder, say)?;
            }
        }
    }
    Ok(count)
}

/// Make the first `depth` folders of `path` there, each one checked and logged by the host; one
/// already there is fine.
fn make_folders<R: Read, W: Write>(
    asker: &mut Asker<R, W>,
    path: &FolderPath,
    depth: usize,
) -> Result<(), AskError> {
    for depth in 1..=depth {
        let step =
            FolderPath::new(path.names()[..depth].to_vec()).map_err(|e| local(&e.to_string()))?;
        asker.make_folder(&step)?;
    }
    Ok(())
}

/// Where `upload <path> [there]` puts it (D-48, like `cp`): inside `there` if that is a folder
/// (the top if `None`), otherwise at `there` itself, with the folders on the way made.
fn upload_target<R: Read, W: Write>(
    asker: &mut Asker<R, W>,
    path: &Path,
    there: Option<&FolderPath>,
) -> Result<FolderPath, AskError> {
    let inside = |folder: &FolderPath| {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| local(&format!("{} has no usable name", path.display())))?;
        if check_file_name(name).is_err() {
            return Err(local(&format!(
                "{} has a name the other system can't store; give a new name after it",
                path.display()
            )));
        }
        join(folder, name)
    };
    // The top is always a folder: never asked, so no answer about it can mislead (review
    // 2026-12-16, Puku files-3 F1: a host answering "not found" crashed this).
    let Some(there) = there.filter(|there| !there.is_root()) else {
        return inside(&FolderPath::root());
    };
    // Listing answers whether it is a folder. (A very full folder costs a long listing; the
    // protocol has no cheaper question, and v1 doesn't need one.)
    match asker.list(there) {
        Ok(_) => inside(there),
        Err(AskError::Refused(NoFolder::NotFound)) => {
            make_folders(asker, there, there.names().len() - 1)?;
            Ok(there.clone())
        }
        // a file there: replaced only with --replace, which the host checks
        Err(AskError::Refused(NoFolder::NotAFolder)) => Ok(there.clone()),
        Err(error) => Err(error),
    }
}

/// Upload a local file, or a folder and everything in it, as `target`; returns the files sent.
fn upload_any<R: Read, W: Write>(
    asker: &mut Asker<R, W>,
    path: &Path,
    target: &FolderPath,
    replace: bool,
    say: &mut dyn FnMut(String),
) -> Result<usize, AskError> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| local(&format!("{}: {e}", path.display())))?;
    if meta.file_type().is_symlink() {
        say(format!(
            "skipped {} (a link; links aren't sent)",
            path.display()
        ));
        return Ok(0);
    }
    let target = target.clone();
    if meta.is_file() {
        let version = asker.upload(path, &target, replace)?;
        say(format!("Uploaded {target} (version {version})"));
        return Ok(1);
    }
    if !meta.is_dir() {
        say(format!("skipped {} (not a file or folder)", path.display()));
        return Ok(0);
    }
    asker.make_folder(&target)?;
    let mut children: Vec<PathBuf> = fs::read_dir(path)
        .map_err(|e| local(&format!("{}: {e}", path.display())))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    children.sort();
    let mut count = 0;
    for child in children {
        let name = child.file_name().and_then(|name| name.to_str());
        let Some(name) = name.filter(|name| check_file_name(name).is_ok()) else {
            say(format!(
                "skipped {} (a name the other system can't store)",
                child.display()
            ));
            continue;
        };
        let Ok(child_target) = join(&target, name) else {
            say(format!(
                "skipped {} (its path there would be too long or too deep)",
                child.display()
            ));
            continue;
        };
        count += upload_any(asker, &child, &child_target, replace, say)?;
    }
    Ok(count)
}

fn join(path: &FolderPath, name: &str) -> Result<FolderPath, AskError> {
    let mut names = path.names().to_vec();
    names.push(name.to_owned());
    FolderPath::new(names).map_err(|e| local(&format!("{path}/{name}: {e}")))
}

fn local(reason: &str) -> AskError {
    AskError::Broken(reason.to_owned())
}

/// `512 B`, `12.3 KB`, `4.0 MB`, `1.2 GB` (powers of 1000, as file managers show).
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Runs one folder command at a time on its own thread, so the terminal stays free for
/// `cancel` (and everything else).
#[derive(Clone, Default)]
pub struct FolderWork {
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<TcpStream>>>,
}

/// Frees the terminal when the command ends, even by a panic (review 2026-12-16, Puku
/// files-4 F-05: a panic left it "still running" for good).
struct Free(Arc<AtomicBool>);

impl Drop for Free {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl FolderWork {
    /// Start `work` on its own thread, unless a command is running (`false` then).
    pub fn start(&self, work: impl FnOnce(&FolderWork) + Send + 'static) -> bool {
        if self.busy.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.cancelled.store(false, Ordering::SeqCst);
        lock(&self.socket).take();
        let this = self.clone();
        std::thread::spawn(move || {
            let _free = Free(Arc::clone(&this.busy));
            work(&this);
            lock(&this.socket).take();
        });
        true
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// Stop the running command (`false` if none is running): the connection it uses is closed
    /// now, and one it gets later is refused, so a command still connecting stops too (review
    /// 2026-12-16, Puku files-4 F-01).
    pub fn cancel(&self) -> bool {
        if !self.is_busy() {
            return false;
        }
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(socket) = lock(&self.socket).as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        true
    }

    /// For the command: the connection it uses, so `cancel` can close it. `Err` if it was
    /// cancelled already (and then the connection is closed).
    pub fn attach(&self, socket: TcpStream) -> Result<(), AskError> {
        *lock(&self.socket) = Some(socket);
        self.check()
    }

    /// For the command: `Err` if it was cancelled.
    pub fn check(&self) -> Result<(), AskError> {
        if self.cancelled.load(Ordering::SeqCst) {
            if let Some(socket) = lock(&self.socket).as_ref() {
                let _ = socket.shutdown(Shutdown::Both);
            }
            return Err(AskError::Broken("cancelled".into()));
        }
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}
