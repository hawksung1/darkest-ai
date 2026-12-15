//! The ConfirmGate: owns the assist mode, the mode generation, the
//! confirmation requests and the permits.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dd_core::{Action, LegalAction, ParamValue, Phase, StateVersion, StateWatch};

use super::env::{Env, Fail};
use super::exec::{Backend, Execution, RunState};
use super::gesture::{GESTURE_MAX_AGE, GestureKind, UserGesture};
use super::policy::{KindClass, KindPolicy};
use super::stop::{EmergencyStop, StopEpoch};
use super::{AssistMode, scaled};
use crate::i18n::Message;

/// Default and maximum lifetime of a confirmation request.
pub const DEFAULT_TTL: Duration = Duration::from_secs(10);
/// Shortest accepted lifetime (shorter values are raised to this).
pub const MIN_TTL: Duration = Duration::from_millis(1);
/// A permit lives at most this long after it was minted, and never longer
/// than the request it came from (review M-1).
pub const PERMIT_TTL_MAX: Duration = Duration::from_secs(1);
/// A request must have been on screen this long before a confirm press
/// counts (review M-5): a press aimed at the previous request cannot
/// confirm a new one that appeared just before it.
pub const MIN_CONFIRM_DWELL: Duration = Duration::from_millis(300);

pub(crate) fn min_dwell() -> Duration {
    scaled(MIN_CONFIRM_DWELL, Duration::from_millis(15))
}

/// Gate settings. The TTL is clamped to [`MIN_TTL`]..=[`DEFAULT_TTL`]
/// (review m-1: no overflow, no "forever").
#[derive(Debug, Clone)]
pub struct GateConfig {
    policy: KindPolicy,
    ttl: Duration,
}

impl Default for GateConfig {
    fn default() -> Self {
        GateConfig {
            policy: KindPolicy::default(),
            ttl: DEFAULT_TTL,
        }
    }
}

impl GateConfig {
    pub fn new(policy: KindPolicy) -> Self {
        GateConfig {
            policy,
            ..GateConfig::default()
        }
    }

    /// Request lifetime, clamped.
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl.clamp(MIN_TTL, DEFAULT_TTL);
        self
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    /// The kind policy (read-only: tests of the wiring pin that the
    /// opt-in reversible tier is off).
    pub fn policy(&self) -> &KindPolicy {
        &self.policy
    }
}

/// Why the gate refused.
#[derive(Debug, Clone, PartialEq)]
pub enum GateError {
    /// The emergency stop is latched, or was triggered (and maybe reset)
    /// since the request/permit was made.
    Stopped,
    /// The mode changed (or permits were invalidated) since the request or
    /// permit was made, or the mode does not allow input.
    ModeChanged,
    /// The request or permit expired.
    Expired,
    /// The action was computed for an older observation.
    StateChanged,
    /// The version comes from another observation clock.
    ForeignState,
    /// An action already ran (or a permit was already issued) for this
    /// observation.
    AlreadyActed,
    /// The action to run is not the action that was shown/permitted.
    ActionMismatch,
    /// Not the outstanding request/permit of this gate: already used
    /// (replay), withdrawn, never issued, or from another gate.
    UnknownRequest,
    /// The request was never reported as shown ([`Gate::mark_shown`]).
    NotShown,
    /// The gesture happened before the request was shown, is older than
    /// [`GESTURE_MAX_AGE`], or was already used.
    StalePress,
    /// The gesture came less than [`MIN_CONFIRM_DWELL`] after the request
    /// was shown.
    TooEarly,
    /// A safety precondition does not hold.
    Preconditions(Message),
    /// Denied by policy (reason).
    Denied(Message),
    /// The execution was aborted (stop, mode change, deadline) and its held
    /// input released; no further events.
    Aborted,
    /// The event is never allowed (modifier, Windows or stop keys).
    ForbiddenInput,
}

/// What a request asks the user to confirm.
#[derive(Debug, Clone, PartialEq)]
enum Purpose {
    Run(LegalAction),
    EnterAuto,
}

/// A confirmation request, as shown to the user. Clonable (the HUD keeps a
/// copy), but it can be confirmed only once and only on this gate.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmRequest {
    id: u64,
    gate: u64,
    purpose: Purpose,
    epoch: StopEpoch,
    generation: u64,
    created: Instant,
    expires: Instant,
    message: Message,
}

