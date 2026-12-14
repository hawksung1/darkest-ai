//! The Actuator: turns one legalized action into one gated click per call.
//!
//! One call = one click (one step of the action's plan). A multi-step plan
//! (skill, then target) is carried over several calls, each with its own
//! fresh observation, badge and permit, as the HUD's click flow needs
//! (D-070: every click has its number displayed before it is sent). The
//! progress through a plan is kept here, bound to the action's identity and
//! to an age limit.
//!
//! `Actuator::execute` (crate-private) contains every check of this crate
//! and talks to the input only through a `Sink`; [`Actuator::perform`] is
//! the only public way to click: it redeems a gate `Permit`, takes the
//! spare slot from the gate's own armed guard and wires the sink to the
//! gate's `Execution`, which re-checks the stop, the mode generation and
//! the gate's own preconditions before every event and releases held input
//! on every exit.
//!
//! A plan is **frozen** when it starts: the target list is kept with the
//! number of clicks done. A later observation continues it only when the
//! plan rebuilt from that observation is exactly the rest of the frozen
//! plan (or the same plan on a stationary sub-screen); anything else
//! restarts at step 0, and the whole plan must be resolvable (every
//! target verified and on the window) before its first click.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::{LegalAction, StateWatch};
use dd_ui::control::{
    ActuateError, Execution, Gate, GateError, InputEvent, MIN_CONFIRM_DWELL, MouseButton, Permit,
    SCREEN_MAX_AGE, actuate,
};

use crate::error::Refusal;
use crate::host::{BadgeSource, Host, ScreenProbe, StartConsent, StopFile, StopSignal};
use crate::limits::{InFlight, RateLimiter};
use crate::plan::{ClickPlan, PlanContext, build_plan, continues};
use crate::target::{ClickTarget, Dd1Layout, Layout, TargetId};

/// Timing and limits. [`Config::sanitized`] (applied by [`Actuator::new`])
/// clamps every value to its safe range: a setting can only make the
/// Actuator slower or stricter than these floors, never faster.
#[derive(Debug, Clone)]
pub struct Config {
    /// A badge must have been on screen this long before its click.
    pub badge_dwell: Duration,
    /// The latest frame with the badge may be at most this old.
    pub badge_max_age: Duration,
    /// Minimum gap between clicks.
    pub min_interval: Duration,
    /// Most clicks in any 60 s.
    pub max_per_minute: usize,
    /// Time between button down and up.
    pub click_hold: Duration,
    /// A started plan is dropped after this long without its next step.
    pub progress_max_age: Duration,
    /// The user must have been idle this long before our first click (or
    /// our last input must be the last input on the PC).
    pub idle_min: Duration,
    /// Consecutive anomalies (wrong screen or process) that latch the stop.
    pub max_anomalies: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            badge_dwell: MIN_CONFIRM_DWELL,
            badge_max_age: Duration::from_millis(750),
            min_interval: Duration::from_millis(600),
            max_per_minute: 40,
            click_hold: Duration::from_millis(60),
            progress_max_age: Duration::from_secs(8),
            idle_min: Duration::from_secs(60),
            max_anomalies: 5,
        }
    }
}

impl Config {
    /// The same values forced into the safe ranges.
    pub fn sanitized(self) -> Config {
        Config {
            badge_dwell: self.badge_dwell.max(MIN_CONFIRM_DWELL),
            badge_max_age: self
                .badge_max_age
                .clamp(Duration::from_millis(100), Duration::from_secs(2)),
            min_interval: self.min_interval.max(crate::limits::MIN_INTERVAL_FLOOR),
            max_per_minute: self
                .max_per_minute
                .clamp(1, crate::limits::MAX_PER_MINUTE_CEILING),
            click_hold: self
                .click_hold
                .clamp(Duration::from_millis(20), Duration::from_millis(150)),
            progress_max_age: self.progress_max_age.min(Duration::from_secs(30)),
            idle_min: self.idle_min.max(Duration::from_secs(30)),
            max_anomalies: self.max_anomalies.clamp(1, 5),
        }
    }
}

