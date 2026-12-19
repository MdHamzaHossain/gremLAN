//! The Linux desktop, through D-Bus (zbus, D-27, D-30): whether the screen is locked, and a
//! notification for "controlled by <device>".
//!
//! Lock state comes from logind: the user's display session (`User.Display`), then that
//! session's `LockedHint`. Going through the user, not "our own session", means it works when
//! gremLAN is started over SSH too. Verified on both laptops (docs/TEST_MATRIX.md).
//!
//! Only some desktops keep that hint right, so the desktop is asked too (`lock.rs` has the rule).
//!
//! **Fail closed (D-21):** until the first successful read, and whenever a read fails, the
//! machine counts as locked, so input is refused rather than let through.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::lock::{is_silent_locker, verdict, DesktopLock, Verdict};
use zbus::{block_on, Connection, OwnedObjectPath, OwnedVariant, Variant};

/// How often the lock state is read.
pub const LOCK_POLL: Duration = Duration::from_millis(250);

/// Reads the lock state on its own thread. Dropping it stops the thread.
pub struct LockWatcher {
    locked: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LockWatcher {
    /// `allow_unknown`: the user accepted that this desktop can't say whether it is locked.
    pub fn start(allow_unknown: bool) -> Self {
        let locked = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("gremlan-lock".into())
            .spawn({
                let (locked, stop) = (Arc::clone(&locked), Arc::clone(&stop));
                move || {
                    let mut warned = false;
                    while !stop.load(Ordering::SeqCst) {
                        let state = read_lock(allow_unknown);
                        let problem = match &state {
                            Ok(Verdict::CannotTell) => Some(CANNOT_TELL.to_owned()),
                            Ok(_) => None,
                            Err(error) => Some(format!("cannot read the lock state: {error}")),
                        };
                        match problem {
                            Some(problem) if !warned => {
                                eprintln!(
                                    "{problem}\nIt counts as locked: no input, no clipboard."
                                );
                                warned = true;
                            }
                            Some(_) => {}
                            None => warned = false,
                        }
                        let open = state == Ok(Verdict::Unlocked);
                        locked.store(!open, Ordering::SeqCst);
                        std::thread::sleep(LOCK_POLL);
                    }
                }
            })
            .ok();
        Self {
            locked,
            stop,
            thread,
        }
    }

    /// True while locked, before the first read, and after a failed read.
    pub fn is_locked(&self) -> bool {
        self.thread.is_none() || self.locked.load(Ordering::SeqCst)
    }
}

impl Drop for LockWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

const CANNOT_TELL: &str = "This desktop doesn't tell programs whether the screen is locked. \
If you accept that gremLAN may miss a locked screen here: gremlan settings unknown-lock allow";

/// Everything known about the lock, once.
pub fn read_lock(allow_unknown: bool) -> Result<Verdict, String> {
    let hint = read_hint()?;
    let desktop = ask_desktop();
    // Reading every process is the slow part: only where nothing better answers.
    let locker = desktop == DesktopLock::Unknown && silent_locker_running()?;
    Ok(verdict(hint, desktop, locker, allow_unknown))
}

/// Screen savers that answer "are you active?": bus name, object, interface.
const SCREEN_SAVERS: [(&str, &str, &str); 4] = [
    (
        "org.kde.screensaver",
        "/ScreenSaver",
        "org.freedesktop.ScreenSaver",
    ),
    (
        "org.cinnamon.ScreenSaver",
        "/org/cinnamon/ScreenSaver",
        "org.cinnamon.ScreenSaver",
    ),
    (
        "org.mate.ScreenSaver",
        "/org/mate/ScreenSaver",
        "org.mate.ScreenSaver",
    ),
    (
        "org.xfce.ScreenSaver",
        "/org/xfce/ScreenSaver",
        "org.xfce.ScreenSaver",
    ),
];

/// Ask the running desktop. GNOME is not asked "are you active?", because it says yes for a
/// screen that is only dark, and then no input could wake it; its hint is right.
fn ask_desktop() -> DesktopLock {
    let asked = block_on(async {
        let session = Connection::session().await?;
        if is_running(&session, "org.gnome.Shell").await? {
            return Ok(DesktopLock::UsesHint);
        }
        for (name, path, interface) in SCREEN_SAVERS {
            if is_running(&session, name).await? {
                let reply = session
                    .call_method(Some(name), path, Some(interface), "GetActive", &())
                    .await?;
                return Ok(DesktopLock::Says(reply.body().deserialize()?));
            }
        }
        Ok::<_, zbus::Error>(DesktopLock::Unknown)
    });
    asked.unwrap_or(DesktopLock::Unknown)
}

async fn is_running(session: &Connection, name: &str) -> zbus::Result<bool> {
    session
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .await?
        .body()
        .deserialize()
}

fn silent_locker_running() -> Result<bool, String> {
    let processes = std::fs::read_dir("/proc").map_err(|e| format!("/proc: {e}"))?;
    // A process may end while we look: then its name can't be read, and it locks nothing.
    Ok(processes
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("comm")).ok())
        .any(|name| is_silent_locker(&name)))
}

/// Read logind's `LockedHint` for this user's display session once.
fn read_hint() -> Result<bool, String> {
    block_on(async {
        let system = Connection::system().await?;
        let display: OwnedVariant = get_property(
            &system,
            "/org/freedesktop/login1/user/self",
            "org.freedesktop.login1.User",
            "Display",
        )
        .await?;
        let (_id, session): (String, OwnedObjectPath) = display.try_into()?;
        let locked: OwnedVariant = get_property(
            &system,
            session.as_str(),
            "org.freedesktop.login1.Session",
            "LockedHint",
        )
        .await?;
        bool::try_from(locked)
    })
    .map_err(|error: zbus::Error| error.to_string())
}

async fn get_property(
    connection: &Connection,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<OwnedVariant> {
    connection
        .call_method(
            Some("org.freedesktop.login1"),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(interface, name),
        )
        .await?
        .body()
        .deserialize()
}

/// Show (or update, if `replaces` is the id of an earlier one) a desktop notification. Returns
/// its id. Failure is reported, never fatal: the terminal shows the same text.
pub fn notify(summary: &str, body: &str, replaces: u32) -> Result<u32, String> {
    block_on(async {
        let session = Connection::session().await?;
        let hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let actions: Vec<&str> = Vec::new();
        let reply = session
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "gremLAN",
                    replaces,
                    "input-mouse",
                    summary,
                    body,
                    actions,
                    hints,
                    0i32, // never expire on its own while control lasts
                ),
            )
            .await?;
        reply.body().deserialize::<u32>()
    })
    .map_err(|error: zbus::Error| error.to_string())
}
