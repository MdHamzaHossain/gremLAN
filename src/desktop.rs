//! The Linux desktop, through D-Bus (zbus, D-27, D-30): whether the screen is locked, and a
//! notification for "controlled by <device>".
//!
//! Lock state comes from logind: the user's display session (`User.Display`), then that
//! session's `LockedHint`. Going through the user, not "our own session", means it works when
//! gremLAN is started over SSH too. Verified on both laptops (docs/TEST_MATRIX.md).
//!
//! **Fail closed (D-21):** until the first successful read, and whenever a read fails, the
//! machine counts as locked, so input is refused rather than let through.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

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
    pub fn start() -> Self {
        let locked = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("gremlan-lock".into())
            .spawn({
                let (locked, stop) = (Arc::clone(&locked), Arc::clone(&stop));
                move || {
                    let mut warned = false;
                    while !stop.load(Ordering::SeqCst) {
                        let state = read_locked();
                        if let Err(error) = &state {
                            if !warned {
                                eprintln!("cannot read the lock state, refusing input: {error}");
                                warned = true;
                            }
                        } else {
                            warned = false;
                        }
                        locked.store(state.unwrap_or(true), Ordering::SeqCst);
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

/// Read logind's `LockedHint` for this user's display session once.
pub fn read_locked() -> Result<bool, String> {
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
