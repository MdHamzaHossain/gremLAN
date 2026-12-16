//! Tests for `gremlan-trust/src/gate.rs`: the receiver decides every input event
//! (docs/THREAT_MODEL.md T4 to T7, rules 2 to 5, D-21). Each rule has an allow and a deny case.

use std::time::{Duration, Instant};

use gremlan_proto::{Edge, Event, State};
use gremlan_trust::gate::{MAX_EVENTS_PER_SECOND, MAX_GRANT};
use gremlan_trust::{
    Capabilities, Capability, Decision, DeviceKey, InputGate, PublicKey, Refusal, SessionId,
    TrustStore,
};

const S1: SessionId = SessionId(1);
const S2: SessionId = SessionId(2);
const MINUTE: Duration = Duration::from_secs(60);

fn key() -> PublicKey {
    DeviceKey::generate().unwrap().public()
}

fn store_with(device: PublicKey, capabilities: Capabilities) -> TrustStore {
    let mut store = TrustStore::new();
    store.pair(device, "PC", capabilities).unwrap();
    store
}

fn input_only() -> Capabilities {
    Capabilities::none().with(Capability::Input)
}

const ENTER: Event = Event::Enter { edge: Edge::Left };
const KEY_A: Event = Event::Key {
    key: 30,
    state: State::Pressed,
};
const KEY_A_UP: Event = Event::Key {
    key: 30,
    state: State::Released,
};
const MOVE: Event = Event::Motion { dx: 1.0, dy: 0.0 };

fn refused(reason: Refusal) -> Decision {
    Decision::Refuse {
        reason,
        release_all: false,
    }
}

fn refused_and_released(reason: Refusal) -> Decision {
    Decision::Refuse {
        reason,
        release_all: true,
    }
}

/// A PC that is paired with input, granted for 10 minutes in session 1, and has entered.
fn in_control() -> (InputGate, TrustStore, PublicKey, Instant) {
    let pc = key();
    let store = store_with(pc, input_only());
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    gate.grant(&store, pc, S1, 10 * MINUTE, t0).unwrap();
    assert_eq!(gate.decide(&store, pc, S1, ENTER, t0), Decision::Accept);
    (gate, store, pc, t0)
}

// ---------------- the whole path allowed

#[test]
fn a_granted_device_that_entered_can_type_and_move() {
    let (mut gate, store, pc, t0) = in_control();
    assert_eq!(
        gate.decide(&store, pc, S1, KEY_A, t0),
        Decision::Inject(KEY_A)
    );
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        Decision::Inject(MOVE)
    );
    assert_eq!(gate.controlled_by(), Some(pc));
}

// ---------------- rule 1: paired, with the input capability

#[test]
fn an_unpaired_device_is_refused() {
    let (mut gate, store, _, t0) = in_control();
    let stranger = key();
    assert_eq!(
        gate.decide(&store, stranger, S1, KEY_A, t0),
        refused(Refusal::NoCapability)
    );
}

#[test]
fn a_device_paired_for_clipboard_only_cannot_type() {
    let phone = key();
    let store = store_with(phone, Capabilities::none().with(Capability::ClipboardIn));
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    assert_eq!(
        gate.grant(&store, phone, S1, MINUTE, t0),
        Err(Refusal::NoCapability)
    );
    for event in [ENTER, KEY_A, MOVE] {
        assert_eq!(
            gate.decide(&store, phone, S1, event, t0),
            refused(Refusal::NoCapability)
        );
    }
}

#[test]
fn removing_the_capability_stops_input_at_the_next_event_and_releases_keys() {
    let (mut gate, mut store, pc, t0) = in_control();
    gate.decide(&store, pc, S1, KEY_A, t0);
    store.set_capabilities(&pc, Capabilities::none().with(Capability::ClipboardIn));
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused_and_released(Refusal::NoCapability)
    );
    assert_eq!(gate.controlled_by(), None);
    // Giving the capability back doesn't bring the old grant back.
    store.set_capabilities(&pc, input_only());
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::NoGrant)
    );
}

#[test]
fn unpairing_stops_input_at_the_next_event() {
    let (mut gate, mut store, pc, t0) = in_control();
    store.unpair(&pc);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused_and_released(Refusal::NoCapability)
    );
}

// ---------------- rule 2: a grant for this device and session, not expired

#[test]
fn the_input_capability_alone_is_not_enough_without_a_grant() {
    let pc = key();
    let store = store_with(pc, input_only());
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    assert_eq!(
        gate.decide(&store, pc, S1, ENTER, t0),
        refused(Refusal::NoGrant)
    );
    assert_eq!(
        gate.decide(&store, pc, S1, KEY_A, t0),
        refused(Refusal::NoGrant)
    );
}

