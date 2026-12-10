//! Assist modes, the ConfirmGate, permits and the emergency stop (design 7,
//! D-050, review M-7). **Interfaces and conservative defaults only**:
//! nothing here sends input, and no Actuator exists yet (CLAUDE.md rule 6).
//! An independent opus/high review of the first Actuator together with
//! this module is required before any input automation (review section 4).
//!
//! How the pieces fit:
//! - [`SafetyRoot::install`] creates, once per process, the one
//!   [`EmergencyStop`] (cloned to everything that may act), the
//!   [`StopReset`] capability (settings window only) and the [`ConfirmKey`]
//!   capability (hotkey service only).
//! - [`Gate`] owns the assist mode. [`Gate::propose`] returns `Allow` with a
//!   [`Permit`], `NeedsConfirm` with a [`ConfirmRequest`] (what the HUD
//!   shows), or `Deny`. Fail-closed: unknown kinds, missing safety
//!   preconditions, a stop, or a poisoned lock all deny.
//! - A confirmation is bound to the exact request shown: its action, the
//!   state version it was computed for, the stop epoch, and an expiry. Each
//!   request can be confirmed once (no replay); a key press older than the
//!   request does not count.
//! - A [`Permit`] cannot be built, cloned or reused outside this module.
//!   [`actuate`] redeems it against the action about to run and the
//!   current state version, hands the [`Actuator`] an [`Execution`] whose
//!   [`Execution::before_input`] must pass before **every** input event,
//!   and calls [`Actuator::release_all_held`] afterwards on every path
//!   (success, error, stop, panic).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dd_core::Action;

use crate::i18n::Message;

/// What the tool may do with its advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AssistMode {
    /// Show advice only; never send input.
    #[default]
    Advice,
    /// Run exactly one suggested action per user confirmation.
    SingleStep,
    /// Run suggested actions continuously (still gated).
    Auto,
    /// Halted by the emergency stop or a safety stop.
    Stopped,
}

impl AssistMode {
    pub fn message(self) -> Message {
        Message::new(match self {
            AssistMode::Advice => "mode-advice",
            AssistMode::SingleStep => "mode-single-step",
            AssistMode::Auto => "mode-auto",
            AssistMode::Stopped => "mode-stopped",
        })
    }

    /// The next mode for the "cycle assist mode" hotkey, as data. Never
    /// leaves `Stopped` and never jumps to `Auto` without passing
    /// `SingleStep`. [`Gate::cycle_mode`] additionally requires a confirm
    /// press to enter `Auto`.
    pub fn cycle(self) -> Self {
        match self {
            AssistMode::Advice => AssistMode::SingleStep,
            AssistMode::SingleStep => AssistMode::Auto,
            AssistMode::Auto => AssistMode::Advice,
            AssistMode::Stopped => AssistMode::Stopped,
        }
    }
}

// ---------------------------------------------------------------------------
// Emergency stop

/// State word: `epoch << 1 | stopped`. Every trigger increments the epoch,
/// so a reset can name exactly the trigger the user saw.
#[derive(Debug, Default)]
struct StopInner(AtomicU64);

/// The latched emergency stop. Cloned to every thread that might act; any
/// clone can trigger it; it stays triggered until the user resets it
/// through [`StopReset`]. There is no public constructor: the one instance
/// comes from [`SafetyRoot::install`], so no component can create a
/// private stop that no hotkey is wired to.
#[derive(Debug, Clone)]
pub struct EmergencyStop(Arc<StopInner>);

/// A snapshot of the stop: which trigger count, and whether it is latched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopEpoch(u64);

impl StopEpoch {
    pub fn is_stopped(self) -> bool {
        self.0 & 1 == 1
    }
}

impl EmergencyStop {
    fn new_unwired() -> Self {
        EmergencyStop(Arc::new(StopInner::default()))
    }

    /// Latches the stop (and starts a new epoch). Safe from any thread,
    /// any number of times.
    pub fn trigger(&self) {
        // Plain CAS loop (`fetch_update` is deprecated on newer toolchains,
        // its replacement does not exist on the MSRV).
        let a = &self.0.0;
        let mut v = a.load(Ordering::SeqCst);
        loop {
            let next = (((v >> 1) + 1) << 1) | 1;
            match a.compare_exchange_weak(v, next, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(cur) => v = cur,
            }
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.epoch().is_stopped()
    }

    pub fn epoch(&self) -> StopEpoch {
        StopEpoch(self.0.0.load(Ordering::SeqCst))
    }
}

/// The only way to clear the stop: held by the settings window, not
/// clonable. Two deliberate steps: [`StopReset::request`] when the user
/// opens "reset emergency stop", [`StopReset::confirm_by_user`] when they
/// confirm that dialog.
#[derive(Debug)]
pub struct StopReset {
    stop: EmergencyStop,
}

/// A pending reset of one specific trigger (not clonable).
#[derive(Debug)]
pub struct ResetTicket {
    state: u64,
}

/// Why a reset did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetError {
    /// The stop was triggered again after the dialog opened; the user must
    /// see and confirm the new trigger.
    TriggeredAgain,
    /// The stop is not latched.
    NotStopped,
}

impl StopReset {
    /// Step 1: the user opened the reset dialog. `None` if not stopped.
    pub fn request(&self) -> Option<ResetTicket> {
        let e = self.stop.epoch();
        e.is_stopped().then_some(ResetTicket { state: e.0 })
    }

