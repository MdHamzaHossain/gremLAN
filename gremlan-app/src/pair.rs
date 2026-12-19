//! Pairing from the window: the same `gremlan::pairing` the terminal runs (D-77), with its
//! questions shown on the page instead of printed. Anything but a clear yes is a no: no answer in
//! time, an answer to a question already gone, or a word that isn't one of the choices.

use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

use gremlan::config;
use gremlan::pairing::{self, FolderAccess, PairingQuestions, PAIRING_TIMEOUT};
use serde::Serialize;

use crate::lock;

/// A question for the person at this machine.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// answers name the question, so a second click can't answer the next one
    pub id: u64,
    /// `code`, `input`, `clipboard-in`, `clipboard-out` or `folder`
    pub kind: &'static str,
    /// the other device's name, checked by the trust store before it gets here
    pub name: String,
    /// the six digits, for `code`
    pub code: String,
}

/// What the page shows.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub busy: bool,
    pub question: Option<Question>,
    /// how the last try ended: the paired device's name, or why not
    pub paired: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    view: View,
    answer: Option<mpsc::Sender<String>>,
    last_id: u64,
}

/// One pairing at a time.
#[derive(Default, Clone)]
pub struct Pairing(Arc<Mutex<State>>);

impl Pairing {
    /// Wait at `on` for the other device to connect (`gremlan pair --listen`).
    pub fn listen(&self, dir: &Path, on: SocketAddr) -> Result<(), String> {
        self.begin(dir, move |session, dir| {
            let listener = TcpListener::bind(on)
                .map_err(|e| format!("cannot listen on port {}: {e}", on.port()))?;
            session.run(&dir, |key, name, store, questions| {
                pairing::listen(listener, key, name, store, questions)
            })
        })
    }

    /// Connect to a device that is waiting (`gremlan pair <address>`).
    pub fn connect(&self, dir: &Path, host: &str, port: u16) -> Result<(), String> {
        let host = host.trim().to_owned();
        if host.is_empty() {
            return Err("give the other device's address".into());
        }
        self.begin(dir, move |session, dir| {
            let address: SocketAddr = (host.as_str(), port)
                .to_socket_addrs()
                .map_err(|e| format!("cannot find {host}: {e}"))?
                .next()
                .ok_or_else(|| format!("cannot find {host}"))?;
            session.run(&dir, |key, name, store, questions| {
                pairing::connect(address, key, name, store, questions)
            })
        })
    }

    pub fn view(&self) -> View {
        lock(&self.0).view.clone()
    }

    /// Answer question `id`: `yes`, or for the folder `read` or `modify`. Anything else is no.
    pub fn answer(&self, id: u64, value: &str) -> Result<(), String> {
        let mut state = lock(&self.0);
        if state.view.question.as_ref().map(|q| q.id) != Some(id) {
            return Err("that question is no longer asked".into());
        }
        state.view.question = None;
        let answer = state.answer.take().ok_or("nothing is being asked")?;
        answer
            .send(value.to_owned())
            .map_err(|_| "that question is no longer asked".into())
    }

    fn begin(
        &self,
        dir: &Path,
        work: impl FnOnce(&Self, PathBuf) -> Result<String, String> + Send + 'static,
    ) -> Result<(), String> {
        let mut state = lock(&self.0);
        if state.view.busy {
            return Err("already pairing; finish that first".into());
        }
        state.view = View {
            busy: true,
            ..View::default()
        };
        drop(state);
        let (session, dir) = (self.clone(), dir.to_owned());
        std::thread::spawn(move || {
            let result = work(&session, dir);
            let mut state = lock(&session.0);
            state.answer = None;
            state.view = match result {
                Ok(name) => View {
                    paired: Some(name),
                    ..View::default()
                },
                Err(error) => View {
                    error: Some(error),
                    ..View::default()
                },
            };
        });
        Ok(())
    }

    fn run(
        &self,
        dir: &Path,
        pair: impl FnOnce(
            &gremlan_trust::DeviceKey,
            &str,
            &mut gremlan_trust::TrustStore,
            &dyn PairingQuestions,
        ) -> Result<pairing::Paired, String>,
    ) -> Result<String, String> {
        let key = config::load_or_create_key(dir)?;
        let mut store = config::load_store(dir)?;
        let paired = pair(&key, &config::default_name(), &mut store, self)?;
        config::save_store(dir, &store)?;
        Ok(paired.name)
    }

    /// Show a question and wait for its answer; `None` if none came in time.
    fn ask(&self, kind: &'static str, name: &str, code: &str) -> Option<String> {
        let (answer, answered) = mpsc::channel();
        {
            let mut state = lock(&self.0);
            state.last_id += 1;
            state.answer = Some(answer);
            state.view.question = Some(Question {
                id: state.last_id,
                kind,
                name: name.to_owned(),
                code: code.to_owned(),
            });
        }
        let got = answered.recv_timeout(PAIRING_TIMEOUT).ok();
        if got.is_none() {
            let mut state = lock(&self.0);
            state.answer = None;
            state.view.question = None;
        }
        got
    }

    fn yes(&self, kind: &'static str, name: &str, code: &str) -> bool {
        self.ask(kind, name, code).as_deref() == Some("yes")
    }
}

impl PairingQuestions for Pairing {
    fn codes_match(&self, code: &str, their_name: &str) -> bool {
        self.yes("code", their_name, code)
    }
    fn allow_input(&self, their_name: &str) -> bool {
        self.yes("input", their_name, "")
    }
    fn allow_clipboard_in(&self, their_name: &str) -> bool {
        self.yes("clipboard-in", their_name, "")
    }
    fn allow_clipboard_out(&self, their_name: &str) -> bool {
        self.yes("clipboard-out", their_name, "")
    }
    fn folder_access(&self, their_name: &str) -> FolderAccess {
        match self.ask("folder", their_name, "").as_deref() {
            Some("read") => FolderAccess::Read,
            Some("modify") => FolderAccess::Modify,
            _ => FolderAccess::None,
        }
    }
}
