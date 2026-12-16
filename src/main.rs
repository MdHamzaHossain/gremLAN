//! The `gremlan` command (D-26): pairing, receiving input (Linux laptop) and controlling a laptop
//! (Windows PC). Arguments are parsed by hand to keep dependencies few.

use std::io::{BufRead, Write};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::process::ExitCode;

use gremlan::config::{self, DEFAULT_PORT};
use gremlan::pairing::{self, FolderAccess, PairingQuestions};
use gremlan::settings;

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
  gremlan devices                                  this device's key and the paired devices
  gremlan settings                                 show this machine's settings
  gremlan settings edge auto|<keys>|record         crossing out of this screen: on touch, or
                                                   only while the keys are held
  gremlan settings hotkey <keys>|record            the switch hotkey: input back here, still
                                                   connected
  gremlan settings killswitch <keys>|record        the kill switch: input back here, connection
                                                   closed, gremlan control exits
  gremlan settings home <keys>|record              back to this machine in one press (D-79)
  gremlan settings layout '<entry>; ...'|none      where each laptop's screen sits, e.g.
                                                   'laptop-a@192.0.2.11 right; laptop-b@192.0.2.12
                                                   right of laptop-a +100'
  gremlan settings clipboard manual|auto           auto also shares the clipboard on crossing
  gremlan settings clipboard-shortcut <keys>|record
                                                   shares the clipboard of the machine the
                                                   pointer is on
  gremlan settings clipboard-ignore <a.exe, b.exe> programs whose copies never leave
  gremlan settings share <folder>|none            the one folder paired devices may use, as
                                                   each was allowed at pairing
  gremlan settings extend-window <seconds>|off     after control by another machine runs out,
                                                   how long you may extend it (default 30)
  gremlan settings notifications on|off            desktop notifications when controlled (the
                                                   terminal lines stay)
  gremlan settings receive-timeout <minutes>|0     receive stops after this long with nobody
                                                   connected (default 30; 0 never stops)
  (record: press the keys and let go; Windows only. Keys look like leftctrl+leftshift.)