    /// Step 2: the user confirmed. Clears the stop only if nothing
    /// triggered it since step 1 (compare-and-swap on the epoch), so a
    /// reset can never swallow a newer trigger.
    pub fn confirm_by_user(&self, ticket: ResetTicket) -> Result<(), ResetError> {
        if ticket.state & 1 == 0 {
            return Err(ResetError::NotStopped);
        }
        self.stop
            .0
            .0
            .compare_exchange(
                ticket.state,
                ticket.state & !1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .map(|_| ())
            .map_err(|_| ResetError::TriggeredAgain)
    }
}

/// The confirm hotkey's capability (hotkey service only, not clonable).
#[derive(Debug)]
pub struct ConfirmKey {
    _private: (),
}

/// One press of the confirm key, with its time. Only [`ConfirmKey`] makes
/// these, so other code cannot fake a user confirmation.
#[derive(Debug)]
pub struct ConfirmPress {
    at: Instant,
}

impl ConfirmKey {
    /// The confirm hotkey was pressed at `at`.
    pub fn press(&self, at: Instant) -> ConfirmPress {
        ConfirmPress { at }
    }
}

/// The process-wide safety handles. Created once.
#[derive(Debug)]
pub struct SafetyRoot {
    pub stop: EmergencyStop,
    pub reset: StopReset,
    pub confirm_key: ConfirmKey,
}

/// [`SafetyRoot::install`] was already called in this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlreadyInstalled;

static SAFETY_ROOT_INSTALLED: AtomicBool = AtomicBool::new(false);

impl SafetyRoot {
    /// Creates the one emergency stop with its reset and confirm
    /// capabilities. A second call in the same process fails.
    pub fn install() -> Result<SafetyRoot, AlreadyInstalled> {
        if SAFETY_ROOT_INSTALLED.swap(true, Ordering::SeqCst) {
            return Err(AlreadyInstalled);
        }
        Ok(SafetyRoot::unregistered())
    }

    fn unregistered() -> SafetyRoot {
        let stop = EmergencyStop::new_unwired();
        SafetyRoot {
            reset: StopReset { stop: stop.clone() },
            stop,
            confirm_key: ConfirmKey { _private: () },
        }
    }
}

/// Installs a panic hook that triggers `stop` before running the previous
/// hook, so a panic on any thread halts automation (review M-7 d).
pub fn install_panic_stop(stop: &EmergencyStop) {
    let stop = stop.clone();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        stop.trigger();
        prev(info);
    }));
}

// ---------------------------------------------------------------------------
// Preconditions

/// Conditions that must hold before any input may be sent (design 7,
/// review M-7 d/g). Checked when a permit is minted and before every input
/// event. `Err` carries the reason shown to the user.
pub trait SafetyPreconditions: Send + Sync {
    fn check(&self, now: Instant) -> Result<(), Message>;
}

/// The default: nothing is ready, so nothing may act (fail-closed).
#[derive(Debug, Clone, Copy, Default)]
pub struct NotReady;

impl SafetyPreconditions for NotReady {
    fn check(&self, _now: Instant) -> Result<(), Message> {
        Err(Message::new("gate-denied-preconditions").arg("reason", "safety service not running"))
    }
}

/// Precondition facts reported by the hotkey/hook service and the game
/// tracker. Every field defaults to "not satisfied".
#[derive(Debug, Clone, Default)]
pub struct SafetyStatus {
    /// Every emergency-stop chord registered (D-039).
    pub stop_keys_registered: bool,
    /// The confirm chord registered.
    pub confirm_key_registered: bool,
    /// Last heartbeat of the hotkey/hook thread.
    pub heartbeat: Option<Instant>,
    /// The game window is in the foreground.
    pub game_foreground: bool,
    /// The active save profile is a user-designated test slot (never
    /// `profile_0`) during development.
    pub test_slot: bool,
    /// `Some(false)` once confirmed that the tool is not elevated.
    pub elevated: Option<bool>,
}

/// Heartbeats older than this count as a dead hotkey/hook thread.
pub const HEARTBEAT_MAX_AGE: Duration = Duration::from_millis(500);

impl SafetyStatus {
    pub fn check_at(&self, now: Instant) -> Result<(), Message> {
        let fail =
            |r: &'static str| Err(Message::new("gate-denied-preconditions").arg("reason", r));
        if !self.stop_keys_registered {
            return fail("emergency stop keys not registered");
        }
        if !self.confirm_key_registered {
            return fail("confirm key not registered");
        }
        match self.heartbeat {
            Some(t) if now.saturating_duration_since(t) <= HEARTBEAT_MAX_AGE && t <= now => {}
            _ => return fail("hotkey service heartbeat missing"),
        }
        if !self.game_foreground {
            return fail("game not in the foreground");
        }
        if !self.test_slot {
            return fail("not on a designated test save slot");
        }
        if self.elevated != Some(false) {
            return fail("elevation not checked");
        }
        Ok(())
    }
}

