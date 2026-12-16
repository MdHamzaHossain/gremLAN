//! The input gate on the receiving machine: decides, for every input event that arrives, whether
//! it may reach the injector. This is where "a device without the input capability cannot move
//! this cursor" is kept (docs/THREAT_MODEL.md T4 to T7, trust-layer rules 2 to 5, D-21).
//!
//! An event is injected only if all of these hold, checked in this order on every event:
//! 1. the sender is paired and has the `Input` capability (looked up each time, so unpairing or
//!    removing the capability takes effect on the next event);
//! 2. the user of this machine granted input to that device **for this session**, and the grant
//!    has not expired;
//! 3. this machine is not locked;
//! 4. the sender has sent `Enter` in this session and no other session is in control;
//! 5. the sender is within the rate limit.
//!
//! Time is passed in, never read here, so the tests control it exactly. The owner of the gate
//! calls `tick` regularly: a grant expires on this machine's clock even if the sender goes quiet
//! (rule 4). Whenever control ends, the decision says to release every held key.

use std::time::{Duration, Instant};

use gremlan_proto::{Event, State};

use crate::identity::PublicKey;
use crate::store::{Capability, TrustStore};

/// Longest input grant the user can give. A longer request is shortened to this.
pub const MAX_GRANT: Duration = Duration::from_secs(8 * 60 * 60);

/// Most events accepted from the controller per second, presses, moves and scrolls together.
/// A 1,000 Hz mouse sends 1,000 moves a second; this leaves room for fast mice and typing.
pub const MAX_EVENTS_PER_SECOND: u32 = 10_000;

/// One connection, numbered by the receiver when it accepts the channel. A grant or control from
/// one session never carries over to the next, even from the same device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u64);

/// Why an event was not injected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// not paired, or paired without the input capability
    NoCapability,
    /// no grant for this device in this session
    NoGrant,
    /// the grant for this device has run out
    GrantExpired,
    /// this machine is locked (D-21)
    Locked,
    /// input before `Enter` in this session
    NotEntered,
    /// another session has control
    OtherController,
    /// too many events this second
    RateLimited,
}

/// What to do with one incoming event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    /// pass this event to the injector
    Inject(Event),
    /// accepted; nothing to inject (`Enter`)
    Accept,
    /// not injected; if `release_all`, control just ended and every held key must be released
    Refuse { reason: Refusal, release_all: bool },
}

#[derive(Debug, Clone, Copy)]
struct Grant {
    device: PublicKey,
    session: SessionId,
    expires: Instant,
}

#[derive(Debug, Default)]
pub struct InputGate {
    grant: Option<Grant>,
    /// the session that sent `Enter` and still has control
    controller: Option<(PublicKey, SessionId)>,
    locked: bool,
    window_start: Option<Instant>,
    window_count: u32,
}