--edge and --hotkey change the setting for one run only. While gremlan control runs, type
`send` (the PC's clipboard to the laptop) or `get` (the laptop's to the PC).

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
        let listener = TcpListener::bind(("0.0.0.0", options.port))
            .map_err(|e| format!("cannot listen on port {}: {e}", options.port))?;
        println!(
            "Waiting up to {} s for a device to connect on port {}...",
            pairing::PAIRING_TIMEOUT.as_secs(),
            options.port
        );
        pairing::listen(listener, &key, &name, &mut store, &Terminal)?
    } else {
        let host = options
            .positional
            .first()
            .ok_or("give the address of the device that is listening, or --listen")?;
        pairing::connect(
            resolve(host, options.port)?,
            &key,
            &name,
            &mut store,
            &Terminal,
        )?
    };
    config::save_store(&dir, &store)?;
    println!(
        "Paired with \"{}\" ({}).",
        paired.name,
        paired.key.fingerprint()
    );
    Ok(())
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
    match args {
        [] => {}
        [name, mode] if name == "clipboard" => {
            current.clipboard_auto = settings::parse_clipboard_mode(mode)?;
            settings::save(&dir, &current)?;
            println!("Saved.");
        }
        [name, folder @ ..] if name == "share" && !folder.is_empty() => {
            // Unquoted spaces arrive as separate words.
            let share = settings::parse_share(&folder.join(" "))?;
            if let Some(path) = &share {
                gremlan_files::SharedFolder::open(path, &dir)?;
            }
            current.share = share;
            settings::save(&dir, &current)?;
            println!("Saved. It takes effect when gremlan receive or control next starts.");
        }
        [name, value] if name == "notifications" => {
            current.notifications = settings::parse_on_off(value)?;
            settings::save(&dir, &current)?;
            println!("Saved. It takes effect when gremlan receive next starts.");
        }
        [name, minutes] if name == "receive-timeout" => {
            current.receive_timeout = settings::parse_receive_timeout(minutes)?;
            settings::save(&dir, &current)?;
            println!("Saved. It takes effect when gremlan receive next starts.");
        }
        [name, seconds] if name == "extend-window" => {
            current.extend_window = settings::parse_extend_window(seconds)?;
            settings::save(&dir, &current)?;
            println!("Saved. It takes effect when gremlan receive next starts.");
        }
        [name, entries @ ..] if name == "layout" && !entries.is_empty() => {
            current.layout = settings::parse_layout(&entries.join(" "))?;
            settings::save(&dir, &current)?;
            println!("Saved.");
        }
        [name, apps @ ..] if name == "clipboard-ignore" => {
            current.clipboard_ignore = settings::parse_apps(&apps.join(" "))?;
            settings::save(&dir, &current)?;
            println!("Saved.");
        }
        [name, rest @ ..]
            if rest.len() <= 1
                && matches!(
                    name.as_str(),
                    "edge" | "hotkey" | "killswitch" | "home" | "clipboard-shortcut"
                ) =>
        {
            let value = rest.first().map(String::as_str);
            let keys = match value {
                None | Some("record") => record()?,
                Some(text) if name == "edge" => settings::parse_edge(text)?,
                Some(text) => settings::parse_keys(text)?,
            };
            match name.as_str() {
                "edge" => current.edge = keys,
                "hotkey" => current.hotkey = keys,
                "killswitch" => current.kill_switch = keys,
                "home" => current.home = keys,
                _ => current.clipboard_shortcut = keys,
            }
            current.check_shortcuts()?;
            settings::save(&dir, &current)?;
            println!("Saved.");
        }
        _ => return Err(format!("unknown settings command\n\n{USAGE}")),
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
        "  clipboard-shortcut = {}  (shares the clipboard of the machine the pointer is on)",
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

// ---------------- receive (Linux)

#[cfg(target_os = "linux")]
fn receive(args: &[String]) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;

    use std::path::PathBuf;

    use gremlan::desktop::{self, LockWatcher};
    use gremlan::receiver::{
        self, GrantPrompt, Indicator, Injector, LockState, Receiver, Stop, Stopped,
    };
    use gremlan_proto::Event;
    use input_injection::UinputDevice;

    struct Uinput(UinputDevice);
    impl Injector for Uinput {
        fn inject(&mut self, event: Event) -> Result<(), String> {
            self.0.inject(event).map_err(|e| e.to_string())
        }
        fn release_all(&mut self) -> Result<(), String> {
            self.0.release_all().map_err(|e| e.to_string())
        }
    }

    struct Lock(LockWatcher);
    impl LockState for Lock {
        fn is_locked(&self) -> bool {
            self.0.is_locked()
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
                    "send" => receiver
                        .send_clipboard_to_all()
                        .iter()
                        .for_each(|line| println!("{line}")),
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
    struct Shown(Option<u32>);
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
            let Some(last) = self.0 else {
                return;
            };
            match desktop::notify(summary, body, last) {
                Ok(id) => self.0 = Some(id),
                Err(error) => eprintln!("(notification failed: {error})"),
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
    let device = UinputDevice::create().map_err(|e| {
        format!("{e}\n(gremLAN needs access to /dev/uinput; see the udev rule in the README)")
    })?;
    let listener = TcpListener::bind(("0.0.0.0", options.port))
        .map_err(|e| format!("cannot listen on port {}: {e}", options.port))?;

    let terminal = Arc::new(Terminal::default());
    let mut receiver = Receiver::new(
        key,
        store,
        screen,
        Box::new(Uinput(device)),
        Box::new(Prompt(Mutex::new(()), Arc::clone(&terminal))),
        Box::new(Lock(LockWatcher::start())),
        Box::new(Shown(saved.notifications.then_some(0))),
    )
    .with_edge_keys(edge.clone())
    .with_extend_window(saved.extend_window)
    .with_folder(start_folder(&dir, &saved));
    if let Some(clipboard) = clipboard {
        receiver = receiver.with_clipboard(
            clipboard,
            saved.clipboard_auto,
            saved.clipboard_ignore.clone(),
        );
    }
    let receiver = Arc::new(receiver);
    let downloads = config::downloads_dir()?;
    std::thread::spawn({
        let receiver = Arc::clone(&receiver);
        move || read_terminal(&terminal, &receiver, downloads)
    });
    // The kill switch's hotkey (D-73): the desktop may ask once to allow it.
    gremlan::shortcut::watch_kill_switch(
        settings::portal_trigger(&saved.kill_switch),
        |bound| match bound {
            Ok(keys) => println!("Kill switch hotkey: {keys}."),
            Err(why) => println!("No kill switch hotkey ({why}); type `kill` instead."),
        },
        {
            let receiver = Arc::clone(&receiver);
            move || {
                receiver.kill();
                println!("Kill switch pressed: everyone disconnected.");
            }
        },
    );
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

/// The clipboard portal, if a paired device may use this clipboard (D-36). Set up on its own
/// thread, so `receive` listens at once while GNOME's dialog waits for an answer (review
/// 2026-12-16, Puku H-2); until then the clipboard counts as unavailable. Failing only turns
/// the clipboard off: input still works.
#[cfg(target_os = "linux")]
fn start_clipboard(
    dir: &std::path::Path,
    store: &gremlan_trust::TrustStore,
) -> Option<Box<dyn gremlan_clipboard::Clipboard>> {
    use gremlan_clipboard::{LateClipboard, PortalClipboard};
    use gremlan_trust::{files, Capability, FileError};

    let wanted = store.devices().any(|(_, device)| {
        device.capabilities.allows(Capability::ClipboardIn)
            || device.capabilities.allows(Capability::ClipboardOut)
    });
    if !wanted {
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
                        println!("Clipboard: the desktop will ask again next time receive starts.")
                    }
                }
                arriving.arrive(Box::new(started.clipboard));
                println!("Clipboard: shared with the devices allowed it.");
            }
            Err(error) => eprintln!("Clipboard off: {error}"),
        }
    });
    Some(Box::new(late))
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

