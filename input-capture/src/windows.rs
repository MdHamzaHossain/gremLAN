//! Windows capture through low-level keyboard and mouse hooks (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`).
//!
//! The hooks run on their own thread with a message loop, as Windows requires. While the pointer
//! is on this machine every event passes through untouched; `Crossing` watches the cursor. Once
//! it crosses, events are swallowed here and sent on the channel as `gremlan_proto::Event`s, and
//! the cursor is parked in the middle of the main screen so moves are never cut short by an edge.
//!
//! Safety rules this file keeps:
//! - Input always comes back here: on the hotkey, on `release()`, when the receiver of the
//!   channel goes away, and when `WindowsCapture` is dropped (the hooks are removed).
//! - The kill switch brings input back and from then on lets everything through, until the
//!   owner (who polls `kill_switch_pressed`) closes the connection (D-34). It is checked before
//!   the hotkey, so it works whatever the hotkey is.
//! - The clipboard shortcut only reports `Action::ShareClipboard` (D-36); the owner decides.
//! - A key or button pressed here is released here, even if the pointer crossed in between, so
//!   nothing sticks on this machine. Keys held on the remote side get `ReleaseAll` on return.
//! - Injected events (from other software, or from us) are never forwarded.
//! - While this PC is locked, input stays here and nothing crosses (D-64): Windows' lock screen
//!   still feeds the mouse hook. The hook thread asks Windows every `LOCK_POLL`; if it can't
//!   tell, it counts as locked.
//! - The hook functions only update state and send on a channel, so they stay fast: Windows
//!   silently removes a low-level hook that is too slow.
//!
//! Ideas, see PROVENANCE.md: low-level hooks on a dedicated thread that swallow events while
//! forwarding them (Lan Mouse); parking the cursor at the screen centre and reading moves as
//! offsets from it (Synergy lineage, now Deskflow; idea only, D-3). Code is our own.

use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use gremlan_proto::{Axis, Edge, Event, State, MAX_MOTION_DELTA, MAX_SCROLL};
use windows_sys::Win32::Foundation::{GetLastError, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, GetSystemMetrics, KillTimer, PeekMessageW, PostThreadMessageW,
    SetCursorPos, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_EXTENDED, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, SM_CXSCREEN,
    SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_XBUTTONDOWN,
    WM_XBUTTONUP, XBUTTON1, XBUTTON2,
};

use crate::crossing::{Crossing, Focus, HoldKeys, Rect, Transition};
use crate::error::CaptureError;
use crate::hotkey::Hotkey;
use crate::ownership::{Ownership, Route};
use crate::scancode::windows_to_evdev;

/// Thread message asking the hook thread to bring input back to this machine.
const WM_GREMLAN_RELEASE: u32 = WM_APP + 1;
/// wparam 1 pauses crossing, 0 resumes it (`WindowsCapture::pause_crossing`)
const WM_GREMLAN_PAUSE: u32 = WM_APP + 2;

/// How often the hook thread asks whether this PC is locked (D-64).
const LOCK_POLL_MS: u32 = 200;

// evdev button codes (linux/input-event-codes.h)
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;

/// A running capture. Dropping it removes the hooks and returns input to this machine.
/// Something the user asked for with a shortcut, for the owner of the capture to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// the clipboard shortcut: share the clipboard of the machine the pointer is on
    ShareClipboard { on_remote: bool },
}

pub struct WindowsCapture {
    thread_id: u32,
    events: Receiver<Event>,
    actions: Receiver<Action>,
    thread: Option<JoinHandle<()>>,
    killed: Arc<AtomicBool>,
}

/// What the hook thread needs to start.
struct Setup {
    remote: Rect,
    exit_edge: Edge,
    hotkey: Hotkey,
    kill: Hotkey,
    clipboard: Hotkey,
    hold: HoldKeys,
    killed: Arc<AtomicBool>,
    actions: Sender<Action>,
}

