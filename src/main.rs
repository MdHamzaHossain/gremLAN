//! The `gremlan` command (D-26): pairing, receiving input (Linux laptop) and controlling a laptop
//! (Windows PC). Arguments are parsed by hand to keep dependencies few.

use std::io::{BufRead, Write};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs, UdpSocket};
use std::process::ExitCode;

use gremlan::config::{self, DEFAULT_PORT};
use gremlan::discovery::{self, Announcer, Mode};
use gremlan::pairing::{self, FolderAccess, PairingQuestions};
use gremlan::settings;
use gremlan_trust::{PublicKey, TrustStore};

const USAGE: &str = "\
gremLAN: one mouse and keyboard across your own machines.

Usage:
  gremlan pair --listen [--port N] [--name NAME]   wait for a device to pair (run this first)
  gremlan pair <address> [--port N] [--name NAME]  pair with a device that is listening
  gremlan receive [--port N] [--screen WxH] [--edge E] [--once]
                                                   Linux: let paired devices ask for control;
                                                   --once stops when the first session ends
  gremlan control <address> [--port N] [--side right|left|top|bottom] [--edge E] [--hotkey K]
                                                   Windows: control a paired laptop; --side is
                                                   where the laptop sits (default right)
  gremlan control [--edge E] [--hotkey K]          Windows: control every laptop in the saved
                                                   layout (gremlan settings layout)
  gremlan find                                     machines on this network that are pairing or receiving
  gremlan devices                                  this device's key and the paired devices
  gremlan settings                                 show this machine's settings
  gremlan settings edge auto|<keys>|record         crossing out of this screen: on touch, or
                                                   only while the keys are held
  gremlan settings hotkey <keys>|record            the switch hotkey: input back here, still
                                                   connected
  gremlan settings killswitch <keys>|record        the kill switch: input back here, connection
                                                   closed, gremlan control exits
  gremlan settings home <keys>|record              back to this machine in one press (D-79)
  gremlan settings theme system|light|dark         the window's colours (the terminal ignores it)
  gremlan settings layout '<entry>; ...'|none      where each laptop's screen sits, e.g.
                                                   'laptop-a@192.0.2.11 right; laptop-b@192.0.2.12
                                                   right of laptop-a +100'
  gremlan settings clipboard manual|auto           auto also shares the clipboard on crossing
  gremlan settings clipboard-shortcut <keys>|record
                                                   sends the clipboard of the machine the
                                                   pointer is on; also works on the keyboard
                                                   of a machine running receive
  gremlan settings clipboard-ignore <a.exe, b.exe> programs whose copies never leave
  gremlan settings share <folder>|none            the one folder paired devices may use, as
                                                   each was allowed at pairing
  gremlan settings extend-window <seconds>|off     after control by another machine runs out,
                                                   how long you may extend it (default 30)
  gremlan settings discoverable on|off             whether `find` on other machines sees this one
  gremlan settings unknown-lock refuse|allow       Linux desktops that can't say whether the
                                                   screen is locked: refuse input (default)
  gremlan settings notifications on|off            desktop notifications when controlled (the
                                                   terminal lines stay)
  gremlan settings receive-timeout <minutes>|0     receive stops after this long with nobody
                                                   connected (default 30; 0 never stops)
  (record: press the keys and let go; Windows only. Keys look like leftctrl+leftshift.)

--edge and --hotkey change the setting for one run only. While gremlan control runs, type
`send` (this machine's clipboard to the other; `receive` takes it too). With several laptops,
start a command with a layout name or `all` (`laptop-b send`, `all send`); without one it goes to
the laptop the pointer is on or was last on.

While gremlan control or receive runs, the other machine's shared folder: `ls [path]`,
`download <path> [folder here]`, `upload [--replace] <file or folder> [there]`,
`mkdir <path>`, `delete <path>`, `cancel`. Quote paths with spaces. Like cp, [there] is a folder
to put it in, or its full new path (missing folders are made).

Ctrl+Alt+Shift+G always brings input back to the PC.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("pair") => pair(&args[1..]),
        Some("receive") => receive(&args[1..]),
        Some("control") => control(&args[1..]),
        Some("devices") => devices(),
        Some("find") => find(),
        Some("settings") => settings_command(&args[1..]),
        Some("--version" | "-V") => {
            println!("gremLAN {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gremlan: {error}");
            ExitCode::FAILURE
        }
    }
}

// ---------------- arguments

struct Options {
    positional: Vec<String>,
    listen: bool,
    port: u16,
    name: Option<String>,
    screen: Option<(u32, u32)>,
    side: String,
    edge: Option<Vec<u16>>,
    hotkey: Option<Vec<u16>>,
    /// receive: stop when the first session ends (D-62)
    once: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        positional: Vec::new(),
        listen: false,
        port: DEFAULT_PORT,
        name: None,
        screen: None,
        side: "right".into(),
        edge: None,
        hotkey: None,
        once: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match arg.as_str() {
            "--listen" => options.listen = true,
            "--once" => options.once = true,
            "--port" => {
                options.port = value("--port")?
                    .parse()
                    .map_err(|_| "--port must be a number from 1 to 65535")?
            }
            "--name" => options.name = Some(value("--name")?),
            "--screen" => {
                let text = value("--screen")?;
                options.screen =
                    Some(parse_size(&text).ok_or("--screen must look like 1920x1080")?);
            }
            "--side" => options.side = value("--side")?,
            "--edge" => {
                let keys = settings::parse_edge(&value("--edge")?);
                options.edge = Some(keys.map_err(|e| format!("--edge: {e}"))?);
            }
            "--hotkey" => {
                let keys = settings::parse_keys(&value("--hotkey")?);
                options.hotkey = Some(keys.map_err(|e| format!("--hotkey: {e}"))?);
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ => options.positional.push(arg.clone()),
        }
    }
    Ok(options)
}

fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.trim().split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {host}: {e}"))?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("no IPv4 address for {host}"))
}

// ---------------- pair

struct Terminal;

impl PairingQuestions for Terminal {
    fn codes_match(&self, code: &str, their_name: &str) -> bool {
        println!();
        println!("Pairing with \"{their_name}\".");
        println!("Code: {} {}", &code[..3], &code[3..]);
        ask_yes_no("Does the other screen show the same code?")
    }

    fn allow_input(&self, their_name: &str) -> bool {
        ask_yes_no(&format!(
            "Allow \"{their_name}\" to ask for control of this machine's mouse and keyboard? \
             (You will still be asked each time it connects.)"
        ))
    }

    fn allow_clipboard_in(&self, their_name: &str) -> bool {
        ask_yes_no(&format!(
            "Allow \"{their_name}\" to put text into this machine's clipboard?"
        ))
    }

    fn allow_clipboard_out(&self, their_name: &str) -> bool {
        ask_yes_no(&format!(
            "Allow \"{their_name}\" to receive this machine's clipboard? (Text a password \
             manager marks as secret is never sent.)"
        ))
    }

    fn folder_access(&self, their_name: &str) -> FolderAccess {
        let answer = ask(&format!(
            "What may \"{their_name}\" do with this machine's shared folder (if you share one)?\n  \
             none, read (browse and download) or modify (also upload, replace and delete) \
             [none] "
        ));
        match answer.as_deref() {
            Some("read" | "r") => FolderAccess::Read,
            Some("modify" | "m") => FolderAccess::Modify,
            _ => FolderAccess::None,
        }
    }
}

fn ask_yes_no(question: &str) -> bool {
    matches!(
        ask(&format!("{question} [y/N] ")).as_deref(),
        Some("y" | "yes")
    )
}

/// Print `prompt` and read one line; `None` if stdin is closed.
fn ask(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_lowercase()),
    }
}