impl ConfirmRequest {
    /// The action to confirm (`None` for "enter auto-play").
    pub fn action(&self) -> Option<&Action> {
        match &self.purpose {
            Purpose::Run(a) => Some(a.action()),
            Purpose::EnterAuto => None,
        }
    }

    /// What the HUD shows: the action kind, every parameter (skill,
    /// targets) and the state version.
    pub fn message(&self) -> &Message {
        &self.message
    }

    pub fn expires(&self) -> Instant {
        self.expires
    }
}

/// Permission to run exactly one action once. Only the gate mints these;
/// not clonable; consumed by [`super::actuate`]. Bound to the gate, the
/// legal action (with its state version and phase), the stop epoch, the
/// mode generation and an expiry; the gate also keeps the id of the one
/// live permit, so a permit is single use by the gate's own record, not
/// only by move semantics.
///
/// ```compile_fail
/// fn forge(p: &dd_ui::control::Permit) -> dd_ui::control::Permit { p.clone() }
/// ```
#[derive(Debug)]
#[must_use = "a permit does nothing until redeemed with `actuate`"]
pub struct Permit {
    id: u64,
    gate: u64,
    legal: LegalAction,
    epoch: StopEpoch,
    generation: u64,
    expires: Instant,
    /// Minted by `Allow` in Auto: redeemable only while still in Auto.
    auto: bool,
}

impl Permit {
    pub fn action(&self) -> &Action {
        self.legal.action()
    }
}

/// The gate's verdict for one proposed action.
#[derive(Debug)]
pub enum GateDecision {
    /// May run now (auto mode, auto-ok kind).
    Allow(Permit),
    /// Show this to the user; runs only after [`Gate::confirm_action`].
    NeedsConfirm(ConfirmRequest),
    /// Must not run; the message says why.
    Deny(Message),
}

/// Result of the "cycle assist mode" hotkey.
#[derive(Debug)]
pub enum ModeChange {
    /// The mode changed to this.
    Changed(AssistMode),
    /// Entering auto-play needs a confirm gesture ([`Gate::confirm_auto`]).
    NeedsConfirm(ConfirmRequest),
    /// Nothing changed (stopped or preconditions missing); the reason.
    Refused(Message),
}

/// What the HUD shows of the gate, read each frame (review M-5).
#[derive(Debug, Clone, PartialEq)]
pub struct GateView {
    pub mode: AssistMode,
    /// The one live confirmation request, if any.
    pub pending: Option<ConfirmRequest>,
    /// Why the last safety stop happened (not the user's own stop key).
    pub last_safety_stop: Option<Message>,
}

#[derive(Debug)]
struct Pending {
    req: ConfirmRequest,
    shown_at: Option<Instant>,
}

#[derive(Debug)]
struct GateInner {
    mode: AssistMode,
    /// Stop state when the mode was last set; any trigger since then
    /// drops the mode back to Advice (a reset never resumes automation).
    mode_epoch: StopEpoch,
    generation: u64,
    next_id: u64,
    /// Only the newest request is live.
    pending: Option<Pending>,
    /// Only the newest permit is live.
    live_permit: Option<u64>,
    /// (state seq, generation) of the last permit issued.
    permitted: Option<(u64, u64)>,
    /// State seq of the last execution started (monotonic).
    last_executed: Option<u64>,
    /// Serial of the last gesture consumed.
    last_gesture: u64,
}

static NEXT_GATE_ID: AtomicU64 = AtomicU64::new(1);

/// The ConfirmGate. Built only by [`super::SafetyRoot::install`].
pub struct Gate {
    id: u64,
    pub(crate) stop: EmergencyStop,
    policy: KindPolicy,
    ttl: Duration,
    env: Arc<Env>,
    clock: StateWatch,
    pub(crate) backend: Arc<dyn Backend>,
    /// Mirror of `GateInner::generation` for lock-free checks per event.
    generation: AtomicU64,
    /// Executions between `begin` and the release of their held input
    /// (the console-close stop waits for this to reach zero).
    in_flight: AtomicUsize,
    /// Separate from `inner`: written while `inner` may be held.
    last_safety_stop: Mutex<Option<Message>>,
    inner: Mutex<GateInner>,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate")
            .field("id", &self.id)
            .field("policy", &self.policy)
            .field("ttl", &self.ttl)
            .finish_non_exhaustive()
    }
}

