//! Saving and loading this device's key and the paired-device list (trust-layer rule 7).
//!
//! Both files are private to the user who owns them:
//! - Linux: mode `0600`. Loading refuses a file that group or others can read or write, as
//!   OpenSSH does for private keys.
//! - Windows: an explicit, protected access list that gives full access to the file's owner and
//!   no one else (`D:P(A;;FA;;;OW)`), instead of whatever the folder would pass down. Loading
//!   refuses any other access list.
//!
//! The key file lets anyone who reads it pose as this device; the list decides who may control
//! this machine, so a file someone else could write is as bad as one they could read.
//!
//! Writes go to `<name>.tmp` (created fresh, never followed through an existing file or link),
//! are made private before any content is written, and are then renamed over the old file, so a
//! crash leaves either the old file or the new one, never half of one.

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use crate::error::FileError;
use crate::identity::{parse_hex_key, to_hex, DeviceKey};
use crate::store::TrustStore;

/// Largest key file read. A real one is about 250 bytes.
const MAX_KEY_FILE: u64 = 4 * 1024;

/// Largest paired-device list read. A real one is under 200 bytes per device.
const MAX_STORE_FILE: u64 = 1024 * 1024;

pub fn save_device_key(path: &Path, key: &DeviceKey) -> Result<(), FileError> {
    let text = format!(
        "# gremLAN device key. Keep this file private: anyone with it can pose as this device.\n\
         # Public key (for reference, derived from the private key when read): {}\n\
         private {}\n",
        key.public().fingerprint(),
        to_hex(key.private_bytes()),
    );
    write_private(path, text.as_bytes())
}

/// Read this device's key. `FileError::NotFound` means first run: generate and save one.
pub fn load_device_key(path: &Path) -> Result<DeviceKey, FileError> {
    let text = read_private(path, MAX_KEY_FILE)?;
    let mut private = None;
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(hex) = line.strip_prefix("private ") else {
            return Err(FileError::BadKeyFile("unexpected line".into()));
        };
        if private.is_some() {
            return Err(FileError::BadKeyFile("more than one private key".into()));
        }
        private = Some(
            parse_hex_key(hex)
                .ok_or_else(|| FileError::BadKeyFile("key must be 64 hex digits".into()))?,
        );
    }
    let private = private.ok_or_else(|| FileError::BadKeyFile("no private key".into()))?;
    DeviceKey::from_private(&private).map_err(|error| FileError::BadKeyFile(error.to_string()))
}

pub fn save_store(path: &Path, store: &TrustStore) -> Result<(), FileError> {
    write_private(path, store.to_text().as_bytes())
}

/// Read the paired-device list. `FileError::NotFound` means nobody is paired yet.
pub fn load_store(path: &Path) -> Result<TrustStore, FileError> {
    let text = read_private(path, MAX_STORE_FILE)?;
    TrustStore::from_text(&text).map_err(FileError::Store)
}

/// Save a small private text, such as the clipboard portal's restore token, the same way as
/// the key: owner-only, never half written.
pub fn save_private_text(path: &Path, text: &str) -> Result<(), FileError> {
    write_private(path, text.as_bytes())
}

/// Read a private text saved with `save_private_text`, refusing it if others could read it or
/// it is over `limit` bytes.
pub fn load_private_text(path: &Path, limit: u64) -> Result<String, FileError> {
    read_private(path, limit)
}

/// Whether only the owner can read or write `path` (see the module notes per platform).
pub fn is_private(path: &Path) -> Result<bool, FileError> {
    platform::is_private(path).map_err(|error| io_error(path, error))
}

fn write_private(path: &Path, content: &[u8]) -> Result<(), FileError> {
    let temp = temp_path(path);
    // A leftover from a crash is ours; remove it so `create_new` below can succeed. If someone
    // else planted it, `create_new` still refuses to write through it.
    match fs::remove_file(&temp) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(io_error(&temp, error)),
        _ => {}
    }
    let result = (|| {
        let mut file = platform::create_private(&temp)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(io_error(path, error));
    }
    Ok(())
}

fn read_private(path: &Path, limit: u64) -> Result<String, FileError> {
    let file = match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(FileError::NotFound),
        result => result.map_err(|error| io_error(path, error))?,
    };
    if !is_private(path)? {
        return Err(FileError::NotPrivate {
            path: path.display().to_string(),
        });
    }
    let mut text = String::new();
    file.take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|error| io_error(path, error))?;
    if text.len() as u64 > limit {
        return Err(FileError::TooLarge {
            path: path.display().to_string(),
        });
    }
    Ok(text)
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

