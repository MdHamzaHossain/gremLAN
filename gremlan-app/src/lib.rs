//! What the window can ask for. Each function is a thin call into the `gremlan` core, the same
//! one the terminal commands use (D-42, D-77): the window decides nothing and enforces nothing.
//! They take the config folder as an argument so tests need no window.

use std::path::Path;

pub mod pair;

use gremlan::{config, settings};
use serde::Serialize;
use serde_json::{json, Value};

/// Every setting as the text the settings file and the terminal use, by its name.
pub fn settings_get(dir: &Path) -> Result<Value, String> {
    let s = settings::load(dir)?;
    Ok(json!({
        "edge": settings::edge_text(&s.edge),
        "hotkey": settings::key_names(&s.hotkey),
        "killswitch": settings::key_names(&s.kill_switch),
        "home": settings::key_names(&s.home),
        "clipboard": if s.clipboard_auto { "auto" } else { "manual" },
        "clipboard-shortcut": settings::key_names(&s.clipboard_shortcut),
        "clipboard-ignore": s.clipboard_ignore.join(", "),
        "share": settings::share_text(&s.share),
        "notifications": if s.notifications { "on" } else { "off" },
        "discoverable": if s.discoverable { "on" } else { "off" },
        "unknown-lock": settings::unknown_lock_text(s.unknown_lock_allowed),
        "theme": s.theme,
        "extend-window": s.extend_window.as_secs().to_string(),
        "receive-timeout": (s.receive_timeout.as_secs() / 60).to_string(),
        "layout": settings::layout_text(&s.layout),
    }))
}

/// Change one setting, as `gremlan settings <name> <value>` does. Returns what to tell the user.
/// Keys arrive as text (`leftctrl+leftalt+leftshift+g`), typed or from `record_keys`. A key setting
/// with no value would start the terminal's recording, so an empty value is refused here.
pub fn settings_set(dir: &Path, name: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() && name != "clipboard-ignore" {
        return Err("give a value".into());
    }
    let mut args = vec![name.to_owned()];
    if !value.is_empty() {
        args.extend(value.split(' ').map(String::from));
    }
    let mut current = settings::load(dir)?;
    let mut record = || Err::<Vec<u16>, _>("use the Record button".to_owned());
    match settings::change(dir, &mut current, &args, &mut record) {
        Ok(Some(note)) => Ok(note.to_owned()),
        Ok(None) => Ok(String::new()),
        Err(error) if error == settings::UNKNOWN_CHANGE => Err(format!("no setting called {name}")),
        Err(error) => Err(error),
    }
}

/// Wait for a key combination and return its text, for the person to look at and save. Saves
/// nothing. The keys don't reach other programs meanwhile, so not while `runner` controls a
/// laptop: two hooks would each want them.
#[cfg(windows)]
pub fn record_keys(runner: &Runner) -> Result<String, String> {
    if runner.poll(usize::MAX).running {
        return Err("stop controlling first".into());
    }
    let keys = input_capture::record_keys(RECORD_LIMIT)
        .map_err(|e| e.to_string())?
        .ok_or("no keys were pressed in time")?;
    settings::check_keys(&keys)?;
    Ok(settings::key_names(&keys))
}

/// How long to wait for the keys, as in the terminal.
#[cfg(windows)]
const RECORD_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

#[cfg(not(windows))]
pub fn record_keys(_runner: &Runner) -> Result<String, String> {
    Err("recording keys needs Windows in this version; type them instead".into())
}

#[derive(Serialize)]
pub struct Device {
    pub name: String,
    pub may: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
pub struct Devices {
    pub this_device: String,
    pub folder: String,
    pub paired: Vec<Device>,
}

/// This device's key and the paired devices, as `gremlan devices` shows them.
pub fn devices_list(dir: &Path) -> Result<Devices, String> {
    let key = config::load_or_create_key(dir)?;
    let store = config::load_store(dir)?;
    Ok(Devices {
        this_device: key.public().fingerprint(),
        folder: dir.display().to_string(),
        paired: store
            .devices()
            .map(|(key, device)| Device {
                name: device.name.clone(),
                may: device.capabilities.to_string(),
                fingerprint: key.fingerprint(),
            })
            .collect(),
    })
}

// ---------------- running control and receive (D-84)

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

/// Most output lines kept; older ones are dropped.
pub const MAX_LINES: usize = 2000;

/// What the page gets when it asks for new output.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Output {
    pub lines: Vec<String>,
    /// pass this back as `since` next time
    pub next: usize,
    pub running: bool,
    /// how it ended, once it has
    pub exit: Option<String>,
}