impl WindowsCapture {
    /// Install the hooks. `remote` is the remote screen size, `exit_edge` the edge of this
    /// desktop that leads to it, `hold` the keys each side's edge needs held (none: on touch),
    /// `kill` the kill switch, `clipboard` the clipboard shortcut.
    pub fn start(
        remote: Rect,
        exit_edge: Edge,
        hotkey: Hotkey,
        kill: Hotkey,
        clipboard: Hotkey,
        hold: HoldKeys,
    ) -> Result<Self, CaptureError> {
        let (event_tx, event_rx) = mpsc::channel();
        let (action_tx, action_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let killed = Arc::new(AtomicBool::new(false));
        let setup = Setup {
            remote,
            exit_edge,
            hotkey,
            kill,
            clipboard,
            hold,
            killed: Arc::clone(&killed),
            actions: action_tx,
        };
        let thread = std::thread::Builder::new()
            .name("gremlan-capture".into())
            .spawn(move || run_hook_thread(setup, event_tx, ready_tx))
            .map_err(|e| CaptureError::Thread(e.to_string()))?;
        let thread_id = ready_rx
            .recv()
            .map_err(|_| CaptureError::Thread("exited before it was ready".into()))??;
        Ok(Self {
            thread_id,
            events: event_rx,
            actions: action_rx,
            thread: Some(thread),
            killed,
        })
    }

    /// What the user asked for with a shortcut, in order.
    pub fn actions(&self) -> &Receiver<Action> {
        &self.actions
    }

    /// True once the kill switch was pressed. Input is already back here, and the final
    /// `ReleaseAll` and `Leave` are waiting in `events`; send them, then close the connection.
    pub fn kill_switch_pressed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }

    /// Captured events to send to the remote machine, in order.
    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    /// Bring input back to this machine now (connection lost, grant expired). Safe to call at
    /// any time; does nothing if input is already here.
    pub fn release(&self) {
        // SAFETY: plain message post to a thread id we own; fails harmlessly if it has exited.
        unsafe { PostThreadMessageW(self.thread_id, WM_GREMLAN_RELEASE, 0, 0) };
    }

    /// Stop (or resume) crossing to the remote machine, by edge or hotkey, while it won't take
    /// input (its grant ran out and its user is being asked, D-58). Doesn't bring input back:
    /// call `release` for that.
    pub fn pause_crossing(&self, paused: bool) {
        // SAFETY: as in `release`.
        unsafe { PostThreadMessageW(self.thread_id, WM_GREMLAN_PAUSE, usize::from(paused), 0) };
    }
}