/// Inputs the Actuator depends on.
pub struct Deps {
    pub host: Arc<dyn Host>,
    pub screen: Arc<dyn ScreenProbe>,
    pub badges: Arc<dyn BadgeSource>,
    pub consent: Arc<dyn StartConsent>,
    pub stop: Arc<dyn StopSignal>,
    pub stop_file: StopFile,
    /// The observation clock's read-only view (`SafetyRoot::state_clock`).
    pub clock: StateWatch,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Deps(..)")
    }
}

/// One click request: everything the Actuator needs to know about it.
#[derive(Debug)]
pub struct ClickRequest<'a> {
    /// The legalized action (proof of `enforce_legal`).
    pub legal: &'a LegalAction,
    /// What the screen reader says now (plan building).
    pub ctx: &'a PlanContext,
    /// The whole percent of the click as logged in the advice record; it
    /// must equal the number on the badge. `None` = no click.
    pub advice_pct: Option<u8>,
}

/// The click the HUD must show a badge for before [`Actuator::perform`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingStep {
    /// 0-based step of the plan.
    pub index: usize,
    pub total: usize,
    /// Badge key of the target to draw.
    pub badge_key: String,
}

/// What one call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickReport {
    pub badge_key: String,
    pub index: usize,
    pub total: usize,
    /// Screen pixel that was clicked.
    pub point: (i32, i32),
    /// The plan is complete.
    pub done: bool,
}

/// Where events go. The gate's `Execution` in production, a recorder in
/// tests.
pub(crate) trait Sink {
    fn send(&self, ev: InputEvent) -> Result<(), Refusal>;
}

struct ExecSink<'a, 'g>(&'a Execution<'g>);

