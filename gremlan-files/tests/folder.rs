//! The host's side of a shared folder (D-44, D-45), on a real folder in the temp directory:
//! what can be listed, read, written and deleted, and what never can.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gremlan_files::{utc_time, Change, ChangeLog, SharedFolder};
use gremlan_proto::{EntryKind, FolderPath, NoFolder};

/// A fresh folder in the temp directory, with `shared` and `config` inside it.
struct Place {
    base: PathBuf,
}

impl Place {
    fn new(test: &str) -> Self {
        let base =
            std::env::temp_dir().join(format!("gremlan-files-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("shared")).unwrap();
        fs::create_dir_all(base.join("config")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        Self { base }
    }

    fn shared(&self) -> PathBuf {
        self.base.join("shared")
    }

    fn folder(&self) -> SharedFolder {
        SharedFolder::open(&self.shared(), &self.base.join("config")).unwrap()
    }

    fn put(&self, relative: &str, text: &str) {
        let path = self.shared().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn path(text: &str) -> FolderPath {
    FolderPath::new(
        text.split('/')
            .filter(|n| !n.is_empty())
            .map(String::from)
            .collect(),
    )
    .unwrap()
}

fn names(folder: &SharedFolder, at: &str) -> Vec<String> {
    let (entries, _) = folder.list(&path(at), 100).unwrap();
    let mut names: Vec<String> = entries.into_iter().map(|entry| entry.name).collect();
    names.sort();
    names
}

fn read_all(folder: &SharedFolder, at: &str) -> String {
    let (mut file, size) = folder.download(&path(at)).unwrap();
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(size, text.len() as u64);
    text
}

fn upload(folder: &SharedFolder, at: &str, text: &str, replace: bool) -> Result<Change, NoFolder> {
    let mut upload = folder.upload(&path(at), text.len() as u64, replace)?;
    for piece in text.as_bytes().chunks(3) {
        upload.write(piece)?;
    }
    upload.finish()
}

/// A link to somewhere outside the shared folder, at `shared/<name>`.
fn link_out(place: &Place, name: &str) -> PathBuf {
    let target = place.base.join("outside");
    fs::write(target.join("secret.txt"), "outside").unwrap();
    let link = place.shared().join(name);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // A junction needs no special right on Windows (a symlink does).
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap()
            .status;
        assert!(status.success());
    }
    target
}

#[test]
fn a_listing_shows_files_and_folders_with_their_sizes() {
    let place = Place::new("list");
    place.put("a.txt", "hello");
    place.put("ছবি/🐸.txt", "frog");
    let folder = place.folder();
    let (mut entries, more) = folder.list(&FolderPath::root(), 100).unwrap();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    assert!(!more);
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (entries[0].name.as_str(), entries[0].kind, entries[0].size),
        ("a.txt", EntryKind::File, 5)
    );
    assert!(entries[0].modified > 1_700_000_000);
    assert_eq!(
        (entries[1].name.as_str(), entries[1].kind),
        ("ছবি", EntryKind::Folder)
    );
    assert_eq!(names(&folder, "ছবি"), ["🐸.txt"]);
    assert_eq!(read_all(&folder, "ছবি/🐸.txt"), "frog");
}

#[test]
fn a_long_listing_stops_at_the_limit_and_says_there_is_more() {
    let place = Place::new("limit");
    for i in 0..5 {
        place.put(&format!("{i}.txt"), "x");
    }
    let (entries, more) = place.folder().list(&FolderPath::root(), 3).unwrap();
    assert_eq!(entries.len(), 3);
    assert!(more);
}

#[test]
fn gremlans_own_temporary_files_are_never_listed() {
    let place = Place::new("hidden");
    place.put(".gremlan-upload-1", "half");
    place.put("ok.txt", "x");
    assert_eq!(names(&place.folder(), ""), ["ok.txt"]);
}

/// A name another system can't store (made by the host itself) is left out, not sent.
#[cfg(unix)]
#[test]
fn names_windows_cant_store_are_left_out_of_listings() {
    let place = Place::new("unportable");
    place.put("a:b", "x");
    place.put("ok.txt", "x");
    let folder = place.folder();
    assert_eq!(names(&folder, ""), ["ok.txt"]);
}

#[test]
fn missing_things_and_wrong_kinds_are_refused() {
    let place = Place::new("kinds");
    place.put("a.txt", "x");
    let folder = place.folder();
    assert_eq!(
        folder.list(&path("nope"), 9).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        folder.list(&path("a.txt"), 9).unwrap_err(),
        NoFolder::NotAFolder
    );
    assert_eq!(
        folder.download(&path("nope")).unwrap_err(),
        NoFolder::NotFound
    );
    fs::create_dir(place.shared().join("dir")).unwrap();
    assert_eq!(
        folder.download(&path("dir")).unwrap_err(),
        NoFolder::NotAFile
    );
    assert_eq!(
        upload(&folder, "missing/b.txt", "x", false).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        upload(&folder, "a.txt/b.txt", "x", false).unwrap_err(),
        NoFolder::NotAFolder
    );
    assert_eq!(
        upload(&folder, "dir", "x", true).unwrap_err(),
        NoFolder::NotAFile
    );
}

/// D-45: links are never followed, so nothing outside the folder is reachable through one.
#[test]
fn a_link_out_of_the_folder_is_never_followed() {
    let place = Place::new("link");
    place.put("ok.txt", "x");
    let outside = link_out(&place, "escape");
    let folder = place.folder();
    assert_eq!(names(&folder, ""), ["ok.txt"]);
    assert_eq!(
        folder.list(&path("escape"), 9).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        folder.download(&path("escape/secret.txt")).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        upload(&folder, "escape/planted.txt", "x", false).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        folder.make_folder(&path("escape/new")).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        folder.delete(&path("escape/secret.txt")).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(
        folder.delete(&path("escape")).unwrap_err(),
        NoFolder::NotFound
    );
    assert!(outside.join("secret.txt").exists());
    assert!(!outside.join("planted.txt").exists());
    assert!(!outside.join("new").exists());
}

#[test]
fn an_upload_appears_only_when_complete() {
    let place = Place::new("upload");
    let folder = place.folder();
    let mut upload = folder.upload(&path("নতুন 🐸.txt"), 6, false).unwrap();
    upload.write(b"hel").unwrap();
    assert_eq!(names(&folder, ""), Vec::<String>::new());
    assert!(!place.shared().join("নতুন 🐸.txt").exists());
    upload.write(b"lo!").unwrap();
    assert_eq!(upload.finish().unwrap(), Change::Uploaded);
    assert_eq!(read_all(&folder, "নতুন 🐸.txt"), "hello!");
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 1);
}

/// Network drop, cancel, or the connection closing: the half file is deleted (D-44).
#[test]
fn a_cut_off_upload_leaves_nothing_behind() {
    let place = Place::new("cut");
    place.put("keep.txt", "original");
    let folder = place.folder();
    let mut upload = folder.upload(&path("new.txt"), 10, false).unwrap();
    upload.write(b"half").unwrap();
    drop(upload);
    let mut replacing = folder.upload(&path("keep.txt"), 10, true).unwrap();
    replacing.write(b"half").unwrap();
    drop(replacing);
    assert_eq!(names(&folder, ""), ["keep.txt"]);
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 1);
    assert_eq!(read_all(&folder, "keep.txt"), "original");
}

/// The size is announced first; a sender that sends more or less is wrong, and nothing is kept.
#[test]
fn an_upload_of_the_wrong_size_is_refused_and_removed() {
    let place = Place::new("size");
    let folder = place.folder();
    let mut long = folder.upload(&path("long.txt"), 3, false).unwrap();
    assert!(long.write(b"four").is_err());
    drop(long);
    let mut short = folder.upload(&path("short.txt"), 5, false).unwrap();
    short.write(b"ab").unwrap();
    assert!(short.finish().is_err());
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 0);
}

#[test]
fn an_empty_file_can_be_uploaded() {
    let place = Place::new("empty");
    let folder = place.folder();
    assert_eq!(
        upload(&folder, "empty", "", false).unwrap(),
        Change::Uploaded
    );
    assert_eq!(read_all(&folder, "empty"), "");
}

#[test]
fn an_existing_file_is_replaced_only_when_asked() {
    let place = Place::new("replace");
    place.put("a.txt", "one");
    let folder = place.folder();
    assert_eq!(
        upload(&folder, "a.txt", "two", false).unwrap_err(),
        NoFolder::Exists
    );
    assert_eq!(read_all(&folder, "a.txt"), "one");
    assert_eq!(
        upload(&folder, "a.txt", "two", true).unwrap(),
        Change::Replaced
    );
    assert_eq!(read_all(&folder, "a.txt"), "two");
    // replace on a new name just uploads
    assert_eq!(
        upload(&folder, "b.txt", "x", true).unwrap(),
        Change::Uploaded
    );
}

/// Windows names ignore case: `A.TXT` is the same file as `a.txt`.
#[cfg(windows)]
#[test]
fn a_name_differing_only_in_case_counts_as_existing_on_windows() {
    let place = Place::new("case");
    place.put("a.txt", "one");
    let folder = place.folder();
    assert_eq!(
        upload(&folder, "A.TXT", "two", false).unwrap_err(),
        NoFolder::Exists
    );
    assert_eq!(read_all(&folder, "a.txt"), "one");
}

#[test]
fn folders_are_made_and_making_one_twice_is_fine() {
    let place = Place::new("mkdir");
    place.put("file", "x");
    let folder = place.folder();
    assert!(folder.make_folder(&path("new")).unwrap());
    assert!(!folder.make_folder(&path("new")).unwrap());
    assert!(folder.make_folder(&path("new/ভিতরে")).unwrap());
    assert_eq!(
        folder.make_folder(&path("file")).unwrap_err(),
        NoFolder::Exists
    );
    assert_eq!(
        folder.make_folder(&path("a/b")).unwrap_err(),
        NoFolder::NotFound
    );
    assert_eq!(names(&folder, "new"), ["ভিতরে"]);
}

#[test]
fn files_and_whole_folders_can_be_deleted() {
    let place = Place::new("delete");
    place.put("a.txt", "x");
    place.put("dir/sub/b.txt", "x");
    let folder = place.folder();
    folder.delete(&path("a.txt")).unwrap();
    folder.delete(&path("dir")).unwrap();
    assert_eq!(names(&folder, ""), Vec::<String>::new());
    assert_eq!(
        folder.delete(&path("a.txt")).unwrap_err(),
        NoFolder::NotFound
    );
}

/// Deleting a folder that holds a link deletes the link, never what it points to.
#[test]
fn deleting_a_folder_with_a_link_inside_leaves_the_target_alone() {
    let place = Place::new("delete-link");
    place.put("dir/a.txt", "x");
    let outside = {
        let target = link_out(&place, "tmp-link");
        let inside = place.shared().join("dir").join("escape");
        fs::rename(place.shared().join("tmp-link"), inside).unwrap();
        target
    };
    place.folder().delete(&path("dir")).unwrap();
    assert!(!place.shared().join("dir").exists());
    assert!(outside.join("secret.txt").exists());
}

#[test]
fn a_folder_holding_gremlans_config_or_a_missing_or_file_path_cant_be_shared() {
    let place = Place::new("open");
    let config = place.base.join("config");
    assert!(SharedFolder::open(&place.base, &config).is_err());
    assert!(SharedFolder::open(&config, &config).is_err());
    assert!(SharedFolder::open(&place.base.join("missing"), &config).is_err());
    place.put("file", "x");
    assert!(SharedFolder::open(&place.shared().join("file"), &config).is_err());
    assert!(SharedFolder::open(&place.shared(), &config).is_ok());
}

// --- the change log ---

fn log_at(place: &Place) -> PathBuf {
    place.base.join("config").join("shared-folder.log")
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn times_are_written_in_utc() {
    assert_eq!(utc_time(at(0)), "1970-01-01 00:00:00 UTC");
    assert_eq!(utc_time(at(951_868_799)), "2000-02-29 23:59:59 UTC");
    assert_eq!(utc_time(at(1_797_379_200)), "2026-12-16 00:00:00 UTC");
}

/// D-44: who changed what, and the file's version number. A file that was there before counts
/// as version 1, so its first replacement is version 2.
#[test]
fn every_change_is_logged_with_its_version() {
    let place = Place::new("log");
    let mut log = ChangeLog::open(&log_at(&place)).unwrap();
    let report = path("docs/report.pdf");
    assert_eq!(
        log.record("laptop-a", Change::Uploaded, &report, at(0))
            .unwrap(),
        1
    );
    assert_eq!(
        log.record("laptop-a", Change::Replaced, &report, at(1))
            .unwrap(),
        2
    );
    assert_eq!(
        log.record("PC", Change::Replaced, &report, at(2)).unwrap(),
        3
    );
    let old = path("old.txt");
    assert_eq!(log.record("PC", Change::Replaced, &old, at(3)).unwrap(), 2);
    assert_eq!(log.record("PC", Change::Deleted, &old, at(4)).unwrap(), 0);
    assert_eq!(
        log.record("PC", Change::MadeFolder, &path("new"), at(5))
            .unwrap(),
        0
    );
    let text = fs::read_to_string(log_at(&place)).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 6);
    assert_eq!(
        lines[2],
        "1970-01-01 00:00:02 UTC\tPC\treplaced\tdocs/report.pdf\tversion 3"
    );
    assert_eq!(lines[4], "1970-01-01 00:00:04 UTC\tPC\tdeleted\told.txt\t-");
}

/// Version numbers carry on after a restart: they are rebuilt from the log.
#[test]
fn versions_carry_on_after_a_restart() {
    let place = Place::new("log-restart");
    let report = path("report.pdf");
    {
        let mut log = ChangeLog::open(&log_at(&place)).unwrap();
        log.record("PC", Change::Uploaded, &report, at(0)).unwrap();
        log.record("PC", Change::Replaced, &report, at(1)).unwrap();
    }
    let mut log = ChangeLog::open(&log_at(&place)).unwrap();
    assert_eq!(
        log.record("PC", Change::Replaced, &report, at(2)).unwrap(),
        3
    );
}

/// A device name can't add columns or lines to the log.
#[test]
fn a_device_name_with_tabs_or_line_breaks_cant_forge_log_lines() {
    let place = Place::new("log-forge");
    let mut log = ChangeLog::open(&log_at(&place)).unwrap();
    let forged = "PC\treplaced\tx\tversion 99\nfake";
    log.record(forged, Change::Uploaded, &path("a"), at(0))
        .unwrap();
    let text = fs::read_to_string(log_at(&place)).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert_eq!(text.trim_end().split('\t').count(), 5);
}

#[cfg(unix)]
#[test]
fn the_log_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new("log-private");
    let mut log = ChangeLog::open(&log_at(&place)).unwrap();
    log.record("PC", Change::Uploaded, &path("a"), at(0))
        .unwrap();
    let mode = fs::metadata(log_at(&place)).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

/// D-46: an upload the disk can't hold is refused at once, before any byte is sent.
#[test]
fn an_upload_bigger_than_the_free_space_is_refused_before_any_byte() {
    let place = Place::new("full");
    let folder = place.folder();
    let refused = folder.upload(&path("huge.bin"), u64::MAX / 2, false);
    assert_eq!(refused.err(), Some(NoFolder::DiskFull));
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 0);
    assert!(folder.upload(&path("small.bin"), 1, false).is_ok());
}

/// Puku files-1 F1, files-2 F8: a log past its size limit used to turn the shared folder off at
/// every start, for good. Now it is kept beside the new log as `.old`, and a new log starts.
#[test]
fn a_log_past_its_limit_is_set_aside_and_a_new_one_starts() {
    let place = Place::new("log-full");
    let full = log_at(&place);
    // made owner-only, as gremLAN makes it, then grown (sparse: no real 65 MiB written)
    gremlan_trust::files::save_private_text(&full, "").unwrap();
    let file = fs::OpenOptions::new().write(true).open(&full).unwrap();
    file.set_len(65 * 1024 * 1024).unwrap();
    drop(file);
    let mut log = ChangeLog::open(&full).unwrap();
    let old = full.with_file_name("shared-folder.log.old");
    assert_eq!(fs::metadata(&old).unwrap().len(), 65 * 1024 * 1024);
    assert_eq!(
        log.record("laptop-a", Change::Uploaded, &path("a.txt"), at(0))
            .unwrap(),
        1
    );
    assert_eq!(fs::read_to_string(&full).unwrap().lines().count(), 1);
}
