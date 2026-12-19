//! Linux capture through the desktop's InputCapture portal, with input arriving over libei
//! (D-89). Every decision is in `portal_crossing`; this file only talks to the desktop.
//!
//! The idea (the portal for barriers, libei for the events) is how Lan Mouse captures on GNOME
//! (see PROVENANCE.md); this code is written from the portal and libei documentation and the
//! `ashpd` and `reis` crates' own examples.
//!
//! One thread runs the portal session. The owner talks to it through `Order`s, checked every
//! `TICK`, and reads `events` and `actions`, as with the Windows hook.

use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use ashpd::desktop::input_capture::{
    Barrier, BarrierID, BarrierPosition, Capabilities, CreateSessionOptions, InputCapture,
    ReleaseOptions,
};
use ashpd::desktop::Session;
use futures_util::{select, StreamExt};
use gremlan_proto::{Edge, Event};
use reis::ei::{self, button::ButtonState, keyboard::KeyState};
use reis::event::{DeviceCapability, EiEvent};

use crate::controls::{Action, Capture, Shortcuts};
use crate::crossing::Rect;
use crate::error::CaptureError;
use crate::layout::ScreenId;
use crate::portal_crossing::{edge_barriers, Command, Input, Out, PortalCrossing};
use crate::walk::ONLY;

/// How often the session checks for orders from its owner.
const TICK: Duration = Duration::from_millis(20);

enum Order {
    Do(Command),
    Stop,
}