impl Sink for ExecSink<'_, '_> {
    fn send(&self, ev: InputEvent) -> Result<(), Refusal> {
        self.0.send(ev).map_err(|e| match e {
            ActuateError::Gate(g) => Refusal::Gate(g),
            ActuateError::Failed(m) => Refusal::SendFailed(m),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Progress {
    kind: String,
    params: std::collections::BTreeMap<String, dd_core::ParamValue>,
    /// The whole plan as it was when it started.
    frozen: Vec<TargetId>,
    /// Clicks done (index of the next one in `frozen`).
    next: usize,
    at: Instant,
}

#[derive(Debug, Default)]
struct State {
    /// `(pid, start_key)` of the game process the session is bound to.
    bound: Option<(u32, u64)>,
    progress: Option<Progress>,
    /// When our last input finished.
    last_ours: Option<Instant>,
    anomalies: u32,
}

/// The Actuator. Holds no OS handle and sends nothing by itself.
pub struct Actuator {
    d: Deps,
    /// The target source: the production layout, fixed. Only tests swap it.
    layout: Arc<dyn Layout>,
    cfg: Config,
    rate: RateLimiter,
    flight: InFlight,
    state: Mutex<State>,
}

impl std::fmt::Debug for Actuator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Actuator")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

/// Idle-time granularity (a tick of `GetLastInputInfo`).
const IDLE_GRANULARITY: Duration = Duration::from_millis(50);

impl Actuator {
    pub fn new(deps: Deps, cfg: Config) -> Actuator {
        let cfg = cfg.sanitized();
        Actuator::build(
            deps,
            Arc::new(Dd1Layout),
            cfg.clone(),
            RateLimiter::new(cfg.min_interval, cfg.max_per_minute),
        )
    }

    fn build(d: Deps, layout: Arc<dyn Layout>, cfg: Config, rate: RateLimiter) -> Actuator {
        Actuator {
            d,
            layout,
            cfg,
            rate,
            flight: InFlight::default(),
            state: Mutex::new(State::default()),
        }
    }

    /// Tests only: unclamped timing.
    #[cfg(test)]
    pub(crate) fn for_test(d: Deps, layout: Arc<dyn Layout>, cfg: Config) -> Actuator {
        let rate = RateLimiter::for_test(cfg.min_interval, cfg.max_per_minute);
        Actuator::build(d, layout, cfg, rate)
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Forgets the bound process and the plan progress (a new session).
    pub fn reset_session(&self) {
        *self.st() = State::default();
    }

    /// The plan for `legal` right now (`build_plan`), for the HUD.
    pub fn plan(&self, req: &ClickRequest<'_>) -> ClickPlan {
        build_plan(req.legal, req.ctx)
    }

    /// The frozen plan and the index of the click to make now: the
    /// started plan when the rebuilt `plan` continues it, else the rebuilt
    /// plan from its first click.
    fn pick(
        &self,
        req: &ClickRequest<'_>,
        plan: &ClickPlan,
        now: Instant,
    ) -> (Vec<TargetId>, usize) {
        let a = req.legal.action();
        let rebuilt: Vec<TargetId> = plan.steps().iter().map(|s| s.target).collect();
        if let Some(p) = &self.st().progress
            && p.kind == a.kind
            && p.params == a.params
            && p.next < p.frozen.len()
            && now.saturating_duration_since(p.at) <= self.cfg.progress_max_age
            && continues(&p.frozen, p.next, &rebuilt, req.ctx.sub)
        {
            return (p.frozen.clone(), p.next);
        }
        (rebuilt, 0)
    }

    /// The click whose badge must be on screen before it is sent. No side
    /// effects. `None` = nothing to click (empty plan).
    pub fn pending_step(&self, req: &ClickRequest<'_>) -> Option<PendingStep> {
        let plan = self.plan(req);
        if plan.is_empty() {
            return None;
        }
        let (frozen, index) = self.pick(req, &plan, Instant::now());
        Some(PendingStep {
            index,
            total: frozen.len(),
            badge_key: frozen[index].badge_key(),
        })
    }

    /// Checks that need no plan: stop, STOP file, slot, version. (The start
    /// consent is spent separately, right before the first event.)
    fn guards(&self, req: &ClickRequest<'_>, slot: Option<u8>) -> Result<(), Refusal> {
        if self.d.stop.is_stopped() {
            return Err(Refusal::Stopped);
        }
        if self.d.stop_file.present() {
            self.d.stop.trigger();
            return Err(Refusal::StopFile);
        }
        match slot {
            None => return Err(Refusal::NoSlot),
            Some(0) => return Err(Refusal::ProfileZero),
            Some(_) => {}
        }
        let v = req.legal.version();
        // the screen facts must come from the observation the action is
        // legal in (an unbound context is refused)
        if req.ctx.version != Some(v) {
            return Err(Refusal::ContextMismatch);
        }
        if !self.d.clock.issued(v) {
            return Err(Refusal::ForeignObservation);
        }
        if self.d.clock.current() != Some(v) {
            return Err(Refusal::StaleObservation);
        }
        Ok(())
    }

    /// The facts that must hold right before an event: the screen and
    /// sub-screen (the live read, the request's context and the target must
    /// all agree), the window, the process, the point. `targets` are the
    /// rest of the plan, the first being the click about to be made: every
    /// one must map to a point on the window. Returns the screen pixel of
    /// the first.
    fn live(&self, req: &ClickRequest<'_>, targets: &[ClickTarget]) -> Result<(i32, i32), Refusal> {
        let target = targets.first().ok_or(Refusal::EmptyPlan)?;
        let now = Instant::now();
        let read = self.d.screen.current().ok_or(Refusal::ScreenUnread)?;
        if read.at > now || now.duration_since(read.at) > SCREEN_MAX_AGE {
            return Err(Refusal::ScreenUnread);
        }
        if read.screen != req.ctx.screen || read.screen != target.screen() {
            return Err(Refusal::WrongScreen);
        }
        if read.sub != req.ctx.sub {
            return Err(Refusal::WrongSubScreen);
        }
        if !target.subs().is_empty() {
            match read.sub {
                Some(s) if target.subs().contains(&s) => {}
                _ => return Err(Refusal::WrongSubScreen),
            }
        }
        let w = self.d.host.window().map_err(Refusal::WindowUnavailable)?;
        if !w.image_ok {
            return Err(Refusal::WrongProcess);
        }
        if !w.foreground || w.minimized {
            return Err(Refusal::NotForeground);
        }
        if !w.per_monitor_aware {
            return Err(Refusal::DpiUnaware);
        }
        {
            let mut s = self.st();
            match s.bound {
                None => s.bound = Some((w.pid, w.start_key)),
                Some(b) if b != (w.pid, w.start_key) => return Err(Refusal::ProcessChanged),
                Some(_) => {}
            }
        }
        let mut first = None;
        for t in targets {
            let (px, py) = w.geometry.to_screen(t.point())?;
            if !w.virtual_screen.contains(px, py) {
                return Err(Refusal::PointOutside);
            }
            first.get_or_insert((px, py));
        }
        let (px, py) = first.ok_or(Refusal::EmptyPlan)?;
        if self.d.host.pid_at(px, py) != Some(w.pid) {
            return Err(Refusal::PointOutside);
        }
        Ok((px, py))
    }

    fn badge(&self, key: &str, req: &ClickRequest<'_>, now: Instant) -> Result<(), Refusal> {
        let want = req.advice_pct.ok_or(Refusal::NoAdviceNumber)?;
        let b = self.d.badges.badge(key).ok_or(Refusal::NoBadge)?;
        if b.key != key {
            return Err(Refusal::NoBadge);
        }
        if b.version != req.legal.version() {
            return Err(Refusal::BadgeStale);
        }
        if b.pct != want {
            return Err(Refusal::BadgeNumberMismatch);
        }
        if now.saturating_duration_since(b.presented_at) > self.cfg.badge_max_age {
            return Err(Refusal::BadgeStale);
        }
        if now.saturating_duration_since(b.shown_since) < self.cfg.badge_dwell {
            return Err(Refusal::BadgeDwell);
        }
        Ok(())
    }

    /// The user has not touched the PC since our last input, or has been
    /// away for [`Config::idle_min`]. Interim rule (`GetLastInputInfo`
    /// based, as the PC helpers); see the design doc 5.
    fn user_away(&self, now: Instant) -> Result<(), Refusal> {
        let idle = self.d.host.user_idle().ok_or(Refusal::UserActive)?;
        if idle >= self.cfg.idle_min {
            return Ok(());
        }
        match self.st().last_ours {
            Some(t) if now.saturating_duration_since(t) <= idle + IDLE_GRANULARITY => Ok(()),
            _ => Err(Refusal::UserActive),
        }
    }

    /// Every check, then one click through `sink`. Crate-private: the
    /// public way to click is [`Actuator::perform`], which carries the
    /// gate's permit.
    pub(crate) fn execute(
        &self,
        req: &ClickRequest<'_>,
        slot: Option<u8>,
        sink: &dyn Sink,
    ) -> Result<ClickReport, Refusal> {
        let r = self.execute_inner(req, slot, sink);
        let mut s = self.st();
        match &r {
            Ok(_) => s.anomalies = 0,
            Err(
                Refusal::WrongScreen
                | Refusal::WrongSubScreen
                | Refusal::WrongProcess
                | Refusal::ProcessChanged,
            ) => {
                s.progress = None;
                s.anomalies += 1;
                if s.anomalies >= self.cfg.max_anomalies {
                    self.d.stop.trigger();
                    return Err(Refusal::TooManyAnomalies);
                }
            }
            Err(Refusal::Stopped | Refusal::StopFile | Refusal::EmptyPlan) => s.progress = None,
            Err(_) => {}
        }
        r
    }

    fn execute_inner(
        &self,
        req: &ClickRequest<'_>,
        slot: Option<u8>,
        sink: &dyn Sink,
    ) -> Result<ClickReport, Refusal> {
        let _flight = self.flight.acquire().ok_or(Refusal::InFlight)?;
        self.guards(req, slot)?;
        let plan = self.plan(req);
        if plan.is_empty() {
            return Err(Refusal::EmptyPlan);
        }
        let kind = plan.kind().ok_or(Refusal::EmptyPlan)?;
        let now = Instant::now();
        let (frozen, index) = self.pick(req, &plan, now);
        // Resolve the whole rest of the plan before the first click: a plan
        // with a step that can never run is refused, not half done.
        let mut targets = Vec::with_capacity(frozen.len() - index);
        for &id in &frozen[index..] {
            let t = self.layout.resolve(id)?;
            if t.id() != id {
                return Err(Refusal::InvalidPlan("layout resolved another target"));
            }
            targets.push(t);
        }
        let key = frozen[index].badge_key();
        // The screen and window checks come before the badge and user
        // checks so that a click aimed at the wrong place is never "almost
        // sent".
        let (x, y) = self.live(req, &targets)?;
        self.badge(&key, req, now)?;
        self.user_away(now)?;
        self.rate.check(now)?;
        // The start consent is single use and covers exactly this click.
        if !self.d.consent.consume(kind, &key, req.legal.version()) {
            return Err(Refusal::NoConsent);
        }

        sink.send(InputEvent::MoveTo { x, y })?;
        // The cursor must be where the move put it: a hand on the mouse
        // (or a missed move) means no button goes down.
        if self.d.host.cursor_pos() != Some((x, y)) {
            return Err(Refusal::CursorMoved);
        }
        // Re-check right before the button goes down (the window may have
        // moved or lost focus during the move).
        match self
            .guards(req, slot)
            .and_then(|()| self.live(req, &targets))
        {
            Ok(p) if p == (x, y) => {}
            Ok(_) => return Err(Refusal::PointOutside),
            Err(e) => return Err(e),
        }
        sink.send(InputEvent::ButtonDown(MouseButton::Left))?;
        std::thread::sleep(self.cfg.click_hold);
        let up = sink.send(InputEvent::ButtonUp(MouseButton::Left));
        let finished = Instant::now();
        self.rate.record(finished);
        let total = frozen.len();
        {
            let mut s = self.st();
            s.last_ours = Some(finished);
            let a = req.legal.action();
            s.progress = (index + 1 < total).then(|| Progress {
                kind: a.kind.clone(),
                params: a.params.clone(),
                frozen,
                next: index + 1,
                at: finished,
            });
        }
        up?;
        Ok(ClickReport {
            badge_key: key,
            index,
            total,
            point: (x, y),
            done: index + 1 == total,
        })
    }

    /// The production entry: redeems the gate `permit` for `req.legal` and
    /// sends one click through the gate's `Execution`. The spare slot is
    /// the one the gate's own armed test-slot guard designates (nothing the
    /// caller says). A refusal sends no button event. A backend failure
    /// latches the gate's stop (the gate's rule for any actuator failure)
    /// and releases held input; a gate error stays typed end to end so that
    /// a lost precondition after the first event latches the stop too.
    pub fn perform(
        &self,
        gate: &Gate,
        permit: Permit,
        req: &ClickRequest<'_>,
    ) -> Result<ClickReport, Refusal> {
        let slot = gate.designated_slot();
        // Cheap checks before the permit is spent.
        self.guards(req, slot)?;
        let mut body = Body {
            act: self,
            req,
            slot,
            out: None,
        };
        actuate(gate, &mut body, permit, req.legal).map_err(|e| match e {
            ActuateError::Gate(g) => Refusal::Gate(g),
            ActuateError::Failed(m) => Refusal::SendFailed(m),
        })?;
        body.out
            .unwrap_or(Err(Refusal::InvalidPlan("no result from the body")))
    }
}

struct Body<'a, 'r> {
    act: &'a Actuator,
    req: &'a ClickRequest<'r>,
    slot: Option<u8>,
    out: Option<Result<ClickReport, Refusal>>,
}

impl dd_ui::control::Actuator for Body<'_, '_> {
    fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
        if exec.action() != self.req.legal.action() {
            return Err(ActuateError::Gate(GateError::ActionMismatch));
        }
        let r = self.act.execute(self.req, self.slot, &ExecSink(exec));
        let hard = match &r {
            Err(Refusal::SendFailed(m)) => Some(ActuateError::Failed(m.clone())),
            Err(Refusal::Gate(g)) => Some(ActuateError::Gate(g.clone())),
            _ => None,
        };
        self.out = Some(r);
        // A refusal is not a failure: no button event was sent.
        hard.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests;
