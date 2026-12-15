//! End-to-end tests of the laptop side (`src/receiver.rs`) over real TCP on this machine, driven
//! by the real PC side (`src/controller.rs`), with a recording injector instead of uinput. These
//! check docs/THREAT_MODEL.md's promises where they are made: on the receiver.

use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gremlan::controller::{self, Granted};
use gremlan::receiver::{GrantPrompt, Indicator, Injector, LockState, Receiver};
use gremlan_proto::{Control, Edge, Event, Message, State};
use gremlan_trust::{Capabilities, Capability, DeviceKey, TrustStore};

#[derive(Debug, Clone, PartialEq)]
enum Record {
    Inject(Event),
    ReleaseAll,
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Record>>>);

impl Recorder {
    fn injected(&self) -> Vec<Event> {
        let records = self.0.lock().unwrap();
        records
            .iter()
            .filter_map(|r| match r {
                Record::Inject(e) => Some(*e),
                Record::ReleaseAll => None,
            })
            .collect()
    }
    fn releases(&self) -> usize {
        let records = self.0.lock().unwrap();
        records.iter().filter(|r| **r == Record::ReleaseAll).count()
    }
    fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
}

impl Injector for Recorder {
    fn inject(&mut self, event: Event) -> Result<(), String> {
        self.0.lock().unwrap().push(Record::Inject(event));
        Ok(())
    }
    fn release_all(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().push(Record::ReleaseAll);
        Ok(())
    }
}

struct Answer(Option<Duration>, Arc<AtomicU32>);
impl GrantPrompt for Answer {
    fn ask(&self, _device_name: &str) -> Option<Duration> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0
    }
}

struct Lock(Arc<AtomicBool>);
impl LockState for Lock {
    fn is_locked(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Default)]
struct Shown(Arc<Mutex<Vec<Option<String>>>>);
impl Shown {
    fn last(&self) -> Option<Option<String>> {
        self.0.lock().unwrap().last().cloned()
    }
}
impl Indicator for Shown {
    fn show(&mut self, controller: Option<&str>) {
        self.0.lock().unwrap().push(controller.map(str::to_owned));
    }
}

struct Laptop {
    receiver: Arc<Receiver>,
    address: SocketAddr,
    recorder: Recorder,
    asked: Arc<AtomicU32>,
    locked: Arc<AtomicBool>,
    shown: Shown,
}

struct Pc {
    key: DeviceKey,
    store: TrustStore,
}

const HOUR: Duration = Duration::from_secs(3600);
const ENTER: Event = Event::Enter { edge: Edge::Left };
const KEY_A: Event = Event::Key {
    key: 30,
    state: State::Pressed,
};
const MOVE: Event = Event::Motion { dx: 5.0, dy: 0.0 };

fn input_only() -> Capabilities {
    Capabilities::none().with(Capability::Input)
}

/// A PC that pinned `laptop`'s key.
fn pc_pinning(laptop: &DeviceKey) -> Pc {
    let mut store = TrustStore::new();
    store
        .pair(laptop.public(), "T490s", Capabilities::none())
        .unwrap();
    Pc {
        key: DeviceKey::generate().unwrap(),
        store,
    }
}

/// A laptop paired with one PC (with `capabilities`) whose user answers `answer`, and that PC.
fn setup(capabilities: Capabilities, answer: Option<Duration>) -> (Laptop, Pc) {
    let laptop_key = DeviceKey::generate().unwrap();
    let pc = pc_pinning(&laptop_key);
    let mut store = TrustStore::new();
    store.pair(pc.key.public(), "PC", capabilities).unwrap();
    (start_laptop(laptop_key, store, answer), pc)
}

fn start_laptop(key: DeviceKey, store: TrustStore, answer: Option<Duration>) -> Laptop {
    start_laptop_with_edge(key, store, answer, Vec::new())
}