fn pair(args: &[String]) -> Result<(), String> {
    let options = parse(args)?;
    let dir = config::config_dir()?;
    let key = config::load_or_create_key(&dir)?;
    let mut store = config::load_store(&dir)?;
    let name = options.name.unwrap_or_else(config::default_name);
    println!(
        "This device: \"{name}\", key {}",
        key.public().fingerprint()
    );

    let paired = if options.listen {
        let saved = settings::load(&dir)?;
        let listener = TcpListener::bind(("0.0.0.0", options.port))
            .map_err(|e| format!("cannot listen on port {}: {e}", options.port))?;
        println!(
            "Waiting up to {} s for a device to connect on port {}...",
            pairing::PAIRING_TIMEOUT.as_secs(),
            options.port
        );
        let _answering = answer_searches(
            saved.discoverable,
            Mode::Pairing,
            options.port,
            &name,
            &key.public(),
        );
        pairing::listen(listener, &key, &name, &mut store, &Terminal)?
    } else {
        let address = match options.positional.first() {
            Some(host) => resolve(host, options.port)?,
            None => choose_to_pair()?,
        };
        pairing::connect(address, &key, &name, &mut store, &Terminal)?
    };
    config::save_store(&dir, &store)?;
    println!(
        "Paired with \"{}\" ({}).",
        paired.name,
        paired.key.fingerprint()
    );
    Ok(())
}

// ---------------- finding

/// Answer `gremlan find` from other machines, until the returned value is dropped.
fn answer_searches(
    wanted: bool,
    mode: Mode,
    port: u16,
    name: &str,
    key: &PublicKey,
) -> Option<Announcer> {
    if !wanted {
        return None;
    }
    UdpSocket::bind(("0.0.0.0", discovery::DISCOVERY_PORT))
        .map_err(|e| e.to_string())
        .and_then(|socket| discovery::announce(socket, mode, port, name, key))
        .map_err(|e| eprintln!("other machines can't find this one ({e}); give them its address"))
        .ok()
}

fn find() -> Result<(), String> {
    let store = config::load_store(&config::config_dir()?)?;
    let found = discovery::find(discovery::FIND_WAIT)?;
    if found.is_empty() {
        println!(
            "Nothing found. The other machine must be running `pair --listen` or `receive`, on \
             this network, with its firewall letting UDP {} in.",
            discovery::DISCOVERY_PORT
        );
    }
    for one in found {
        let doing = match one.mode {
            Mode::Pairing => "waiting to pair",
            Mode::Receiving => "receiving",
        };
        let known = store
            .devices()
            .find(|(key, _)| one.claims(key))
            .map_or(String::new(), |(_, device)| {
                format!(", looks like paired \"{}\"", device.name)
            });
        println!("  \"{}\" at {}: {doing}{known}", one.name, one.address);
    }
    Ok(())
}

/// Look for machines waiting to pair, and let the user pick one.
fn choose_to_pair() -> Result<SocketAddr, String> {
    const NONE: &str = "no machine waiting to pair was found; start `gremlan pair --listen` \
                        there, or give its address";
    println!("Looking for machines waiting to pair...");
    let mut found = discovery::find(discovery::FIND_WAIT)?;
    found.retain(|one| one.mode == Mode::Pairing);
    if found.is_empty() {
        return Err(NONE.into());
    }
    for (number, one) in found.iter().enumerate() {
        println!("  {}. \"{}\" at {}", number + 1, one.name, one.address);
    }
    ask("Pair with which number? ")
        .and_then(|text| text.parse::<usize>().ok())
        .and_then(|number| found.get(number.checked_sub(1)?))
        .map(|one| one.address)
        .ok_or_else(|| "nothing chosen".into())
}

/// The address of `host`: a paired device's name is looked for on the network first.
fn locate(host: &str, port: u16, store: &TrustStore) -> Result<SocketAddr, String> {
    if let Some((key, _)) = store.devices().find(|(_, device)| device.name == host) {
        // Not being able to search is no reason to stop: the name may also be a host name.
        let found = discovery::find(discovery::FIND_WAIT).unwrap_or_else(|why| {
            eprintln!("{why}");
            Vec::new()
        });
        let receiving = |one: &&discovery::Found| one.mode == Mode::Receiving && one.claims(key);
        if let Some(one) = found.iter().find(receiving) {
            println!("Found \"{host}\" at {}.", one.address);
            return Ok(one.address);
        }
    }
    resolve(host, port)
}

// ---------------- devices

fn devices() -> Result<(), String> {
    let dir = config::config_dir()?;
    let key = config::load_or_create_key(&dir)?;
    let store = config::load_store(&dir)?;
    println!("This device: {}", key.public().fingerprint());
    println!("Files: {}", dir.display());
    if store.devices().next().is_none() {
        println!("No paired devices.");
    }
    for (key, device) in store.devices() {
        println!(
            "  \"{}\" may: {}  key {}",
            device.name,
            device.capabilities,
            key.fingerprint()
        );
    }
    Ok(())
}

// ---------------- settings

fn settings_command(args: &[String]) -> Result<(), String> {
    let dir = config::config_dir()?;
    let mut current = settings::load(&dir)?;
    match settings::change(&dir, &mut current, args, &mut record) {
        Ok(Some(note)) => println!("{note}"),
        Ok(None) => {}
        Err(error) if error == settings::UNKNOWN_CHANGE => {
            return Err(format!("{error}\n\n{USAGE}"))
        }
        Err(error) => return Err(error),
    }
    println!("Settings: {}", settings::settings_path(&dir).display());
    println!(
        "  edge   = {}  (crossing out of this screen)",
        settings::edge_text(&current.edge)
    );
    println!(
        "  hotkey = {}  (switches machines; used when this machine controls)",
        settings::key_names(&current.hotkey)
    );
    println!(
        "  killswitch = {}  (ends control and disconnects; used when this machine controls)",
        settings::key_names(&current.kill_switch)
    );
    println!(
        "  home   = {}  (back to this machine in one press; used when this machine controls)",
        settings::key_names(&current.home)
    );
    println!(
        "  clipboard = {}  (auto also shares it on every crossing)",
        if current.clipboard_auto {
            "auto"
        } else {
            "manual"
        }
    );
    println!(
        "  clipboard-shortcut = {}  (sends the clipboard of the machine the pointer is on)",
        settings::key_names(&current.clipboard_shortcut)
    );
    println!(
        "  clipboard-ignore = {}  (copies from these programs never leave)",
        current.clipboard_ignore.join(", ")
    );
    println!(
        "  share = {}  (the folder paired devices may use, as each was allowed)",
        settings::share_text(&current.share)
    );
    println!(
        "  extend-window = {}  (seconds to extend control that ran out; 0 never asks)",
        current.extend_window.as_secs()
    );
    println!(
        "  notifications = {}  (desktop notifications when controlled; the terminal says it anyway)",
        if current.notifications { "on" } else { "off" }
    );
    println!(
        "  receive-timeout = {}  (minutes receive waits with nobody connected; 0 never stops)",
        current.receive_timeout.as_secs() / 60
    );
    println!(
        "  theme = {}  (the window's colours; the terminal ignores it)",
        current.theme
    );
    println!(
        "  layout = {}  (where each laptop's screen sits, for controlling several)",
        settings::layout_text(&current.layout)
    );
    Ok(())
}

/// This machine's shared folder (D-44), if one is set and can be shared. Failing only turns
/// the shared folder off: everything else still works.
fn start_folder(dir: &std::path::Path, saved: &settings::Settings) -> gremlan_files::Host {
    use gremlan_files::{ChangeLog, Host, SharedFolder};

    let Some(path) = &saved.share else {
        return Host::none();
    };
    let log_path = dir.join("shared-folder.log");
    match SharedFolder::open(path, dir)
        .and_then(|folder| ChangeLog::open(&log_path).map(|log| Host::new(folder, log)))
    {
        Ok(host) => {
            println!(
                "Shared folder: {} (as each paired device was allowed; changes logged in {})",
                path.display(),
                log_path.display()
            );
            host
        }
        Err(error) => {
            eprintln!("Shared folder off: {error}");
            Host::none()
        }
    }
}