impl InputGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// The user of this machine allows `device` to control it, in `session`, for `duration`
    /// (at most `MAX_GRANT`). Refused unless the device has the input capability. Replaces any
    /// earlier grant; returns true if that ended someone's control (release every key).
    pub fn grant(
        &mut self,
        store: &TrustStore,
        device: PublicKey,
        session: SessionId,
        duration: Duration,
        now: Instant,
    ) -> Result<bool, Refusal> {
        if !store.allows(&device, Capability::Input) {
            return Err(Refusal::NoCapability);
        }
        let release = self
            .controller
            .is_some_and(|controller| controller != (device, session));
        if release {
            self.controller = None;
        }
        self.grant = Some(Grant {
            device,
            session,
            expires: now + duration.min(MAX_GRANT),
        });
        Ok(release)
    }

    /// The user withdraws the grant. Returns true if someone was in control (release every key).
    pub fn revoke(&mut self) -> bool {
        self.grant = None;
        self.controller.take().is_some()
    }

    /// The session's channel closed. Its grant and control end. Returns true to release.
    pub fn session_ended(&mut self, session: SessionId) -> bool {
        if self.grant.is_some_and(|grant| grant.session == session) {
            self.grant = None;
        }
        if self.controller.is_some_and(|(_, s)| s == session) {
            self.controller = None;
            return true;
        }
        false
    }

    /// This machine was locked or unlocked. Returns true if locking must release held keys.
    /// Control and the grant stay: input resumes after a local unlock (D-21).
    pub fn set_locked(&mut self, locked: bool) -> bool {
        let release = locked && !self.locked && self.controller.is_some();
        self.locked = locked;
        release
    }

    /// Call regularly (for example every 100 ms). Ends an expired grant even if no event arrives.
    /// Returns true if control ended (release every key).
    pub fn tick(&mut self, now: Instant) -> bool {
        match self.grant {
            Some(grant) if now >= grant.expires => {
                self.grant = None;
                self.controller.take().is_some()
            }
            _ => false,
        }
    }

    /// The device and session in control right now, if any.
    pub fn controller(&self) -> Option<(PublicKey, SessionId)> {
        self.controller
    }

    /// The session holding an unexpired grant at `now`, if any: what permission checks use.
    /// Unlike `controller`, this stays after `Leave`: the holder may cross again until the grant
    /// ends. A grant past its expiry counts as gone even before `tick` removes it.
    pub fn grant_session(&self, now: Instant) -> Option<SessionId> {
        self.grant
            .filter(|grant| now < grant.expires)
            .map(|grant| grant.session)
    }

    /// The session the stored grant belongs to, expired or not, until `tick` or a change removes
    /// it. For noticing that a grant ended (so its holder is told); never for permission.
    pub fn grant_holder(&self) -> Option<SessionId> {
        self.grant.map(|grant| grant.session)
    }

    /// The unexpired grant at `now`: its device, session and the time it has left.
    pub fn granted(&self, now: Instant) -> Option<(PublicKey, SessionId, Duration)> {
        self.grant
            .filter(|grant| now < grant.expires)
            .map(|grant| (grant.device, grant.session, grant.expires - now))
    }

    /// Who controls this machine right now, for the on-screen indicator.
    pub fn controlled_by(&self) -> Option<PublicKey> {
        self.controller.map(|(device, _)| device)
    }

    /// Decide one event from `device` in `session`.
    pub fn decide(
        &mut self,
        store: &TrustStore,
        device: PublicKey,
        session: SessionId,
        event: Event,
        now: Instant,
    ) -> Decision {
        let is_controller = self.controller == Some((device, session));
        let refuse = |reason, release_all| Decision::Refuse {
            reason,
            release_all,
        };

        // 1. capability, looked up every time
        if !store.allows(&device, Capability::Input) {
            let release = is_controller && self.revoke();
            return refuse(Refusal::NoCapability, release);
        }

        // 2. a grant for exactly this device and session, still valid
        let Some(grant) = self.grant else {
            return refuse(Refusal::NoGrant, false);
        };
        if grant.device != device || grant.session != session {
            return refuse(Refusal::NoGrant, false);
        }
        if now >= grant.expires {
            let release = self.tick(now);
            return refuse(Refusal::GrantExpired, release);
        }

        // 3. not locked
        if self.locked {
            return refuse(Refusal::Locked, false);
        }

        // 4. Enter first; one controller at a time
        match event {
            Event::Enter { .. } => {
                if self.controller.is_some() && !is_controller {
                    return refuse(Refusal::OtherController, false);
                }
                if !self.within_rate(now) {
                    return refuse(Refusal::RateLimited, false);
                }
                self.controller = Some((device, session));
                return Decision::Accept;
            }
            Event::Leave => {
                if !is_controller {
                    return refuse(Refusal::NotEntered, false);
                }
                self.controller = None;
                return Decision::Inject(Event::Leave);
            }
            _ => {}
        }
        if !is_controller {
            let reason = if self.controller.is_some() {
                Refusal::OtherController
            } else {
                Refusal::NotEntered
            };
            return refuse(reason, false);
        }

        // 5. rate limit; releases always pass so a flood can never leave a key stuck
        if !is_release(&event) && !self.within_rate(now) {
            return refuse(Refusal::RateLimited, false);
        }
        Decision::Inject(event)
    }

    fn within_rate(&mut self, now: Instant) -> bool {
        let fresh_window = self
            .window_start
            .is_none_or(|start| now.duration_since(start) >= Duration::from_secs(1));
        if fresh_window {
            self.window_start = Some(now);
            self.window_count = 0;
        }
        if self.window_count >= MAX_EVENTS_PER_SECOND {
            return false;
        }
        self.window_count += 1;
        true
    }
}

fn is_release(event: &Event) -> bool {
    matches!(
        event,
        Event::Key {
            state: State::Released,
            ..
        } | Event::Button {
            state: State::Released,
            ..
        } | Event::ReleaseAll
    )
}
