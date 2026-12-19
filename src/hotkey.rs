//! A hotkey this machine's own keyboard can press, whatever the OS. The `shortcut` module of
//! each OS registers them.

use std::sync::mpsc::sync_channel;

/// One hotkey to register.
pub struct Hotkey {
    /// the name the desktop remembers it by
    pub id: &'static str,
    /// what it does, shown by the desktop
    pub description: &'static str,
    /// the keys, from `settings::portal_trigger`; the desktop may bind others
    pub trigger: Option<String>,
    /// called once: the keys that were bound, or why there is no hotkey
    pub ready: Box<dyn FnOnce(Result<String, String>) + Send>,
    /// called on each press, on the one thread all hotkeys share: it must return at once
    pub pressed: Box<dyn Fn() + Send>,
}

/// Run `work` on a thread of its own each time the result is called, so a slow action (reading
/// a clipboard can take seconds) never delays the kill switch. While it runs, one more press
/// waits and any others are dropped.
pub fn in_background(work: impl Fn() + Send + 'static) -> Box<dyn Fn() + Send> {
    let (press, presses) = sync_channel::<()>(1);
    std::thread::spawn(move || presses.iter().for_each(|()| work()));
    Box::new(move || {
        let _ = press.try_send(());
    })
}