/// Start a folder command on `work`'s thread, or say why not; prints the failure.
fn start_folder_command(
    work: &gremlan::folder_commands::FolderWork,
    command: impl FnOnce(&gremlan::folder_commands::FolderWork) -> Result<(), gremlan_files::AskError>
        + Send
        + 'static,
) {
    let started = work.start(move |work| {
        if let Err(error) = command(work) {
            println!("Not done: {error}");
        }
    });
    if !started {
        println!("A folder command is still running; `cancel` stops it.");
    }
}

/// The terminal's `cancel`.
fn cancel_folder_command(work: &gremlan::folder_commands::FolderWork, also: impl FnOnce()) {
    if work.cancel() {
        also();
        println!("Cancelling; nothing half-done is kept.");
    } else {
        println!("Nothing to cancel.");
    }
}

/// Record a key combination by pressing it (Windows), and confirm it.
#[cfg(windows)]
fn record() -> Result<Vec<u16>, String> {
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(15);
    println!(
        "Press the keys together, then let go ({} s). They won't reach other apps meanwhile.",
        LIMIT.as_secs()
    );
    let keys = input_capture::record_keys(LIMIT)
        .map_err(|e| e.to_string())?
        .ok_or("no keys recorded in time; nothing changed")?;
    settings::check_keys(&keys)?;
    if !ask_yes_no(&format!("Recorded {}. Save?", settings::key_names(&keys))) {
        return Err("not saved".into());
    }
    Ok(keys)
}

#[cfg(not(windows))]
fn record() -> Result<Vec<u16>, String> {
    Err(
        "recording keys needs Windows in this version (Wayland can't see key presses \
         outside its own window); type them instead, e.g. `leftctrl+leftshift`"
            .into(),
    )
}

// ---------------- receive (Linux and Windows)