impl SafetyPreconditions for Mutex<SafetyStatus> {
    fn check(&self, now: Instant) -> Result<(), Message> {
        match self.lock() {
            Ok(s) => s.check_at(now),
            Err(_) => {
                Err(Message::new("gate-denied-preconditions").arg("reason", "status lock poisoned"))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Action kinds

/// Kinds that always need confirmation; settings can add to this list but
/// never remove from it (review M-7 f).
pub const CONFIRM_FLOOR: &[&str] = &["retreat", "dismiss_hero", "embark", "spend", "abandon"];

/// Which kinds may run in auto mode and which always need confirmation.
/// Fields are private: kinds can only be added to the confirm side, and
/// the floor is always included. Unknown kinds are denied.
#[derive(Debug, Clone)]
pub struct KindPolicy {
    auto_ok: Vec<String>,
    extra_confirm: Vec<String>,
}

impl Default for KindPolicy {
    fn default() -> Self {
        KindPolicy {
            auto_ok: ["skill", "move", "pass"].map(String::from).to_vec(),
            extra_confirm: Vec::new(),
        }
    }
}

/// How a kind is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindClass {
    AlwaysConfirm,
    AutoOk,
    Unknown,
}

impl KindPolicy {
    /// Adds a kind that always needs confirmation.
    pub fn with_confirm(mut self, kind: &str) -> Self {
        self.extra_confirm.push(kind.to_owned());
        self
    }

    /// Allows a kind in auto mode (still confirmed if on the confirm side).
    pub fn with_auto(mut self, kind: &str) -> Self {
        self.auto_ok.push(kind.to_owned());
        self
    }

    /// Removes a kind from auto mode (safe direction).
    pub fn without_auto(mut self, kind: &str) -> Self {
        self.auto_ok.retain(|k| k != kind);
        self
    }

    /// Confirm side first, so a kind on both lists needs confirmation.
    pub fn classify(&self, kind: &str) -> KindClass {
        if CONFIRM_FLOOR.contains(&kind) || self.extra_confirm.iter().any(|k| k == kind) {
            KindClass::AlwaysConfirm
        } else if self.auto_ok.iter().any(|k| k == kind) {
            KindClass::AutoOk
        } else {
            KindClass::Unknown
        }
    }
}

// ---------------------------------------------------------------------------
// Gate

/// The observation/state version an action was computed for (e.g. a
/// counter bumped on every new observation). A permit for version `v` is
/// useless once the state moved on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StateVersion(pub u64);

/// Why the gate refused.
#[derive(Debug, Clone, PartialEq)]
pub enum GateError {
    /// The emergency stop is latched, or was triggered (and maybe reset)
    /// since the request/permit was made.
    Stopped,
    /// The mode no longer allows input.
    ModeChanged,
    /// The request or permit expired.
    Expired,
    /// The state moved on since the action was shown.
    StateChanged,
    /// The action to run is not the action that was shown/permitted.
    ActionMismatch,
    /// Not an outstanding request of this gate: already used (replay),
    /// never issued, or from another gate.
    UnknownRequest,
    /// The confirm press happened before the request was shown.
    StalePress,
    /// A safety precondition does not hold.
    Preconditions(Message),
    /// Denied by policy (reason).
    Denied(Message),
}

/// What a request asks the user to confirm.
#[derive(Debug, Clone, PartialEq)]
enum Purpose {
    Run(Action),
    EnterAuto,
}

/// A confirmation request, as shown to the user. Clonable (the HUD keeps a
/// copy), but it can be confirmed only once and only on this gate.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmRequest {
    id: u64,
    gate: u64,
    purpose: Purpose,
    version: StateVersion,
    epoch: StopEpoch,
    created: Instant,
    expires: Instant,
    message: Message,
}

impl ConfirmRequest {
    /// The action to confirm (`None` for "enter auto-play").
    pub fn action(&self) -> Option<&Action> {
        match &self.purpose {
            Purpose::Run(a) => Some(a),
            Purpose::EnterAuto => None,
        }
    }

    /// What the HUD shows.
    pub fn message(&self) -> &Message {
        &self.message
    }

    pub fn expires(&self) -> Instant {
        self.expires
    }
}

/// Permission to run exactly one action once. Only the gate mints these;
/// not clonable; consumed by [`actuate`].
#[derive(Debug)]
#[must_use = "a permit does nothing until redeemed with `actuate`"]
pub struct Permit {
    gate: u64,
    action: Action,
    version: StateVersion,
    epoch: StopEpoch,
    expires: Instant,
}

impl Permit {
    pub fn action(&self) -> &Action {
        &self.action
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
    /// Entering auto-play needs a confirm press ([`Gate::confirm_auto`]).
    NeedsConfirm(ConfirmRequest),
    /// Nothing changed (stopped or preconditions missing); the reason.
    Refused(Message),
}

#[derive(Debug)]
struct GateInner {
    mode: AssistMode,
    /// Stop state when the mode was last set; any trigger since then
    /// drops the mode back to Advice (a reset never resumes automation).
    mode_epoch: StopEpoch,
    next_id: u64,
    pending: HashMap<u64, ConfirmRequest>,
}

static NEXT_GATE_ID: AtomicU64 = AtomicU64::new(1);

/// Default lifetime of confirm requests and permits.
pub const DEFAULT_TTL: Duration = Duration::from_secs(10);

/// The ConfirmGate: owns the assist mode, mints permits.
pub struct Gate {
    id: u64,
    stop: EmergencyStop,
    policy: KindPolicy,
    pre: Arc<dyn SafetyPreconditions>,
    ttl: Duration,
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

impl Gate {
    /// A gate in Advice mode.
    pub fn new(
        stop: EmergencyStop,
        policy: KindPolicy,
        pre: Arc<dyn SafetyPreconditions>,
        ttl: Duration,
    ) -> Gate {
        let mode_epoch = stop.epoch();
        Gate {
            id: NEXT_GATE_ID.fetch_add(1, Ordering::Relaxed),
            stop,
            policy,
            pre,
            ttl,
            inner: Mutex::new(GateInner {
                mode: AssistMode::Advice,
                mode_epoch,
                next_id: 1,
                pending: HashMap::new(),
            }),
        }
    }

    /// Locks the state; a poisoned lock triggers the stop (fail-closed).
    fn lock(&self) -> Result<MutexGuard<'_, GateInner>, GateError> {
        self.inner.lock().map_err(|_| {
            self.stop.trigger();
            GateError::Stopped
        })
    }

    /// The effective mode: `Stopped` while the stop is latched; `Advice`
    /// after any trigger since the mode was set.
    fn effective(&self, g: &mut GateInner) -> AssistMode {
        let e = self.stop.epoch();
        if e.is_stopped() {
            return AssistMode::Stopped;
        }
        if e != g.mode_epoch {
            g.mode = AssistMode::Advice;
            g.mode_epoch = e;
            g.pending.clear();
        }
        g.mode
    }

    pub fn mode(&self) -> AssistMode {
        match self.lock() {
            Ok(mut g) => self.effective(&mut g),
            Err(_) => AssistMode::Stopped,
        }
    }

    /// Back to advice (always allowed: the safe direction). Drops every
    /// pending request.
    pub fn set_advice(&self) {
        if let Ok(mut g) = self.lock() {
            g.mode = AssistMode::Advice;
            g.mode_epoch = self.stop.epoch();
            g.pending.clear();
        }
    }

    fn request(
        &self,
        g: &mut GateInner,
        purpose: Purpose,
        version: StateVersion,
        now: Instant,
    ) -> ConfirmRequest {
        let message = match &purpose {
            Purpose::Run(a) => Message::new("gate-needs-confirm").arg("action", a.kind.clone()),
            Purpose::EnterAuto => Message::new("gate-needs-confirm-auto"),
        };
        let id = g.next_id;
        g.next_id += 1;
        let r = ConfirmRequest {
            id,
            gate: self.id,
            purpose,
            version,
            epoch: self.stop.epoch(),
            created: now,
            expires: now + self.ttl,
            message,
        };
        // Only the newest request is live: showing a new one withdraws the
        // old, so a late press cannot confirm something no longer shown.
        g.pending.clear();
        g.pending.insert(id, r.clone());
        r
    }

    /// The "cycle assist mode" hotkey: Advice -> SingleStep -> (confirm)
    /// Auto -> Advice. Entering SingleStep or Auto needs the
    /// preconditions; entering Auto also needs a confirm press.
    pub fn cycle_mode(&self, now: Instant) -> ModeChange {
        let Ok(mut g) = self.lock() else {
            return ModeChange::Refused("gate-denied-stopped".into());
        };
        match self.effective(&mut g) {
            AssistMode::Stopped => ModeChange::Refused("gate-denied-stopped".into()),
            AssistMode::Auto => {
                g.mode = AssistMode::Advice;
                g.pending.clear();
                ModeChange::Changed(AssistMode::Advice)
            }
            m @ (AssistMode::Advice | AssistMode::SingleStep) => {
                if let Err(why) = self.pre.check(now) {
                    g.mode = AssistMode::Advice;
                    return ModeChange::Refused(why);
                }
                if m == AssistMode::Advice {
                    g.mode = AssistMode::SingleStep;
                    ModeChange::Changed(AssistMode::SingleStep)
                } else {
                    ModeChange::NeedsConfirm(self.request(
                        &mut g,
                        Purpose::EnterAuto,
                        StateVersion(0),
                        now,
                    ))
                }
            }
        }
    }

    /// Asks whether `action`, computed for state `version`, may run.
    pub fn propose(&self, action: &Action, version: StateVersion, now: Instant) -> GateDecision {
        let mut g = match self.lock() {
            Ok(g) => g,
            Err(_) => return GateDecision::Deny("gate-denied-stopped".into()),
        };
        let mode = self.effective(&mut g);
        if mode == AssistMode::Stopped {
            return GateDecision::Deny("gate-denied-stopped".into());
        }
        if mode == AssistMode::Advice {
            return GateDecision::Deny("gate-denied-mode".into());
        }
        if let Err(why) = self.pre.check(now) {
            return GateDecision::Deny(why);
        }
        match self.policy.classify(&action.kind) {
            KindClass::Unknown => GateDecision::Deny(
                Message::new("gate-denied-unknown").arg("kind", action.kind.clone()),
            ),
            KindClass::AutoOk if mode == AssistMode::Auto => GateDecision::Allow(Permit {
                gate: self.id,
                action: action.clone(),
                version,
                epoch: self.stop.epoch(),
                expires: now + self.ttl,
            }),
            KindClass::AutoOk | KindClass::AlwaysConfirm => GateDecision::NeedsConfirm(
                self.request(&mut g, Purpose::Run(action.clone()), version, now),
            ),
        }
    }

    /// Takes `req` out of the pending set if it is exactly the request this
    /// gate issued and still valid for `press`. Single use: a second call
    /// with the same (cloned) request fails with `UnknownRequest`.
    fn take(
        &self,
        g: &mut GateInner,
        req: &ConfirmRequest,
        press: &ConfirmPress,
        now: Instant,
    ) -> Result<ConfirmRequest, GateError> {
        if req.gate != self.id {
            return Err(GateError::UnknownRequest);
        }
        let stored = g.pending.remove(&req.id).ok_or(GateError::UnknownRequest)?;
        if &stored != req {
            return Err(GateError::ActionMismatch);
        }
        if self.stop.epoch() != stored.epoch {
            return Err(GateError::Stopped);
        }
        if now > stored.expires || press.at > stored.expires {
            return Err(GateError::Expired);
        }
        if press.at < stored.created {
            return Err(GateError::StalePress);
        }
        self.pre.check(now).map_err(GateError::Preconditions)?;
        Ok(stored)
    }

    /// The user pressed confirm while `req` was shown. Returns a permit for
    /// exactly `req`'s action if the state is still `current`.
    pub fn confirm_action(
        &self,
        req: &ConfirmRequest,
        press: ConfirmPress,
        current: StateVersion,
        now: Instant,
    ) -> Result<Permit, GateError> {
        let mut g = self.lock()?;
        let mode = self.effective(&mut g);
        if !matches!(mode, AssistMode::SingleStep | AssistMode::Auto) {
            g.pending.remove(&req.id);
            return Err(if mode == AssistMode::Stopped {
                GateError::Stopped
            } else {
                GateError::ModeChanged
            });
        }
        let stored = self.take(&mut g, req, &press, now)?;
        let Purpose::Run(action) = stored.purpose else {
            return Err(GateError::ActionMismatch);
        };
        if stored.version != current {
            return Err(GateError::StateChanged);
        }
        Ok(Permit {
            gate: self.id,
            action,
            version: stored.version,
            epoch: stored.epoch,
            expires: now + self.ttl,
        })
    }

    /// The user pressed confirm on the "enter auto-play" request.
    pub fn confirm_auto(
        &self,
        req: &ConfirmRequest,
        press: ConfirmPress,
        now: Instant,
    ) -> Result<(), GateError> {
        let mut g = self.lock()?;
        if self.effective(&mut g) != AssistMode::SingleStep {
            g.pending.remove(&req.id);
            return Err(GateError::ModeChanged);
        }
        let stored = self.take(&mut g, req, &press, now)?;
        if stored.purpose != Purpose::EnterAuto {
            return Err(GateError::ActionMismatch);
        }
        g.mode = AssistMode::Auto;
        Ok(())
    }

    /// Redeems `permit` for running `expected` on state `current`.
    fn begin(
        &self,
        permit: Permit,
        expected: &Action,
        current: StateVersion,
        now: Instant,
    ) -> Result<Execution<'_>, GateError> {
        if permit.gate != self.id {
            return Err(GateError::UnknownRequest);
        }
        let mode = self.mode();
        if mode == AssistMode::Stopped || self.stop.epoch() != permit.epoch {
            return Err(GateError::Stopped);
        }
        if !matches!(mode, AssistMode::SingleStep | AssistMode::Auto) {
            return Err(GateError::ModeChanged);
        }
        if now > permit.expires {
            return Err(GateError::Expired);
        }
        if &permit.action != expected {
            return Err(GateError::ActionMismatch);
        }
        if permit.version != current {
            return Err(GateError::StateChanged);
        }
        self.pre.check(now).map_err(GateError::Preconditions)?;
        Ok(Execution {
            gate: self,
            action: permit.action,
            epoch: permit.epoch,
        })
    }
}

// ---------------------------------------------------------------------------
// Actuator interface (no implementation sends input in this crate)

/// One permitted action being executed.
#[derive(Debug)]
pub struct Execution<'g> {
    gate: &'g Gate,
    action: Action,
    epoch: StopEpoch,
}

impl Execution<'_> {
    /// The only action the Actuator may perform.
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// Must pass before **every** input event (design 7): the stop has not
    /// been triggered since the permit, and the preconditions (foreground,
    /// heartbeat, ...) still hold.
    pub fn before_input(&self) -> Result<(), GateError> {
        if self.gate.stop.epoch() != self.epoch {
            return Err(GateError::Stopped);
        }
        self.gate
            .pre
            .check(Instant::now())
            .map_err(GateError::Preconditions)
    }
}

