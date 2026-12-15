//! Where gremLAN keeps its files, and loading them (D-31).
//!
//! - Linux: `$XDG_CONFIG_HOME/gremlan`, else `~/.config/gremlan`, created `0700`.
//! - Windows: `%APPDATA%\gremLAN` (inside the user's own profile).
//!
//! Files: `device.key` (this device's key) and `paired-devices` (the list). Both are written
//! owner-only and refused if anyone else could read or change them (`gremlan_trust::files`).

use std::path::{Path, PathBuf};

use gremlan_trust::files;
use gremlan_trust::store::MAX_NAME_LEN;
use gremlan_trust::{DeviceKey, FileError, TrustStore};

/// TCP port for pairing and control, unless `--port` says otherwise.
pub const DEFAULT_PORT: u16 = 4250;

pub fn config_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let dir = std::env::var_os("APPDATA")
        .map(|appdata| PathBuf::from(appdata).join("gremLAN"))
        .ok_or("APPDATA is not set")?;
    #[cfg(not(windows))]
    let dir = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(config) => PathBuf::from(config).join("gremlan"),
        None => std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".config").join("gremlan"))
            .ok_or("HOME is not set")?,
    };
    create_private_dir(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub fn key_path(dir: &Path) -> PathBuf {
    dir.join("device.key")
}

pub fn store_path(dir: &Path) -> PathBuf {
    dir.join("paired-devices")
}

/// This device's key, made and saved on first use.
pub fn load_or_create_key(dir: &Path) -> Result<DeviceKey, String> {
    let path = key_path(dir);
    match files::load_device_key(&path) {
        Ok(key) => Ok(key),
        Err(FileError::NotFound) => {
            let key = DeviceKey::generate().map_err(|e| e.to_string())?;
            files::save_device_key(&path, &key).map_err(|e| e.to_string())?;
            println!("Created this device's key: {}", key.public().fingerprint());
            Ok(key)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// The paired-device list; empty if nobody is paired yet.
pub fn load_store(dir: &Path) -> Result<TrustStore, String> {
    match files::load_store(&store_path(dir)) {
        Ok(store) => Ok(store),
        Err(FileError::NotFound) => Ok(TrustStore::new()),
        Err(error) => Err(error.to_string()),
    }
}

pub fn save_store(dir: &Path, store: &TrustStore) -> Result<(), String> {
    files::save_store(&store_path(dir), store).map_err(|e| e.to_string())
}

/// This machine's name, as suggested to the other side when pairing: the host name with
/// control characters dropped, shortened to the allowed length.
pub fn default_name() -> String {
    #[cfg(windows)]
    let raw = std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(not(windows))]
    let raw = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_LEN)
        .collect();
    if name.trim().is_empty() {
        "gremLAN device".into()
    } else {
        name
    }
}

/// Where `download` saves when no folder is given: the Downloads folder.
pub fn downloads_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let profile = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
        Ok(PathBuf::from(profile).join("Downloads"))
    }
    #[cfg(not(windows))]
    {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let named = std::fs::read_to_string(config.join("user-dirs.dirs"))
            .ok()
            .and_then(|text| download_dir_from_user_dirs(&text, &home));
        Ok(named.unwrap_or_else(|| home.join("Downloads")))
    }
}

/// The `XDG_DOWNLOAD_DIR` line of a `user-dirs.dirs` file (the desktop's own, possibly
/// translated, folder names), with `$HOME` replaced. `None` if it isn't there, or names the
/// home folder itself.
pub fn download_dir_from_user_dirs(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("XDG_DOWNLOAD_DIR=")
            .map(|value| value.trim().trim_matches('"').to_owned())
    })?;
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => {
            let rest = rest.trim_start_matches('/');
            if rest.is_empty() {
                return None;
            }
            home.join(rest)
        }
        None => PathBuf::from(value),
    };
    // `has_root`, not `is_absolute`: the same answer on Linux, and the test runs on Windows too.
    path.has_root().then_some(path)
}
