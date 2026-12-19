//! Shared folders end to end (D-44, D-45) over real TCP on this machine: the real laptop side
//! (`src/receiver.rs`), the real PC side (`src/controller.rs`) and real folders in the temp
//! directory. Each permission is checked where it is enforced: on the machine whose folder it is.

use std::fs;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gremlan::controller;
use gremlan::receiver::{GrantPrompt, Indicator, Injector, LockState, Receiver};
use gremlan_files::{AskError, Asker, ChangeLog, Host, SharedFolder};
use gremlan_proto::{Control, Event, FolderMessage, FolderPath, Message, NoFolder};
use gremlan_trust::{Capabilities, Capability, Channel, DeviceKey, TrustStore};

struct Nobody;
impl Injector for Nobody {
    fn inject(&mut self, _: Event) -> Result<(), String> {
        Ok(())
    }
    fn release_all(&mut self) -> Result<(), String> {
        Ok(())
    }
}
impl GrantPrompt for Nobody {
    fn ask(&self, _: &str) -> Option<Duration> {
        None
    }
}
impl LockState for Nobody {
    fn is_locked(&self) -> bool {
        false
    }
}
impl Indicator for Nobody {
    fn show(&mut self, _: Option<&str>) {}
}

/// A folder in the temp directory with `shared`, `config` and `downloads` inside.
struct Place {
    base: PathBuf,
}