#[test]
fn a_grant_does_not_carry_over_to_a_new_session() {
    let (mut gate, store, pc, t0) = in_control();
    // The PC reconnects (or someone replays its handshake): a new session, no grant.
    assert_eq!(
        gate.decide(&store, pc, S2, ENTER, t0),
        refused(Refusal::NoGrant)
    );
    assert_eq!(
        gate.decide(&store, pc, S2, KEY_A, t0),
        refused(Refusal::NoGrant)
    );
}

#[test]
fn a_grant_for_one_device_does_not_let_another_paired_device_in() {
    let (mut gate, mut store, _pc, t0) = in_control();
    let laptop2 = key();
    store.pair(laptop2, "other laptop", input_only()).unwrap();
    assert_eq!(
        gate.decide(&store, laptop2, S2, ENTER, t0),
        refused(Refusal::NoGrant)
    );
    assert_eq!(
        gate.decide(&store, laptop2, S2, KEY_A, t0),
        refused(Refusal::NoGrant)
    );
}

#[test]
fn input_works_until_the_last_instant_of_the_grant() {
    let (mut gate, store, pc, t0) = in_control();
    let just_before = t0 + 10 * MINUTE - Duration::from_millis(1);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, just_before),
        Decision::Inject(MOVE)
    );
}

#[test]
fn an_expired_grant_stops_input_and_releases_keys() {
    let (mut gate, store, pc, t0) = in_control();
    gate.decide(&store, pc, S1, KEY_A, t0);
    let expiry = t0 + 10 * MINUTE;
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, expiry),
        refused_and_released(Refusal::GrantExpired)
    );
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, expiry),
        refused(Refusal::NoGrant)
    );
    assert_eq!(gate.controlled_by(), None);
}

#[test]
fn a_grant_expires_on_this_machines_clock_even_if_the_sender_goes_quiet() {
    let (mut gate, store, pc, t0) = in_control();
    gate.decide(&store, pc, S1, KEY_A, t0); // then nothing more arrives
    assert!(!gate.tick(t0 + 9 * MINUTE));
    assert!(gate.tick(t0 + 10 * MINUTE)); // release every held key now
    assert_eq!(gate.controlled_by(), None);
    assert!(!gate.tick(t0 + 11 * MINUTE)); // only once
}

#[test]
fn a_grant_longer_than_the_maximum_is_shortened() {
    let pc = key();
    let store = store_with(pc, input_only());
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    gate.grant(&store, pc, S1, Duration::from_secs(365 * 24 * 3600), t0)
        .unwrap();
    gate.decide(&store, pc, S1, ENTER, t0);
    assert!(!gate.tick(t0 + MAX_GRANT - Duration::from_secs(1)));
    assert!(gate.tick(t0 + MAX_GRANT));
}

#[test]
fn a_zero_length_grant_allows_nothing() {
    let pc = key();
    let store = store_with(pc, input_only());
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    gate.grant(&store, pc, S1, Duration::ZERO, t0).unwrap();
    assert_eq!(
        gate.decide(&store, pc, S1, ENTER, t0),
        refused(Refusal::GrantExpired)
    );
}

#[test]
fn revoking_the_grant_stops_input_and_releases_keys() {
    let (mut gate, store, pc, t0) = in_control();
    assert!(gate.revoke());
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::NoGrant)
    );
    assert!(!gate.revoke());
}

#[test]
fn the_session_ending_ends_its_grant_and_control() {
    let (mut gate, store, pc, t0) = in_control();
    assert!(!gate.session_ended(S2)); // some other session: nothing changes
    assert_eq!(gate.controlled_by(), Some(pc));
    assert!(gate.session_ended(S1));
    assert_eq!(gate.controlled_by(), None);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::NoGrant)
    );
}

// ---------------- rule 3: not while locked (D-21)

#[test]
fn nothing_is_injected_while_locked_and_input_resumes_after_unlock() {
    let (mut gate, store, pc, t0) = in_control();
    gate.decide(&store, pc, S1, KEY_A, t0);
    assert!(gate.set_locked(true)); // release the held A at once
    for event in [KEY_A, KEY_A_UP, MOVE, ENTER] {
        assert_eq!(
            gate.decide(&store, pc, S1, event, t0),
            refused(Refusal::Locked)
        );
    }
    assert!(!gate.set_locked(true)); // already locked: nothing more to release
    assert!(!gate.set_locked(false));
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        Decision::Inject(MOVE)
    );
}