/// Why an actuation ended without success.
#[derive(Debug, Clone, PartialEq)]
pub enum ActuateError {
    /// The permit was not redeemable, or a check before an input event
    /// failed.
    Gate(GateError),
    /// The Actuator failed (its description).
    Failed(String),
}

/// Something that turns one permitted action into input events. Phase 3;
/// nothing in this crate implements it for real input.
pub trait Actuator {
    /// Performs `exec.action()`, calling `exec.before_input()?` before
    /// every single input event and stopping at the first error.
    fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError>;

    /// Releases every key and mouse button this Actuator holds down (a
    /// click is move + down + up; stopping in between must not leave a
    /// button held). Called by [`actuate`] after every `perform`, on
    /// success, error, stop and panic. Must be idempotent and must not
    /// panic.
    fn release_all_held(&mut self);
}

struct ReleaseOnDrop<'a, A: Actuator + ?Sized>(&'a mut A);

impl<A: Actuator + ?Sized> Drop for ReleaseOnDrop<'_, A> {
    fn drop(&mut self) {
        self.0.release_all_held();
    }
}

/// Redeems `permit` and runs it on `actuator`. `expected` is the action
/// the caller is about to run (the current advice) and `current` the
/// current state version: both must match what was permitted. Held input
/// is released on every exit path, including a panic in `perform`.
pub fn actuate<A: Actuator + ?Sized>(
    gate: &Gate,
    actuator: &mut A,
    permit: Permit,
    expected: &Action,
    current: StateVersion,
    now: Instant,
) -> Result<(), ActuateError> {
    let exec = gate
        .begin(permit, expected, current, now)
        .map_err(ActuateError::Gate)?;
    let guard = ReleaseOnDrop(actuator);
    let r = exec.before_input().map_err(ActuateError::Gate);
    let r = r.and_then(|()| guard.0.perform(&exec));
    drop(guard);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// All preconditions satisfied (tests only).
    struct Ready;
    impl SafetyPreconditions for Ready {
        fn check(&self, _now: Instant) -> Result<(), Message> {
            Ok(())
        }
    }

    fn root() -> SafetyRoot {
        SafetyRoot::unregistered()
    }

    fn gate(stop: &EmergencyStop) -> Gate {
        Gate::new(
            stop.clone(),
            KindPolicy::default(),
            Arc::new(Ready),
            DEFAULT_TTL,
        )
    }

    fn skill() -> Action {
        Action::new("skill").with("id", "smite").with("target", 1)
    }

    fn single_step(g: &Gate, now: Instant) {
        assert!(matches!(
            g.cycle_mode(now),
            ModeChange::Changed(AssistMode::SingleStep)
        ));
    }

    fn auto(g: &Gate, key: &ConfirmKey, now: Instant) {
        if g.mode() == AssistMode::Advice {
            single_step(g, now);
        }
        let ModeChange::NeedsConfirm(req) = g.cycle_mode(now) else {
            panic!("entering auto must need a confirm press")
        };
        assert_eq!(req.action(), None);
        g.confirm_auto(&req, key.press(now), now).expect("auto");
        assert_eq!(g.mode(), AssistMode::Auto);
    }

    fn request(g: &Gate, a: &Action, v: u64, now: Instant) -> ConfirmRequest {
        match g.propose(a, StateVersion(v), now) {
            GateDecision::NeedsConfirm(r) => r,
            other => panic!("expected NeedsConfirm, got {other:?}"),
        }
    }

    /// Records events instead of sending input.
    #[derive(Default)]
    struct Recorder {
        events: Vec<String>,
        held: usize,
        releases: usize,
    }

    impl Actuator for Recorder {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            for step in ["move", "down", "up"] {
                exec.before_input().map_err(ActuateError::Gate)?;
                self.events.push(format!("{step} {}", exec.action().kind));
                if step == "down" {
                    self.held += 1;
                }
                if step == "up" {
                    self.held -= 1;
                }
            }
            Ok(())
        }
        fn release_all_held(&mut self) {
            self.held = 0;
            self.releases += 1;
        }
    }

    #[test]
    fn default_gate_is_conservative() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        let weird = Action::new("teleport");
        // Advice: everything denied.
        assert!(matches!(
            g.propose(&skill(), StateVersion(1), now),
            GateDecision::Deny(_)
        ));
        single_step(&g, now);
        assert!(matches!(
            g.propose(&skill(), StateVersion(1), now),
            GateDecision::NeedsConfirm(_)
        ));
        assert!(matches!(
            g.propose(&weird, StateVersion(1), now),
            GateDecision::Deny(_)
        ));
        auto(&g, &r.confirm_key, now);
        assert!(matches!(
            g.propose(&skill(), StateVersion(1), now),
            GateDecision::Allow(_)
        ));
        assert!(matches!(
            g.propose(&Action::new("retreat"), StateVersion(1), now),
            GateDecision::NeedsConfirm(_)
        ));
        assert!(matches!(
            g.propose(&weird, StateVersion(1), now),
            GateDecision::Deny(_)
        ));
    }

    #[test]
    fn confirm_floor_cannot_be_removed_by_settings() {
        let p = KindPolicy::default()
            .with_auto("retreat")
            .with_auto("embark")
            .without_auto("retreat");
        for k in CONFIRM_FLOOR {
            assert_eq!(p.classify(k), KindClass::AlwaysConfirm, "{k}");
        }
        let p = KindPolicy::default().with_confirm("skill");
        assert_eq!(p.classify("skill"), KindClass::AlwaysConfirm);
        assert_eq!(
            KindPolicy::default()
                .without_auto("skill")
                .classify("skill"),
            KindClass::Unknown
        );
    }

    #[test]
    fn preconditions_fail_closed() {
        let r = root();
        let now = Instant::now();
        let g = Gate::new(
            r.stop.clone(),
            KindPolicy::default(),
            Arc::new(NotReady),
            DEFAULT_TTL,
        );
        assert!(matches!(g.cycle_mode(now), ModeChange::Refused(_)));
        assert_eq!(g.mode(), AssistMode::Advice);
        assert!(matches!(
            g.propose(&skill(), StateVersion(1), now),
            GateDecision::Deny(_)
        ));

        let mut st = SafetyStatus::default();
        assert!(st.check_at(now).is_err());
        st = SafetyStatus {
            stop_keys_registered: true,
            confirm_key_registered: true,
            heartbeat: Some(now),
            game_foreground: true,
            test_slot: true,
            elevated: Some(false),
        };
        assert!(st.check_at(now).is_ok());
        assert!(
            st.check_at(now + Duration::from_secs(2)).is_err(),
            "stale heartbeat"
        );
        for broken in [
            SafetyStatus {
                stop_keys_registered: false,
                ..st.clone()
            },
            SafetyStatus {
                confirm_key_registered: false,
                ..st.clone()
            },
            SafetyStatus {
                game_foreground: false,
                ..st.clone()
            },
            SafetyStatus {
                test_slot: false,
                ..st.clone()
            },
            SafetyStatus {
                elevated: None,
                ..st.clone()
            },
            SafetyStatus {
                elevated: Some(true),
                ..st.clone()
            },
            SafetyStatus {
                heartbeat: None,
                ..st.clone()
            },
        ] {
            assert!(broken.check_at(now).is_err(), "{broken:?}");
        }
        // Preconditions lost after a request: the confirm fails too.
        let status = Arc::new(Mutex::new(st));
        let g = Gate::new(
            r.stop.clone(),
            KindPolicy::default(),
            status.clone(),
            DEFAULT_TTL,
        );
        single_step(&g, now);
        let req = request(&g, &skill(), 1, now);
        status.lock().expect("lock").game_foreground = false;
        assert!(matches!(
            g.confirm_action(&req, r.confirm_key.press(now), StateVersion(1), now),
            Err(GateError::Preconditions(_))
        ));
    }

    #[test]
    fn confirmed_action_runs_once_and_releases_held_input() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        single_step(&g, now);
        let req = request(&g, &skill(), 7, now);
        assert_eq!(req.action(), Some(&skill()));
        let permit = g
            .confirm_action(&req, r.confirm_key.press(now), StateVersion(7), now)
            .expect("permit");
        let mut act = Recorder::default();
        actuate(&g, &mut act, permit, &skill(), StateVersion(7), now).expect("runs");
        assert_eq!(act.events, ["move skill", "down skill", "up skill"]);
        assert_eq!(act.releases, 1);
        // Replay of the same (cloned) request: refused.
        assert_eq!(
            g.confirm_action(&req, r.confirm_key.press(now), StateVersion(7), now)
                .err(),
            Some(GateError::UnknownRequest)
        );
    }

    #[test]
    fn mismatched_action_state_or_gate_is_refused() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        single_step(&g, now);
        let press = || r.confirm_key.press(now);

        // State moved on between showing and confirming.
        let req = request(&g, &skill(), 1, now);
        assert_eq!(
            g.confirm_action(&req, press(), StateVersion(2), now).err(),
            Some(GateError::StateChanged)
        );
        // A tampered copy of the request (another action) is not the one shown.
        let req = request(&g, &skill(), 1, now);
        let mut forged = req.clone();
        forged.purpose = Purpose::Run(Action::new("retreat"));
        assert_eq!(
            g.confirm_action(&forged, press(), StateVersion(1), now)
                .err(),
            Some(GateError::ActionMismatch)
        );
        // A newer request withdraws the older one.
        let old = request(&g, &skill(), 1, now);
        let new = request(&g, &Action::new("pass"), 1, now);
        assert_eq!(
            g.confirm_action(&old, press(), StateVersion(1), now).err(),
            Some(GateError::UnknownRequest)
        );
        // Permit redeemed for another action or another state version.
        let p = g
            .confirm_action(&new, press(), StateVersion(1), now)
            .expect("permit");
        let mut act = Recorder::default();
        assert_eq!(
            actuate(&g, &mut act, p, &skill(), StateVersion(1), now),
            Err(ActuateError::Gate(GateError::ActionMismatch))
        );
        let req = request(&g, &skill(), 1, now);
        let p = g
            .confirm_action(&req, press(), StateVersion(1), now)
            .expect("permit");
        assert_eq!(
            actuate(&g, &mut act, p, &skill(), StateVersion(2), now),
            Err(ActuateError::Gate(GateError::StateChanged))
        );
        assert!(act.events.is_empty());
        // Requests and permits of another gate are refused.
        let other = gate(&r.stop);
        single_step(&other, now);
        let req = request(&g, &skill(), 1, now);
        assert_eq!(
            other
                .confirm_action(&req, press(), StateVersion(1), now)
                .err(),
            Some(GateError::UnknownRequest)
        );
        let p = g
            .confirm_action(&req, press(), StateVersion(1), now)
            .expect("permit");
        assert_eq!(
            actuate(&other, &mut act, p, &skill(), StateVersion(1), now),
            Err(ActuateError::Gate(GateError::UnknownRequest))
        );
    }

    #[test]
    fn requests_and_permits_expire_and_old_presses_do_not_count() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        single_step(&g, now);
        let later = now + DEFAULT_TTL + Duration::from_millis(1);
        let req = request(&g, &skill(), 1, now);
        assert_eq!(
            g.confirm_action(&req, r.confirm_key.press(later), StateVersion(1), later)
                .err(),
            Some(GateError::Expired)
        );
        // A press queued before the request was shown.
        let t1 = now + Duration::from_secs(1);
        let req = request(&g, &skill(), 1, t1);
        assert_eq!(
            g.confirm_action(&req, r.confirm_key.press(now), StateVersion(1), t1)
                .err(),
            Some(GateError::StalePress)
        );
        // Permit used too late.
        let req = request(&g, &skill(), 1, now);
        let p = g
            .confirm_action(&req, r.confirm_key.press(now), StateVersion(1), now)
            .expect("permit");
        let mut act = Recorder::default();
        assert_eq!(
            actuate(&g, &mut act, p, &skill(), StateVersion(1), later),
            Err(ActuateError::Gate(GateError::Expired))
        );
    }

    #[test]
    fn concurrent_confirms_of_one_request_mint_one_permit() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        single_step(&g, now);
        let req = request(&g, &skill(), 1, now);
        let ok = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    if g.confirm_action(&req, r.confirm_key.press(now), StateVersion(1), now)
                        .is_ok()
                    {
                        ok.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(ok.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stop_invalidates_permits_and_reset_returns_to_advice() {
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        auto(&g, &r.confirm_key, now);
        let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
            panic!("auto-ok kind in auto mode")
        };
        r.stop.trigger();
        assert_eq!(g.mode(), AssistMode::Stopped);
        assert!(matches!(g.cycle_mode(now), ModeChange::Refused(_)));
        // Reset after the permit was minted: the permit stays dead.
        r.reset
            .confirm_by_user(r.reset.request().expect("stopped"))
            .expect("reset");
        assert!(!r.stop.is_stopped());
        assert_eq!(
            g.mode(),
            AssistMode::Advice,
            "a reset never resumes automation"
        );
        let mut act = Recorder::default();
        assert_eq!(
            actuate(&g, &mut act, p, &skill(), StateVersion(1), now),
            Err(ActuateError::Gate(GateError::Stopped))
        );
        assert!(act.events.is_empty());
        // Pending requests die with a trigger too.
        single_step(&g, now);
        let req = request(&g, &skill(), 1, now);
        r.stop.trigger();
        r.reset
            .confirm_by_user(r.reset.request().expect("stopped"))
            .expect("reset");
        assert!(
            g.confirm_action(&req, r.confirm_key.press(now), StateVersion(1), now)
                .is_err()
        );
    }

    #[test]
    fn reset_cannot_swallow_a_newer_trigger() {
        let r = root();
        assert!(r.reset.request().is_none());
        r.stop.trigger();
        let ticket = r.reset.request().expect("stopped");
        r.stop.trigger(); // pressed again while the dialog was open
        assert_eq!(
            r.reset.confirm_by_user(ticket),
            Err(ResetError::TriggeredAgain)
        );
        assert!(r.stop.is_stopped());
        // Concurrent triggers during a reset: the stop ends latched or the
        // reset failed; never a lost trigger.
        for _ in 0..200 {
            let ticket = r.reset.request().expect("stopped");
            let stop = r.stop.clone();
            let before = stop.epoch();
            let t = std::thread::spawn(move || stop.trigger());
            let res = r.reset.confirm_by_user(ticket);
            t.join().expect("join");
            assert!(r.stop.is_stopped() || res.is_ok());
            assert_ne!(r.stop.epoch(), before);
            if !r.stop.is_stopped() {
                r.stop.trigger();
            }
        }
    }

    #[test]
    fn stop_during_perform_halts_before_the_next_event_and_releases() {
        struct Slow<'a> {
            stop: &'a EmergencyStop,
            events: usize,
            released: bool,
        }
        impl Actuator for Slow<'_> {
            fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
                for i in 0..10 {
                    exec.before_input().map_err(ActuateError::Gate)?;
                    self.events += 1;
                    if i == 2 {
                        // Another thread hits the stop key mid-action.
                        let s = self.stop.clone();
                        std::thread::spawn(move || s.trigger())
                            .join()
                            .expect("join");
                    }
                }
                Ok(())
            }
            fn release_all_held(&mut self) {
                self.released = true;
            }
        }
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        auto(&g, &r.confirm_key, now);
        let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
            panic!("allow")
        };
        let mut act = Slow {
            stop: &r.stop,
            events: 0,
            released: false,
        };
        assert_eq!(
            actuate(&g, &mut act, p, &skill(), StateVersion(1), now),
            Err(ActuateError::Gate(GateError::Stopped))
        );
        assert_eq!(act.events, 3);
        assert!(act.released);
    }

    #[test]
    fn panic_in_perform_still_releases_held_input() {
        struct Panicky {
            released: Arc<AtomicBool>,
        }
        impl Actuator for Panicky {
            fn perform(&mut self, _exec: &Execution<'_>) -> Result<(), ActuateError> {
                panic!("actuator bug");
            }
            fn release_all_held(&mut self) {
                self.released.store(true, Ordering::SeqCst);
            }
        }
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        auto(&g, &r.confirm_key, now);
        let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
            panic!("allow")
        };
        let released = Arc::new(AtomicBool::new(false));
        let mut act = Panicky {
            released: released.clone(),
        };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            actuate(&g, &mut act, p, &skill(), StateVersion(1), now)
        }));
        assert!(res.is_err());
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn panic_hook_triggers_the_stop() {
        let r = root();
        install_panic_stop(&r.stop);
        let _ = std::thread::spawn(|| panic!("boom")).join();
        assert!(r.stop.is_stopped());
    }

    #[test]
    fn safety_root_installs_once_per_process() {
        let first = SafetyRoot::install();
        assert!(first.is_ok());
        assert_eq!(SafetyRoot::install().err(), Some(AlreadyInstalled));
    }

    #[test]
    fn mode_cycle_never_skips_single_step_or_leaves_stopped() {
        assert_eq!(AssistMode::Advice.cycle(), AssistMode::SingleStep);
        assert_eq!(AssistMode::SingleStep.cycle(), AssistMode::Auto);
        assert_eq!(AssistMode::Stopped.cycle(), AssistMode::Stopped);
        // On the gate, a double press of the cycle key never starts auto.
        let r = root();
        let now = Instant::now();
        let g = gate(&r.stop);
        single_step(&g, now);
        assert!(matches!(g.cycle_mode(now), ModeChange::NeedsConfirm(_)));
        assert_eq!(g.mode(), AssistMode::SingleStep);
        // An action request cannot be used to enter auto, and vice versa.
        let req = request(&g, &skill(), 1, now);
        assert_eq!(
            g.confirm_auto(&req, r.confirm_key.press(now), now).err(),
            Some(GateError::ActionMismatch)
        );
        let ModeChange::NeedsConfirm(auto_req) = g.cycle_mode(now) else {
            panic!("needs confirm")
        };
        assert_eq!(
            g.confirm_action(&auto_req, r.confirm_key.press(now), StateVersion(0), now)
                .err(),
            Some(GateError::ActionMismatch)
        );
        assert_eq!(g.mode(), AssistMode::SingleStep);
    }
}