impl Drop for WindowsCapture {
    fn drop(&mut self) {
        // SAFETY: as in `release`. WM_QUIT ends the message loop, which removes the hooks.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// ---------------- hook thread

thread_local! {
    /// State for the hook functions. Windows calls them on the thread that installed the hooks,
    /// so a thread-local is enough and no locking is needed.
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn run_hook_thread(setup: Setup, events: Sender<Event>, ready: Sender<Result<u32, CaptureError>>) {
    let Setup {
        remote,
        exit_edge,
        hotkey,
        kill,
        clipboard,
        hold,
        killed,
        actions,
    } = setup;
    // SAFETY: all calls below are plain Win32 calls on this thread with valid arguments; the
    // hook functions are `extern "system"` with the signature Windows expects.
    unsafe {
        // Physical pixels, so hook positions and screen sizes agree on scaled displays.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let local = Rect {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            right: GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        };
        let park = (
            GetSystemMetrics(SM_CXSCREEN) / 2,
            GetSystemMetrics(SM_CYSCREEN) / 2,
        );
        let Some(crossing) =
            Crossing::new(local, remote, exit_edge).map(|c| c.with_hold_keys(&hold))
        else {
            let _ = ready.send(Err(CaptureError::InvalidScreen { local, remote }));
            return;
        };
        STATE.with(|state| {
            *state.borrow_mut() = Some(HookState {
                crossing,
                hotkey,
                kill,
                clipboard,
                actions,
                killed,
                ownership: Ownership::new(),
                locked: false,
                events,
                park,
            })
        });

        let module = GetModuleHandleW(std::ptr::null());
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
        if keyboard.is_null() {
            let _ = ready.send(Err(CaptureError::HookFailed {
                hook: "keyboard",
                code: GetLastError(),
            }));
            return;
        }
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
        if mouse.is_null() {
            let code = GetLastError();
            UnhookWindowsHookEx(keyboard);
            let _ = ready.send(Err(CaptureError::HookFailed {
                hook: "mouse",
                code,
            }));
            return;
        }

        // Create this thread's message queue before anyone posts to it.
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        let _ = ready.send(Ok(GetCurrentThreadId()));

        // With no window, the timer posts WM_TIMER to this thread's queue.
        with_state(|state| state.on_lock(is_locked()));
        let timer = SetTimer(null_mut(), 0, LOCK_POLL_MS, None);

        // GetMessageW returns 0 on WM_QUIT and -1 on error; both end the loop.
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER && msg.hwnd.is_null() {
                with_state(|state| state.on_lock(is_locked()));
            } else if msg.message == WM_GREMLAN_RELEASE {
                with_state(|state| state.force_local());
            } else if msg.message == WM_GREMLAN_PAUSE {
                with_state(|state| state.crossing.set_paused(msg.wParam != 0));
            }
        }

        if timer != 0 {
            KillTimer(null_mut(), timer);
        }
        with_state(|state| state.force_local());
        unhook(keyboard);
        unhook(mouse);
    }
}

/// Whether this PC's session is locked (D-64). If Windows can't say, it counts as locked
/// (fail closed), and that is reported once.
pub fn is_locked() -> bool {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    match session_locked() {
        Ok(locked) => locked,
        Err(code) => {
            if !REPORTED.swap(true, Ordering::SeqCst) {
                eprintln!("cannot tell whether this PC is locked (error {code}); not crossing");
            }
            true
        }
    }
}

fn session_locked() -> Result<bool, u32> {
    let mut buffer = null_mut();
    let mut bytes = 0u32;
    // SAFETY: Windows allocates the buffer; it is read only if the call succeeded and it is big
    // enough, and freed once with WTSFreeMemory.
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        ) == 0
        {
            return Err(GetLastError());
        }
        let result = if buffer.is_null() || (bytes as usize) < std::mem::size_of::<WTSINFOEXW>() {
            Err(0)
        } else {
            let info = &*(buffer as *const WTSINFOEXW);
            if info.Level != 1 {
                Err(0)
            } else {
                // Windows 7 had these the other way round; gremLAN needs 10 or later.
                Ok(info.Data.WTSInfoExLevel1.SessionFlags as u32 != WTS_SESSIONSTATE_UNLOCK)
            }
        };
        WTSFreeMemory(buffer.cast());
        result
    }
}

unsafe fn unhook(hook: HHOOK) {
    // SAFETY: `hook` came from SetWindowsHookExW on this thread and is removed once.
    unsafe { UnhookWindowsHookEx(hook) };
}