#[test]
fn locking_with_nobody_in_control_releases_nothing() {
    let mut gate = InputGate::new();
    assert!(!gate.set_locked(true));
}

// ---------------- rule 4: Enter first, one controller

#[test]
fn input_before_enter_is_refused() {
    let pc = key();
    let store = store_with(pc, input_only());
    let mut gate = InputGate::new();
    let t0 = Instant::now();
    gate.grant(&store, pc, S1, MINUTE, t0).unwrap();
    for event in [KEY_A, MOVE, Event::Leave] {
        assert_eq!(
            gate.decide(&store, pc, S1, event, t0),
            refused(Refusal::NotEntered)
        );
    }
    assert_eq!(gate.controlled_by(), None);
}

#[test]
fn after_leave_input_is_refused_until_the_next_enter() {
    let (mut gate, store, pc, t0) = in_control();
    assert_eq!(
        gate.decide(&store, pc, S1, Event::Leave, t0),
        Decision::Inject(Event::Leave) // the injector releases every key on Leave
    );
    assert_eq!(gate.controlled_by(), None);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::NotEntered)
    );
    assert_eq!(gate.decide(&store, pc, S1, ENTER, t0), Decision::Accept);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        Decision::Inject(MOVE)
    );
}

#[test]
fn a_new_grant_to_another_device_ends_the_first_ones_control() {
    let (mut gate, mut store, pc, t0) = in_control();
    let laptop2 = key();
    store.pair(laptop2, "other laptop", input_only()).unwrap();
    assert_eq!(gate.grant(&store, laptop2, S2, MINUTE, t0), Ok(true)); // release the PC's keys
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::NoGrant)
    );
    assert_eq!(
        gate.decide(&store, laptop2, S2, ENTER, t0),
        Decision::Accept
    );
    assert_eq!(gate.controlled_by(), Some(laptop2));
}

#[test]
fn renewing_the_grant_for_the_controller_keeps_control_and_releases_nothing() {
    let (mut gate, store, pc, t0) = in_control();
    assert_eq!(gate.grant(&store, pc, S1, 30 * MINUTE, t0), Ok(false));
    assert_eq!(gate.controlled_by(), Some(pc));
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0 + 20 * MINUTE),
        Decision::Inject(MOVE)
    );
}

// ---------------- rule 5: rate limit

#[test]
fn events_beyond_the_rate_limit_are_dropped_until_the_next_second() {
    let (mut gate, store, pc, t0) = in_control(); // Enter used one slot
    for _ in 1..MAX_EVENTS_PER_SECOND {
        assert_eq!(
            gate.decide(&store, pc, S1, MOVE, t0),
            Decision::Inject(MOVE)
        );
    }
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, t0),
        refused(Refusal::RateLimited)
    );
    let next_second = t0 + Duration::from_secs(1);
    assert_eq!(
        gate.decide(&store, pc, S1, MOVE, next_second),
        Decision::Inject(MOVE)
    );
}

#[test]
fn key_releases_always_pass_the_rate_limit_so_nothing_sticks() {
    let (mut gate, store, pc, t0) = in_control();
    gate.decide(&store, pc, S1, KEY_A, t0);
    while gate.decide(&store, pc, S1, MOVE, t0) == Decision::Inject(MOVE) {}
    assert_eq!(
        gate.decide(&store, pc, S1, KEY_A, t0),
        refused(Refusal::RateLimited)
    );
    assert_eq!(
        gate.decide(&store, pc, S1, KEY_A_UP, t0),
        Decision::Inject(KEY_A_UP)
    );
    assert_eq!(
        gate.decide(&store, pc, S1, Event::ReleaseAll, t0),
        Decision::Inject(Event::ReleaseAll)
    );
}

/// Review 2026-12-16 (Puku M-1, Copilot 2): an expired grant counts as gone at once, not only
/// after the next tick removes it.
#[test]
fn an_expired_grant_has_no_session_even_before_the_tick() {
    let (gate, _, _, t0) = in_control();
    assert_eq!(gate.grant_session(t0 + MINUTE), Some(S1));
    assert_eq!(gate.grant_session(t0 + 10 * MINUTE), None);
}

/// D-61: the receiver asks who holds the grant, and for how long, to refuse a holder's request
/// without asking the user again.
#[test]
fn granted_tells_the_holder_and_the_time_left_until_expiry() {
    let (gate, _store, device, now) = in_control();
    let (holder, session, left) = gate.granted(now).unwrap();
    assert_eq!((holder, session), (device, S1));
    assert!(left > Duration::ZERO);
    assert_eq!(gate.granted(now + left), None, "gone at expiry");
    assert_eq!(InputGate::new().granted(now), None);
}