/// A running capture. Dropping it ends the portal session, which gives input back to the desktop.
pub struct PortalCapture {
    orders: Sender<Order>,
    events: Receiver<(ScreenId, Event)>,
    actions: Receiver<Action>,
    killed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PortalCapture {
    /// Start capturing for one laptop (screen `ONLY`): `remote` is its screen, `exit_edge` this
    /// desktop's edge that leads to it, `back_keys` the laptop's own setting for leaving it.
    /// The desktop may show a dialog asking to allow it; this waits for the answer.
    pub fn start(
        remote: Rect,
        exit_edge: Edge,
        back_keys: Vec<u16>,
        keys: Shortcuts,
    ) -> Result<Self, CaptureError> {
        let (orders, order_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let (action_tx, actions) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let killed = Arc::new(AtomicBool::new(false));
        let session = Setup {
            remote,
            exit_edge,
            back_keys,
            keys,
            orders: order_rx,
            ends: Ends {
                events: event_tx,
                actions: action_tx,
                killed: Arc::clone(&killed),
            },
        };
        let thread = std::thread::Builder::new()
            .name("gremlan-capture".into())
            .spawn(move || {
                if let Err(error) = zbus::block_on(run(session, &ready_tx)) {
                    // Before ready: `start` reports it. After: the owner sees `killed`.
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|e| CaptureError::Thread(e.to_string()))?;
        ready_rx
            .recv()
            .map_err(|_| CaptureError::Thread("exited before it was ready".into()))??;
        Ok(Self {
            orders,
            events,
            actions,
            killed,
            thread: Some(thread),
        })
    }

    /// What the user asked for with a shortcut, in order.
    pub fn actions(&self) -> &Receiver<Action> {
        &self.actions
    }

    /// True once the kill switch was pressed, or capture ended by itself (the reason is
    /// printed). Input is back here and the final `ReleaseAll` and `Leave` are in `events`.
    pub fn kill_switch_pressed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }

    /// Captured events, in order, each with the screen to send it to (`ONLY`).
    pub fn events(&self) -> &Receiver<(ScreenId, Event)> {
        &self.events
    }

    /// Bring input back here now. Safe at any time.
    pub fn release(&self) {
        self.order(Command::Release);
    }

    /// Bring input back here if it is on `screen` (there is only `ONLY`).
    pub fn release_from(&self, _screen: ScreenId) {
        self.order(Command::Release);
    }

    pub fn pause_crossing(&self, paused: bool) {
        self.order(Command::Pause(paused));
    }

    pub fn pause_screen(&self, _screen: ScreenId, paused: bool) {
        self.order(Command::Pause(paused));
    }

    /// The laptop's connection ended: input back here, and not crossing again.
    pub fn disconnected(&self, _screen: ScreenId) {
        self.order(Command::Gone);
    }

    /// The kill switch pressed while input is here (the desktop's shortcut sees it, not us).
    pub fn kill(&self) {
        self.order(Command::Kill);
    }

    /// A handle that presses a shortcut from another thread (the desktop's own shortcuts).
    pub fn shortcut_handle(&self) -> ShortcutHandle {
        ShortcutHandle(self.orders.clone())
    }

    fn order(&self, command: Command) {
        let _ = self.orders.send(Order::Do(command));
    }
}

impl Capture for PortalCapture {
    fn events(&self) -> &Receiver<(ScreenId, Event)> {
        PortalCapture::events(self)
    }
    fn actions(&self) -> &Receiver<Action> {
        PortalCapture::actions(self)
    }
    fn kill_switch_pressed(&self) -> bool {
        PortalCapture::kill_switch_pressed(self)
    }
    fn release(&self) {
        PortalCapture::release(self)
    }
    fn release_from(&self, screen: ScreenId) {
        PortalCapture::release_from(self, screen)
    }
    fn pause_screen(&self, screen: ScreenId, paused: bool) {
        PortalCapture::pause_screen(self, screen, paused)
    }
    fn disconnected(&self, screen: ScreenId) {
        PortalCapture::disconnected(self, screen)
    }
}

impl Drop for PortalCapture {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Presses the shortcuts of a `PortalCapture` from any thread. Never waits.
#[derive(Clone)]
pub struct ShortcutHandle(Sender<Order>);

impl ShortcutHandle {
    pub fn kill(&self) {
        let _ = self.0.send(Order::Do(Command::Kill));
    }

    /// This machine's clipboard, if input is here; with input on the laptop it does nothing.
    pub fn share_clipboard(&self) {
        let _ = self.0.send(Order::Do(Command::ShareClipboard));
    }
}

struct Setup {
    remote: Rect,
    exit_edge: Edge,
    back_keys: Vec<u16>,
    keys: Shortcuts,
    orders: Receiver<Order>,
    ends: Ends,
}

/// Where the session's results go.
struct Ends {
    events: Sender<(ScreenId, Event)>,
    actions: Sender<Action>,
    killed: Arc<AtomicBool>,
}

fn portal_error(what: &str) -> impl Fn(ashpd::Error) -> CaptureError + '_ {
    move |error| CaptureError::Portal(format!("{what}: {error}"))
}

async fn run(setup: Setup, ready: &Sender<Result<(), CaptureError>>) -> Result<(), CaptureError> {
    let Setup {
        remote,
        exit_edge,
        back_keys,
        keys,
        orders,
        ends,
    } = setup;
    let portal = InputCapture::new().await.map_err(portal_error(
        "no InputCapture portal (GNOME 45 or newer is needed)",
    ))?;
    let (session, granted) = portal
        .create_session(
            None,
            CreateSessionOptions::default()
                .set_capabilities(Capabilities::KEYBOARD | Capabilities::POINTER),
        )
        .await
        .map_err(portal_error("the desktop refused to capture input"))?;
    if !granted.contains(Capabilities::KEYBOARD | Capabilities::POINTER) {
        return Err(CaptureError::Portal(format!(
            "the desktop allowed only {granted:?}; keyboard and pointer are both needed"
        )));
    }

    // The input arrives over libei, on a socket the portal hands us.
    let socket = UnixStream::from(
        portal
            .connect_to_eis(&session, Default::default())
            .await
            .map_err(portal_error("no input connection"))?,
    );
    socket
        .set_nonblocking(true)
        .map_err(|e| CaptureError::Portal(e.to_string()))?;
    let context = ei::Context::new(socket).map_err(|e| CaptureError::Portal(e.to_string()))?;
    let (_connection, ei_events) = context
        .handshake_async_io("gremLAN", ei::handshake::ContextType::Receiver)
        .await
        .map_err(|e| CaptureError::Portal(format!("input connection handshake: {e}")))?;

    // Barriers on the exit edge of the whole desktop.
    let zones = portal
        .zones(&session, Default::default())
        .await
        .and_then(|request| request.response())
        .map_err(portal_error("cannot read the screens"))?;
    let monitors: Vec<Rect> = zones
        .regions()
        .iter()
        .map(|r| Rect {
            left: r.x_offset(),
            top: r.y_offset(),
            right: r.x_offset() + r.width() as i32,
            bottom: r.y_offset() + r.height() as i32,
        })
        .collect();
    let (desktop, positions) = edge_barriers(&monitors, exit_edge)
        .ok_or_else(|| CaptureError::Portal("the desktop reported no screens".into()))?;
    let barriers: Vec<Barrier> = positions
        .iter()
        .enumerate()
        .filter_map(|(i, [x1, y1, x2, y2])| {
            let id = BarrierID::new(u32::try_from(i + 1).ok()?)?;
            Some(Barrier::new(id, BarrierPosition::new(*x1, *y1, *x2, *y2)))
        })
        .collect();
    let placed = portal
        .set_pointer_barriers(&session, &barriers, zones.zone_set(), Default::default())
        .await
        .and_then(|request| request.response())
        .map_err(portal_error("cannot place the crossing edge"))?;
    if placed.failed_barriers().len() == barriers.len() {
        return Err(CaptureError::Portal(format!(
            "the desktop refused every crossing edge on the {:?} side",
            exit_edge
        )));
    }

    let mut logic = PortalCrossing::new(desktop, remote, exit_edge, back_keys, keys).ok_or(
        CaptureError::InvalidScreen {
            local: desktop,
            remote,
        },
    )?;
    let mut activated = portal
        .receive_activated()
        .await
        .map_err(portal_error("activation signal"))?
        .fuse();
    let mut deactivated = portal
        .receive_deactivated()
        .await
        .map_err(portal_error("deactivation signal"))?
        .fuse();
    let mut disabled = portal
        .receive_disabled()
        .await
        .map_err(portal_error("disable signal"))?
        .fuse();
    portal
        .enable(&session, Default::default())
        .await
        .map_err(portal_error("cannot start capturing"))?;
    let _ = ready.send(Ok(()));

    let mut ei_events = ei_events.fuse();
    let mut ticks = StreamExt::fuse(async_io::Timer::interval(TICK));
    let mut activation_id = None;
    // Every way out of the loop closes the session, which gives input back whatever else failed.
    let reason = loop {
        let out = select! {
            signal = activated.next() => {
                let Some(signal) = signal else { break "the desktop stopped capture" };
                activation_id = signal.activation_id();
                // With no position given, cross at the middle of the edge, as the switch hotkey
                // does; never leave input with us undecided.
                let (x, y) = signal
                    .cursor_position()
                    .map(|(x, y)| (f64::from(x), f64::from(y)))
                    .unwrap_or_else(|| middle_of(desktop, exit_edge));
                logic.on_input(Input::Activated { x, y })
            }
            _ = deactivated.next() => logic.on_input(Input::Deactivated),
            _ = disabled.next() => {
                break "the desktop ended capture (were the screens changed?); start control again";
            }
            event = ei_events.next() => match event {
                Some(Ok(event)) => match input_of(&context, event) {
                    Some(input) => logic.on_input(input),
                    None => continue,
                },
                Some(Err(error)) => {
                    eprintln!("input connection: {error}");
                    break "the input connection failed";
                }
                None => break "the input connection closed",
            },
            _ = ticks.next() => {
                let mut out = Out::default();
                for order in orders.try_iter() {
                    match order {
                        Order::Stop => {
                            let _ = session.close().await;
                            return Ok(());
                        }
                        Order::Do(command) => merge(&mut out, logic.on_command(command)),
                    }
                }
                out
            }
        };
        if let Err(reason) = perform(&ends, &portal, &session, activation_id, out).await {
            break reason;
        }
    };
    // Capture ended on its own: tell the laptop to let go, and the owner to stop.
    let _ = session.close().await;
    for event in logic.on_input(Input::Deactivated).events {
        let _ = ends.events.send((ONLY, event));
    }
    eprintln!("Capture ended: {reason}.");
    ends.killed.store(true, Ordering::SeqCst);
    Ok(())
}

/// The captured event as an input for `PortalCrossing`, or `None` for ones that don't matter.
fn input_of(context: &ei::Context, event: EiEvent) -> Option<Input> {
    Some(match event {
        EiEvent::SeatAdded(seat) => {
            seat.seat.bind_capabilities(
                DeviceCapability::Pointer
                    | DeviceCapability::Keyboard
                    | DeviceCapability::Scroll
                    | DeviceCapability::Button,
            );
            let _ = context.flush();
            return None;
        }
        EiEvent::PointerMotion(m) => Input::Motion {
            dx: f64::from(m.dx),
            dy: f64::from(m.dy),
        },
        EiEvent::Button(b) => Input::Button {
            code: b.button,
            pressed: b.state == ButtonState::Press,
        },
        EiEvent::KeyboardKey(k) => Input::Key {
            code: k.key,
            pressed: k.state == KeyState::Press,
        },
        EiEvent::ScrollDiscrete(s) => Input::ScrollDiscrete {
            dx: s.discrete_dx,
            dy: s.discrete_dy,
        },
        EiEvent::ScrollDelta(s) => Input::ScrollSmooth {
            dx: f64::from(s.dx),
            dy: f64::from(s.dy),
        },
        _ => return None,
    })
}

/// The middle of `edge` of `desktop`, on the edge itself.
fn middle_of(desktop: Rect, edge: Edge) -> (f64, f64) {
    let mid_x = f64::from(desktop.left + desktop.right) / 2.0;
    let mid_y = f64::from(desktop.top + desktop.bottom) / 2.0;
    match edge {
        Edge::Left => (f64::from(desktop.left), mid_y),
        Edge::Right => (f64::from(desktop.right), mid_y),
        Edge::Top => (mid_x, f64::from(desktop.top)),
        Edge::Bottom => (mid_x, f64::from(desktop.bottom)),
    }
}

fn merge(into: &mut Out, more: Out) {
    into.events.extend(more.events);
    into.actions.extend(more.actions);
    into.killed |= more.killed;
    if more.release_at.is_some() {
        into.release_at = more.release_at;
    }
}

/// Send the events and actions, then release if asked. An error ends capture: the owner has gone,
/// or the desktop didn't take input back, and then only ending the session surely frees it.
async fn perform(
    ends: &Ends,
    portal: &InputCapture,
    session: &Session<InputCapture>,
    activation_id: Option<u32>,
    out: Out,
) -> Result<(), &'static str> {
    for event in out.events {
        if ends.events.send((ONLY, event)).is_err() {
            return Err("the owner has gone");
        }
    }
    for action in out.actions {
        let _ = ends.actions.send(action);
    }
    if out.killed {
        ends.killed.store(true, Ordering::SeqCst);
    }
    if let Some((x, y)) = out.release_at {
        let options = ReleaseOptions::default()
            .set_activation_id(activation_id)
            .set_cursor_position((x, y));
        if let Err(error) = portal.release(session, options).await {
            eprintln!("could not give input back to the desktop: {error}");
            return Err("the desktop did not take input back");
        }
    }
    Ok(())
}