impl Place {
    fn new(test: &str) -> Self {
        let base =
            std::env::temp_dir().join(format!("gremlan-folders-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for sub in ["shared", "config", "downloads"] {
            fs::create_dir_all(base.join(sub)).unwrap();
        }
        Self { base }
    }
    fn shared(&self) -> PathBuf {
        self.base.join("shared")
    }
    fn downloads(&self) -> PathBuf {
        self.base.join("downloads")
    }
    fn log(&self) -> String {
        fs::read_to_string(self.base.join("config").join("shared-folder.log")).unwrap_or_default()
    }
    fn host(&self) -> Host {
        let folder = SharedFolder::open(&self.shared(), &self.base.join("config")).unwrap();
        let log = ChangeLog::open(&self.base.join("config").join("shared-folder.log")).unwrap();
        Host::new(folder, log)
    }
    fn put(&self, relative: &str, text: &str) {
        let path = self.shared().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn local(&self, name: &str, text: &str) -> PathBuf {
        let path = self.base.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

struct Laptop {
    receiver: Arc<Receiver>,
    address: SocketAddr,
    key: PublicKeyOf,
}
type PublicKeyOf = gremlan_trust::PublicKey;

struct Pc {
    key: DeviceKey,
    store: TrustStore,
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

fn with(capabilities: &[Capability]) -> Capabilities {
    capabilities
        .iter()
        .fold(Capabilities::none(), |all, c| all.with(*c))
}

/// A laptop sharing `host`, paired with one PC that it allows `capabilities`; and that PC,
/// which allows the laptop `pc_allows` on its own side.
fn setup(capabilities: Capabilities, host: Host, pc_allows: Capabilities) -> (Laptop, Pc) {
    let laptop_key = DeviceKey::generate().unwrap();
    let pc_key = DeviceKey::generate().unwrap();
    let mut pc_store = TrustStore::new();
    pc_store
        .pair(laptop_key.public(), "laptop-a", pc_allows)
        .unwrap();
    let mut store = TrustStore::new();
    store.pair(pc_key.public(), "PC", capabilities).unwrap();
    let laptop_public = laptop_key.public();
    let receiver = Arc::new(
        Receiver::new(
            laptop_key,
            store,
            (1920, 1080),
            Box::new(Nobody),
            Box::new(Nobody),
            Box::new(Nobody),
            Box::new(Nobody),
        )
        .with_receive_timeout(Duration::from_secs(2))
        .with_folder(host),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let serving = Arc::clone(&receiver);
    std::thread::spawn(move || serving.serve(listener));
    (
        Laptop {
            receiver,
            address,
            key: laptop_public,
        },
        Pc {
            key: pc_key,
            store: pc_store,
        },
    )
}

fn ask(laptop: &Laptop, pc: &Pc) -> Asker<TcpStream, TcpStream> {
    controller::ask_folder(laptop.address, &pc.key, &pc.store).unwrap()
}

fn names(asker: &mut Asker<TcpStream, TcpStream>, at: &str) -> Vec<String> {
    let (entries, _) = asker.list(&path(at)).unwrap();
    let mut names: Vec<String> = entries.into_iter().map(|e| e.name).collect();
    names.sort();
    names
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

const READ: &[Capability] = &[Capability::FolderRead];
const MODIFY: &[Capability] = &[Capability::FolderModify];

#[test]
fn a_pc_allowed_read_lists_and_downloads_the_laptops_folder() {
    let place = Place::new("read");
    place.put("ক্লাস/নোট 🐸.txt", "hello");
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let mut asker = ask(&laptop, &pc);
    assert_eq!(names(&mut asker, ""), ["ক্লাস"]);
    assert_eq!(names(&mut asker, "ক্লাস"), ["নোট 🐸.txt"]);
    let saved = asker
        .download(&path("ক্লাস/নোট 🐸.txt"), &place.downloads())
        .unwrap();
    assert_eq!(saved, place.downloads().join("নোট 🐸.txt"));
    assert_eq!(fs::read_to_string(&saved).unwrap(), "hello");
}

#[test]
fn a_download_never_replaces_a_file_already_there() {
    let place = Place::new("copy");
    place.put("report.pdf", "new");
    fs::write(place.downloads().join("report.pdf"), "mine").unwrap();
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let mut asker = ask(&laptop, &pc);
    let saved = asker
        .download(&path("report.pdf"), &place.downloads())
        .unwrap();
    assert_eq!(saved, place.downloads().join("report (1).pdf"));
    assert_eq!(
        fs::read_to_string(place.downloads().join("report.pdf")).unwrap(),
        "mine"
    );
    // nothing half-written is left in the downloads folder
    assert_eq!(fs::read_dir(place.downloads()).unwrap().count(), 2);
}

/// Read means read: every change is refused, and the folder is untouched.
#[test]
fn a_pc_allowed_only_read_cannot_change_anything() {
    let place = Place::new("read-only");
    place.put("keep.txt", "original");
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let mut asker = ask(&laptop, &pc);
    let local = place.local("evil.txt", "evil");
    let refused = Err(AskError::Refused(NoFolder::NotAllowed));
    assert_eq!(
        asker.upload(&local, &path("new.txt"), false),
        refused.clone().map(|()| 0)
    );
    assert_eq!(
        asker.upload(&local, &path("keep.txt"), true),
        refused.clone().map(|()| 0)
    );
    assert_eq!(asker.make_folder(&path("dir")), refused);
    assert_eq!(asker.delete(&path("keep.txt")), refused);
    assert_eq!(names(&mut asker, ""), ["keep.txt"]);
    assert_eq!(
        fs::read_to_string(place.shared().join("keep.txt")).unwrap(),
        "original"
    );
    assert_eq!(place.log(), "");
}

#[test]
fn a_pc_without_folder_permission_cannot_even_list() {
    let place = Place::new("none");
    place.put("secret.txt", "x");
    let (laptop, pc) = setup(
        with(&[Capability::Input]),
        place.host(),
        Capabilities::none(),
    );
    let mut asker = ask(&laptop, &pc);
    assert_eq!(
        asker.list(&FolderPath::root()).unwrap_err(),
        AskError::Refused(NoFolder::NotAllowed)
    );
    assert_eq!(
        asker
            .download(&path("secret.txt"), &place.downloads())
            .unwrap_err(),
        AskError::Refused(NoFolder::NotAllowed)
    );
    assert_eq!(fs::read_dir(place.downloads()).unwrap().count(), 0);
}

/// Not allowed comes first, so a device without permission doesn't learn whether anything is
/// shared.
#[test]
fn a_laptop_sharing_nothing_says_so_only_to_allowed_devices() {
    let (laptop, pc) = setup(with(READ), Host::none(), Capabilities::none());
    assert_eq!(
        ask(&laptop, &pc).list(&FolderPath::root()).unwrap_err(),
        AskError::Refused(NoFolder::NotShared)
    );
    let (laptop, pc) = setup(Capabilities::none(), Host::none(), Capabilities::none());
    assert_eq!(
        ask(&laptop, &pc).list(&FolderPath::root()).unwrap_err(),
        AskError::Refused(NoFolder::NotAllowed)
    );
}

#[test]
fn a_pc_allowed_modify_uploads_replaces_makes_folders_and_deletes_and_it_is_logged() {
    let place = Place::new("modify");
    place.put("old.txt", "x");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let mut asker = ask(&laptop, &pc);
    asker.make_folder(&path("ছবি")).unwrap();
    let first = place.local("one.txt", "one");
    assert_eq!(asker.upload(&first, &path("ছবি/a.txt"), false).unwrap(), 1);
    let second = place.local("two.txt", "two two");
    assert_eq!(
        asker
            .upload(&second, &path("ছবি/a.txt"), false)
            .unwrap_err(),
        AskError::Refused(NoFolder::Exists)
    );
    assert_eq!(asker.upload(&second, &path("ছবি/a.txt"), true).unwrap(), 2);
    asker.delete(&path("old.txt")).unwrap();
    assert_eq!(
        fs::read_to_string(place.shared().join("ছবি").join("a.txt")).unwrap(),
        "two two"
    );
    assert!(!place.shared().join("old.txt").exists());
    let log = place.log();
    let lines: Vec<Vec<&str>> = log.lines().map(|l| l.split('\t').collect()).collect();
    let summary: Vec<(&str, &str, &str, &str)> =
        lines.iter().map(|c| (c[1], c[2], c[3], c[4])).collect();
    assert_eq!(
        summary,
        [
            ("PC", "made folder", "ছবি", "-"),
            ("PC", "uploaded", "ছবি/a.txt", "version 1"),
            ("PC", "replaced", "ছবি/a.txt", "version 2"),
            ("PC", "deleted", "old.txt", "-"),
        ]
    );
}

#[test]
fn a_large_file_arrives_whole() {
    let place = Place::new("large");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let content: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let local = place.base.join("big.bin");
    fs::write(&local, &content).unwrap();
    let mut asker = ask(&laptop, &pc);
    asker.upload(&local, &path("big.bin"), false).unwrap();
    assert_eq!(fs::read(place.shared().join("big.bin")).unwrap(), content);
    let saved = asker
        .download(&path("big.bin"), &place.downloads())
        .unwrap();
    assert_eq!(fs::read(saved).unwrap(), content);
}

/// D-44: a cut-off transfer leaves nothing behind, on either side.
#[test]
fn an_upload_cut_off_halfway_leaves_nothing_on_the_laptop() {
    let place = Place::new("cut-upload");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let (mut reader, mut writer) = raw_folder(&laptop, &pc, true);
    send(
        &mut writer,
        FolderMessage::Upload {
            path: path("half.bin"),
            size: 10_000,
            replace: false,
        },
    );
    assert_eq!(receive(&mut reader), FolderMessage::Ready);
    send(
        &mut writer,
        FolderMessage::FileData {
            bytes: vec![1; 4000],
        },
    );
    drop((reader, writer));
    wait_until("the half file is gone", || {
        fs::read_dir(place.shared()).unwrap().count() == 0
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 0);
    assert_eq!(place.log(), "");
}

#[test]
fn a_download_cut_off_halfway_leaves_nothing_in_downloads() {
    let place = Place::new("cut-download");
    let (laptop, pc) = setup(with(READ), Host::none(), Capabilities::none());
    // A fake laptop that announces 10,000 bytes and sends 4,000, then hangs up.
    let fake = TcpListener::bind("127.0.0.1:0").unwrap();
    let fake_address = fake.local_addr().unwrap();
    let laptop_key = DeviceKey::generate().unwrap();
    let mut store = pc.store.clone();
    store
        .pair(laptop_key.public(), "fake", Capabilities::none())
        .unwrap();
    std::thread::spawn(move || {
        let (stream, _) = fake.accept().unwrap();
        let channel = Channel::accept(stream, &laptop_key, |_| true).unwrap();
        let (mut reader, mut writer) = channel.split().unwrap();
        for control in [
            Control::Screen {
                width: 100,
                height: 100,
            },
            Control::EdgeKeys { keys: Vec::new() },
        ] {
            writer
                .send(&Message::Control(control).encode().unwrap())
                .unwrap();
        }
        let _open = reader.receive().unwrap();
        let _download = reader.receive().unwrap();
        send(&mut writer, FolderMessage::FileStart { size: 10_000 });
        send(
            &mut writer,
            FolderMessage::FileData {
                bytes: vec![1; 4000],
            },
        );
    });
    drop(laptop);
    let mut asker = controller::ask_folder(fake_address, &pc.key, &store).unwrap();
    assert!(matches!(
        asker.download(&path("x.bin"), &place.downloads()),
        Err(AskError::Broken(_))
    ));
    assert_eq!(fs::read_dir(place.downloads()).unwrap().count(), 0);
}

/// Sending more than announced is a lie; the connection ends and nothing is kept.
#[test]
fn an_upload_with_more_bytes_than_announced_ends_the_connection_and_keeps_nothing() {
    let place = Place::new("lie");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let (mut reader, mut writer) = raw_folder(&laptop, &pc, true);
    send(
        &mut writer,
        FolderMessage::Upload {
            path: path("a.txt"),
            size: 3,
            replace: false,
        },
    );
    assert_eq!(receive(&mut reader), FolderMessage::Ready);
    send(
        &mut writer,
        FolderMessage::FileData {
            bytes: b"four".to_vec(),
        },
    );
    assert_eq!(
        receive(&mut reader),
        FolderMessage::Refused {
            reason: NoFolder::Failed
        }
    );
    assert!(reader.receive().is_err());
    assert_eq!(fs::read_dir(place.shared()).unwrap().count(), 0);
}

/// Only an asker's requests are accepted on a folder connection.
#[test]
fn a_piece_of_a_file_nobody_announced_ends_the_connection() {
    let place = Place::new("stray");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let (mut reader, mut writer) = raw_folder(&laptop, &pc, true);
    send(
        &mut writer,
        FolderMessage::FileData {
            bytes: b"x".to_vec(),
        },
    );
    assert!(reader.receive().is_err());
}

/// A folder connection is decided by its first message, and only by it.
#[test]
fn opening_a_folder_later_in_a_control_session_ends_the_session() {
    let place = Place::new("late-open");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let stream = TcpStream::connect(laptop.address).unwrap();
    let channel = Channel::connect(stream, &pc.key, |_| true).unwrap();
    let (mut reader, mut writer) = channel.split().unwrap();
    reader.receive().unwrap(); // Screen
    reader.receive().unwrap(); // EdgeKeys
    for control in [Control::KeepAlive, Control::OpenFolder { yours: true }] {
        writer
            .send(&Message::Control(control).encode().unwrap())
            .unwrap();
    }
    // At once, not by the 2 s silence limit.
    let started = Instant::now();
    assert!(reader.receive().is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// Folder messages mean nothing on a control connection.
#[test]
fn a_folder_message_on_a_control_connection_ends_the_session() {
    let place = Place::new("wrong-connection");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let stream = TcpStream::connect(laptop.address).unwrap();
    let channel = Channel::connect(stream, &pc.key, |_| true).unwrap();
    let (mut reader, mut writer) = channel.split().unwrap();
    reader.receive().unwrap();
    reader.receive().unwrap();
    send(
        &mut writer,
        FolderMessage::List {
            path: FolderPath::root(),
        },
    );
    assert!(reader.receive().is_err());
}

// --- the other way: the laptop asks for the PC's folder, over a connection the PC opened ---

/// Start the PC's side of a "you may ask for my folder" connection, serving `host`.
fn offer(laptop: &Laptop, pc: Pc, host: Host) {
    let address = laptop.address;
    std::thread::spawn(move || controller::serve_folder(address, &pc.key, &pc.store, &host));
}

#[test]
fn the_laptop_uses_the_pcs_folder_by_what_the_pc_allowed_it() {
    let pc_place = Place::new("pc-read");
    pc_place.put("from pc.txt", "pc text");
    let (laptop, pc) = setup(Capabilities::none(), Host::none(), with(READ));
    offer(&laptop, pc, pc_place.host());
    wait_until("the PC offered its folder", || {
        laptop.receiver.folder_offered()
    });
    let listed = laptop
        .receiver
        .ask_folder(|asker| asker.list(&FolderPath::root()))
        .unwrap();
    assert_eq!(listed.0.len(), 1);
    let downloads = pc_place.base.join("laptop-downloads");
    fs::create_dir_all(&downloads).unwrap();
    let saved = laptop
        .receiver
        .ask_folder(|asker| asker.download(&path("from pc.txt"), &downloads))
        .unwrap();
    assert_eq!(fs::read_to_string(saved).unwrap(), "pc text");
    // read only on the PC: the laptop can't change the PC's folder
    let local = pc_place.local("laptop.txt", "x");
    assert_eq!(
        laptop
            .receiver
            .ask_folder(|asker| asker.upload(&local, &path("laptop.txt"), false)),
        Err(AskError::Refused(NoFolder::NotAllowed))
    );
    assert!(!pc_place.shared().join("laptop.txt").exists());
}

#[test]
fn with_no_pc_offering_its_folder_the_laptop_is_told_so() {
    let (laptop, _pc) = setup(Capabilities::none(), Host::none(), Capabilities::none());
    assert!(!laptop.receiver.folder_offered());
    assert!(matches!(
        laptop
            .receiver
            .ask_folder(|asker| asker.list(&FolderPath::root())),
        Err(AskError::Broken(_))
    ));
    let _ = laptop.key;
}

/// Cancel (the terminal's `cancel`) ends a transfer at once, and the partial file is deleted.
#[test]
fn cancelling_a_download_on_the_laptop_leaves_nothing() {
    let pc_place = Place::new("cancel");
    // Big enough that it can't finish before the cancel, even on a busy machine.
    fs::File::create(pc_place.shared().join("big.bin"))
        .and_then(|file| file.set_len(300_000_000))
        .unwrap();
    let (laptop, pc) = setup(Capabilities::none(), Host::none(), with(READ));
    offer(&laptop, pc, pc_place.host());
    wait_until("the PC offered its folder", || {
        laptop.receiver.folder_offered()
    });
    let downloads = pc_place.base.join("laptop-downloads");
    fs::create_dir_all(&downloads).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let receiver = Arc::clone(&laptop.receiver);
    let flag = Arc::clone(&cancelled);
    let arriving = downloads.clone();
    let canceller = std::thread::spawn(move || {
        wait_until("the download started", || {
            fs::read_dir(&arriving).unwrap().next().is_some()
        });
        receiver.cancel_folder();
        flag.store(true, Ordering::SeqCst);
    });
    let result = laptop
        .receiver
        .ask_folder(|asker| asker.download(&path("big.bin"), &downloads));
    canceller.join().unwrap();
    assert!(cancelled.load(Ordering::SeqCst));
    assert!(matches!(result, Err(AskError::Broken(_))), "{result:?}");
    assert_eq!(fs::read_dir(&downloads).unwrap().count(), 0);
}

/// D-24 asked to measure 4 KB frames for files: `cargo test --release --test folders -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_upload_and_download_speed() {
    let place = Place::new("speed");
    let (laptop, pc) = setup(with(MODIFY), place.host(), Capabilities::none());
    let content = vec![42u8; 200_000_000];
    let local = place.base.join("speed.bin");
    fs::write(&local, &content).unwrap();
    let mut asker = ask(&laptop, &pc);
    let started = Instant::now();
    asker.upload(&local, &path("speed.bin"), false).unwrap();
    let up = started.elapsed();
    let started = Instant::now();
    asker
        .download(&path("speed.bin"), &place.downloads())
        .unwrap();
    let down = started.elapsed();
    let mb = content.len() as f64 / 1_000_000.0;
    println!(
        "upload {:.0} MB/s, download {:.0} MB/s (loopback)",
        mb / up.as_secs_f64(),
        mb / down.as_secs_f64()
    );
}

// --- raw helpers ---

fn raw_folder(
    laptop: &Laptop,
    pc: &Pc,
    yours: bool,
) -> (
    gremlan_trust::ChannelReader<TcpStream>,
    gremlan_trust::ChannelWriter<TcpStream>,
) {
    let stream = TcpStream::connect(laptop.address).unwrap();
    let channel = Channel::connect(stream, &pc.key, |_| true).unwrap();
    let (mut reader, mut writer) = channel.split().unwrap();
    reader.receive().unwrap(); // Screen
    reader.receive().unwrap(); // EdgeKeys
    writer
        .send(
            &Message::Control(Control::OpenFolder { yours })
                .encode()
                .unwrap(),
        )
        .unwrap();
    (reader, writer)
}

fn send(writer: &mut gremlan_trust::ChannelWriter<TcpStream>, message: FolderMessage) {
    writer.send(&message.encode().unwrap()).unwrap();
}

fn receive(reader: &mut gremlan_trust::ChannelReader<TcpStream>) -> FolderMessage {
    FolderMessage::decode(&reader.receive().unwrap()).unwrap()
}

// ----- Puku files review, 2026-12-16 (reviews/puku-files.md) -----

/// A hostile laptop for the PC to ask: it sends the screen and edge keys, reads `OpenFolder`,
/// then runs `script`.
fn hostile_laptop(
    pc: &Pc,
    script: impl FnOnce(
            &mut gremlan_trust::ChannelReader<TcpStream>,
            &mut gremlan_trust::ChannelWriter<TcpStream>,
        ) + Send
        + 'static,
) -> (SocketAddr, TrustStore) {
    let fake = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = fake.local_addr().unwrap();
    let key = DeviceKey::generate().unwrap();
    let mut store = pc.store.clone();
    store
        .pair(key.public(), "hostile", Capabilities::none())
        .unwrap();
    std::thread::spawn(move || {
        let (stream, _) = fake.accept().unwrap();
        let channel = Channel::accept(stream, &key, |_| true).unwrap();
        let (mut reader, mut writer) = channel.split().unwrap();
        for control in [
            Control::Screen {
                width: 100,
                height: 100,
            },
            Control::EdgeKeys { keys: Vec::new() },
        ] {
            writer
                .send(&Message::Control(control).encode().unwrap())
                .unwrap();
        }
        let _open = reader.receive().unwrap();
        script(&mut reader, &mut writer);
    });
    (address, store)
}

/// The other machine's user may have a slow disk: an answer over an offered folder has
/// `FOLDER_ANSWER_TIMEOUT`, not the shorter limit of a control session. On Windows a handle keeps
/// the timeouts it was cloned with, so setting them on another handle changed nothing.
#[test]
fn a_slow_answer_over_an_offered_folder_is_waited_for() {
    let (laptop, pc) = setup(Capabilities::none(), Host::none(), with(READ));
    let (mut reader, mut writer) = raw_folder(&laptop, &pc, false);
    wait_until("offered", || laptop.receiver.folder_offered());
    std::thread::spawn(move || {
        let _list = receive(&mut reader);
        std::thread::sleep(Duration::from_millis(2500)); // the session limit here is 2 s
        send(&mut writer, FolderMessage::ListEnd { more: false });
        std::thread::sleep(Duration::from_secs(1));
    });
    let listed = laptop
        .receiver
        .ask_folder(|asker| asker.list(&FolderPath::root()));
    assert_eq!(listed, Ok((Vec::new(), false)));
}

/// Puku files-2 F2, files-3 F2: a hostile host can't grow a listing without end.
#[test]
fn a_hostile_host_cannot_send_an_endless_listing() {
    let (_laptop, pc) = setup(Capabilities::none(), Host::none(), Capabilities::none());
    let (address, store) = hostile_laptop(&pc, |reader, writer| {
        let _list = reader.receive();
        for i in 0..=gremlan_files::MAX_LIST_ENTRIES {
            let entry = FolderMessage::Entry {
                name: format!("f{i}"),
                kind: gremlan_proto::EntryKind::File,
                size: 1,
                modified: 0,
            };
            if writer.send(&entry.encode().unwrap()).is_err() {
                return;
            }
        }
        let _ = writer.send(&FolderMessage::ListEnd { more: false }.encode().unwrap());
    });
    let mut asker = controller::ask_folder(address, &pc.key, &store).unwrap();
    let result = asker.list(&FolderPath::root());
    assert!(
        matches!(result, Err(AskError::Broken(_))),
        "{:?}",
        result.map(|r| r.0.len())
    );
}

/// Puku files-3 F1: `upload <file> /` never asks the host about the top, so a host answering
/// "not found" can't crash the command (it subtracted one from zero).
#[test]
fn upload_to_the_top_does_not_crash_whatever_the_host_answers() {
    let place = Place::new("hostile-top");
    let local = place.local("f.txt", "x");
    let (_laptop, pc) = setup(Capabilities::none(), Host::none(), Capabilities::none());
    let (address, store) = hostile_laptop(&pc, |reader, writer| {
        while reader.receive().is_ok() {
            let refused = FolderMessage::Refused {
                reason: NoFolder::NotFound,
            };
            if writer.send(&refused.encode().unwrap()).is_err() {
                return;
            }
        }
    });
    let mut asker = controller::ask_folder(address, &pc.key, &store).unwrap();
    let command = gremlan::folder_commands::parse(&format!(r#"upload "{}" /"#, local.display()))
        .unwrap()
        .unwrap();
    let result =
        gremlan::folder_commands::run(&mut asker, &command, &place.downloads(), &mut |_| {});
    assert_eq!(result, Err(AskError::Refused(NoFolder::NotFound)));
}

/// Puku files-4 F-04: a PC slow to read (a virus scan, a slow disk) doesn't break a download
/// from the laptop (the session's 2-second write limit used to apply).
#[test]
fn a_slow_reader_does_not_break_a_download() {
    let place = Place::new("slow");
    fs::write(place.shared().join("big.bin"), vec![3u8; 30_000_000]).unwrap();
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let (mut reader, mut writer) = raw_folder(&laptop, &pc, true);
    send(
        &mut writer,
        FolderMessage::Download {
            path: path("big.bin"),
        },
    );
    let FolderMessage::FileStart { size } = receive(&mut reader) else {
        panic!("expected FileStart")
    };
    std::thread::sleep(Duration::from_secs(3));
    let mut got = 0u64;
    while got < size {
        match FolderMessage::decode(&reader.receive().expect("the laptop kept sending")).unwrap() {
            FolderMessage::FileData { bytes } => got += bytes.len() as u64,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(got, 30_000_000);
}

/// Puku files-2 F3: one device can't hold folder connections without end (each is a thread).
#[test]
fn one_device_cannot_open_folder_connections_without_end() {
    let place = Place::new("many");
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let list = |connection: &mut (
        gremlan_trust::ChannelReader<TcpStream>,
        gremlan_trust::ChannelWriter<TcpStream>,
    )| {
        connection
            .1
            .send(
                &FolderMessage::List {
                    path: FolderPath::root(),
                }
                .encode()
                .unwrap(),
            )
            .ok()?;
        connection.0.receive().ok()
    };
    let mut open: Vec<_> = (0..gremlan::receiver::MAX_FOLDER_CONNECTIONS)
        .map(|_| raw_folder(&laptop, &pc, true))
        .collect();
    for connection in &mut open {
        assert!(list(connection).is_some());
    }
    let mut extra = raw_folder(&laptop, &pc, true);
    assert!(list(&mut extra).is_none(), "one too many was served");
    drop(open);
    wait_until("a connection is served again", || {
        list(&mut raw_folder(&laptop, &pc, true)).is_some()
    });
}

/// Puku files-2 F4: a new offer from the same PC while its old one is in use neither breaks
/// the transfer nor leaves a dead offer behind.
#[test]
fn a_new_offer_during_a_transfer_leaves_both_working() {
    let pc_place = Place::new("re-offer");
    fs::write(pc_place.shared().join("big.bin"), vec![5u8; 20_000_000]).unwrap();
    let (laptop, pc) = setup(Capabilities::none(), Host::none(), with(READ));
    let pc = Arc::new(pc);
    let offer_again = |host: Host| {
        let (pc, address) = (Arc::clone(&pc), laptop.address);
        std::thread::spawn(move || controller::serve_folder(address, &pc.key, &pc.store, &host));
    };
    offer_again(pc_place.host());
    wait_until("the PC offered its folder", || {
        laptop.receiver.folder_offered()
    });
    let downloads = pc_place.base.join("laptop-downloads");
    fs::create_dir_all(&downloads).unwrap();
    let result = laptop.receiver.ask_folder(|asker| {
        offer_again(pc_place.host());
        wait_until("the second offer", || laptop.receiver.folder_offered());
        asker.download(&path("big.bin"), &downloads)
    });
    assert!(result.is_ok(), "{result:?}");
    let listed = laptop
        .receiver
        .ask_folder(|asker| asker.list(&FolderPath::root()));
    assert!(listed.is_ok(), "{listed:?}");
}

/// Puku files-2 F5, files-4 F-06: `cancel` stops the transfer in use, not every other
/// machine's offer.
#[test]
fn cancel_stops_only_the_transfer_in_use() {
    let laptop_key = DeviceKey::generate().unwrap();
    let (pc1, pc2) = (
        DeviceKey::generate().unwrap(),
        DeviceKey::generate().unwrap(),
    );
    let mut store = TrustStore::new();
    store
        .pair(pc1.public(), "PC 1", Capabilities::none())
        .unwrap();
    store
        .pair(pc2.public(), "PC 2", Capabilities::none())
        .unwrap();
    let mut pc_store = TrustStore::new();
    pc_store
        .pair(laptop_key.public(), "laptop-a", with(READ))
        .unwrap();
    let receiver = Arc::new(Receiver::new(
        laptop_key,
        store,
        (1920, 1080),
        Box::new(Nobody),
        Box::new(Nobody),
        Box::new(Nobody),
        Box::new(Nobody),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let serving = Arc::clone(&receiver);
    std::thread::spawn(move || serving.serve(listener));

    let small = Place::new("cancel-one-small");
    small.put("small.txt", "still here");
    let big = Place::new("cancel-one-big");
    fs::write(big.shared().join("big.bin"), vec![7u8; 20_000_000]).unwrap();
    // PC 2 offers first, PC 1 last: the most recent offer (PC 1's) is used first.
    for (key, place) in [(pc2, &small), (pc1, &big)] {
        let (store, host) = (pc_store.clone(), place.host());
        let before = Arc::clone(&receiver);
        let count =
            std::thread::spawn(move || controller::serve_folder(address, &key, &store, &host));
        drop(count);
        wait_until("an offer", || before.folder_offered());
    }
    let newest_has = |name: &str| {
        receiver
            .ask_folder(|asker| asker.list(&FolderPath::root()))
            .map(|(entries, _)| entries.iter().any(|e| e.name == name))
            .unwrap_or(false)
    };
    wait_until("PC 1's offer is the newest", || newest_has("big.bin"));
    let downloads = big.base.join("laptop-downloads");
    fs::create_dir_all(&downloads).unwrap();
    // cancel once the download has started (its hidden temporary file is there), and before
    // the next command, so the cancel can't land on that one
    let (canceller, watched) = (Arc::clone(&receiver), downloads.clone());
    let cancelling = std::thread::spawn(move || {
        wait_until("the download started", || {
            fs::read_dir(&watched).unwrap().count() > 0
        });
        canceller.cancel_folder();
    });
    let cut = receiver.ask_folder(|asker| asker.download(&path("big.bin"), &downloads));
    cancelling.join().unwrap();
    assert!(matches!(cut, Err(AskError::Broken(_))), "{cut:?}");
    let listed = receiver.ask_folder(|asker| asker.list(&FolderPath::root()));
    assert!(listed.is_ok(), "PC 2's offer was cut too: {listed:?}");
}

/// D-53 (2026-12-16): a file downloaded on Windows carries the "came from another
/// computer" mark, like a browser download, so Windows warns before running it.
#[cfg(windows)]
#[test]
fn a_download_on_windows_is_marked_as_from_another_computer() {
    let place = Place::new("marked");
    place.put("tool.exe", "not really a program");
    let (laptop, pc) = setup(with(READ), place.host(), Capabilities::none());
    let mut asker = ask(&laptop, &pc);
    let saved = asker
        .download(&path("tool.exe"), &place.downloads())
        .unwrap();
    let mark = fs::read_to_string(format!("{}:Zone.Identifier", saved.display())).unwrap();
    assert!(
        mark.contains("[ZoneTransfer]") && mark.contains("ZoneId=3"),
        "{mark}"
    );
}