#[cfg(any(target_os = "linux", windows))]
fn receive(args: &[String]) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;

    use std::path::PathBuf;

    #[cfg(target_os = "linux")]
    use gremlan::desktop;
    use gremlan::hotkey::Hotkey;
    use gremlan::receiver::{self, GrantPrompt, Indicator, Injector, Receiver, Stop, Stopped};
    use gremlan_proto::Event;
    #[cfg(windows)]
    use input_injection::SendInputDevice as InputDevice;
    #[cfg(target_os = "linux")]
    use input_injection::UinputDevice as InputDevice;

    /// Linux writes to uinput, Windows calls SendInput; both take the same events.
    struct Injected(InputDevice);
    impl Injector for Injected {
        fn inject(&mut self, event: Event) -> Result<(), String> {
            self.0.inject(event).map_err(|e| e.to_string())
        }
        fn release_all(&mut self) -> Result<(), String> {
            self.0.release_all().map_err(|e| e.to_string())
        }
    }

    /// The terminal has one reader (`read_terminal`): a line answers the question being asked,
    /// if there is one, and is a command (`send`) otherwise.
    #[derive(Default)]
    struct Terminal {
        answer: Mutex<Option<mpsc::Sender<String>>>,
        closed: AtomicBool,
    }

    impl Terminal {
        fn ask(&self, question: &str) -> Option<String> {
            self.ask_while(question, &|| true)
        }

        /// Ask, and stop waiting (no answer) once `still_wanted` turns false.
        fn ask_while(&self, question: &str, still_wanted: &dyn Fn() -> bool) -> Option<String> {
            let (tx, rx) = mpsc::channel();
            *self.answer.lock().unwrap_or_else(|p| p.into_inner()) = Some(tx);
            if self.closed.load(Ordering::SeqCst) {
                return None;
            }
            print!("{question}");
            let _ = std::io::stdout().flush();
            let answer = loop {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(line) => break Some(line),
                    Err(mpsc::RecvTimeoutError::Timeout) if still_wanted() => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        println!("\n(no longer asked)");
                        break None;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                }
            };
            self.answer.lock().unwrap_or_else(|p| p.into_inner()).take();
            answer
        }
    }

    /// `send`, typed or by hotkey: to every connected device allowed to have it, with the
    /// result for each in the terminal.
    fn send_clipboard(receiver: &Receiver) {
        for line in receiver.send_clipboard_to_all() {
            println!("{line}");
        }
    }

    fn read_terminal(terminal: &Terminal, receiver: &Arc<Receiver>, downloads: PathBuf) {
        use gremlan::folder_commands::{self, FolderCommand};

        let work = folder_commands::FolderWork::default();
        for typed in std::io::stdin().lines().map_while(Result::ok) {
            let line = typed.trim().to_lowercase();
            // The kill switch (D-73) works even while a question is up: that question is
            // dropped (no answer is no) along with everything else.
            if line == "kill" {
                receiver.kill();
                println!("Kill switch: everyone disconnected.");
                continue;
            }
            let waiting = terminal
                .answer
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take();
            if let Some(answer) = waiting {
                // A folder command typed while the question is up runs, and the question keeps
                // waiting (D-53): it doesn't count as "no".
                if folder_commands::parse(typed.trim()).is_none() {
                    let _ = answer.send(line);
                    continue;
                }
                *terminal.answer.lock().unwrap_or_else(|p| p.into_inner()) = Some(answer);
            }
            // Folder commands keep their case: paths need it.
            match folder_commands::parse(typed.trim()) {
                Some(Err(error)) => println!("{error}"),
                Some(Ok(FolderCommand::Cancel)) => {
                    cancel_folder_command(&work, || receiver.cancel_folder())
                }
                Some(Ok(command)) => {
                    let (receiver, downloads) = (Arc::clone(receiver), downloads.clone());
                    start_folder_command(&work, move |work| {
                        receiver.ask_folder(|asker| {
                            // the offer is in use before this check: `cancel` reaches it either way
                            work.check()?;
                            folder_commands::run(asker, &command, &downloads, &mut |line| {
                                println!("{line}")
                            })
                        })
                    });
                }
                None => match line.as_str() {
                    "send" => send_clipboard(receiver),
                    "" => {}
                    other => println!(
                        "unknown command `{other}`: `send` sends this clipboard; `kill` \
                         disconnects everyone and stops receiving; {}",
                        folder_commands::HELP
                    ),
                },
            }
        }
        // No terminal (or it closed): every question from now on is answered no.
        terminal.closed.store(true, Ordering::SeqCst);
        terminal
            .answer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
    }

    /// One question at a time, even if two devices ask together.
    struct Prompt(Mutex<()>, Arc<Terminal>);
    impl GrantPrompt for Prompt {
        fn ask(&self, device_name: &str) -> Option<Duration> {
            let _one_at_a_time = self.0.lock().unwrap_or_else(|p| p.into_inner());
            println!();
            let answer = self.1.ask(&format!(
                "\"{device_name}\" asks to control this machine's mouse and keyboard.\n\
                 Allow? [y = 1 hour / a number of minutes (max 480) / N] "
            ))?;
            let minutes: u64 = match answer.as_str() {
                "y" | "yes" => 60,
                number => number.parse().ok().filter(|m| (1..=480).contains(m))?,
            };
            Some(Duration::from_secs(minutes * 60))
        }

        /// D-58: the PC's input is refused now, but it may have left text on this line before.
        /// A code made only now is the answer, so that text can't extend control (the maintainer's
        /// choice, over a dependency to clear the line).
        fn ask_extend(
            &self,
            device_name: &str,
            still_wanted: &dyn Fn() -> bool,
        ) -> Option<Duration> {
            let _one_at_a_time = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if !still_wanted() {
                return None;
            }
            println!();
            println!("Control by \"{device_name}\" ran out; input is yours again.");
            ask_code(&self.1, "To extend it", still_wanted)
        }

        /// D-61: another device controls this machine and could type here; its input is
        /// paused, and only a code made now allows.
        fn ask_guarded(
            &self,
            device_name: &str,
            still_wanted: &dyn Fn() -> bool,
        ) -> Option<Duration> {
            let _one_at_a_time = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if !still_wanted() {
                return None;
            }
            println!();
            println!(
                "\"{device_name}\" asks to control this machine's mouse and keyboard, while \
                 another device controls it (that one's input is paused until you answer)."
            );
            ask_code(&self.1, "To allow it", still_wanted)
        }
    }

    /// A question answered with a fresh code, `CODE_TRIES` tries (D-58, D-61).
    fn ask_code(
        terminal: &Terminal,
        to_do: &str,
        still_wanted: &dyn Fn() -> bool,
    ) -> Option<Duration> {
        let code = receiver::fresh_code();
        receiver::ask_with_code(code, |note| {
            terminal.ask_while(
                &format!(
                    "{note}{to_do}, type {code} (1 hour) or {code} and minutes, e.g. \
                     `{code} 30` (max {}). Enter alone: no. ",
                    receiver::MAX_ANSWER_MINUTES
                ),
                still_wanted,
            )
        })
    }

    /// The last notification's id, so the next replaces it; `None`: notifications are off.
    #[cfg(target_os = "linux")]
    struct Shown(Option<u32>);
    /// `None`: notifications are off.
    #[cfg(windows)]
    struct Shown(Option<gremlan::notify::Notifier>);
    impl Indicator for Shown {
        fn show(&mut self, controller: Option<&str>) {
            let (summary, body) = match controller {
                Some(name) => (
                    format!("Controlled by {name}"),
                    "Your mouse and keyboard are shared. Stop gremlan to end it.".to_owned(),
                ),
                None => (
                    "Control ended".to_owned(),
                    "Input is yours again.".to_owned(),
                ),
            };
            self.tell(&summary, &body);
        }

        fn warn(&mut self, controller: &str, left: Duration) {
            let seconds = (left.as_millis() + 500) / 1000;
            let left = if seconds >= 60 {
                "1 minute".to_owned()
            } else {
                format!("{seconds} seconds")
            };
            self.tell(
                &format!("Control by {controller} ends in {left}"),
                "You'll be asked in gremlan's terminal then whether to extend it.",
            );
        }
    }

    impl Shown {
        fn tell(&mut self, summary: &str, body: &str) {
            println!("{summary}");
            let Some(last) = &mut self.0 else {
                return;
            };
            #[cfg(target_os = "linux")]
            let shown = desktop::notify(summary, body, *last).map(|id| *last = id);
            #[cfg(windows)]
            let shown = last.notify(summary, body);
            if let Err(error) = shown {
                eprintln!("(notification failed: {error})");
            }
        }
    }

    let options = parse(args)?;
    let dir = config::config_dir()?;
    let key = config::load_or_create_key(&dir)?;
    let store = config::load_store(&dir)?;
    if store.devices().next().is_none() {
        return Err("no paired devices: run `gremlan pair --listen` first".into());
    }
    let saved = settings::load(&dir)?;
    let edge = options.edge.unwrap_or_else(|| saved.edge.clone());
    let clipboard = start_clipboard(&dir, &store);
    let screen = match options.screen {
        Some(size) => size,
        None => detect_screen().ok_or("cannot find the screen size; give --screen WxH")?,
    };
    #[cfg(target_os = "linux")]
    let device = InputDevice::create().map_err(|e| {
        format!("{e}\n(gremLAN needs access to /dev/uinput; see the udev rule in the README)")
    })?;
    #[cfg(windows)]
    let device = InputDevice::create().map_err(|e| e.to_string())?;
    let listener = TcpListener::bind(("0.0.0.0", options.port))
        .map_err(|e| format!("cannot listen on port {}: {e}", options.port))?;

    let terminal = Arc::new(Terminal::default());
    let public = key.public();
    let name = config::default_name();
    let mut receiver = Receiver::new(
        key,
        store,
        screen,
        Box::new(Injected(device)),
        Box::new(Prompt(Mutex::new(()), Arc::clone(&terminal))),
        #[cfg(target_os = "linux")]
        Box::new(Lock::start(&saved)),
        #[cfg(windows)]
        Box::new(Lock),
        #[cfg(target_os = "linux")]
        Box::new(Shown(saved.notifications.then_some(0))),
        #[cfg(windows)]
        Box::new(Shown(
            saved.notifications.then(gremlan::notify::Notifier::start),
        )),
    )
    .with_edge_keys(edge.clone())
    .with_extend_window(saved.extend_window)
    .with_folder(start_folder(&dir, &saved));
    let shares_clipboard = clipboard.is_some();
    if let Some(clipboard) = clipboard {
        receiver = receiver.with_clipboard(
            Box::new(clipboard),
            saved.clipboard_auto,
            saved.clipboard_ignore.clone(),
        );
    }
    let receiver = Arc::new(receiver);
    let downloads = config::downloads_dir()?;
    let send_hotkey = shares_clipboard.then(|| {
        let receiver = Arc::clone(&receiver);
        Hotkey {
            id: "send-clipboard",
            description: "gremLAN: send this clipboard to the machine in control",
            trigger: settings::portal_trigger(&saved.clipboard_shortcut),
            ready: Box::new(|bound| match bound {
                Ok(keys) => println!("Clipboard hotkey: {keys} sends this clipboard."),
                Err(why) => println!("No clipboard hotkey ({why}); type `send` instead."),
            }),
            pressed: gremlan::hotkey::in_background(move || send_clipboard(&receiver)),
        }
    });
    std::thread::spawn({
        let receiver = Arc::clone(&receiver);
        move || read_terminal(&terminal, &receiver, downloads)
    });
    // The kill switch's hotkey (D-73) and the clipboard's (D-98): the desktop may ask once to
    // allow them.
    let kill_switch = Hotkey {
        id: "kill-switch",
        description: "gremLAN kill switch: disconnect everyone and stop receiving",
        trigger: settings::portal_trigger(&saved.kill_switch),
        ready: Box::new(|bound| match bound {
            Ok(keys) => println!("Kill switch hotkey: {keys}."),
            Err(why) => println!("No kill switch hotkey ({why}); type `kill` instead."),
        }),
        pressed: {
            let receiver = Arc::clone(&receiver);
            Box::new(move || {
                receiver.kill();
                println!("Kill switch pressed: everyone disconnected.");
            })
        },
    };
    gremlan::shortcut::watch(std::iter::once(kill_switch).chain(send_hotkey).collect());
    let stop = Stop {
        idle: saved.receive_timeout,
        once: options.once,
    };
    let minutes = stop.idle.as_secs() / 60;
    let stops = match (stop.once, minutes) {
        (true, _) => "when this session ends".to_owned(),
        (false, 0) => "never on its own (receive-timeout 0)".to_owned(),
        (false, 1) => "after 1 minute with nobody connected".to_owned(),
        (false, _) => format!("after {minutes} minutes with nobody connected"),
    };
    println!(
        "Receiving on port {} (screen {}x{}, crossing back: {}). Stops {stops}. Kill switch: \
         type `kill`, or the hotkey once the desktop allows it.",
        options.port,
        screen.0,
        screen.1,
        edge_rule(&edge)
    );
    let _answering = answer_searches(
        saved.discoverable,
        Mode::Receiving,
        options.port,
        &name,
        &public,
    );
    let ticking = Arc::clone(&receiver);
    std::thread::spawn(move || ticking.run_ticks());
    match receiver
        .serve_until(listener, stop)
        .map_err(|e| e.to_string())?
    {
        Stopped::Idle => println!(
            "Nobody connected for {minutes} minute{}; receive stopped (`gremlan settings \
             receive-timeout` changes this).",
            if minutes == 1 { "" } else { "s" }
        ),
        Stopped::Once => println!("The session ended; receive stopped (--once)."),
        Stopped::Killed => println!(
            "Kill switch: every connection closed and every key released; receive stopped."
        ),
    }
    Ok(())
}