/// Run `f` on the hook state. Returns `None` (and the event passes through) if the state is
/// missing or already borrowed, so a re-entrant call can never panic inside a hook.
fn with_state<T>(f: impl FnOnce(&mut HookState) -> T) -> Option<T> {
    STATE.with(|state| {
        let mut guard = state.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Negative code: Windows says pass it on without looking.
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL with code >= 0, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.flags & LLKHF_INJECTED == 0
            && with_state(|s| s.on_key(wparam as u32, info)) == Some(true)
        {
            return 1;
        }
    }
    // SAFETY: forwarding the same arguments Windows gave us.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_MOUSE_LL with code >= 0, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if info.flags & LLMHF_INJECTED == 0
            && with_state(|s| s.on_mouse(wparam as u32, info)) == Some(true)
        {
            return 1;
        }
    }
    // SAFETY: as above.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

// ---------------- what the hooks decide

struct HookState {
    crossing: Crossing,
    hotkey: Hotkey,
    kill: Hotkey,
    clipboard: Hotkey,
    actions: Sender<Action>,
    /// set by the kill switch; from then on every event passes through untouched
    killed: Arc<AtomicBool>,
    events: Sender<Event>,
    /// which machine each held key and button belongs to
    ownership: Ownership,
    /// where the cursor waits while input goes to the remote machine
    park: (i32, i32),
    /// this PC was locked at the last check (D-64)
    locked: bool,
}

impl HookState {
    /// Returns true to swallow the event (it went to the remote machine).
    fn on_key(&mut self, message: u32, info: &KBDLLHOOKSTRUCT) -> bool {
        if self.killed.load(Ordering::SeqCst) {
            return false;
        }
        let state = match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => State::Pressed,
            WM_KEYUP | WM_SYSKEYUP => State::Released,
            _ => return false,
        };
        let extended = info.flags & LLKHF_EXTENDED != 0;
        let Some(key) = windows_to_evdev(info.scanCode as u16, extended, info.vkCode as u16) else {
            // Unknown key: fine to pass here, but never leak it here while the user is typing
            // on the other machine.
            return self.crossing.focus() == Focus::Remote;
        };

        self.crossing.on_key(key, state);
        if self.kill.on_key(key, state) {
            // Queue ReleaseAll and Leave first, then tell the owner.
            self.force_local();
            self.killed.store(true, Ordering::SeqCst);
            return true;
        }
        if self.clipboard.on_key(key, state) {
            self.ownership.taken(key);
            let on_remote = self.crossing.focus() == Focus::Remote;
            let _ = self.actions.send(Action::ShareClipboard { on_remote });
            return true;
        }
        if self.hotkey.on_key(key, state) {
            self.ownership.taken(key);
            if let Some(transition) = self.crossing.on_hotkey() {
                self.apply(transition);
            }
            return true;
        }

        self.route(key, state, Event::Key { key, state })
    }

    /// Returns true to swallow the event.
    fn on_mouse(&mut self, message: u32, info: &MSLLHOOKSTRUCT) -> bool {
        if self.killed.load(Ordering::SeqCst) {
            return false;
        }
        if message == WM_MOUSEMOVE {
            return self.on_move(info.pt.x, info.pt.y);
        }
        if message == WM_MOUSEWHEEL || message == WM_MOUSEHWHEEL {
            if self.crossing.focus() == Focus::Local {
                return false;
            }
            // High word of mouseData is the signed wheel delta, 120 per notch. Positive is away
            // from the user (up) and right, as in Linux REL_WHEEL and REL_HWHEEL.
            // A free-spinning wheel can report more than the protocol allows in one event; clamp
            // rather than have the event refused (Puku, reviews/puku-proto-decoder.md P3).
            let value =
                i32::from((info.mouseData >> 16) as u16 as i16).clamp(-MAX_SCROLL, MAX_SCROLL);
            let axis = if message == WM_MOUSEWHEEL {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            self.send(Event::Scroll { axis, value });
            return true;
        }
        let Some((button, state)) = button_of(message, info.mouseData) else {
            return false;
        };
        self.route(button, state, Event::Button { button, state })
    }

    /// Send a key or button event where `Ownership` says. Returns true to swallow it here.
    fn route(&mut self, code: u16, state: State, event: Event) -> bool {
        match self.ownership.route(code, state, self.crossing.focus()) {
            Route::Local => false,
            Route::Swallow => true,
            Route::Remote => {
                self.send(event);
                true
            }
        }
    }

    fn on_move(&mut self, x: i32, y: i32) -> bool {
        match self.crossing.focus() {
            Focus::Local => match self.crossing.on_local_position(x, y) {
                Some(transition) => {
                    self.apply(transition);
                    true
                }
                None => false,
            },
            Focus::Remote => {
                // Clamp so the estimate and what is sent never disagree (puku-proto-decoder P4).
                let dx = f64::from(x - self.park.0).clamp(-MAX_MOTION_DELTA, MAX_MOTION_DELTA);
                let dy = f64::from(y - self.park.1).clamp(-MAX_MOTION_DELTA, MAX_MOTION_DELTA);
                if dx == 0.0 && dy == 0.0 {
                    return true;
                }
                match self.crossing.on_remote_motion(dx, dy) {
                    Some(transition) => self.apply(transition),
                    None => self.send(Event::Motion { dx, dy }),
                }
                true
            }
        }
    }

    fn apply(&mut self, transition: Transition) {
        match transition {
            Transition::ToRemote { edge } => {
                self.send(Event::Enter { edge });
                // `send` returns input here if nobody is listening; don't park it then.
                if self.crossing.focus() == Focus::Remote {
                    // SAFETY: plain Win32 call.
                    unsafe { SetCursorPos(self.park.0, self.park.1) };
                }
            }
            Transition::ToLocal { x, y } => {
                self.send(Event::ReleaseAll);
                self.send(Event::Leave);
                // SAFETY: plain Win32 call.
                unsafe { SetCursorPos(x, y) };
            }
        }
    }

    /// The lock state, every `LOCK_POLL_MS` (D-64). On a change, keys may have been missed (the
    /// lock screen gets the keyboard), so held keys are forgotten; locking brings input back.
    fn on_lock(&mut self, locked: bool) {
        if locked == self.locked {
            return;
        }
        self.locked = locked;
        self.hotkey.reset();
        self.kill.reset();
        self.clipboard.reset();
        self.crossing.reset_keys();
        self.ownership.reset();
        if let Some(transition) = self.crossing.set_locked(locked) {
            self.apply(transition);
        }
    }

    /// Bring input back without being asked by the user: release request, shutdown, or nobody
    /// is listening any more.
    fn force_local(&mut self) {
        self.hotkey.reset();
        self.kill.reset();
        self.clipboard.reset();
        self.crossing.reset_keys();
        self.ownership.reset();
        if let Some(Transition::ToLocal { x, y }) = self.crossing.on_disconnect() {
            let _ = self.events.send(Event::ReleaseAll);
            let _ = self.events.send(Event::Leave);
            // SAFETY: plain Win32 call.
            unsafe { SetCursorPos(x, y) };
        }
    }

    fn send(&mut self, event: Event) {
        if self.events.send(event).is_err() {
            // The receiver is gone: never keep swallowing input that goes nowhere.
            self.force_local();
        }
    }
}

/// The evdev button and state for a Windows mouse button message.
fn button_of(message: u32, mouse_data: u32) -> Option<(u16, State)> {
    let x_button = || match (mouse_data >> 16) as u16 {
        XBUTTON1 => Some(BTN_SIDE),
        XBUTTON2 => Some(BTN_EXTRA),
        _ => None,
    };
    match message {
        WM_LBUTTONDOWN => Some((BTN_LEFT, State::Pressed)),
        WM_LBUTTONUP => Some((BTN_LEFT, State::Released)),
        WM_RBUTTONDOWN => Some((BTN_RIGHT, State::Pressed)),
        WM_RBUTTONUP => Some((BTN_RIGHT, State::Released)),
        WM_MBUTTONDOWN => Some((BTN_MIDDLE, State::Pressed)),
        WM_MBUTTONUP => Some((BTN_MIDDLE, State::Released)),
        WM_XBUTTONDOWN => x_button().map(|b| (b, State::Pressed)),
        WM_XBUTTONUP => x_button().map(|b| (b, State::Released)),
        _ => None,
    }
}