fn start_laptop_with_edge(
    key: DeviceKey,
    store: TrustStore,
    answer: Option<Duration>,
    edge_keys: Vec<u16>,
) -> Laptop {
    let recorder = Recorder::default();
    let asked = Arc::new(AtomicU32::new(0));
    let locked = Arc::new(AtomicBool::new(false));
    let shown = Shown::default();
    let receiver = Arc::new(
        Receiver::new(
            key,
            store,
            (1920, 1080),
            Box::new(recorder.clone()),
            Box::new(Answer(answer, Arc::clone(&asked))),
            Box::new(Lock(Arc::clone(&locked))),
            Box::new(shown.clone()),
        )
        .with_receive_timeout(Duration::from_millis(500))
        .with_edge_keys(edge_keys),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let serving = Arc::clone(&receiver);
    std::thread::spawn(move || serving.serve(listener));
    Laptop {
        receiver,
        address,
        recorder,
        asked,
        locked,
        shown,
    }
}

fn connect(laptop: &Laptop, pc: &Pc) -> Result<Granted, String> {
    controller::request_control(laptop.address, &pc.key, &pc.store)
}

fn send(granted: &mut Granted, message: Message) {
    granted.writer.send(&message.encode().unwrap()).unwrap();
}

fn send_input(granted: &mut Granted, event: Event) {
    send(granted, Message::Input(event));
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Time for the receiver to act on anything already sent, before a "nothing happened" check.
fn settle() {
    std::thread::sleep(Duration::from_millis(150));
}

fn next_control(granted: &mut Granted) -> Control {
    match Message::decode(&granted.reader.receive().unwrap()).unwrap() {
        Message::Control(control) => control,
        other => panic!("expected a control message, got {other:?}"),
    }
}

// ---------------- allowed

#[test]
fn a_granted_pc_that_entered_moves_and_types_on_the_laptop() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    assert_eq!(granted.screen, (1920, 1080));
    assert_eq!(granted.seconds, 3600);
    assert_eq!(granted.laptop_name, "T490s");
    send_input(&mut granted, ENTER);
    send_input(&mut granted, MOVE);
    send_input(&mut granted, KEY_A);
    wait_until("move and key", || {
        laptop.recorder.injected() == [MOVE, KEY_A]
    });
    wait_until("indicator", || {
        laptop.shown.last() == Some(Some("PC".into()))
    });
}

/// Each machine decides how its own edges cross (D-32): the PC learns the laptop's choice.
#[test]
fn the_pc_learns_the_laptops_own_edge_keys() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    assert!(connect(&laptop, &pc).unwrap().edge_keys.is_empty(), "auto");

    let laptop_key = DeviceKey::generate().unwrap();
    let pc = pc_pinning(&laptop_key);
    let mut store = TrustStore::new();
    store.pair(pc.key.public(), "PC", input_only()).unwrap();
    let laptop = start_laptop_with_edge(laptop_key, store, Some(HOUR), vec![29, 42]);
    assert_eq!(connect(&laptop, &pc).unwrap().edge_keys, [29, 42]);
}

// ---------------- refused before any input

#[test]
fn an_unpaired_pc_cannot_connect() {
    let laptop_key = DeviceKey::generate().unwrap();
    let stranger = pc_pinning(&laptop_key); // it knows the laptop; the laptop doesn't know it
    let laptop = start_laptop(laptop_key, TrustStore::new(), Some(HOUR));
    // Cut off at the handshake (rule 1), not later by the gate: the laptop never even sends its
    // screen size, so the PC's first read fails instead of reaching "refused input".
    let error = connect(&laptop, &stranger).err().unwrap();
    assert!(
        !error.contains("refused"),
        "got past the handshake: {error}"
    );
    assert!(!error.contains("screen"), "got past the handshake: {error}");
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 0);
    assert!(laptop.recorder.is_empty());
}

#[test]
fn a_pc_paired_without_input_is_refused_without_asking_the_user() {
    let (laptop, pc) = setup(Capabilities::none().with(Capability::Clipboard), Some(HOUR));
    let error = connect(&laptop, &pc).err().unwrap();
    assert!(error.contains("refused"), "{error}");
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn when_the_user_says_no_nothing_is_injected() {
    let (laptop, pc) = setup(input_only(), None);
    assert!(connect(&laptop, &pc).is_err());
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 1);
    assert!(laptop.recorder.is_empty());
}

#[test]
fn the_pc_refuses_a_laptop_whose_key_it_did_not_pin() {
    let (laptop, mut pc) = setup(input_only(), Some(HOUR));
    pc.store = TrustStore::new();
    assert!(connect(&laptop, &pc).is_err());
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 0);
}

// ---------------- the gate, end to end

#[test]
fn input_before_enter_is_not_injected() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, KEY_A);
    send_input(&mut granted, MOVE);
    settle();
    assert!(laptop.recorder.injected().is_empty());
}

#[test]
fn locking_releases_keys_and_nothing_is_injected_while_locked() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    wait_until("key", || laptop.recorder.injected() == [KEY_A]);
    laptop.locked.store(true, Ordering::SeqCst);
    laptop.receiver.tick(Instant::now());
    assert_eq!(laptop.recorder.releases(), 1);
    send_input(&mut granted, MOVE);
    settle();
    assert_eq!(laptop.recorder.injected(), [KEY_A]);
}

#[test]
fn an_expired_grant_releases_keys_and_tells_the_pc() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    wait_until("key", || laptop.recorder.injected() == [KEY_A]);
    laptop.receiver.tick(Instant::now() + HOUR);
    assert_eq!(laptop.recorder.releases(), 1);
    assert_eq!(next_control(&mut granted), Control::Ended);
    send_input(&mut granted, MOVE);
    settle();
    assert_eq!(laptop.recorder.injected(), [KEY_A]);
    assert_eq!(laptop.shown.last(), Some(None));
}

