//! The Linux clipboard through the desktop portal (D-36): a RemoteDesktop session with no
//! devices (`types 0`) and the Clipboard interface. Works on GNOME's Wayland, which offers no
//! other way for a background program to use the clipboard. Proven by the probe in
//! docs/TEST_MATRIX.md.
//!
//! Setting up asks the user in GNOME's own dialog. The portal can return a restore token so
//! later starts skip the dialog; the caller saves it privately and passes it back. GNOME 50
//! returns none for a clipboard-only session: its backend saves a session only if it has
//! devices or screen-cast streams (xdg-desktop-portal-gnome 50.0, `remotedesktop.c`,
//! `serialize_session_as_restore_data`). So today GNOME asks on every start; the token code is
//! kept for desktops that do return one.
//!
//! A thread (`serve`) answers paste requests for text this machine offered, and follows who
//! owns the clipboard and what formats they offer. `read` uses that to skip secret copies
//! without reading them (`offer::is_secret`).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gremlan_proto::MAX_CLIPBOARD_BYTES;
use zbus::export::futures_core::Stream;
use zbus::proxy::SignalStream;
use zbus::{block_on, Connection, OwnedFd, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use crate::offer::{is_secret, is_text_format, text_format, SECRET_FORMAT, TEXT_FORMATS};
use crate::pipe::{read_patiently, write_patiently};
use crate::{Clipboard, Copied};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const CLIPBOARD: &str = "org.freedesktop.portal.Clipboard";

/// How long the other program may take to hand over (or take) the text.
const READ_LIMIT: Duration = Duration::from_secs(2);

/// Keep the permission until the user revokes it (portal `persist_mode` 2).
const PERSIST_UNTIL_REVOKED: u32 = 2;

pub struct PortalClipboard {
    clipboard: Proxy<'static>,
    session: OwnedObjectPath,
    offer: Arc<Mutex<Offer>>,
    // Closing the connection closes the session.
    _connection: Connection,
}

/// What the clipboard holds, as far as this machine knows.
#[derive(Debug, Default)]
struct Offer {
    /// this machine owns the clipboard (it last wrote it)
    ours: bool,
    /// the text this machine offers, while `ours`
    text: Option<String>,
    /// the formats the current owner offers; `None` until the first change is seen
    formats: Option<Vec<String>>,
}

/// A started portal clipboard and the token that skips the dialog next time, if the portal
/// gave one.
pub struct Started {
    pub clipboard: PortalClipboard,
    pub restore_token: Option<String>,
}

impl PortalClipboard {
    /// Set up the session. Without a valid `restore_token` this waits for the user to answer
    /// GNOME's dialog.
    pub fn start(restore_token: Option<&str>) -> Result<Started, String> {
        block_on(start(restore_token)).map_err(|e| format!("clipboard portal: {e}"))
    }

    /// The bytes of `format`, at most one more than the clipboard limit.
    fn read_format(&self, format: &str) -> Result<Vec<u8>, String> {
        let fd: OwnedFd = block_on(
            self.clipboard
                .call("SelectionRead", &(&self.session, format)),
        )
        .map_err(|e| e.to_string())?;
        let file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
        // The copying program writes into a non-blocking pipe, maybe not yet (pipe.rs).
        read_patiently(file, MAX_CLIPBOARD_BYTES, READ_LIMIT).map_err(|e| e.to_string())
    }
}

impl Clipboard for PortalClipboard {
    fn read(&mut self) -> Result<Copied, String> {
        let (ours, text, formats) = {
            let offer = self.offer.lock().unwrap_or_else(|p| p.into_inner());
            (offer.ours, offer.text.clone(), offer.formats.clone())
        };
        if ours {
            return Ok(Copied {
                text,
                ..Copied::default()
            });
        }
        let (secret, format) = match &formats {
            Some(offered) => (is_secret(offered), text_format(offered).map(str::to_owned)),
            // A copy from before this session started: ask for the mark directly. Any answer
            // means the mark is there: presence is enough, as in `is_secret` (review
            // 2026-12-16, Puku C-3).
            None => (
                self.read_format(SECRET_FORMAT).is_ok(),
                Some(TEXT_FORMATS[0].to_owned()),
            ),
        };
        if secret {
            return Ok(Copied {
                sensitive: true,
                ..Copied::default()
            });
        }
        let text = match (format, &formats) {
            (Some(format), Some(_)) => {
                Some(String::from_utf8_lossy(&self.read_format(&format)?).into_owned())
            }
            // Nothing seen copied since this session started: the portal can only be asked, and
            // with nothing on the clipboard it answers with an error. That is "empty", not "could
            // not be read" (Hamza, 2026-12-16).
            (Some(format), None) => self
                .read_format(&format)
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
            (None, _) => None,
        };
        Ok(Copied {
            text,
            ..Copied::default()
        })
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        {
            // We know what we now offer: don't wait for the portal's owner-changed signal, or a
            // read in between sees the previous owner's formats (review 2026-12-16, Puku M-3).
            let mut offer = self.offer.lock().unwrap_or_else(|p| p.into_inner());
            offer.text = Some(text.to_owned());
            offer.ours = true;
            offer.formats = Some(TEXT_FORMATS.iter().map(|f| f.to_string()).collect());
        }
        let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
        options.insert("mime_types", Variant::from(TEXT_FORMATS.to_vec()));
        block_on(
            self.clipboard
                .call::<_, _, ()>("SetSelection", &(&self.session, options)),
        )
        .map_err(|e| e.to_string())
    }
}

async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// A fresh token for a portal request or session (letters, digits and `_` only).
fn token() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    format!(
        "gremlan_{}_{}",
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

async fn start(restore_token: Option<&str>) -> zbus::Result<Started> {
    let connection = Connection::session().await?;
    let remote = Proxy::new(&connection, DEST, PATH, REMOTE_DESKTOP).await?;
    let clipboard = Proxy::new(&connection, DEST, PATH, CLIPBOARD).await?;

    let handle = token();
    let mut waiting = subscribe(&connection, &handle).await?;
    let session_token = token();
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    options.insert(
        "session_handle_token",
        Variant::from(session_token.as_str()),
    );
    let _: OwnedObjectPath = remote.call("CreateSession", &(options,)).await?;
    let results = answer(&mut waiting, "CreateSession").await?;
    let session_text: String = results
        .get("session_handle")
        .cloned()
        .ok_or_else(|| failure("CreateSession: no session"))?
        .try_into()?;
    let session = OwnedObjectPath::try_from(session_text)?;

    let none: HashMap<&str, Variant<'_>> = HashMap::new();
    let _: () = clipboard
        .call("RequestClipboard", &(&session, none))
        .await?;

    let handle = token();
    let mut waiting = subscribe(&connection, &handle).await?;
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    options.insert("types", Variant::from(0u32));
    options.insert("persist_mode", Variant::from(PERSIST_UNTIL_REVOKED));
    if let Some(restore) = restore_token {
        options.insert("restore_token", Variant::from(restore));
    }
    let _: OwnedObjectPath = remote.call("SelectDevices", &(&session, options)).await?;
    answer(&mut waiting, "SelectDevices").await?;

    // Subscribe before Start, so no clipboard change after it is missed.
    let events = clipboard.receive_all_signals().await?;

    let handle = token();
    let mut waiting = subscribe(&connection, &handle).await?;
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle.as_str()));
    let _: OwnedObjectPath = remote.call("Start", &(&session, "", options)).await?;
    let results = answer(&mut waiting, "Start").await?;
    let enabled = results
        .get("clipboard_enabled")
        .and_then(|value| bool::try_from(value.clone()).ok())
        .unwrap_or(false);
    if !enabled {
        return Err(failure("Start: the clipboard was not allowed"));
    }
    let restore_token = results
        .get("restore_token")
        .and_then(|value| String::try_from(value.clone()).ok());

    let offer = Arc::new(Mutex::new(Offer::default()));
    std::thread::Builder::new()
        .name("gremlan-clipboard".into())
        .spawn({
            let (clipboard, session, offer) =
                (clipboard.clone(), session.clone(), Arc::clone(&offer));
            move || {
                if let Err(error) = block_on(serve(clipboard, session, offer, events)) {
                    eprintln!("clipboard portal stopped: {error}");
                }
            }
        })
        .map_err(|e| failure(e.to_string()))?;

    Ok(Started {
        clipboard: PortalClipboard {
            clipboard,
            session,
            offer,
            _connection: connection,
        },
        restore_token,
    })
}