fn details(a: &Action) -> String {
    if a.params.is_empty() {
        return "-".into();
    }
    a.params
        .iter()
        .map(|(k, v)| match v {
            ParamValue::Int(i) => format!("{k}={i}"),
            ParamValue::Str(s) => format!("{k}={s}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn deny_of(e: &GateError) -> Message {
    match e {
        GateError::Stopped => "gate-denied-stopped".into(),
        GateError::ModeChanged => "gate-denied-mode".into(),
        GateError::StateChanged => "gate-denied-stale-state".into(),
        GateError::ForeignState => "gate-denied-foreign-state".into(),
        GateError::AlreadyActed => "gate-denied-already-acted".into(),
        GateError::Preconditions(m) | GateError::Denied(m) => m.clone(),
        _ => "gate-denied-mode".into(),
    }
}

impl Gate {
    pub(crate) fn new(
        stop: EmergencyStop,
        config: GateConfig,
        env: Arc<Env>,
        clock: StateWatch,
        backend: Arc<dyn Backend>,
    ) -> Gate {
        let mode_epoch = stop.epoch();
        Gate {
            id: NEXT_GATE_ID.fetch_add(1, Ordering::Relaxed),
            stop,
            policy: config.policy,
            ttl: config.ttl.clamp(MIN_TTL, DEFAULT_TTL),
            env,
            clock,
            backend,
            generation: AtomicU64::new(0),
            in_flight: AtomicUsize::new(0),
            last_safety_stop: Mutex::new(None),
            inner: Mutex::new(GateInner {
                mode: AssistMode::Advice,
                mode_epoch,
                generation: 0,
                next_id: 1,
                pending: None,
                live_permit: None,
                permitted: None,
                last_executed: None,
                last_gesture: 0,
            }),
        }
    }

    fn permit_ttl(&self) -> Duration {
        self.ttl.min(PERMIT_TTL_MAX)
    }

    /// Locks the state; a poisoned lock triggers the stop (fail-closed).
    fn lock(&self) -> Result<MutexGuard<'_, GateInner>, GateError> {
        self.inner.lock().map_err(|_| {
            self.stop.trigger();
            GateError::Stopped
        })
    }

    /// New generation: every request and permit made before is dead.
    fn bump(&self, g: &mut GateInner) {
        g.generation = g.generation.wrapping_add(1);
        self.generation.store(g.generation, Ordering::SeqCst);
        g.pending = None;
        g.live_permit = None;
    }

    fn set_mode(&self, g: &mut GateInner, mode: AssistMode) {
        g.mode = mode;
        g.mode_epoch = self.stop.epoch();
        self.bump(g);
    }

    /// The effective mode: `Stopped` while the stop is latched; `Advice`
    /// (new generation) after any trigger since the mode was set.
    fn effective(&self, g: &mut GateInner) -> AssistMode {
        let e = self.stop.epoch();
        if e != g.mode_epoch {
            g.mode = AssistMode::Advice;
            g.mode_epoch = e;
            self.bump(g);
        }
        if e.is_stopped() {
            AssistMode::Stopped
        } else {
            g.mode
        }
    }

    /// The profile number of the armed test slot (never 0), read from the
    /// gate's own slot guard; `None` when no slot is designated. The
    /// Actuator takes the slot from here, not from its caller.
    pub fn designated_slot(&self) -> Option<u8> {
        self.env.designated_slot()
    }

    /// Poisons the state lock (tests of the fail-closed path).
    #[cfg(test)]
    pub(crate) fn poison_for_test(&self) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = self.inner.lock();
            panic!("poison the gate lock");
        }));
    }

    pub(crate) fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// An execution is running (a click in flight, a button possibly held).
    pub fn input_in_flight(&self) -> bool {
        self.in_flight.load(Ordering::SeqCst) > 0
    }

    pub(crate) fn execution_started(&self) {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn execution_over(&self) {
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
    }

    /// The process is being closed (Ctrl+C, console close, logoff,
    /// shutdown; review A4 of PR #86): latches the emergency stop, whose
    /// watchdog releases every held key and button within a few
    /// milliseconds, and waits (at most `max_wait`) until no execution is
    /// in flight any more. Returns whether the gate was idle when it
    /// returned. Safe from any thread, any number of times; never sends
    /// input itself.
    pub fn stop_and_wait_released(&self, max_wait: Duration) -> bool {
        self.stop.trigger();
        let end = Instant::now() + max_wait;
        while self.input_in_flight() {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    pub fn mode(&self) -> AssistMode {
        match self.lock() {
            Ok(mut g) => self.effective(&mut g),
            Err(_) => AssistMode::Stopped,
        }
    }

    /// Mode, live request and last safety-stop reason, for the HUD.
    pub fn view(&self) -> GateView {
        match self.lock() {
            Ok(mut g) => {
                let mode = self.effective(&mut g);
                GateView {
                    mode,
                    pending: g.pending.as_ref().map(|p| p.req.clone()),
                    last_safety_stop: self.last_safety_stop(),
                }
            }
            Err(_) => GateView {
                mode: AssistMode::Stopped,
                pending: None,
                last_safety_stop: self.last_safety_stop(),
            },
        }
    }

    /// Back to advice (always allowed: the safe direction). Kills every
    /// request and permit and halts a running action at its next event.
    pub fn set_advice(&self) {
        if let Ok(mut g) = self.lock() {
            self.effective(&mut g);
            self.set_mode(&mut g, AssistMode::Advice);
        }
    }

    /// Invalidates every request and permit without changing the mode
    /// (game window lost focus, session locked, system resumed; review
    /// m-6). A running action halts at its next event.
    pub fn invalidate_all(&self) {
        if let Ok(mut g) = self.lock() {
            self.effective(&mut g);
            self.bump(&mut g);
        }
    }

    /// Records why automation was stopped and latches the stop.
    pub(crate) fn safety_stop(&self, why: Message) {
        self.stop.trigger();
        *self
            .last_safety_stop
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(why);
    }

    fn last_safety_stop(&self) -> Option<Message> {
        self.last_safety_stop
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Precondition check; a violation latches the stop.
    fn pre(&self, phase: Option<Phase>) -> Result<(), GateError> {
        self.env
            .check(phase)
            .map_err(|Fail { message, violation }| {
                if violation {
                    self.safety_stop(message.clone());
                }
                GateError::Preconditions(message)
            })
    }

    /// The version must be from our clock, the current observation, and
    /// newer than the last execution.
    fn check_version(&self, g: &GateInner, v: StateVersion) -> Result<(), GateError> {
        if !self.clock.issued(v) {
            return Err(GateError::ForeignState);
        }
        if self.clock.current() != Some(v) {
            return Err(GateError::StateChanged);
        }
        if g.last_executed.is_some_and(|last| v.seq() <= last) {
            return Err(GateError::AlreadyActed);
        }
        Ok(())
    }

    fn request(&self, g: &mut GateInner, purpose: Purpose, now: Instant) -> ConfirmRequest {
        // Idempotent for the same purpose in the same generation (review
        // m-4): re-proposing does not withdraw what the user is looking at.
        if let Some(p) = &g.pending
            && p.req.purpose == purpose
            && p.req.generation == g.generation
            && p.req.epoch == self.stop.epoch()
            && now <= p.req.expires
        {
            return p.req.clone();
        }
        let message = match &purpose {
            Purpose::Run(a) => Message::new("gate-needs-confirm")
                .arg("action", a.action().kind.clone())
                .arg("details", details(a.action()))
                .arg("version", a.version().seq()),
            Purpose::EnterAuto => Message::new("gate-needs-confirm-auto"),
        };
        let id = g.next_id;
        g.next_id = g.next_id.wrapping_add(1);
        let r = ConfirmRequest {
            id,
            gate: self.id,
            purpose,
            epoch: self.stop.epoch(),
            generation: g.generation,
            created: now,
            // Clamped TTL; on overflow the request is born expired.
            expires: now.checked_add(self.ttl).unwrap_or(now),
            message,
        };
        g.pending = Some(Pending {
            req: r.clone(),
            shown_at: None,
        });
        r
    }

    fn mint(&self, g: &mut GateInner, legal: LegalAction, expires: Instant, auto: bool) -> Permit {
        let id = g.next_id;
        g.next_id = g.next_id.wrapping_add(1);
        g.live_permit = Some(id);
        g.permitted = Some((legal.version().seq(), g.generation));
        Permit {
            id,
            gate: self.id,
            legal,
            epoch: self.stop.epoch(),
            generation: g.generation,
            expires,
            auto,
        }
    }

    /// The "cycle assist mode" hotkey: Advice -> SingleStep -> (confirm)
    /// Auto -> Advice. Entering SingleStep or Auto needs the
    /// preconditions; entering Auto also needs a confirm gesture.
    pub fn cycle_mode(&self) -> ModeChange {
        let now = Instant::now();
        let Ok(mut g) = self.lock() else {
            return ModeChange::Refused("gate-denied-stopped".into());
        };
        match self.effective(&mut g) {
            AssistMode::Stopped => ModeChange::Refused("gate-denied-stopped".into()),
            AssistMode::Auto => {
                self.set_mode(&mut g, AssistMode::Advice);
                ModeChange::Changed(AssistMode::Advice)
            }
            m @ (AssistMode::Advice | AssistMode::SingleStep) => {
                if let Err(e) = self.pre(None) {
                    if g.mode != AssistMode::Advice {
                        self.set_mode(&mut g, AssistMode::Advice);
                    }
                    return ModeChange::Refused(deny_of(&e));
                }
                if m == AssistMode::Advice {
                    self.set_mode(&mut g, AssistMode::SingleStep);
                    ModeChange::Changed(AssistMode::SingleStep)
                } else {
                    ModeChange::NeedsConfirm(self.request(&mut g, Purpose::EnterAuto, now))
                }
            }
        }
    }

    /// Asks whether `legal` may run. Only actions that passed
    /// `enforce_legal_at` for the **current** observation are considered.
    pub fn propose(&self, legal: &LegalAction) -> GateDecision {
        let now = Instant::now();
        let mut g = match self.lock() {
            Ok(g) => g,
            Err(_) => return GateDecision::Deny("gate-denied-stopped".into()),
        };
        match self.effective(&mut g) {
            AssistMode::Stopped => return GateDecision::Deny("gate-denied-stopped".into()),
            AssistMode::Advice => return GateDecision::Deny("gate-denied-mode".into()),
            AssistMode::SingleStep | AssistMode::Auto => {}
        }
        let mode = g.mode;
        if let Err(e) = self.check_version(&g, legal.version()) {
            return GateDecision::Deny(deny_of(&e));
        }
        if let Err(e) = self.pre(Some(legal.phase())) {
            return GateDecision::Deny(deny_of(&e));
        }
        match self.policy.classify(legal.action(), legal.phase()) {
            KindClass::Unknown => GateDecision::Deny(
                Message::new("gate-denied-unknown").arg("kind", legal.action().kind.clone()),
            ),
            KindClass::AutoOk if mode == AssistMode::Auto => {
                if g.permitted == Some((legal.version().seq(), g.generation)) {
                    return GateDecision::Deny("gate-denied-already-permitted".into());
                }
                let Some(expires) = now.checked_add(self.permit_ttl()) else {
                    return GateDecision::Deny("gate-denied-mode".into());
                };
                GateDecision::Allow(self.mint(&mut g, legal.clone(), expires, true))
            }
            KindClass::AutoOk | KindClass::AlwaysConfirm => {
                GateDecision::NeedsConfirm(self.request(&mut g, Purpose::Run(legal.clone()), now))
            }
        }
    }

    /// The HUD presented a frame that contains `req`. Confirm presses
    /// count only from [`MIN_CONFIRM_DWELL`] after the first such frame.
    pub fn mark_shown(&self, req: &ConfirmRequest) -> Result<(), GateError> {
        let now = Instant::now();
        let mut g = self.lock()?;
        match g.pending.as_mut() {
            Some(p) if p.req.id == req.id && req.gate == self.id => {
                p.shown_at.get_or_insert(now);
                Ok(())
            }
            _ => Err(GateError::UnknownRequest),
        }
    }

    /// Takes `req` out of the pending set if it is exactly the live request
    /// and `gesture` is a valid confirmation of it. Every failure after the
    /// request was found also consumes it (fail-closed).
    fn take(
        &self,
        g: &mut GateInner,
        req: &ConfirmRequest,
        gesture: &UserGesture,
        now: Instant,
    ) -> Result<ConfirmRequest, GateError> {
        if req.gate != self.id || g.pending.as_ref().is_none_or(|p| p.req.id != req.id) {
            return Err(GateError::UnknownRequest);
        }
        let Some(Pending {
            req: stored,
            shown_at,
        }) = g.pending.take()
        else {
            return Err(GateError::UnknownRequest);
        };
        // Each gesture counts once, whatever happens next.
        if gesture.serial() <= g.last_gesture {
            return Err(GateError::StalePress);
        }
        g.last_gesture = gesture.serial();
        if &stored != req {
            return Err(GateError::ActionMismatch);
        }
        if self.stop.epoch() != stored.epoch {
            return Err(GateError::Stopped);
        }
        if stored.generation != g.generation {
            return Err(GateError::ModeChanged);
        }
        if now > stored.expires || gesture.at() > stored.expires {
            return Err(GateError::Expired);
        }
        if gesture.kind() != GestureKind::Confirm
            || gesture.at() > now
            || now.saturating_duration_since(gesture.at()) > GESTURE_MAX_AGE
        {
            return Err(GateError::StalePress);
        }
        let Some(shown) = shown_at else {
            return Err(GateError::NotShown);
        };
        if gesture.at() < shown {
            return Err(GateError::StalePress);
        }
        if gesture.at() < shown + min_dwell() {
            return Err(GateError::TooEarly);
        }
        let phase = match &stored.purpose {
            Purpose::Run(a) => Some(a.phase()),
            Purpose::EnterAuto => None,
        };
        self.pre(phase)?;
        Ok(stored)
    }

    /// The user confirmed `req` with a hardware gesture. Returns a permit
    /// for exactly `req`'s action if the observation is still the one it
    /// was computed for.
    pub fn confirm_action(
        &self,
        req: &ConfirmRequest,
        gesture: UserGesture,
    ) -> Result<Permit, GateError> {
        let now = Instant::now();
        let mut g = self.lock()?;
        let mode = self.effective(&mut g);
        if !matches!(mode, AssistMode::SingleStep | AssistMode::Auto) {
            if g.pending.as_ref().is_some_and(|p| p.req.id == req.id) {
                g.pending = None;
            }
            return Err(if mode == AssistMode::Stopped {
                GateError::Stopped
            } else {
                GateError::ModeChanged
            });
        }
        let stored = self.take(&mut g, req, &gesture, now)?;
        let Purpose::Run(legal) = stored.purpose else {
            return Err(GateError::ActionMismatch);
        };
        self.check_version(&g, legal.version())?;
        let expires = now
            .checked_add(self.permit_ttl())
            .map_or(stored.expires, |t| t.min(stored.expires));
        Ok(self.mint(&mut g, legal, expires, false))
    }

    /// The user confirmed the "enter auto-play" request with a gesture.
    pub fn confirm_auto(
        &self,
        req: &ConfirmRequest,
        gesture: UserGesture,
    ) -> Result<(), GateError> {
        let now = Instant::now();
        let mut g = self.lock()?;
        if self.effective(&mut g) != AssistMode::SingleStep {
            if g.pending.as_ref().is_some_and(|p| p.req.id == req.id) {
                g.pending = None;
            }
            return Err(GateError::ModeChanged);
        }
        let stored = self.take(&mut g, req, &gesture, now)?;
        if stored.purpose != Purpose::EnterAuto {
            return Err(GateError::ActionMismatch);
        }
        self.set_mode(&mut g, AssistMode::Auto);
        Ok(())
    }

    /// Redeems `permit` for running `expected`. Consumes the permit and the
    /// state version (at most one execution per observation).
    pub(crate) fn begin(
        &self,
        permit: Permit,
        expected: &LegalAction,
    ) -> Result<Execution<'_>, GateError> {
        let now = Instant::now();
        if permit.gate != self.id {
            return Err(GateError::UnknownRequest);
        }
        let mut g = self.lock()?;
        let mode = self.effective(&mut g);
        if mode == AssistMode::Stopped || self.stop.epoch() != permit.epoch {
            return Err(GateError::Stopped);
        }
        if permit.generation != g.generation
            || !matches!(mode, AssistMode::SingleStep | AssistMode::Auto)
            || (permit.auto && mode != AssistMode::Auto)
        {
            return Err(GateError::ModeChanged);
        }
        if g.live_permit != Some(permit.id) {
            return Err(GateError::UnknownRequest);
        }
        g.live_permit = None;
        if now > permit.expires {
            return Err(GateError::Expired);
        }
        if &permit.legal != expected {
            return Err(GateError::ActionMismatch);
        }
        self.check_version(&g, permit.legal.version())?;
        self.pre(Some(permit.legal.phase()))?;
        g.last_executed = Some(permit.legal.version().seq());
        Ok(Execution::new(
            self,
            permit.legal,
            permit.epoch,
            permit.generation,
            Arc::new(RunState::default()),
        ))
    }

    /// Checks before one input event of a running execution: stop epoch,
    /// mode generation and every precondition, read now.
    pub(crate) fn check_event(
        &self,
        epoch: StopEpoch,
        generation: u64,
        phase: Phase,
    ) -> Result<(), GateError> {
        if self.stop.epoch() != epoch {
            return Err(GateError::Stopped);
        }
        if self.current_generation() != generation {
            return Err(GateError::ModeChanged);
        }
        self.pre(Some(phase))
    }
}