#[cfg(not(target_os = "linux"))]
fn receive(_args: &[String]) -> Result<(), String> {
    Err("receiving input is Linux-only in this version".into())
}

// ---------------- control (Windows)

#[cfg(windows)]
fn control(args: &[String]) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gremlan::controller::{self, FromLaptop, LaptopMessages, KEEP_ALIVE};
    use gremlan::folder_commands::{self, FolderCommand};
    use gremlan_clipboard::{describe, WindowsClipboard};
    use gremlan_proto::{Control, Edge, Event, Message};
    use input_capture::crossing::{HoldKeys, Rect};
    use input_capture::hotkey::Hotkey;
    use input_capture::layout::PC;
    use input_capture::{Action, Shortcuts, WindowsCapture};

    let mut options = parse(args)?;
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
    let host = options
        .positional
        .first()
        .ok_or("give the laptop's address")?;
    let dir = config::config_dir()?;
    let key = config::load_or_create_key(&dir)?;
    let store = config::load_store(&dir)?;
    let mut saved = settings::load(&dir)?;
    if let Some(keys) = options.hotkey.take() {
        saved.hotkey = keys;
    }
    saved.check_shortcuts()?;
    let exit_keys = options.edge.take().unwrap_or_else(|| saved.edge.clone());
    let hotkey_keys = saved.hotkey.clone();
    let address = resolve(host, options.port)?;
    let folder = start_folder(&dir, &saved);
    let downloads = config::downloads_dir()?;

    println!("Asking {address} for control; answer on the laptop...");
    let granted = controller::request_control(address, &key, &store)?;
    let key = Arc::new(key);
    let (width, height) = granted.screen;
    println!(
        "\"{}\" granted control for {} min. Ctrl+C here (on the PC) stops.\n  \
         to the laptop: the {} edge, {}\n  \
         back: the laptop's edge, {} (its own setting)\n  \
         either way: {}\n  \
         back here at once: {}\n  \
         kill switch (end and disconnect): {}\n  \
         clipboard: {} (shares the clipboard of the machine the pointer is on), \
         or type `send` / `get` here{}",
        granted.laptop_name,
        granted.seconds / 60,
        options.side,
        edge_rule(&exit_keys),
        edge_rule(&granted.edge_keys),
        settings::key_names(&hotkey_keys),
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
    let keys = Shortcuts {
        hotkey: Hotkey::new(&hotkey_keys).ok_or("invalid hotkey")?,
        home: Hotkey::new(&saved.home).ok_or("invalid home key")?,
        kill: Hotkey::new(&saved.kill_switch).ok_or("invalid kill switch")?,
        clipboard: Hotkey::new(&saved.clipboard_shortcut).ok_or("invalid clipboard shortcut")?,
    };
    let hold = HoldKeys {
        exit: exit_keys,
        back: granted.edge_keys,
    };
    let capture = WindowsCapture::start(remote, edge, hold, keys).map_err(|e| e.to_string())?;

    let ended = Arc::new(AtomicBool::new(false));
    // Set by the reader when the laptop says it is locked; the loop takes input back (D-55).
    let laptop_locked = Arc::new(AtomicBool::new(false));
    // Set by the reader when the grant ran out and the laptop's user may extend it (D-58).
    let laptop_extending = Arc::new(AtomicBool::new(false));
    let laptop_extended = Arc::new(AtomicBool::new(false));
    // Set by the reader when the laptop's user is asked about another device (D-61).
    let laptop_asking = Arc::new(AtomicBool::new(false));
    // What last crossed either way, shared by the reader (laptop text) and the sender (D-47).
    let last_shared_out = gremlan_clipboard::LastShared::default();
    let last_shared = last_shared_out.clone();
    let laptop = granted.laptop;
    let laptop_name = granted.laptop_name.clone();
    let mut reader = granted.reader;
    let mut writer = granted.writer;
    std::thread::spawn({
        let ended = Arc::clone(&ended);
        let laptop_locked = Arc::clone(&laptop_locked);
        let laptop_extending = Arc::clone(&laptop_extending);
        let laptop_extended = Arc::clone(&laptop_extended);
        let laptop_asking = Arc::clone(&laptop_asking);
        let store = store.clone();
        let name = laptop_name.clone();
        move || {
            let mut messages = LaptopMessages::new(laptop).with_last_shared(last_shared);
            let mut clipboard = WindowsClipboard;
            while let Ok(bytes) = reader.receive() {
                match messages.on_message(&bytes, &store, Some(&mut clipboard)) {
                    Ok(FromLaptop::Ended) => break,
                    Ok(FromLaptop::Locked) => laptop_locked.store(true, Ordering::SeqCst),
                    Ok(FromLaptop::Extending) => laptop_extending.store(true, Ordering::SeqCst),
                    Ok(FromLaptop::Asking) => laptop_asking.store(true, Ordering::SeqCst),
                    Ok(FromLaptop::Granted(seconds)) => {
                        laptop_extended.store(true, Ordering::SeqCst);
                        println!(
                            "{name} extended control by {} min; cross to it again.",
                            (seconds / 60).max(1)
                        )
                    }
                    Ok(FromLaptop::Clipboard(n)) => println!("Clipboard from {name}: {n} bytes"),
                    Ok(FromLaptop::Refused(reason)) => {
                        println!("Clipboard from {name} not used: {}", describe(reason))
                    }
                    Ok(FromLaptop::NoClipboard(reason)) => {
                        println!("No clipboard from {name}: {}", describe(reason))
                    }
                    Ok(FromLaptop::Nothing) => {}
                    Err(error) => {
                        eprintln!("{name} broke the protocol ({error}); disconnecting");
                        break;
                    }
                }
            }
            ended.store(true, Ordering::SeqCst);
        }
    });

    // Offer this PC's folder to the laptop (D-45): the laptop can't connect here, so the PC
    // keeps one connection open for it, and opens a new one whenever that ends.
    std::thread::spawn({
        let (ended, key, store) = (Arc::clone(&ended), Arc::clone(&key), store.clone());
        move || {
            while !ended.load(Ordering::SeqCst) {
                let _ = controller::serve_folder(address, &key, &store, &folder);
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    });

    // Commands typed in this terminal: `send`, `get`, and the folder commands.
    let (typed_tx, typed) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if typed_tx.send(line.trim().to_owned()).is_err() {
                break;
            }
        }
    });
    let folder_work = folder_commands::FolderWork::default();
    let mut pc_clipboard = WindowsClipboard;
    // The PC's clipboard as messages for the laptop, or nothing (and why, printed).
    // `auto`: a crossing in auto mode, which sends only a new copy (D-47) and says nothing
    // about an empty clipboard.
    let mut clipboard_out = |auto: bool| -> Vec<Message> {
        match controller::clipboard_to_send(
            &laptop,
            &store,
            &mut pc_clipboard,
            &saved.clipboard_ignore,
            &last_shared_out,
            auto,
        ) {
            Ok(pieces) => pieces.into_iter().map(Message::Control).collect(),
            Err(reason) => {
                let quiet = auto && reason == gremlan_proto::NoClipboard::Empty;
                if !quiet {
                    println!("Clipboard not sent: {}", describe(reason));
                }
                Vec::new()
            }
        }
    };

    let send = |writer: &mut gremlan_trust::ChannelWriter<std::net::TcpStream>,
                message: Message| {
        message
            .encode()
            .map_err(|e| e.to_string())
            .and_then(|bytes| writer.send(&bytes).map_err(|e| e.to_string()))
    };
    let mut last_sent = Instant::now();
    let mut pause = controller::CrossingPause::default();
    let mut paused = false;
    let reason = loop {
        if ended.load(Ordering::SeqCst) {
            break "the laptop ended control (grant over, refused or disconnected)";
        }
        if laptop_locked.swap(false, Ordering::SeqCst) {
            pause.locked(Instant::now());
            capture.release();
            println!("{laptop_name} is locked; input is back here. Unlock it to cross again.");
        }
        if laptop_extending.swap(false, Ordering::SeqCst) {
            // No crossing until the user there says yes: it would only bounce back (D-58).
            pause.extending();
            capture.release();
            println!(
                "{laptop_name}'s time ran out; input is back here. Waiting for someone at \
                 {laptop_name} to extend it..."
            );
        }
        if laptop_extended.swap(false, Ordering::SeqCst) {
            pause.extended();
        }
        if laptop_asking.swap(false, Ordering::SeqCst) {
            pause.locked(Instant::now()); // the same short pause: no end signal comes
            capture.release();
            println!(
                "Another device asked {laptop_name} for control; input is back here while \
                 someone there answers."
            );
        }
        if pause.paused(Instant::now()) != paused {
            paused = !paused;
            capture.pause_crossing(paused);
        }
        if capture.kill_switch_pressed() {
            // The hook queued ReleaseAll and Leave (if input was on the laptop): send them, then
            // close. Closing ends the laptop's session, which drops the grant.
            for (_, event) in capture.events().try_iter() {
                let _ = send(&mut writer, Message::Input(event));
            }
            break "kill switch pressed; the connection is closed and the laptop must allow again";
        }
        let mut messages = Vec::new();
        for action in capture.actions().try_iter() {
            match action {
                Action::ShareClipboard { screen: PC } => messages.extend(clipboard_out(false)),
                Action::ShareClipboard { .. } => {
                    messages.push(Message::Control(Control::ClipboardRequest))
                }
            }
        }
        for typed_line in typed.try_iter() {
            match folder_commands::parse(&typed_line) {
                Some(Err(error)) => println!("{error}"),
                Some(Ok(FolderCommand::Cancel)) => cancel_folder_command(&folder_work, || {}),
                Some(Ok(command)) => {
                    let (key, store, downloads) =
                        (Arc::clone(&key), store.clone(), downloads.clone());
                    start_folder_command(&folder_work, move |work| {
                        let (mut asker, socket) =
                            controller::ask_folder_cancellable(address, &key, &store)
                                .map_err(gremlan_files::AskError::Broken)?;
                        work.attach(socket)?;
                        folder_commands::run(&mut asker, &command, &downloads, &mut |line| {
                            println!("{line}")
                        })
                    });
                }
                None => match typed_line.to_ascii_lowercase().as_str() {
                    "send" => messages.extend(clipboard_out(false)),
                    "get" => messages.push(Message::Control(Control::ClipboardRequest)),
                    "" => {}
                    other => println!(
                        "unknown command `{other}`: `send`, `get`; {}",
                        folder_commands::HELP
                    ),
                },
            }
        }
        match capture.events().recv_timeout(Duration::from_millis(50)) {
            Ok((_, event)) => {
                // Auto mode: the PC's clipboard goes ahead of the pointer, so it is there to
                // paste the moment the pointer arrives.
                if saved.clipboard_auto && matches!(event, Event::Enter { .. }) {
                    messages.extend(clipboard_out(true));
                }
                messages.push(Message::Input(event));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break "capture stopped",
        }
        if messages.is_empty() && last_sent.elapsed() >= KEEP_ALIVE {
            messages.push(Message::Control(Control::KeepAlive));
        }
        if messages.is_empty() {
            continue;
        }
        if messages
            .into_iter()
            .any(|message| send(&mut writer, message).is_err())
        {
            break "the connection to the laptop failed";
        }
        last_sent = Instant::now();
    };
    capture.release();
    drop(capture);
    println!("Stopped: {reason}. Input is back on this PC.");
    Ok(())
}

#[cfg(not(windows))]
fn control(_args: &[String]) -> Result<(), String> {
    Err("controlling another machine is Windows-only in this version".into())
}

/// "on touch", or "while leftctrl is held".
fn edge_rule(keys: &[u16]) -> String {
    match keys.len() {
        0 => "on touch".into(),
        1 => format!("while {} is held", settings::key_names(keys)),
        _ => format!("while {} are held", settings::key_names(keys)),
    }
}