/// Answer paste requests for our text; follow who owns the clipboard and what it offers.
///
/// One bad signal never stops this loop (review 2026-12-16, Puku C-2): if it stopped, the owner
/// and formats would freeze, and a later password copy could be read as plain text. Pastes are
/// served on their own threads (Puku C-1), so a program that never reads its pipe can't delay
/// the owner-changed signals behind it.
async fn serve(
    clipboard: Proxy<'static>,
    session: OwnedObjectPath,
    offer: Arc<Mutex<Offer>>,
    mut events: SignalStream<'static>,
) -> zbus::Result<()> {
    while let Some(message) = next(&mut events).await {
        let header = message.header();
        match header.member().map(|member| member.as_str()) {
            Some("SelectionTransfer") => {
                let Ok((from, format, serial)) = message
                    .body()
                    .deserialize::<(OwnedObjectPath, String, u32)>()
                else {
                    continue;
                };
                if from != session {
                    continue;
                }
                // Our text only for a text format (Puku M-2).
                let text = if is_text_format(&format) {
                    offer.lock().unwrap_or_else(|p| p.into_inner()).text.clone()
                } else {
                    None
                };
                let (clipboard, session) = (clipboard.clone(), session.clone());
                std::thread::spawn(move || {
                    if let Err(error) = block_on(transfer(&clipboard, &session, serial, text)) {
                        eprintln!("clipboard paste not served: {error}");
                    }
                });
            }
            Some("SelectionOwnerChanged") => {
                let Ok((from, options)) = message
                    .body()
                    .deserialize::<(OwnedObjectPath, HashMap<String, OwnedVariant>)>()
                else {
                    // Can't tell who owns it now: forget what we knew, so `read` asks afresh.
                    *offer.lock().unwrap_or_else(|p| p.into_inner()) = Offer::default();
                    continue;
                };
                if from != session {
                    continue;
                }
                let ours = options
                    .get("session_is_owner")
                    .and_then(|value| bool::try_from(value.clone()).ok())
                    .unwrap_or(false);
                let formats = options
                    .get("mime_types")
                    .and_then(|value| Vec::<String>::try_from(value.clone()).ok())
                    .unwrap_or_default();
                let mut offer = offer.lock().unwrap_or_else(|p| p.into_inner());
                offer.ours = ours;
                offer.formats = Some(formats);
                if !ours {
                    offer.text = None;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Hand our text to a program pasting it, or say we can't (`text` is `None`).
async fn transfer(
    clipboard: &Proxy<'static>,
    session: &OwnedObjectPath,
    serial: u32,
    text: Option<String>,
) -> zbus::Result<()> {
    let fd: OwnedFd = clipboard.call("SelectionWrite", &(session, serial)).await?;
    let mut file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
    let written =
        text.is_some_and(|text| write_patiently(&mut file, text.as_bytes(), READ_LIMIT).is_ok());
    drop(file);
    clipboard
        .call("SelectionWriteDone", &(session, serial, written))
        .await
}
