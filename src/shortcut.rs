//! This machine's own hotkeys (kill switch D-73, clipboard D-98), through the desktop's global
//! shortcuts portal
//! (`org.freedesktop.portal.GlobalShortcuts`, GNOME 48 and later; both laptops have version 1).
//! On Wayland a program can't watch the keyboard itself, so the desktop does it and sends
//! `Activated` when the keys are pressed. The desktop may ask the user once to allow the
//! shortcut, and the user may pick other keys there.
//!
//! Keys typed by a controlling PC arrive through uinput like any keyboard, so it could press
//! these too. The PC never forwards its own kill switch (`Ownership::taken`, D-65), and one that
//! typed it would only cut itself off; the clipboard hotkey sends only to devices allowed to
//! receive this clipboard.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use zbus::export::futures_core::Stream;
use zbus::proxy::SignalStream;
use zbus::{block_on, Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use crate::hotkey::Hotkey;

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

/// A hotkey's id, description and preferred keys.
type Wanted = (&'static str, &'static str, Option<String>);
type Pressed = (&'static str, Box<dyn Fn() + Send>);
type Ready = Box<dyn FnOnce(Result<String, String>) + Send>;
type Shortcuts = Vec<(String, HashMap<String, OwnedVariant>)>;

/// Ask the desktop for `hotkeys`, all in one dialog, and call each one's `pressed` when it is
/// pressed, on one thread of their own. Each `ready` is called once: `Ok` with the keys the
/// desktop bound, or `Err` with why there is no hotkey (the terminal's commands still work).
pub fn watch(hotkeys: Vec<Hotkey>) {
    let spawned = std::thread::Builder::new()
        .name("gremlan-hotkey".into())
        .spawn(move || {
            let mut waiting = Vec::new();
            let mut wanted = Vec::new();
            let mut pressed = Vec::new();
            for hotkey in hotkeys {
                waiting.push((hotkey.id, hotkey.ready));
                wanted.push((hotkey.id, hotkey.description, hotkey.trigger));
                pressed.push((hotkey.id, hotkey.pressed));
            }
            if let Err(error) = block_on(run(&wanted, &mut waiting, &pressed)) {
                for (_, ready) in waiting {
                    ready(Err(error.to_string()));
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("no hotkeys: {error}");
    }
}

async fn run(
    wanted: &[Wanted],
    ready: &mut Vec<(&'static str, Ready)>,
    pressed: &[Pressed],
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
    let asked: Vec<(&str, HashMap<&str, Variant<'_>>)> = wanted
        .iter()
        .map(|(id, description, trigger)| {
            let mut details = HashMap::from([("description", Variant::from(*description))]);
            if let Some(trigger) = trigger {
                details.insert("preferred_trigger", Variant::from(trigger.as_str()));
            }
            (*id, details)
        })
        .collect();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    let _: OwnedObjectPath = shortcuts
        .call("BindShortcuts", &(&session, asked, "", options))
        .await?;
    let results = answer(&mut waiting, "BindShortcuts").await?;
    for (id, ready) in ready.drain(..) {
        ready(Ok(
            bound_keys(&results, id).unwrap_or_else(|| "as set in the desktop".into())
        ));
    }

    while let Some(message) = next(&mut presses).await {
        let Ok((from, id, _, _)) =
            message
                .body()
                .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>)>()
        else {
            continue; // one bad signal doesn't stop the hotkey
        };
        if from != session {
            continue;
        }
        for (_, pressed) in pressed.iter().filter(|(ours, _)| *ours == id) {
            pressed();
        }
    }
    Err(failure("the desktop stopped sending the hotkeys"))
}

/// The keys the desktop says it bound for `wanted` (`trigger_description`), if it says.
fn bound_keys(results: &HashMap<String, OwnedVariant>, wanted: &str) -> Option<String> {
    let bound: Shortcuts = results.get("shortcuts")?.clone().try_into().ok()?;
    let (_, details) = bound.into_iter().find(|(id, _)| id == wanted)?;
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
