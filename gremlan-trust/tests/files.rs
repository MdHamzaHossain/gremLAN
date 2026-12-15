//! Tests for `gremlan-trust/src/files.rs`: the key and the paired-device list on disk, private
//! to their owner (trust-layer rule 7).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use gremlan_trust::files::{self, testing};
use gremlan_trust::{Capabilities, Capability, DeviceKey, FileError, TrustStore};

/// A fresh folder per test, removed afterwards.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "gremlan-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---------------- the device key

#[test]
fn a_saved_key_loads_back_as_the_same_device() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    let key = DeviceKey::generate().unwrap();
    files::save_device_key(&path, &key).unwrap();
    let loaded = files::load_device_key(&path).unwrap();
    assert_eq!(loaded.public(), key.public());
}

#[test]
fn the_public_key_is_derived_the_same_way_snow_generates_it() {
    for _ in 0..5 {
        let key = DeviceKey::generate().unwrap();
        let dir = TempDir::new();
        let path = dir.file("device.key");
        files::save_device_key(&path, &key).unwrap();
        assert_eq!(
            files::load_device_key(&path).unwrap().public(),
            key.public()
        );
    }
}

#[test]
fn a_saved_key_file_is_private_to_its_owner() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    files::save_device_key(&path, &DeviceKey::generate().unwrap()).unwrap();
    assert!(files::is_private(&path).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[cfg(windows)]
    {
        let dacl = testing::dacl_string(&path).unwrap();
        assert!(dacl.starts_with("D:P"), "{dacl}");
        assert!(
            dacl.ends_with("(A;;FA;;;OW)") && dacl.matches('(').count() == 1,
            "{dacl}"
        );
    }
}

#[test]
fn a_key_file_others_can_read_is_refused() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    files::save_device_key(&path, &DeviceKey::generate().unwrap()).unwrap();
    testing::make_public(&path).unwrap();
    assert!(!files::is_private(&path).unwrap());
    assert!(matches!(
        files::load_device_key(&path),
        Err(FileError::NotPrivate { .. })
    ));
}

#[test]
fn a_missing_key_file_says_not_found_so_the_caller_can_make_one() {
    let dir = TempDir::new();
    assert_eq!(
        files::load_device_key(&dir.file("device.key")).err(),
        Some(FileError::NotFound)
    );
}

#[test]
fn a_damaged_key_file_is_refused() {
    let hex = "ab".repeat(32);
    let cases = [
        String::new(),                             // empty
        "# only a comment\n".to_owned(),           // no key
        format!("private {}\n", &hex[..62]),       // short
        format!("private {hex}00\n"),              // long
        format!("private {}zz\n", &hex[..62]),     // not hex
        format!("private {hex}\nprivate {hex}\n"), // two keys
        format!("public {hex}\n"),                 // a public key is not a private key
        format!("private  {hex}\n"),               // two spaces
    ];
    for content in cases {
        let dir = TempDir::new();
        let path = dir.file("device.key");
        testing::write_private(&path, content.as_bytes()).unwrap();
        assert!(
            matches!(files::load_device_key(&path), Err(FileError::BadKeyFile(_))),
            "{content:?}"
        );
    }
}

#[test]
fn a_huge_file_is_refused_without_reading_it_all() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    testing::write_private(&path, &vec![b'#'; 5000]).unwrap();
    assert!(matches!(
        files::load_device_key(&path),
        Err(FileError::TooLarge { .. })
    ));
}

#[test]
fn the_key_file_shows_the_public_fingerprint_for_people() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    let key = DeviceKey::generate().unwrap();
    files::save_device_key(&path, &key).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(&key.public().fingerprint()));
}

// ---------------- writing safely

#[test]
fn saving_again_replaces_the_file_and_leaves_no_temporary_file() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    files::save_device_key(&path, &DeviceKey::generate().unwrap()).unwrap();
    let second = DeviceKey::generate().unwrap();
    files::save_device_key(&path, &second).unwrap();
    assert_eq!(
        files::load_device_key(&path).unwrap().public(),
        second.public()
    );
    assert_eq!(names_in(&dir.0), ["device.key"]);
}

#[test]
fn a_temporary_file_left_by_a_crash_does_not_block_saving() {
    let dir = TempDir::new();
    let path = dir.file("device.key");
    fs::write(dir.file("device.key.tmp"), "half a key from a crash").unwrap();
    let key = DeviceKey::generate().unwrap();
    files::save_device_key(&path, &key).unwrap();
    assert_eq!(
        files::load_device_key(&path).unwrap().public(),
        key.public()
    );
    assert_eq!(names_in(&dir.0), ["device.key"]);
}

#[cfg(unix)]
#[test]
fn a_link_planted_at_the_temporary_name_is_not_written_through() {
    let dir = TempDir::new();
    let victim = dir.file("victim");
    fs::write(&victim, "keep me").unwrap();
    std::os::unix::fs::symlink(&victim, dir.file("device.key.tmp")).unwrap();
    files::save_device_key(&dir.file("device.key"), &DeviceKey::generate().unwrap()).unwrap();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
}

// ---------------- the paired-device list

#[test]
fn the_paired_device_list_survives_saving_and_loading() {
    let dir = TempDir::new();
    let path = dir.file("paired-devices");
    let mut store = TrustStore::new();
    store
        .pair(
            DeviceKey::generate().unwrap().public(),
            "PC",
            Capabilities::none().with(Capability::Input),
        )
        .unwrap();
    files::save_store(&path, &store).unwrap();
    assert!(files::is_private(&path).unwrap());
    assert_eq!(files::load_store(&path).unwrap(), store);
}

#[test]
fn a_paired_device_list_others_can_change_is_refused() {
    let dir = TempDir::new();
    let path = dir.file("paired-devices");
    files::save_store(&path, &TrustStore::new()).unwrap();
    testing::make_public(&path).unwrap();
    assert!(matches!(
        files::load_store(&path),
        Err(FileError::NotPrivate { .. })
    ));
}

#[test]
fn a_damaged_paired_device_list_is_refused_with_its_line() {
    let dir = TempDir::new();
    let path = dir.file("paired-devices");
    testing::write_private(&path, b"# ok\nnot a device line\n").unwrap();
    assert!(matches!(
        files::load_store(&path),
        Err(FileError::Store(gremlan_trust::StoreError::BadLine {
            line: 2,
            ..
        }))
    ));
}

// ---------------- small private texts (the clipboard portal's restore token)

#[test]
fn a_private_text_round_trips_and_is_saved_private() {
    let dir = TempDir::new();
    let path = dir.file("clipboard-token");
    files::save_private_text(&path, "a-token").unwrap();
    assert!(files::is_private(&path).unwrap());
    assert_eq!(files::load_private_text(&path, 64).unwrap(), "a-token");
}

#[test]
fn a_private_text_others_can_read_or_too_large_is_refused() {
    let dir = TempDir::new();
    let path = dir.file("clipboard-token");
    files::save_private_text(&path, &"x".repeat(65)).unwrap();
    assert!(matches!(
        files::load_private_text(&path, 64),
        Err(FileError::TooLarge { .. })
    ));
    files::save_private_text(&path, "a-token").unwrap();
    testing::make_public(&path).unwrap();
    assert!(matches!(
        files::load_private_text(&path, 64),
        Err(FileError::NotPrivate { .. })
    ));
}
