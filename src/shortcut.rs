//! The kill switch's hotkey on the laptop (D-73), through the desktop's global shortcuts portal
//! (`org.freedesktop.portal.GlobalShortcuts`, GNOME 48 and later; both laptops have version 1).
//! On Wayland a program can't watch the keyboard itself, so the desktop does it and sends
//! `Activated` when the keys are pressed. The desktop may ask the user once to allow the
//! shortcut, and the user may pick other keys there.
//!
//! The hotkey can only disconnect, so a press can't give anything away: keys typed by a
//! controlling PC arrive through uinput like any keyboard, but the PC never forwards its own
//! kill switch (`Ownership::taken`, D-65), and a PC that typed these keys would only be cutting
//! itself off.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use zbus::export::futures_core::Stream;
use zbus::proxy::SignalStream;
use zbus::{block_on, Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// The one shortcut gremLAN asks for.
const KILL_SWITCH: &str = "kill-switch";

/// Ask the desktop for the kill switch hotkey (`trigger`, from `settings::portal_trigger`, is
/// only a preference) and call `pressed` each time it is pressed, on a thread of its own.
/// `ready` is called once: `Ok` with the keys the desktop bound, or `Err` with why there is no
/// hotkey (the terminal's `kill` still works).
pub fn watch_kill_switch(
    trigger: Option<String>,
    ready: impl FnOnce(Result<String, String>) + Send + 'static,
    pressed: impl Fn() + Send + 'static,
) {
    let spawned = std::thread::Builder::new()
        .name("gremlan-hotkey".into())
        .spawn(move || {
            let mut ready = Some(ready);
            let result = block_on(run(trigger.as_deref(), &mut ready, &pressed));
            if let (Err(error), Some(ready)) = (result, ready.take()) {
                ready(Err(error.to_string()));
            }
        });
    if let Err(error) = spawned {
        eprintln!("no kill switch hotkey: {error}");
    }
}

async fn run(
    trigger: Option<&str>,
    ready: &mut Option<impl FnOnce(Result<String, String>)>,
    pressed: &impl Fn(),
) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let shortcuts = Proxy::new(&connection, DEST, PATH, SHORTCUTS).await?;

    let handle = token();
    let mut waiting = subscribe(&connection, &handle).await?;
    let session_token = token();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    options.insert(
        "session_handle_token",
        Variant::from(session_token.as_str()),
    );
    let _: OwnedObjectPath = shortcuts.call("CreateSession", &(options,)).await?;
    let results = answer(&mut waiting, "CreateSession").await?;
    let session_text: String = results
        .get("session_handle")
        .cloned()
        .ok_or_else(|| failure("CreateSession: no session"))?
        .try_into()?;
    let session = OwnedObjectPath::try_from(session_text)?;

    // Subscribe before binding, so no press after it is missed.
    let mut presses = shortcuts.receive_signal("Activated").await?;

    let handle = token();
    let mut waiting = subscribe(&connection, &handle).await?;
    let mut wanted: HashMap<&str, Variant<'_>> = HashMap::new();
    wanted.insert(
        "description",
        Variant::from("gremLAN kill switch: disconnect everyone and stop receiving"),
    );
    if let Some(trigger) = trigger {
        wanted.insert("preferred_trigger", Variant::from(trigger));
    }
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    let _: OwnedObjectPath = shortcuts
        .call(
            "BindShortcuts",
            &(&session, vec![(KILL_SWITCH, wanted)], "", options),
        )
        .await?;
    let results = answer(&mut waiting, "BindShortcuts").await?;
    let bound = bound_keys(&results).unwrap_or_else(|| "as set in the desktop".into());
    if let Some(ready) = ready.take() {
        ready(Ok(bound));
    }

    while let Some(message) = next(&mut presses).await {
        let Ok((from, id, _, _)) =
            message
                .body()
                .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
        else {
            continue; // one bad signal doesn't stop the hotkey
        };
        if from == session && id == KILL_SWITCH {
            pressed();
        }
    }
    Err(failure("the desktop stopped sending the hotkey"))
}

/// The keys the desktop says it bound (`trigger_description`), if it says.
fn bound_keys(results: &HashMap<String, OwnedVariant>) -> Option<String> {
    let bound: Vec<(String, HashMap<String, OwnedVariant>)> =
        results.get("shortcuts")?.clone().try_into().ok()?;
    let (_, details) = bound.into_iter().find(|(id, _)| id == KILL_SWITCH)?;
    let text: String = details
        .get("trigger_description")?
        .clone()
        .try_into()
        .ok()?;
    (!text.is_empty()).then_some(text)
}

async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// A fresh token for a portal request or session (letters, digits and `_` only).
fn token() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    format!(
        "gremlan_hotkey_{}_{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    )
}

fn failure(message: impl Into<String>) -> zbus::Error {
    zbus::Error::Failure(message.into())
}

/// A portal request: subscribe to its `Response` before calling, or the answer can be missed.
async fn subscribe(connection: &Connection, token: &str) -> zbus::Result<SignalStream<'static>> {
    let sender = connection
        .unique_name()
        .ok_or_else(|| failure("no bus name"))?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let request = Proxy::new(connection, DEST, path, "org.freedesktop.portal.Request").await?;
    request.receive_signal("Response").await
}

/// The request's results if the user (or portal) said yes.
async fn answer(
    stream: &mut SignalStream<'static>,
    step: &str,
) -> zbus::Result<HashMap<String, OwnedVariant>> {
    let message = next(stream)
        .await
        .ok_or_else(|| failure(format!("{step}: no answer")))?;
    let (code, results): (u32, HashMap<String, OwnedVariant>) = message.body().deserialize()?;
    match code {
        0 => Ok(results),
        1 => Err(failure(format!("{step}: refused in the dialog"))),
        _ => Err(failure(format!("{step}: failed (code {code})"))),
    }
}
