//! The terminal's folder commands (`src/folder_commands.rs`): how a typed line is read, and what
//! each command does against a real host over a real secure channel.

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use gremlan::folder_commands::{self, FolderCommand};
use gremlan_files::{Access, AskError, Asker, ChangeLog, Host, SharedFolder};
use gremlan_proto::{FolderPath, NoFolder};
use gremlan_trust::{Channel, DeviceKey};

fn path(text: &str) -> FolderPath {
    folder_commands::remote_path(text).unwrap()
}

fn parse(line: &str) -> FolderCommand {
    folder_commands::parse(line)
        .expect("a folder command")
        .unwrap()
}

#[test]
fn commands_are_read_with_quotes_and_either_slash() {
    assert_eq!(parse("ls"), FolderCommand::List(FolderPath::root()));
    assert_eq!(parse("LS /"), FolderCommand::List(FolderPath::root()));
    assert_eq!(parse("ls ছবি/2026"), FolderCommand::List(path("ছবি/2026")));
    assert_eq!(
        parse(r#"download "notes\week 1.pdf""#),
        FolderCommand::Download {
            remote: path("notes/week 1.pdf"),
            into: None
        }
    );
    assert_eq!(
        parse(r#"download a.txt "C:\Users\me\My Stuff""#),
        FolderCommand::Download {
            remote: path("a.txt"),
            into: Some(PathBuf::from(r"C:\Users\me\My Stuff"))
        }
    );
    assert_eq!(
        parse(r#"upload "D:\My Files\Report.PDF""#),
        FolderCommand::Upload {
            local: PathBuf::from(r"D:\My Files\Report.PDF"),
            there: None,
            replace: false
        }
    );
    assert_eq!(
        parse("upload --replace ./a.txt docs"),
        FolderCommand::Upload {
            local: PathBuf::from("./a.txt"),
            there: Some(path("docs")),
            replace: true
        }
    );
    assert_eq!(
        parse("mkdir new/ভিতরে"),
        FolderCommand::MakeFolder(path("new/ভিতরে"))
    );
    assert_eq!(
        parse("delete old.txt"),
        FolderCommand::Delete(path("old.txt"))
    );
    assert_eq!(parse("cancel"), FolderCommand::Cancel);
}

#[test]
fn other_lines_are_not_folder_commands() {
    for line in ["send", "get", "", "y", "60"] {
        assert!(folder_commands::parse(line).is_none(), "{line:?}");
    }
}

#[test]
fn bad_folder_commands_say_what_is_wrong() {
    for line in [
        "download",
        "upload",
        "mkdir",
        "delete",
        "delete /",
        "mkdir ../up",
        "ls a/../b",
        "download NUL",
        r#"upload "unclosed"#,
        "ls a b",
        "download a b c",
        "upload --force a",
    ] {
        assert!(
            matches!(folder_commands::parse(line), Some(Err(_))),
            "{line:?} should be refused"
        );
    }
}

// --- running them ---

struct Place {
    base: PathBuf,
}

impl Place {
    fn new(test: &str) -> Self {
        let base = std::env::temp_dir().join(format!("gremlan-cmd-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for sub in ["shared", "config", "downloads", "local"] {
            fs::create_dir_all(base.join(sub)).unwrap();
        }
        Self { base }
    }
    fn at(&self, sub: &str) -> PathBuf {
        self.base.join(sub)
    }
    fn write(&self, relative: &str, text: &str) {
        let path = self.base.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.base.join(relative)).unwrap()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// An asker connected to a host serving `place/shared` with `access`.
fn connect(place: &Place, access: Access) -> Asker<TcpStream, TcpStream> {
    let folder = SharedFolder::open(&place.at("shared"), &place.at("config")).unwrap();
    let log = ChangeLog::open(&place.at("config").join("shared-folder.log")).unwrap();
    let host = Host::new(folder, log);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let key = DeviceKey::generate().unwrap();
        let (stream, _) = listener.accept().unwrap();
        let channel = Channel::accept(stream, &key, |_| true).unwrap();
        let (mut reader, mut writer) = channel.split().unwrap();
        let _ = host.serve(&mut reader, &mut writer, "PC", access);
    });
    let key = DeviceKey::generate().unwrap();
    let channel = Channel::connect(TcpStream::connect(address).unwrap(), &key, |_| true).unwrap();
    let (reader, writer) = channel.split().unwrap();
    Asker::new(reader, writer)
}

fn run(
    asker: &mut Asker<TcpStream, TcpStream>,
    line: &str,
    downloads: &Path,
) -> (Result<(), AskError>, Vec<String>) {
    let mut said = Vec::new();
    let result = folder_commands::run(asker, &parse(line), downloads, &mut |line| said.push(line));
    (result, said)
}

const MODIFY: Access = Access {
    read: true,
    modify: true,
};

#[test]
fn a_listing_shows_folders_first_then_files_with_sizes() {
    let place = Place::new("ls");
    place.write("shared/b.txt", "12345");
    place.write("shared/a folder/x", "x");
    let mut asker = connect(&place, MODIFY);
    let (result, said) = run(&mut asker, "ls", &place.at("downloads"));
    result.unwrap();
    assert_eq!(said.len(), 2);
    assert!(said[0].ends_with("a folder/"), "{said:?}");
    assert!(
        said[1].contains("5 B") && said[1].ends_with("b.txt"),
        "{said:?}"
    );
}

#[test]
fn uploading_a_folder_sends_everything_in_it_and_skips_links() {
    let place = Place::new("upload-tree");
    place.write("local/proj/readme.md", "hi");
    place.write("local/proj/src/main.rs", "fn main() {}");
    place.write("local/proj/src/নতুন/🐸.txt", "frog");
    place.write("outside/secret.txt", "not for sending");
    #[cfg(unix)]
    std::os::unix::fs::symlink(place.at("outside"), place.at("local/proj/etc-link")).unwrap();
    let mut asker = connect(&place, MODIFY);
    let line = format!(r#"upload "{}""#, place.at("local/proj").display());
    let (result, said) = run(&mut asker, &line, &place.at("downloads"));
    result.unwrap();
    assert_eq!(place.read("shared/proj/readme.md"), "hi");
    assert_eq!(place.read("shared/proj/src/main.rs"), "fn main() {}");
    assert_eq!(place.read("shared/proj/src/নতুন/🐸.txt"), "frog");
    assert!(!place.at("shared/proj/etc-link").exists());
    #[cfg(unix)]
    assert!(
        said.iter()
            .any(|l| l.contains("skipped") && l.contains("etc-link")),
        "{said:?}"
    );
    let _ = said;
}

#[test]
fn an_existing_file_is_replaced_only_with_replace() {
    let place = Place::new("upload-replace");
    place.write("shared/a.txt", "old");
    place.write("local/a.txt", "new");
    let mut asker = connect(&place, MODIFY);
    let local = place.at("local/a.txt");
    let (result, _) = run(
        &mut asker,
        &format!(r#"upload "{}""#, local.display()),
        Path::new("."),
    );
    assert_eq!(result, Err(AskError::Refused(NoFolder::Exists)));
    assert_eq!(place.read("shared/a.txt"), "old");
    let line = format!(r#"upload --replace "{}""#, local.display());
    let (result, said) = run(&mut asker, &line, Path::new("."));
    result.unwrap();
    assert_eq!(place.read("shared/a.txt"), "new");
    assert!(said.iter().any(|l| l.contains("version 2")), "{said:?}");
}

#[test]
fn downloading_a_folder_brings_everything_and_never_merges_into_an_existing_one() {
    let place = Place::new("download-tree");
    place.write("shared/notes/a.txt", "a");
    place.write("shared/notes/week 2/b.txt", "b");
    fs::create_dir_all(place.at("downloads/notes")).unwrap();
    place.write("downloads/notes/mine.txt", "mine");
    let mut asker = connect(&place, MODIFY);
    let (result, _) = run(&mut asker, "download notes", &place.at("downloads"));
    result.unwrap();
    assert_eq!(place.read("downloads/notes (1)/a.txt"), "a");
    assert_eq!(place.read("downloads/notes (1)/week 2/b.txt"), "b");
    assert_eq!(place.read("downloads/notes/mine.txt"), "mine");
    assert!(!place.at("downloads/notes/a.txt").exists());
}

#[test]
fn downloading_into_a_folder_that_isnt_there_is_refused() {
    let place = Place::new("download-missing");
    place.write("shared/a.txt", "a");
    let mut asker = connect(&place, MODIFY);
    let line = format!(r#"download a.txt "{}""#, place.at("nope").display());
    let (result, _) = run(&mut asker, &line, Path::new("."));
    assert!(matches!(result, Err(AskError::Broken(_))));
}

#[test]
fn mkdir_and_delete_report_what_they_did() {
    let place = Place::new("mkdir-delete");
    let mut asker = connect(&place, MODIFY);
    let (result, said) = run(&mut asker, "mkdir new", Path::new("."));
    result.unwrap();
    assert!(place.at("shared/new").is_dir());
    assert!(said[0].contains("new"));
    let (result, _) = run(&mut asker, "delete new", Path::new("."));
    result.unwrap();
    assert!(!place.at("shared/new").exists());
}

/// What the other side refuses is reported, never worked around (the host decides).
#[test]
fn a_read_only_host_refuses_uploads_from_the_commands_too() {
    let place = Place::new("read-only");
    place.write("local/a.txt", "x");
    let read = Access {
        read: true,
        modify: false,
    };
    let mut asker = connect(&place, read);
    let line = format!(r#"upload "{}""#, place.at("local/a.txt").display());
    let (result, _) = run(&mut asker, &line, Path::new("."));
    assert_eq!(result, Err(AskError::Refused(NoFolder::NotAllowed)));
    assert!(!place.at("shared/a.txt").exists());
}

/// Linux: the Downloads folder is the one the desktop names in `user-dirs.dirs` (it may be
/// translated, e.g. "ডাউনলোড"); `$HOME` is replaced, and a missing entry gives `None`.
#[test]
fn the_downloads_folder_is_read_from_user_dirs() {
    use gremlan::config::download_dir_from_user_dirs;
    let home = std::path::Path::new("/home/me");
    let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/ডাউনলোড\"\n";
    assert_eq!(
        download_dir_from_user_dirs(text, home),
        Some(PathBuf::from("/home/me/ডাউনলোড"))
    );
    assert_eq!(
        download_dir_from_user_dirs("XDG_DOWNLOAD_DIR=\"/data/dl\"\n", home),
        Some(PathBuf::from("/data/dl"))
    );
    assert_eq!(
        download_dir_from_user_dirs("XDG_DESKTOP_DIR=\"$HOME/D\"\n", home),
        None
    );
    // `$HOME/` alone means "no separate folder": use the default instead
    assert_eq!(
        download_dir_from_user_dirs("XDG_DOWNLOAD_DIR=\"$HOME/\"\n", home),
        None
    );
}

/// Hamza, 2026-12-16: `mkdir a/b/c` makes every missing folder on the way, like `mkdir -p`;
/// folders already there are fine, and a file in the way is reported.
#[test]
fn mkdir_makes_every_missing_folder_on_the_way() {
    let place = Place::new("mkdir-p");
    place.write("shared/a/keep.txt", "x");
    place.write("shared/file", "x");
    let mut asker = connect(&place, MODIFY);
    let (result, _) = run(&mut asker, "mkdir a/ক/🐸", Path::new("."));
    result.unwrap();
    assert!(place.at("shared/a/ক/🐸").is_dir());
    assert_eq!(place.read("shared/a/keep.txt"), "x");
    let (result, _) = run(&mut asker, "mkdir a/ক/🐸", Path::new("."));
    result.unwrap();
    let (result, _) = run(&mut asker, "mkdir file/inside", Path::new("."));
    assert_eq!(result, Err(AskError::Refused(NoFolder::Exists)));
    // only the folders actually made are logged
    let log = fs::read_to_string(place.at("config/shared-folder.log")).unwrap();
    assert_eq!(log.lines().filter(|l| l.contains("made folder")).count(), 2);
}

/// D-48 (Hamza, 2026-12-16): `upload <here> <there>` works like `cp`. An existing folder there
/// gets the file inside it; otherwise <there> is the full new path (renaming allowed), with
/// missing folders on the way made.
#[test]
fn upload_destination_works_like_cp() {
    let place = Place::new("upload-cp");
    place.write("local/hehe.txt", "hehe");
    place.write("local/proj/readme.md", "hi");
    fs::create_dir_all(place.at("shared/docs")).unwrap();
    let mut asker = connect(&place, MODIFY);
    let file = place.at("local/hehe.txt").display().to_string();
    let folder = place.at("local/proj").display().to_string();
    let mut go = |line: String| run(&mut asker, &line, Path::new(".")).0;

    // into an existing folder
    go(format!(r#"upload "{file}" docs"#)).unwrap();
    assert_eq!(place.read("shared/docs/hehe.txt"), "hehe");
    // a full new path: folders made on the way
    go(format!(r#"upload "{file}" "nestTest/test/nest/hehe.txt""#)).unwrap();
    assert_eq!(place.read("shared/nestTest/test/nest/hehe.txt"), "hehe");
    // a new name
    go(format!(r#"upload "{file}" docs/renamed.txt"#)).unwrap();
    assert_eq!(place.read("shared/docs/renamed.txt"), "hehe");
    // an existing file there: replaced only with --replace
    assert_eq!(
        go(format!(r#"upload "{file}" docs/renamed.txt"#)),
        Err(AskError::Refused(NoFolder::Exists))
    );
    go(format!(r#"upload --replace "{file}" docs/renamed.txt"#)).unwrap();
    // a folder to a new name, and into an existing folder
    go(format!(r#"upload "{folder}" copy"#)).unwrap();
    assert_eq!(place.read("shared/copy/readme.md"), "hi");
    go(format!(r#"upload "{folder}" docs"#)).unwrap();
    assert_eq!(place.read("shared/docs/proj/readme.md"), "hi");
}

/// Hamza, 2026-12-16: names and paths at the limits (a 255-byte name, a 1024-byte path) work on
/// both systems, including a Windows path past the old 260-character limit; one byte or one
/// folder more is refused before anything is sent.
#[test]
fn the_longest_allowed_names_and_paths_work_and_longer_are_refused() {
    let place = Place::new("long");
    let name = "ব".repeat(85); // 255 bytes
    let dirs: Vec<String> = (0..3).map(|i| format!("{i}{}", "d".repeat(254))).collect();
    let folder = dirs.join("/"); // 765 bytes of names
    let remote = format!("{folder}/{name}"); // 1020 bytes of names
    place.write("local/f.txt", "long");
    let file = place.at("local/f.txt").display().to_string();
    let mut asker = connect(&place, MODIFY);

    run(&mut asker, &format!("mkdir {folder}"), Path::new("."))
        .0
        .unwrap();
    let (result, _) = run(
        &mut asker,
        &format!(r#"upload "{file}" {remote}"#),
        Path::new("."),
    );
    result.unwrap();
    let stored = place.at("shared").join(&remote);
    assert!(stored.display().to_string().chars().count() > 260);
    assert_eq!(fs::read_to_string(&stored).unwrap(), "long");
    let (result, said) = run(&mut asker, &format!("ls {folder}"), Path::new("."));
    result.unwrap();
    assert!(said.iter().any(|l| l.ends_with(&name)), "{said:?}");
    let downloads = place.at("downloads");
    run(&mut asker, &format!("download {remote}"), &downloads)
        .0
        .unwrap();
    assert_eq!(fs::read_to_string(downloads.join(&name)).unwrap(), "long");

    for line in [
        format!(r#"upload "{file}" {remote}xxxxx"#), // 1025 bytes
        format!("mkdir {}", "x".repeat(256)),
        format!("mkdir {}", vec!["a"; 33].join("/")),
    ] {
        assert!(
            matches!(folder_commands::parse(&line), Some(Err(_))),
            "{line:.60} should be refused"
        );
    }
}

/// Hamza, 2026-12-16: in a folder sent or fetched whole, an entry whose path there would be too
/// long is skipped with a message; the rest still go.
#[test]
fn entries_too_long_for_a_path_are_skipped_not_fatal() {
    let place = Place::new("long-tree");
    let dirs: Vec<String> = (0..3).map(|i| format!("{i}{}", "d".repeat(254))).collect();
    let deep = format!("{}/{}", dirs.join("/"), "p".repeat(242)); // 1007 bytes of names
    place.write("local/proj/a.txt", "short");
    place.write("local/proj/a-much-longer-name.txt", "too long there");
    let folder = place.at("local/proj").display().to_string();
    let mut asker = connect(&place, MODIFY);

    // "proj" goes inside `deep`: deep/proj/a.txt is 1019 bytes, the other one is past 1024
    run(&mut asker, &format!("mkdir {deep}"), Path::new("."))
        .0
        .unwrap();
    let (result, said) = run(
        &mut asker,
        &format!(r#"upload "{folder}" {deep}"#),
        Path::new("."),
    );
    result.unwrap();
    assert_eq!(place.read(&format!("shared/{deep}/proj/a.txt")), "short");
    assert!(
        said.iter()
            .any(|l| l.contains("a-much-longer-name.txt") && l.contains("skipped")),
        "{said:?}"
    );

    place.write(
        &format!("shared/{deep}/proj/b-much-longer-name.txt"),
        "only on the host",
    );
    let downloads = place.at("downloads");
    let (result, said) = run(&mut asker, &format!("download {deep}/proj"), &downloads);
    result.unwrap();
    assert_eq!(
        fs::read_to_string(downloads.join("proj/a.txt")).unwrap(),
        "short"
    );
    assert!(!downloads.join("proj/b-much-longer-name.txt").exists());
    assert!(
        said.iter()
            .any(|l| l.contains("b-much-longer-name.txt") && l.contains("skipped")),
        "{said:?}"
    );
}

/// Puku files-4 F-01: `cancel` typed while a command is still connecting used to print
/// "Cancelling" and stop nothing; now the command stops as soon as it has its connection.
#[test]
fn cancel_before_the_connection_is_made_still_stops_the_command() {
    use std::io::Read as _;
    use std::sync::mpsc;
    let work = folder_commands::FolderWork::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (go, wait) = mpsc::channel::<()>();
    let (said, heard) = mpsc::channel();
    assert!(work.start(move |work| {
        wait.recv().unwrap();
        let socket = TcpStream::connect(address).unwrap();
        said.send(work.attach(socket)).unwrap();
    }));
    assert!(work.cancel());
    go.send(()).unwrap();
    assert!(matches!(heard.recv().unwrap(), Err(AskError::Broken(_))));
    let (mut accepted, _) = listener.accept().unwrap();
    assert_eq!(
        accepted.read(&mut [0u8; 1]).unwrap(),
        0,
        "the connection was closed"
    );
}

/// Puku files-3 F1, files-4 F-05: a command that panics doesn't leave the terminal "busy".
#[test]
fn a_command_that_panics_frees_the_terminal() {
    let work = folder_commands::FolderWork::default();
    assert!(work.start(|_| panic!("deliberately, for this test")));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while work.is_busy() {
        assert!(std::time::Instant::now() < deadline, "still busy");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(work.start(|_| {}));
    assert!(!work.cancel() || work.is_busy());
}