/// Crossing back to the PC (`Leave`) gives up control for now, not the grant: the PC must be able
/// to cross again. Found on the first real run, when returning ended the whole session.
#[test]
fn leaving_keeps_the_grant_and_the_pc_can_enter_again() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, MOVE);
    send_input(&mut granted, Event::Leave);
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    wait_until("move, leave, key", || {
        laptop.recorder.injected() == [MOVE, Event::Leave, KEY_A]
    });
    // Asking again gets an answer, and nothing came before it: no `Ended` was sent on `Leave`.
    send(&mut granted, Message::Control(Control::RequestInput));
    assert_eq!(
        next_control(&mut granted),
        Control::Granted { seconds: 3600 }
    );
}

/// The other half: a grant that expires while the PC is back on its own screen must still be
/// reported, or the PC would cross later and swallow input that the laptop refuses.
#[test]
fn a_grant_expiring_after_leave_still_tells_the_pc() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, Event::Leave);
    wait_until("leave", || laptop.recorder.injected() == [Event::Leave]);
    // Nothing waiting yet (so the `Ended` below can only come from the expiry).
    send(&mut granted, Message::Control(Control::RequestInput));
    assert_eq!(
        next_control(&mut granted),
        Control::Granted { seconds: 3600 }
    );
    laptop.receiver.tick(Instant::now() + 2 * HOUR);
    // Asked again after the expiry: `Ended` must come first, then the new answer.
    send(&mut granted, Message::Control(Control::RequestInput));
    assert_eq!(next_control(&mut granted), Control::Ended);
    assert_eq!(
        next_control(&mut granted),
        Control::Granted { seconds: 3600 }
    );
}

/// What the PC's kill switch relies on (D-34): closing the connection ends the laptop's session
/// and drops the grant, so connecting again asks the laptop's user again.
#[test]
fn closing_the_connection_drops_the_grant_so_the_user_is_asked_again() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    wait_until("key", || laptop.recorder.injected() == [KEY_A]);
    drop(granted);
    wait_until("keys released", || laptop.recorder.releases() == 1);
    wait_until("indicator cleared", || laptop.shown.last() == Some(None));
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 1);
    connect(&laptop, &pc).unwrap();
    assert_eq!(laptop.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_dropped_connection_releases_held_keys() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    wait_until("key", || laptop.recorder.injected() == [KEY_A]);
    drop(granted);
    wait_until("released", || laptop.recorder.releases() == 1);
}

#[test]
fn a_silent_pc_is_ended_after_the_timeout_and_keys_released() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send_input(&mut granted, KEY_A);
    // The network goes quiet without the socket closing.
    wait_until("released after silence", || laptop.recorder.releases() == 1);
    drop(granted);
}

#[test]
fn keep_alives_keep_a_quiet_session_open() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(100));
        send(&mut granted, Message::Control(Control::KeepAlive));
    }
    send_input(&mut granted, KEY_A);
    wait_until("key", || laptop.recorder.injected() == [KEY_A]);
    assert_eq!(laptop.recorder.releases(), 0);
}

#[test]
fn a_message_only_the_laptop_may_send_ends_the_session() {
    let (laptop, pc) = setup(input_only(), Some(HOUR));
    let mut granted = connect(&laptop, &pc).unwrap();
    send_input(&mut granted, ENTER);
    send(
        &mut granted,
        Message::Control(Control::Granted { seconds: 60 }),
    );
    // The laptop ends control (telling the PC) and closes the connection.
    assert_eq!(next_control(&mut granted), Control::Ended);
    assert!(granted.reader.receive().is_err());
    let _ = granted
        .writer
        .send(&Message::Input(KEY_A).encode().unwrap());
    settle();
    assert!(laptop.recorder.injected().is_empty());
}

#[test]
fn a_second_granted_pc_ends_the_first_ones_control() {
    let laptop_key = DeviceKey::generate().unwrap();
    let first_pc = pc_pinning(&laptop_key);
    let second_pc = pc_pinning(&laptop_key);
    let mut store = TrustStore::new();
    store
        .pair(first_pc.key.public(), "PC", input_only())
        .unwrap();
    store
        .pair(second_pc.key.public(), "other PC", input_only())
        .unwrap();
    let laptop = start_laptop(laptop_key, store, Some(HOUR));

    let mut first = connect(&laptop, &first_pc).unwrap();
    send_input(&mut first, ENTER);
    send_input(&mut first, KEY_A);
    wait_until("first types", || laptop.recorder.injected() == [KEY_A]);

    let mut second = connect(&laptop, &second_pc).unwrap();
    assert_eq!(next_control(&mut first), Control::Ended);
    wait_until("first's keys released", || laptop.recorder.releases() == 1);
    send_input(&mut first, MOVE);
    send_input(&mut second, ENTER);
    send_input(&mut second, MOVE);
    wait_until("second moves", || laptop.recorder.injected().len() == 2);
    assert_eq!(laptop.recorder.injected(), [KEY_A, MOVE]);
    assert_eq!(laptop.shown.last(), Some(Some("other PC".into())));
}