/// The clipboard portal, if a paired device may use this clipboard (D-36), for `receive` and
/// `control` alike. Set up on its own thread, so `receive` listens at once while GNOME's dialog waits for an answer (review
/// 2026-12-16, Puku H-2); until then the clipboard counts as unavailable. Failing only turns
/// the clipboard off: input still works.
#[cfg(target_os = "linux")]
fn start_clipboard(
    dir: &std::path::Path,
    store: &gremlan_trust::TrustStore,
) -> Option<gremlan_clipboard::LateClipboard> {
    use gremlan_clipboard::{LateClipboard, PortalClipboard};
    use gremlan_trust::{files, FileError};

    if !clipboard_wanted(store) {
        return None;
    }
    let path = dir.join("clipboard-token");
    let token = match files::load_private_text(&path, 4096) {
        Ok(token) => Some(token),
        Err(FileError::NotFound) => None,
        // Others could read it, or it's damaged: don't use it, and say so (Puku M-4).
        Err(error) => {
            eprintln!("(clipboard permission not used: {error})");
            None
        }
    };
    let late = LateClipboard::default();
    let arriving = late.clone();
    std::thread::spawn(move || {
        if token.is_none() {
            println!("Clipboard: allow gremLAN in the dialog on this screen.");
        }
        match PortalClipboard::start(token.as_deref().map(str::trim)) {
            Ok(started) => {
                match started.restore_token {
                    Some(token) => {
                        if let Err(error) = files::save_private_text(&path, &token) {
                            eprintln!("(could not save the clipboard permission: {error})");
                        }
                    }
                    // GNOME 50 never keeps a clipboard-only permission (D-39), so there this is
                    // expected.
                    None => {
                        println!("Clipboard: the desktop will ask again next time.")
                    }
                }
                arriving.arrive(Box::new(started.clipboard));
                println!("Clipboard: shared with the devices allowed it.");
            }
            Err(error) => eprintln!("Clipboard off: {error}"),
        }
    });
    Some(late)
}

/// The first connected display's preferred mode, from the kernel (`/sys/class/drm`). This is the
/// panel's pixel size; with display scaling the desktop's own size differs (known limit).
#[cfg(target_os = "linux")]
fn detect_screen() -> Option<(u32, u32)> {
    let mut entries: Vec<_> = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    entries.into_iter().find_map(|entry| {
        let status = std::fs::read_to_string(entry.path().join("status")).ok()?;
        if status.trim() != "connected" {
            return None;
        }
        let modes = std::fs::read_to_string(entry.path().join("modes")).ok()?;
        parse_size(modes.lines().next()?)
    })
}

/// The Windows clipboard, if a paired device may use it (D-36). It needs no permission, so it is
/// there at once.
#[cfg(windows)]
fn start_clipboard(
    _dir: &std::path::Path,
    store: &gremlan_trust::TrustStore,
) -> Option<gremlan_clipboard::LateClipboard> {
    if !clipboard_wanted(store) {
        return None;
    }
    let clipboard = gremlan_clipboard::LateClipboard::default();
    clipboard.arrive(Box::new(gremlan_clipboard::WindowsClipboard));
    Some(clipboard)
}

/// Whether any paired device may put text in this clipboard or get it.
#[cfg(any(target_os = "linux", windows))]
fn clipboard_wanted(store: &gremlan_trust::TrustStore) -> bool {
    use gremlan_trust::Capability;

    store.devices().any(|(_, device)| {
        device.capabilities.allows(Capability::ClipboardIn)
            || device.capabilities.allows(Capability::ClipboardOut)
    })
}