fn io_error(path: &Path, error: std::io::Error) -> FileError {
    FileError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    /// Created with mode 0600 from the start (the umask can only remove bits), never through an
    /// existing file or symlink.
    pub fn create_private(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    }

    pub fn is_private(path: &Path) -> io::Result<bool> {
        Ok(fs::metadata(path)?.permissions().mode() & 0o077 == 0)
    }

    /// For tests: make a file readable by others, to check that loading refuses it.
    #[allow(dead_code)]
    pub fn make_public(path: &Path) -> io::Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(0o644))
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::OsStr;
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
        SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };

    /// Protected (nothing inherited from the folder); one entry: full access for the owner.
    pub const OWNER_ONLY: &str = "D:P(A;;FA;;;OW)";

    /// For tests: the owner plus read access for Everyone.
    #[allow(dead_code)]
    pub const OWNER_AND_EVERYONE_READ: &str = "D:P(A;;FA;;;OW)(A;;FR;;;WD)";

    /// Created empty, made owner-only, and only then written to by the caller.
    pub fn create_private(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        set_dacl(path, OWNER_ONLY)?;
        Ok(file)
    }

    pub fn is_private(path: &Path) -> io::Result<bool> {
        let dacl = dacl_string(path)?;
        // Accept the protected flag with or without "auto-inherited" (AI), which Windows adds
        // itself, and exactly the one owner entry.
        let Some(rest) = dacl.strip_prefix("D:") else {
            return Ok(false);
        };
        let (flags, entries) = rest.split_at(rest.find('(').unwrap_or(rest.len()));
        Ok(flags.contains('P') && entries == "(A;;FA;;;OW)")
    }

    #[allow(dead_code)]
    pub fn make_public(path: &Path) -> io::Result<()> {
        set_dacl(path, OWNER_AND_EVERYONE_READ)
    }

    pub fn set_dacl(path: &Path, sddl: &str) -> io::Result<()> {
        let sddl = wide(OsStr::new(sddl));
        let path = wide(path.as_os_str());
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated; on success Windows allocates `descriptor`, which we
        // free with LocalFree below on every path.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let (mut present, mut defaulted) = (0, 0);
            let mut dacl: *mut ACL = ptr::null_mut();
            // SAFETY: `descriptor` is valid until LocalFree; `dacl` points into it.
            let ok = unsafe {
                GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted)
            };
            if ok == 0 || present == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `path` is NUL-terminated; `dacl` is valid while `descriptor` lives.
            let status = unsafe {
                SetNamedSecurityInfoW(
                    path.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    dacl,
                    ptr::null(),
                )
            };
            if status != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            Ok(())
        })();
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW above.
        unsafe { LocalFree(descriptor) };
        result
    }

    /// The file's access list in SDDL form, for example `D:PAI(A;;FA;;;OW)`.
    pub fn dacl_string(path: &Path) -> io::Result<String> {
        let path = wide(path.as_os_str());
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `path` is NUL-terminated; on success Windows allocates `descriptor`.
        let status = unsafe {
            GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut text = ptr::null_mut();
        let mut length = 0u32;
        // SAFETY: `descriptor` is valid; on success Windows allocates `text` (`length` chars).
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                &mut length,
            )
        };
        let result = if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: `text` is a NUL-terminated wide string of at most `length` chars.
            let chars = unsafe { std::slice::from_raw_parts(text, length as usize) };
            let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
            Ok(String::from_utf16_lossy(&chars[..end]))
        };
        // SAFETY: both were allocated by the calls above (LocalFree accepts null).
        unsafe {
            LocalFree(text.cast());
            LocalFree(descriptor);
        }
        result
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }
}

/// Test helpers, public so the integration tests can damage a file's permissions on purpose.
#[doc(hidden)]
pub mod testing {
    use std::path::Path;

    /// Write `content` exactly as a real save would (private, atomic), to plant bad contents.
    pub fn write_private(path: &Path, content: &[u8]) -> Result<(), crate::FileError> {
        super::write_private(path, content)
    }

    /// Make `path` readable by others (Linux 0644; Windows adds Everyone: read).
    pub fn make_public(path: &Path) -> std::io::Result<()> {
        super::platform::make_public(path)
    }

    #[cfg(windows)]
    pub fn dacl_string(path: &Path) -> std::io::Result<String> {
        super::platform::dacl_string(path)
    }
}
