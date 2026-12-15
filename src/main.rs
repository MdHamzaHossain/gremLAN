//! The `gremlan` command (D-26): pairing, receiving input (Linux laptop) and controlling a laptop
//! (Windows PC). Arguments are parsed by hand to keep dependencies few.

use std::io::{BufRead, Write};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::process::ExitCode;

use gremlan::config::{self, DEFAULT_PORT};
use gremlan::pairing::{self, PairingQuestions};

const USAGE: &str = "\
gremLAN: one mouse and keyboard across your own machines.

Usage:
  gremlan pair --listen [--port N] [--name NAME]   wait for a device to pair (run this first)
  gremlan pair <address> [--port N] [--name NAME]  pair with a device that is listening
  gremlan receive [--port N] [--screen WxH]        Linux: let paired devices ask for control
  gremlan control <address> [--port N] [--side right|left|top|bottom]
                                                   Windows: control a paired laptop; --side is
                                                   where the laptop sits (default right)
  gremlan devices                                  this device's key and the paired devices

Ctrl+Alt+Shift+G always brings input back to the PC.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("pair") => pair(&args[1..]),
        Some("receive") => receive(&args[1..]),
        Some("control") => control(&args[1..]),
        Some("devices") => devices(),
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
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        positional: Vec::new(),
        listen: false,
        port: DEFAULT_PORT,
        name: None,
        screen: None,
        side: "right".into(),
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

// ---------------- receive (Linux)

#[cfg(target_os = "linux")]
fn receive(args: &[String]) -> Result<(), String> {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use gremlan::desktop::{self, LockWatcher};
    use gremlan::receiver::{GrantPrompt, Indicator, Injector, LockState, Receiver};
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

    /// One question at a time, even if two devices ask together.
    struct Prompt(Mutex<()>);
    impl GrantPrompt for Prompt {
        fn ask(&self, device_name: &str) -> Option<Duration> {
            let _one_at_a_time = self.0.lock().unwrap_or_else(|p| p.into_inner());
            println!();
            let answer = ask(&format!(
                "\"{device_name}\" asks to control this machine's mouse and keyboard.\n\
                 Allow? [y = 1 hour / a number of minutes (max 480) / N] "
            ))?;
            let minutes: u64 = match answer.as_str() {
                "y" | "yes" => 60,
                number => number.parse().ok().filter(|m| (1..=480).contains(m))?,
            };
            Some(Duration::from_secs(minutes * 60))
        }
    }

    struct Shown(u32);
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
            println!("{summary}");
            match desktop::notify(&summary, &body, self.0) {
                Ok(id) => self.0 = id,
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
    let screen = match options.screen {
        Some(size) => size,
        None => detect_screen().ok_or("cannot find the screen size; give --screen WxH")?,
    };
    let device = UinputDevice::create().map_err(|e| {
        format!("{e}\n(gremLAN needs access to /dev/uinput; see the udev rule in the README)")
    })?;
    let listener = TcpListener::bind(("0.0.0.0", options.port))
        .map_err(|e| format!("cannot listen on port {}: {e}", options.port))?;

    let receiver = Arc::new(Receiver::new(
        key,
        store,
        screen,
        Box::new(Uinput(device)),
        Box::new(Prompt(Mutex::new(()))),
        Box::new(Lock(LockWatcher::start())),
        Box::new(Shown(0)),
    ));
    println!(
        "Receiving on port {} (screen {}x{}). Ctrl+C stops and releases everything.",
        options.port, screen.0, screen.1
    );
    let ticking = Arc::clone(&receiver);
    std::thread::spawn(move || ticking.run_ticks());
    receiver.serve(listener).map_err(|e| e.to_string())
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

    use gremlan::controller::{self, KEEP_ALIVE};
    use gremlan_proto::{Control, Edge, Message};
    use input_capture::crossing::Rect;
    use input_capture::hotkey::{Hotkey, DEFAULT_KEYS};
    use input_capture::WindowsCapture;

    let options = parse(args)?;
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
    let address = resolve(host, options.port)?;

    println!("Asking {address} for control; answer on the laptop...");
    let granted = controller::request_control(address, &key, &store)?;
    let (width, height) = granted.screen;
    println!(
        "\"{}\" granted control for {} min. Move past the {} edge to cross; \
         Ctrl+Alt+Shift+G comes back. Ctrl+C here (on the PC) stops.",
        granted.laptop_name,
        granted.seconds / 60,
        options.side
    );

    let remote = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    let hotkey = Hotkey::new(&DEFAULT_KEYS).ok_or("invalid hotkey")?;
    let capture = WindowsCapture::start(remote, edge, hotkey).map_err(|e| e.to_string())?;

    let ended = Arc::new(AtomicBool::new(false));
    let mut reader = granted.reader;
    let mut writer = granted.writer;
    std::thread::spawn({
        let ended = Arc::clone(&ended);
        move || {
            loop {
                match reader.receive().map(|bytes| Message::decode(&bytes)) {
                    Ok(Ok(Message::Control(Control::Ended))) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            ended.store(true, Ordering::SeqCst);
        }
    });

    let mut last_sent = Instant::now();
    let reason = loop {
        if ended.load(Ordering::SeqCst) {
            break "the laptop ended control (grant over, refused or disconnected)";
        }
        let message = match capture.events().recv_timeout(Duration::from_millis(100)) {
            Ok(event) => Message::Input(event),
            Err(RecvTimeoutError::Timeout) if last_sent.elapsed() >= KEEP_ALIVE => {
                Message::Control(Control::KeepAlive)
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break "capture stopped",
        };
        let sent = message
            .encode()
            .map_err(|e| e.to_string())
            .and_then(|bytes| writer.send(&bytes).map_err(|e| e.to_string()));
        if sent.is_err() {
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