#[derive(Default)]
struct Buffer {
    lines: Vec<String>,
    /// how many lines were dropped from the front
    dropped: usize,
    exit: Option<String>,
}

struct Running {
    child: Child,
    stdin: ChildStdin,
}

/// One child at a time: `gremlan control` or `gremlan receive`, run as the terminal would.
#[derive(Default)]
pub struct Runner {
    running: Mutex<Option<Running>>,
    buffer: Arc<Mutex<Buffer>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The terminal binary next to the window, as installed together.
pub fn gremlan_binary() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = if cfg!(windows) {
        "gremlan.exe"
    } else {
        "gremlan"
    };
    let path = exe.with_file_name(name);
    path.is_file()
        .then_some(path)
        .ok_or_else(|| format!("{name} was not found next to the window"))
}

/// The only two things the window may run.
pub fn subcommand(kind: &str) -> Result<&'static str, String> {
    match kind {
        "control" => Ok("control"),
        "receive" => Ok("receive"),
        other => Err(format!(
            "the window can start control or receive, not {other}"
        )),
    }
}

impl Drop for Runner {
    /// The window going away must never leave a control running with nobody to stop it.
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Runner {
    /// The running child's process id, if any (for tests and diagnostics).
    pub fn pid(&self) -> Option<u32> {
        lock(&self.running).as_ref().map(|r| r.child.id())
    }

    /// Start `gremlan control` or `gremlan receive`: nothing else can be named.
    pub fn start_gremlan(&self, kind: &str) -> Result<(), String> {
        let subcommand = subcommand(kind)?;
        self.start(&gremlan_binary()?, &[subcommand])
    }

    /// Start `program` with `args`, one at a time. Public so tests can use a stand-in program.
    pub fn start(&self, program: &std::path::Path, args: &[&str]) -> Result<(), String> {
        let mut running = lock(&self.running);
        if let Some(current) = running.as_mut() {
            if current
                .child
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_none()
            {
                return Err("already running; stop it first".into());
            }
        }
        *lock(&self.buffer) = Buffer::default();
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console pops up
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("could not start: {e}"))?;
        let stdin = child.stdin.take().ok_or("no input pipe")?;
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(spawn_reader(out, Arc::clone(&self.buffer)));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(spawn_reader(err, Arc::clone(&self.buffer)));
        }
        *running = Some(Running { child, stdin });
        Ok(())
    }

    /// Type one line, as in the terminal.
    pub fn send(&self, line: &str) -> Result<(), String> {
        let mut running = lock(&self.running);
        let current = running.as_mut().ok_or("nothing is running")?;
        if current
            .child
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err("it has ended".into());
        }
        if line.contains(['\n', '\r']) {
            return Err("one line at a time".into());
        }
        writeln!(current.stdin, "{line}")
            .and_then(|()| current.stdin.flush())
            .map_err(|e| e.to_string())
    }

    /// End it. Its connections close and input comes back (the hooks end with the process).
    pub fn stop(&self) -> Result<(), String> {
        let mut running = lock(&self.running);
        let mut current = running.take().ok_or("nothing is running")?;
        let _ = current.child.kill();
        let status = current.child.wait().map_err(|e| e.to_string())?;
        let mut buffer = lock(&self.buffer);
        buffer
            .exit
            .get_or_insert_with(|| format!("stopped ({status})"));
        Ok(())
    }

    /// Output since line `since`, and whether it still runs.
    pub fn poll(&self, since: usize) -> Output {
        let mut running = lock(&self.running);
        let mut ended = None;
        if let Some(current) = running.as_mut() {
            if let Ok(Some(status)) = current.child.try_wait() {
                ended = Some(format!("ended ({status})"));
            }
        }
        if ended.is_some() {
            running.take();
        }
        let still = running.is_some();
        let mut buffer = lock(&self.buffer);
        if let Some(text) = ended {
            buffer.exit.get_or_insert(text);
        }
        let total = buffer.dropped + buffer.lines.len();
        let from = since.max(buffer.dropped) - buffer.dropped;
        Output {
            lines: buffer.lines[from.min(buffer.lines.len())..].to_vec(),
            next: total,
            running: still,
            exit: buffer.exit.clone(),
        }
    }
}

fn spawn_reader(
    stream: impl std::io::Read + Send + 'static,
    buffer: Arc<Mutex<Buffer>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let mut buffer = lock(&buffer);
            buffer.lines.push(line);
            if buffer.lines.len() > MAX_LINES {
                buffer.lines.remove(0);
                buffer.dropped += 1;
            }
        }
    })
}