/// This PC's main screen in physical pixels.
#[cfg(windows)]
fn detect_screen() -> Option<(u32, u32)> {
    let desktop = input_capture::desktop();
    Some((
        u32::try_from(desktop.right - desktop.left).ok()?,
        u32::try_from(desktop.bottom - desktop.top).ok()?,
    ))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn receive(_args: &[String]) -> Result<(), String> {
    Err("receiving input needs Linux or Windows in this version".into())
}

// ---------------- control (Windows; Linux with one laptop)

/// One laptop `control` is connected to.
#[cfg(any(windows, target_os = "linux"))]
struct Link {
    screen: input_capture::layout::ScreenId,
    /// its layout name, or with one laptop, the name it gave
    name: String,
    laptop: gremlan_trust::PublicKey,
    address: SocketAddr,
    writer: gremlan_trust::ChannelWriter<std::net::TcpStream>,
    /// what last crossed between this laptop and the PC (D-47)
    last_shared: gremlan_clipboard::LastShared,
    pause: gremlan::controller::CrossingPause,
    paused: bool,
    last_sent: std::time::Instant,
    /// its connection ended or failed: nothing more is sent to it
    gone: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// its clipboard was asked for by the shortcut in auto mode: pass it on to the others (D-82)
    relay: bool,
}

/// What this machine brings to `run_control`.
#[cfg(any(windows, target_os = "linux"))]
struct Ours {
    key: gremlan_trust::DeviceKey,
    store: gremlan_trust::TrustStore,
    clipboard: gremlan_clipboard::LateClipboard,
}

/// What a laptop's reader thread tells the loop.
#[cfg(any(windows, target_os = "linux"))]
enum Heard {
    Ended,
    Locked,
    Extending,
    Extended,
    Asking,
    Clipboard,
}

/// This machine's session lock, for `receive` and `control` alike.
#[cfg(target_os = "linux")]
struct Lock(gremlan::desktop::LockWatcher);
#[cfg(target_os = "linux")]
impl gremlan::receiver::LockState for Lock {
    fn is_locked(&self) -> bool {
        self.0.is_locked()
    }
}

/// Windows: the session lock, which fails closed (D-64).
#[cfg(windows)]
struct Lock;
#[cfg(windows)]
impl gremlan::receiver::LockState for Lock {
    fn is_locked(&self) -> bool {
        input_capture::is_locked()
    }
}

#[cfg(target_os = "linux")]
impl Lock {
    fn start(saved: &settings::Settings) -> Self {
        Self(gremlan::desktop::LockWatcher::start(
            saved.unknown_lock_allowed,
        ))
    }
}
#[cfg(windows)]
impl Lock {
    fn start(_saved: &settings::Settings) -> Self {
        Self
    }
}

/// What a connection may change on the controlling machine, and the lock that forbids it.
#[cfg(any(windows, target_os = "linux"))]
#[derive(Clone)]
struct Here {
    clipboard: gremlan_clipboard::LateClipboard,
    lock: std::sync::Arc<dyn gremlan::receiver::LockState>,
}

/// Start reading what this laptop sends, and wrap its connection.
#[cfg(any(windows, target_os = "linux"))]
fn connect_link(
    screen: input_capture::layout::ScreenId,
    name: String,
    address: SocketAddr,
    granted: gremlan::controller::Granted,
    store: &gremlan_trust::TrustStore,
    here: &Here,
    heard: &std::sync::mpsc::Sender<(input_capture::layout::ScreenId, Heard)>,
) -> Link {
    use gremlan::controller::{FromLaptop, LaptopMessages};
    use gremlan_clipboard::describe;

    let last_shared = gremlan_clipboard::LastShared::default();
    let mut reader = granted.reader;
    std::thread::spawn({
        let (store, name, heard) = (store.clone(), name.clone(), heard.clone());
        let (laptop, last_shared) = (granted.laptop, last_shared.clone());
        let Here {
            mut clipboard,
            lock,
        } = here.clone();
        move || {
            let mut messages = LaptopMessages::new(laptop, lock).with_last_shared(last_shared);
            let tell = |what| heard.send((screen, what)).is_ok();
            while let Ok(bytes) = reader.receive() {
                let told = match messages.on_message(&bytes, &store, Some(&mut clipboard)) {
                    Ok(FromLaptop::Ended) => break,
                    Ok(FromLaptop::Locked) => tell(Heard::Locked),
                    Ok(FromLaptop::Extending) => tell(Heard::Extending),
                    Ok(FromLaptop::Asking) => tell(Heard::Asking),
                    Ok(FromLaptop::Granted(seconds)) => {
                        println!(
                            "{name} extended control by {} min; cross to it again.",
                            (seconds / 60).max(1)
                        );
                        tell(Heard::Extended)
                    }
                    Ok(FromLaptop::Clipboard(n)) => {
                        println!("Clipboard from {name}: {n} bytes");
                        tell(Heard::Clipboard)
                    }
                    Ok(FromLaptop::Refused(reason)) => {
                        println!("Clipboard from {name} not used: {}", describe(reason));
                        true
                    }
                    Ok(FromLaptop::NoClipboard(reason)) => {
                        println!("No clipboard from {name}: {}", describe(reason));
                        true
                    }
                    Ok(FromLaptop::Nothing) => true,
                    Err(error) => {
                        eprintln!("{name} broke the protocol ({error}); disconnecting");
                        break;
                    }
                };
                if !told {
                    break;
                }
            }
            let _ = heard.send((screen, Heard::Ended));
        }
    });
    Link {
        screen,
        name,
        laptop: granted.laptop,
        address,
        writer: granted.writer,
        last_shared,
        pause: gremlan::controller::CrossingPause::default(),
        paused: false,
        last_sent: std::time::Instant::now(),
        gone: Default::default(),
        relay: false,
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn control(args: &[String]) -> Result<(), String> {
    use gremlan::controller;
    use gremlan_proto::Edge;
    use input_capture::crossing::{HoldKeys, Rect};
    use input_capture::hotkey::Hotkey;
    use input_capture::walk::ONLY;
    use input_capture::{Capture, Shortcuts};

    let mut options = parse(args)?;
    let dir = config::config_dir()?;
    let key = config::load_or_create_key(&dir)?;
    let store = config::load_store(&dir)?;
    let mut saved = settings::load(&dir)?;
    if let Some(keys) = options.hotkey.take() {
        saved.hotkey = keys;
    }
    saved.check_shortcuts()?;
    let exit_keys = options.edge.take().unwrap_or_else(|| saved.edge.clone());
    let keys = Shortcuts {
        hotkey: Hotkey::new(&saved.hotkey).ok_or("invalid hotkey")?,
        home: Hotkey::new(&saved.home).ok_or("invalid home key")?,
        kill: Hotkey::new(&saved.kill_switch).ok_or("invalid kill switch")?,
        clipboard: Hotkey::new(&saved.clipboard_shortcut).ok_or("invalid clipboard shortcut")?,
    };
    let (heard_tx, heard) = std::sync::mpsc::channel();
    // With nobody allowed the clipboard, an empty slot: every use is refused before reading it.
    let clipboard = start_clipboard(&dir, &store).unwrap_or_default();
    let here = Here {
        clipboard: clipboard.clone(),
        lock: std::sync::Arc::new(Lock::start(&saved)),
    };

    let (capture, links) = match options.positional.first() {
        // One laptop, as in v1: its edge maps in proportion (`Crossing`).
        Some(host) => {
            let edge = match options.side.as_str() {
                "right" => Edge::Right,
                "left" => Edge::Left,
                "top" => Edge::Top,
                "bottom" => Edge::Bottom,
                other => {
                    return Err(format!(
                        "--side must be right, left, top or bottom, not {other}"
                    ))
                }
            };
            let address = locate(host, options.port, &store)?;
            println!("Asking {address} for control; answer on the laptop...");
            #[cfg_attr(windows, allow(unused_mut))]
            let mut granted = controller::request_control(address, &key, &store)?;
            let (width, height) = granted.screen;
            println!(
                "\"{}\" granted control for {} min. Ctrl+C here (on the PC) stops.\n  \
                 to the laptop: the {} edge, {}\n  \
                 back: the laptop's edge, {} (its own setting)\n  \
                 either way: {}\n  \
                 back here at once: {}\n  \
                 kill switch (end and disconnect): {}\n  \
                 clipboard: {} (sends the clipboard of the machine the pointer is on), \
                 or type `send` here{}",
                granted.laptop_name,
                granted.seconds / 60,
                options.side,
                edge_rule(&exit_keys),
                edge_rule(&granted.edge_keys),
                settings::key_names(&saved.hotkey),
                settings::key_names(&saved.home),
                settings::key_names(&saved.kill_switch),
                settings::key_names(&saved.clipboard_shortcut),
                if saved.clipboard_auto {
                    "; also on every crossing"
                } else {
                    ""
                }
            );
            let remote = Rect {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            let hold = HoldKeys {
                exit: exit_keys,
                back: granted.edge_keys.clone(),
            };
            #[cfg(windows)]
            let capture: Box<dyn Capture> = Box::new(
                input_capture::WindowsCapture::start(remote, edge, hold, keys)
                    .map_err(|e| e.to_string())?,
            );
            #[cfg(target_os = "linux")]
            let capture: Box<dyn Capture> = Box::new(controller::keep_alive_while(
                &mut granted.writer,
                controller::KEEP_ALIVE,
                || start_portal_capture(remote, edge, hold, keys, &saved),
            )?);
            let name = granted.laptop_name.clone();
            let link = connect_link(ONLY, name, address, granted, &store, &here, &heard_tx);
            (capture, vec![link])
        }
        // Several laptops, from the saved layout (D-78, D-80).
        #[cfg(windows)]
        None => {
            let (capture, links) =
                control_layout(&saved, exit_keys, keys, &key, &store, &here, &heard_tx)?;
            (Box::new(capture) as Box<dyn Capture>, links)
        }
        #[cfg(target_os = "linux")]
        None => {
            return Err(
                "several laptops need Windows in this version: give one address, \
                        `gremlan control <address>`"
                    .into(),
            )
        }
    };
    drop(heard_tx);
    let ours = Ours {
        key,
        store,
        clipboard,
    };
    run_control(capture, links, heard, ours, saved, &dir)
}

/// Connect to every laptop in the saved layout, place those that answered, and start capture.
#[cfg(windows)]
fn control_layout(
    saved: &settings::Settings,
    exit_keys: Vec<u16>,
    keys: input_capture::Shortcuts,
    key: &gremlan_trust::DeviceKey,
    store: &gremlan_trust::TrustStore,
    here: &Here,
    heard: &std::sync::mpsc::Sender<(input_capture::layout::ScreenId, Heard)>,
) -> Result<(input_capture::WindowsCapture, Vec<Link>), String> {
    use gremlan::multi;

    if saved.layout.is_empty() {
        return Err(
            "give the laptop's address, or save a layout of several with \
                    `gremlan settings layout` (`gremlan` alone lists the commands)"
                .into(),
        );
    }
    // One at a time: each laptop's user answers in turn.
    let mut answered = Vec::new();
    for placement in &saved.layout {
        let got = multi::split_address(&placement.address, DEFAULT_PORT)
            .and_then(|(host, port)| resolve(host, port))
            .and_then(|address| {
                println!(
                    "Asking {} ({address}) for control; answer there...",
                    placement.name
                );
                gremlan::controller::request_control(address, key, store).map(|g| (address, g))
            });
        match got {
            Ok(got) => answered.push(Some(got)),
            Err(error) => {
                println!("{}: {error}; going on without it.", placement.name);
                answered.push(None);
            }
        }
    }
    let sizes: Vec<_> = answered
        .iter()
        .map(|got| got.as_ref().map(|(_, granted)| granted.screen))
        .collect();
    let (layout, placed) = multi::place(input_capture::desktop(), &saved.layout, &sizes)?;
    let reachable = layout.reachable();
    let mut leave_keys = vec![Vec::new(); layout.screens().len()];
    leave_keys[input_capture::layout::PC] = exit_keys.clone();
    let mut links = Vec::new();
    for ((placement, result), got) in saved.layout.iter().zip(placed).zip(answered) {
        let Some((address, granted)) = got else {
            continue; // said above
        };
        match result {
            Ok(screen) => {
                println!(
                    "{}: \"{}\" granted control for {} min; back out of it: {}{}",
                    placement.name,
                    granted.laptop_name,
                    granted.seconds / 60,
                    edge_rule(&granted.edge_keys),
                    if reachable[screen] {
                        ""
                    } else {
                        " (no edge leads to it: reach it with the hotkey)"
                    }
                );
                leave_keys[screen] = granted.edge_keys.clone();
                let name = placement.name.clone();
                links.push(connect_link(
                    screen, name, address, granted, store, here, heard,
                ));
            }
            // Dropping `granted` closes its connection, which ends its session there.
            Err(why) => println!("{}: left out, {why}; disconnected.", placement.name),
        }
    }
    if links.is_empty() {
        return Err("no laptop in the layout could be controlled".into());
    }
    println!(
        "Controlling {} laptops. Ctrl+C here (on the PC) stops.\n  \
         out of this PC: {}\n  \
         next laptop: {}; back here at once: {}\n  \
         kill switch (every laptop disconnects): {}\n  \
         clipboard: {} sends this PC's to every laptop; on a laptop, sends that laptop's here{}\n  \
         commands: start with a name or `all` (`laptop-b ls`, `all send`); without one, they \
         go to the laptop the pointer is on or was last on",
        links.len(),
        edge_rule(&exit_keys),
        settings::key_names(&saved.hotkey),
        settings::key_names(&saved.home),
        settings::key_names(&saved.kill_switch),
        settings::key_names(&saved.clipboard_shortcut),
        if saved.clipboard_auto {
            " and passes it on to the others; also on every crossing"
        } else {
            ""
        }
    );
    let capture = input_capture::WindowsCapture::start_layout(layout, leave_keys, keys)
        .map_err(|e| e.to_string())?;
    Ok((capture, links))
}

/// The PC's clipboard as messages for one laptop, or nothing (and why, printed). `auto`: a
/// crossing in auto mode, which sends only a new copy (D-47) and says nothing about an empty
/// clipboard.
#[cfg(any(windows, target_os = "linux"))]
fn clipboard_out(
    link: &Link,
    store: &gremlan_trust::TrustStore,
    clipboard: &gremlan_clipboard::LateClipboard,
    saved: &settings::Settings,
    several: bool,
    auto: bool,
) -> Vec<gremlan_proto::Message> {
    match gremlan::controller::clipboard_to_send(
        &link.laptop,
        store,
        &mut clipboard.clone(),
        &saved.clipboard_ignore,
        &link.last_shared,
        auto,
    ) {
        Ok(pieces) => pieces
            .into_iter()
            .map(gremlan_proto::Message::Control)
            .collect(),
        Err(reason) => {
            let quiet = auto && reason == gremlan_proto::NoClipboard::Empty;
            if !quiet {
                let to = if several {
                    format!(" to {}", link.name)
                } else {
                    String::new()
                };
                println!(
                    "Clipboard not sent{to}: {}",
                    gremlan_clipboard::describe(reason)
                );
            }
            Vec::new()
        }
    }
}

/// The loop of `control`, with one laptop or several: input, shortcuts, typed commands and what
/// each laptop says, until every laptop is gone, the kill switch, or capture stops.
#[cfg(any(windows, target_os = "linux"))]
fn run_control(
    capture: Box<dyn input_capture::Capture>,
    mut links: Vec<Link>,
    heard: std::sync::mpsc::Receiver<(input_capture::layout::ScreenId, Heard)>,
    ours: Ours,
    saved: settings::Settings,
    dir: &std::path::Path,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::RecvTimeoutError;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gremlan::controller::{self, KEEP_ALIVE};
    use gremlan::folder_commands::{self, FolderCommand};
    use gremlan::multi::{self, Target};
    use gremlan_proto::{Control, Event, Message};
    use input_capture::layout::{ScreenId, PC};
    use input_capture::walk::ONLY;
    use input_capture::Action;

    let Ours {
        key,
        store,
        clipboard,
    } = ours;
    let key = Arc::new(key);
    let folder = Arc::new(start_folder(dir, &saved));
    let downloads = config::downloads_dir()?;
    let several = links.len() > 1;

    // Offer this PC's folder to each laptop (D-45): a laptop can't connect here, so the PC keeps
    // one connection open for it, and opens a new one whenever that ends.
    for link in &links {
        let (gone, key, store, folder) = (
            Arc::clone(&link.gone),
            Arc::clone(&key),
            store.clone(),
            Arc::clone(&folder),
        );
        let address = link.address;
        std::thread::spawn(move || {
            while !gone.load(Ordering::SeqCst) {
                let _ = controller::serve_folder(address, &key, &store, &folder);
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    // Commands typed in this terminal: `send` and the folder commands.
    let (typed_tx, typed) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if typed_tx.send(line.trim().to_owned()).is_err() {
                break;
            }
        }
    });
    let folder_work = folder_commands::FolderWork::default();

    let index = |links: &[Link], screen: ScreenId| links.iter().position(|l| l.screen == screen);
    let is_gone = |link: &Link| link.gone.load(Ordering::SeqCst);
    // Where input went last, as the events say (the hook knows for sure; this is for commands).
    let mut on = PC;
    let mut last_on: Option<ScreenId> = if several { None } else { Some(ONLY) };
    let reason = loop {
        if links.iter().all(is_gone) {
            break if several {
                "every laptop left"
            } else {
                "the laptop ended control (grant over, refused or disconnected)"
            };
        }
        let mut out: Vec<Vec<Message>> = vec![Vec::new(); links.len()];
        for (screen, what) in heard.try_iter() {
            let Some(i) = index(&links, screen) else {
                continue;
            };
            let link = &mut links[i];
            let name = link.name.clone();
            match what {
                Heard::Ended => {
                    if !link.gone.swap(true, Ordering::SeqCst) {
                        capture.disconnected(screen);
                        if several {
                            println!("{name} left; the others stay connected.");
                        }
                    }
                }
                Heard::Locked => {
                    link.pause.locked(Instant::now());
                    capture.release_from(screen);
                    println!("{name} is locked; input is back here. Unlock it to cross again.");
                }
                Heard::Extending => {
                    // No crossing until the user there says yes: it would only bounce back (D-58).
                    link.pause.extending();
                    capture.release_from(screen);
                    println!(
                        "{name}'s time ran out; input is back here. Waiting for someone at \
                         {name} to extend it..."
                    );
                }
                Heard::Extended => link.pause.extended(),
                Heard::Asking => {
                    link.pause.locked(Instant::now()); // the same short pause: no end signal comes
                    capture.release_from(screen);
                    println!(
                        "Another device asked {name} for control; input is back here while \
                         someone there answers."
                    );
                }
                Heard::Clipboard => {
                    // D-82: asked for by the shortcut in auto mode: on to every other laptop.
                    if std::mem::take(&mut link.relay) {
                        for (j, other) in links.iter().enumerate() {
                            if j != i && !is_gone(other) {
                                out[j].extend(clipboard_out(
                                    other, &store, &clipboard, &saved, several, false,
                                ));
                            }
                        }
                    }
                }
            }
        }
        for link in &mut links {
            if link.pause.paused(Instant::now()) != link.paused {
                link.paused = !link.paused;
                capture.pause_screen(link.screen, link.paused);
            }
        }
        if capture.kill_switch_pressed() {
            // The hook queued ReleaseAll and Leave (if input was on a laptop): send them, then
            // close every connection. Closing ends each laptop's session, which drops its grant.
            for (screen, event) in capture.events().try_iter() {
                if let Some(i) = index(&links, screen) {
                    let _ = send_message(&mut links[i].writer, Message::Input(event));
                }
            }
            break if several {
                "kill switch pressed; every laptop is disconnected and must allow again"
            } else {
                "kill switch pressed; the connection is closed and the laptop must allow again"
            };
        }
        for action in capture.actions().try_iter() {
            match action {
                // D-82: from this PC, to every laptop.
                Action::ShareClipboard { screen: PC } => {
                    for (i, link) in links.iter().enumerate() {
                        if !is_gone(link) {
                            out[i].extend(clipboard_out(
                                link, &store, &clipboard, &saved, several, false,
                            ));
                        }
                    }
                }
                Action::ShareClipboard { screen } => {
                    if let Some(i) = index(&links, screen) {
                        out[i].push(Message::Control(Control::ClipboardRequest));
                        links[i].relay = several && saved.clipboard_auto;
                    }
                }
            }
        }
        for line in typed.try_iter() {
            if line.is_empty() {
                continue;
            }
            if line.eq_ignore_ascii_case("cancel") {
                cancel_folder_command(&folder_work, || {});
                continue;
            }
            let live: Vec<(ScreenId, &str)> = links
                .iter()
                .filter(|l| !is_gone(l))
                .map(|l| (l.screen, l.name.as_str()))
                .collect();
            let (target, command) = match multi::target(&line, &live, last_on) {
                Ok(found) => found,
                Err(error) => {
                    println!("{error}");
                    continue;
                }
            };
            let targets: Vec<usize> = (0..links.len())
                .filter(|&i| !is_gone(&links[i]))
                .filter(|&i| target == Target::All || target == Target::One(links[i].screen))
                .collect();
            if targets.is_empty() {
                println!("That laptop isn't connected any more.");
                continue;
            }
            match folder_commands::parse(command) {
                Some(Err(error)) => println!("{error}"),
                Some(Ok(FolderCommand::Cancel)) => cancel_folder_command(&folder_work, || {}),
                Some(Ok(command)) => {
                    let jobs: Vec<(String, SocketAddr)> = targets
                        .iter()
                        .map(|&i| (links[i].name.clone(), links[i].address))
                        .collect();
                    let (key, store, downloads) =
                        (Arc::clone(&key), store.clone(), downloads.clone());
                    start_folder_command(&folder_work, move |work| {
                        for (name, address) in jobs {
                            if several {
                                println!("{name}:");
                            }
                            let done = controller::ask_folder_cancellable(address, &key, &store)
                                .map_err(gremlan_files::AskError::Broken)
                                .and_then(|(mut asker, socket)| {
                                    work.attach(socket)?;
                                    folder_commands::run(
                                        &mut asker,
                                        &command,
                                        &downloads,
                                        &mut |line| println!("{line}"),
                                    )
                                });
                            match done {
                                Ok(()) => {}
                                // Cancelled: stop here, for every laptop.
                                Err(error) if work.check().is_err() => return Err(error),
                                Err(error) => println!("{name}: not done: {error}"),
                            }
                        }
                        Ok(())
                    });
                }
                None => match command.to_ascii_lowercase().as_str() {
                    "send" => {
                        for &i in &targets {
                            out[i].extend(clipboard_out(
                                &links[i], &store, &clipboard, &saved, several, false,
                            ));
                        }
                    }
                    other => println!(
                        "unknown command `{other}`: `send` sends this clipboard; {}",
                        folder_commands::HELP
                    ),
                },
            }
        }
        match capture.events().recv_timeout(Duration::from_millis(50)) {
            Ok((screen, event)) => {
                if let Some(i) = index(&links, screen) {
                    match event {
                        Event::Enter { .. } => {
                            (on, last_on) = (screen, Some(screen));
                            // Auto mode: the PC's clipboard goes ahead of the pointer, so it is
                            // there to paste the moment the pointer arrives.
                            if saved.clipboard_auto {
                                out[i].extend(clipboard_out(
                                    &links[i], &store, &clipboard, &saved, several, true,
                                ));
                            }
                        }
                        Event::Leave if on == screen => on = PC,
                        _ => {}
                    }
                    out[i].push(Message::Input(event));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break "capture stopped",
        }
        for (link, messages) in links.iter_mut().zip(out) {
            if is_gone(link) {
                continue;
            }
            let mut messages = messages;
            if messages.is_empty() && link.last_sent.elapsed() >= KEEP_ALIVE {
                messages.push(Message::Control(Control::KeepAlive));
            }
            if messages.is_empty() {
                continue;
            }
            if messages
                .into_iter()
                .any(|message| send_message(&mut link.writer, message).is_err())
            {
                link.gone.store(true, Ordering::SeqCst);
                capture.disconnected(link.screen);
                println!("The connection to {} failed.", link.name);
                continue;
            }
            link.last_sent = Instant::now();
        }
    };
    capture.release();
    drop(capture);
    for link in &links {
        link.gone.store(true, Ordering::SeqCst);
    }
    println!("Stopped: {reason}. Input is back on this PC.");
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
fn send_message(
    writer: &mut gremlan_trust::ChannelWriter<std::net::TcpStream>,
    message: gremlan_proto::Message,
) -> Result<(), String> {
    message
        .encode()
        .map_err(|e| e.to_string())
        .and_then(|bytes| writer.send(&bytes).map_err(|e| e.to_string()))
}

/// Capture on Linux, through the desktop's portal (D-89). This machine's own exit keys can't
/// apply (it sees no keys until the desktop hands them over), so crossing out is on touch.
#[cfg(target_os = "linux")]
fn start_portal_capture(
    remote: input_capture::crossing::Rect,
    edge: gremlan_proto::Edge,
    hold: input_capture::crossing::HoldKeys,
    keys: input_capture::Shortcuts,
    saved: &settings::Settings,
) -> Result<input_capture::PortalCapture, String> {
    if !hold.exit.is_empty() {
        println!(
            "(On Linux the pointer leaves this screen on touch; the held-keys setting applies \
             only on Windows.)"
        );
    }
    println!("Capture: allow gremLAN in the dialog on this screen if one appears.");
    let capture = input_capture::PortalCapture::start(remote, edge, hold.back, keys)
        .map_err(|e| e.to_string())?;
    // While input is still here the desktop has the keys, so its own shortcuts do these two.
    let (kill, share) = (capture.shortcut_handle(), capture.shortcut_handle());
    gremlan::shortcut::watch(vec![
        gremlan::hotkey::Hotkey {
            id: "kill-switch",
            description: "gremLAN kill switch: disconnect and stop controlling",
            trigger: settings::portal_trigger(&saved.kill_switch),
            ready: Box::new(|bound| match bound {
                Ok(keys) => println!("Kill switch here: {keys}."),
                Err(why) => println!("No kill switch hotkey here ({why}); Ctrl+C stops control."),
            }),
            pressed: Box::new(move || kill.kill()),
        },
        gremlan::hotkey::Hotkey {
            id: "send-clipboard",
            description: "gremLAN: send this clipboard to the machine you control",
            trigger: settings::portal_trigger(&saved.clipboard_shortcut),
            ready: Box::new(|bound| match bound {
                Ok(keys) => println!("Clipboard hotkey here: {keys}."),
                Err(why) => println!("No clipboard hotkey here ({why}); type `send` instead."),
            }),
            pressed: Box::new(move || share.share_clipboard()),
        },
    ]);
    Ok(capture)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn control(_args: &[String]) -> Result<(), String> {
    Err("controlling another machine needs Windows or Linux in this version".into())
}

/// "on touch", or "while leftctrl is held".
fn edge_rule(keys: &[u16]) -> String {
    match keys.len() {
        0 => "on touch".into(),
        1 => format!("while {} is held", settings::key_names(keys)),
        _ => format!("while {} are held", settings::key_names(keys)),
    }
}
