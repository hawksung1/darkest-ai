//! Unit tests of the safety layer. The `vuln_*` tests are the scenario
//! tests of `docs/reviews/2026-12-11-safety-gate-review.md` (formerly
//! `#[ignore]`d in `tests/safety_gate_vulns.rs`), now asserting the fixed
//! behaviour. They live here because the hardened API cannot be driven
//! from outside the crate: no public precondition trait, no public gate
//! constructor and no public gesture constructor exist. The harness swaps
//! only the OS probes (foreground, elevation, "slot ok" while no real
//! guard is armed) and the input backend (a recorder); every gate, stop,
//! gesture and execution path is the production code.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dd_core::{
    Action, LegalAction, Observation, Phase, RankedAction, StateClock, enforce_legal_at,
};

use super::env::{Env, FakeOs};
use super::exec::testing::Recording;
use super::gate::min_dwell;
use super::gesture::RawKeyEvent;
use super::slot::{SlotLister, SlotState, TestSlotGuard};
use super::stop::{install_panic_stop_for_test, reset_min_delay};
use super::test_lister::FsLister;
use super::*;
use crate::hotkeys::{VK_BACK, VK_CANCEL, VK_F9, VK_PAUSE};

const VK_LCONTROL: u16 = 0xA2;
const VK_LSHIFT: u16 = 0xA0;

struct T {
    root: SafetyRoot,
    os: Arc<FakeOs>,
    rec: Arc<Recording>,
}

fn harness() -> T {
    harness_with(GateConfig::default())
}

fn harness_with(cfg: GateConfig) -> T {
    let os = Arc::new(FakeOs::default());
    let rec = Arc::new(Recording::default());
    let root = SafetyRoot::build(cfg, Arc::new(Env::fake(os.clone())), rec.clone());
    T { root, os, rec }
}

fn skill() -> Action {
    Action::new("skill").with("id", "smite").with("target", 1)
}

fn key(vk: u16, down: bool) -> RawKeyEvent {
    RawKeyEvent {
        vk,
        down,
        injected: false,
        extra_info: 0,
        at: Instant::now(),
    }
}

impl T {
    fn env(&self) -> &Env {
        &self.root.hotkeys.env
    }

    fn gate(&self) -> &Gate {
        &self.root.gate
    }

    /// Every precondition satisfied (fresh heartbeat and combat screen).
    fn ready(&self) {
        self.os.game_in_front.store(true, Ordering::SeqCst);
        self.os.not_elevated.store(true, Ordering::SeqCst);
        self.os.slot_ok.store(true, Ordering::SeqCst);
        self.env().set_stop_registered(true);
        self.env().set_gesture_hook(true);
        self.beat(Phase::Combat);
    }

    fn beat(&self, phase: Phase) {
        self.root.hotkeys.heartbeat();
        self.root.screen.recognized(phase);
    }

    /// Feeds raw events; the gestures that came out.
    fn feed(&mut self, evs: &[RawKeyEvent]) -> Vec<UserGesture> {
        evs.iter()
            .filter_map(|e| self.root.gestures.on_key(*e))
            .collect()
    }

    /// The user presses F9 on the hardware keyboard (D-058).
    fn press(&mut self) -> UserGesture {
        let mut g = self.feed(&[key(VK_F9, true), key(VK_F9, false)]);
        assert_eq!(g.len(), 1, "one hardware confirm press");
        g.pop().expect("gesture")
    }

    fn legal_in(&self, a: Action, phase: Phase) -> LegalAction {
        let v = self.root.state_clock.observe();
        let obs = Observation::empty(phase);
        let mut out = enforce_legal_at(vec![RankedAction::new(a.clone(), 1.0)], &[a], &obs, v);
        out.pop().expect("legal").legal
    }

    /// A new observation and the given action legal in it (combat).
    fn legal(&self, a: Action) -> LegalAction {
        self.legal_in(a, Phase::Combat)
    }

    fn show_and_wait(&self, req: &ConfirmRequest) {
        self.gate().mark_shown(req).expect("shown");
        std::thread::sleep(min_dwell() + Duration::from_millis(5));
    }

    fn single_step(&self) {
        assert!(matches!(
            self.gate().cycle_mode(),
            ModeChange::Changed(AssistMode::SingleStep)
        ));
    }

    fn auto(&mut self) {
        self.beat(Phase::Combat);
        if self.gate().mode() == AssistMode::Advice {
            self.single_step();
        }
        let ModeChange::NeedsConfirm(req) = self.gate().cycle_mode() else {
            panic!("entering auto must need a confirm gesture")
        };
        assert_eq!(req.action(), None);
        self.show_and_wait(&req);
        let g = self.press();
        self.gate().confirm_auto(&req, g).expect("auto");
        assert_eq!(self.gate().mode(), AssistMode::Auto);
    }

    fn request(&self, legal: &LegalAction) -> ConfirmRequest {
        match self.gate().propose(legal) {
            GateDecision::NeedsConfirm(r) => r,
            other => panic!("expected NeedsConfirm, got {other:?}"),
        }
    }

    fn confirm(&mut self, req: &ConfirmRequest) -> Result<Permit, GateError> {
        self.show_and_wait(req);
        self.beat(Phase::Combat);
        let g = self.press();
        self.gate().confirm_action(req, g)
    }

    fn allow(&self, legal: &LegalAction) -> Permit {
        match self.gate().propose(legal) {
            GateDecision::Allow(p) => p,
            other => panic!("expected Allow, got {other:?}"),
        }
    }
}

/// Click = move, down, up, through `Execution::send`.
#[derive(Default)]
struct Clicker {
    sent: usize,
}

impl Actuator for Clicker {
    fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
        exec.send(InputEvent::MoveTo { x: 10, y: 20 })?;
        self.sent += 1;
        exec.send(InputEvent::ButtonDown(MouseButton::Left))?;
        self.sent += 1;
        exec.send(InputEvent::ButtonUp(MouseButton::Left))?;
        self.sent += 1;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Former #[ignore] vulnerability tests (review section 5), now passing.

/// B-1: an Auto permit dies when the mode changes (Auto -> Advice ->
/// SingleStep within the TTL); it cannot run in SingleStep unconfirmed.
#[test]
fn vuln_b1_auto_permit_must_not_run_after_mode_change() {
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    assert!(matches!(
        t.gate().cycle_mode(),
        ModeChange::Changed(AssistMode::Advice)
    ));
    assert!(matches!(
        t.gate().cycle_mode(),
        ModeChange::Changed(AssistMode::SingleStep)
    ));
    let mut act = Clicker::default();
    assert_eq!(
        actuate(t.gate(), &mut act, p, &legal),
        Err(ActuateError::Gate(GateError::ModeChanged))
    );
    assert_eq!(act.sent, 0);
    assert!(t.rec.take().is_empty());
}

/// B-2: at most one permit and one execution per observation; versions
/// cannot go back.
#[test]
fn vuln_b2_at_most_one_execution_per_state_version() {
    let mut t = harness();
    t.ready();
    t.auto();
    let old = t.legal(skill());
    let legal = t.legal(skill());
    let p1 = t.allow(&legal);
    assert!(
        matches!(t.gate().propose(&legal), GateDecision::Deny(_)),
        "second permit for the same observation"
    );
    actuate(t.gate(), &mut Clicker::default(), p1, &legal).expect("first runs");
    assert!(
        matches!(t.gate().propose(&legal), GateDecision::Deny(_)),
        "a second execution on the same observation"
    );
    assert!(
        matches!(t.gate().propose(&old), GateDecision::Deny(_)),
        "older observation accepted"
    );
    // A new observation may act again.
    let next = t.legal(skill());
    let p = t.allow(&next);
    actuate(t.gate(), &mut Clicker::default(), p, &next).expect("next observation");
}

/// M-1: expiry uses the gate's own clock; there is no time argument to
/// keep stale. Permits never outlive their request.
#[test]
fn vuln_m1_expired_permit_with_stale_caller_clock() {
    let mut t = harness_with(GateConfig::default().with_ttl(Duration::from_millis(40)));
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    std::thread::sleep(Duration::from_millis(80));
    t.beat(Phase::Combat);
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::Expired))
    );
}

/// m-1: a huge TTL is clamped instead of overflowing in `propose`.
#[test]
fn vuln_m1b_huge_ttl_does_not_panic() {
    assert_eq!(
        GateConfig::default().with_ttl(Duration::MAX).ttl(),
        DEFAULT_TTL
    );
    assert_eq!(
        GateConfig::default().with_ttl(Duration::ZERO).ttl(),
        MIN_TTL
    );
    let t = harness_with(GateConfig::default().with_ttl(Duration::MAX));
    t.ready();
    t.single_step();
    let legal = t.legal(skill());
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.gate().propose(&legal)));
    assert!(matches!(res, Ok(GateDecision::NeedsConfirm(_))));
    assert!(!t.root.stop.is_stopped());
}

/// M-4: kinds match only in canonical spelling; misspelled kinds are
/// unknown (denied), never auto-ok; the floor covers every irreversible
/// kind in every phase.
#[test]
fn vuln_m4_floor_is_not_bypassed_by_spelling() {
    let p = KindPolicy::default();
    for spelled in ["Retreat", "retreat ", " retreat", "RETREAT", "re-treat"] {
        assert_eq!(
            p.classify(&Action::new(spelled), Phase::Combat),
            KindClass::Unknown,
            "{spelled:?}"
        );
    }
    for k in dd_core::ActionKind::ALL {
        for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
            let c = p.classify(&Action::new(k.name()), phase);
            if k.is_irreversible() || phase != Phase::Combat {
                assert_eq!(c, KindClass::AlwaysConfirm, "{k:?} {phase:?}");
            }
        }
    }
    // A dungeon-walk "move" or a camp "skill" is not auto-ok.
    assert_eq!(
        p.classify(&Action::new("move"), Phase::Dungeon),
        KindClass::AlwaysConfirm
    );
    assert_eq!(
        KindPolicy::default()
            .with_confirm(dd_core::ActionKind::Skill)
            .classify(&skill(), Phase::Combat),
        KindClass::AlwaysConfirm
    );
    // On the gate: a misspelled retreat is denied even in Auto.
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(Action::new("Retreat"));
    assert!(matches!(t.gate().propose(&legal), GateDecision::Deny(_)));
    let legal = t.legal(Action::new("retreat"));
    assert!(matches!(
        t.gate().propose(&legal),
        GateDecision::NeedsConfirm(_)
    ));
}

/// M-5: the confirm text names the kind, every parameter (skill, target)
/// and the state version.
#[test]
fn vuln_m5_confirm_text_shows_what_will_run() {
    let t = harness();
    t.ready();
    t.single_step();
    let legal = t.legal(skill());
    let req = t.request(&legal);
    let text = crate::Catalog::english().tr(req.message());
    let version = format!("#{}", legal.version().seq());
    assert!(
        text.contains("skill")
            && text.contains("smite")
            && text.contains("target=1")
            && text.contains(&version),
        "user is asked to confirm {text:?}"
    );
    // The HUD reads mode and the live request from the gate.
    let view = t.gate().view();
    assert_eq!(view.mode, AssistMode::SingleStep);
    assert_eq!(view.pending.as_ref(), Some(&req));
    let mut m = crate::HudModel::empty();
    m.sync_from_gate(&view);
    assert_eq!(m.mode, AssistMode::SingleStep);
}

/// M-2: leaving Auto halts the running action before its next event and
/// releases what it holds.
#[test]
fn vuln_m2_leaving_auto_halts_the_running_action() {
    struct Multi<'a> {
        gate: &'a Gate,
        events: usize,
    }
    impl Actuator for Multi<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::ButtonDown(MouseButton::Left))?;
            self.events += 1;
            self.gate.set_advice(); // the user leaves auto-play
            for _ in 0..4 {
                exec.send(InputEvent::MoveTo { x: 1, y: 1 })?;
                self.events += 1;
            }
            Ok(())
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let mut act = Multi {
        gate: t.gate(),
        events: 0,
    };
    let res = actuate(t.gate(), &mut act, p, &legal);
    assert!(res.is_err());
    assert_eq!(act.events, 1, "input continued after the user left Auto");
    assert!(t.rec.still_held().is_empty(), "button left held");
}

/// M-3: a failed actuation or a panic in `perform` latches the stop, with
/// no panic hook involved.
#[test]
fn vuln_m3_actuator_failure_or_panic_stops_automation() {
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    t.rec.fail.store(true, Ordering::SeqCst);
    let res = actuate(t.gate(), &mut Clicker::default(), p, &legal);
    assert!(matches!(res, Err(ActuateError::Failed(_))));
    assert_ne!(t.gate().mode(), AssistMode::Auto);
    assert!(t.root.stop.is_stopped());
    assert!(t.gate().view().last_safety_stop.is_some());

    struct Panics;
    impl Actuator for Panics {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::KeyDown(0x31))?;
            panic!("actuator bug")
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        actuate(t.gate(), &mut Panics, p, &legal)
    }));
    assert!(res.is_err());
    assert!(
        t.root.stop.is_stopped(),
        "a panic in perform did not latch the stop"
    );
    assert!(t.rec.still_held().is_empty(), "key left held after a panic");
}

// ---------------------------------------------------------------------------
// B-3: sealed preconditions, each fact fails closed.

#[test]
fn every_precondition_fails_closed() {
    let t = harness();
    // Nothing set: nothing opens.
    assert!(matches!(t.gate().cycle_mode(), ModeChange::Refused(_)));
    assert_eq!(t.gate().mode(), AssistMode::Advice);
    let legal = t.legal(skill());
    assert!(matches!(t.gate().propose(&legal), GateDecision::Deny(_)));

    type Breaker = fn(&T);
    let breakers: [(&str, Breaker); 7] = [
        ("stop keys", |t| t.env().set_stop_registered(false)),
        ("gesture hook", |t| t.env().set_gesture_hook(false)),
        ("heartbeat", |t| t.root.hotkeys.stopped()),
        ("elevation", |t| {
            t.os.not_elevated.store(false, Ordering::SeqCst)
        }),
        ("foreground", |t| {
            t.os.game_in_front.store(false, Ordering::SeqCst)
        }),
        ("slot", |t| t.os.slot_ok.store(false, Ordering::SeqCst)),
        ("screen", |t| t.root.screen.unknown()),
    ];
    for (name, brk) in breakers {
        let t = harness();
        t.ready();
        assert!(t.env().check(Some(Phase::Combat)).is_ok());
        brk(&t);
        assert!(t.env().check(Some(Phase::Combat)).is_err(), "{name}");
        assert!(matches!(t.gate().cycle_mode(), ModeChange::Refused(_)) || name == "screen");
    }
    // Wrong screen for the action's phase.
    let t = harness();
    t.ready();
    t.root.screen.recognized(Phase::Town);
    assert!(t.env().check(Some(Phase::Combat)).is_err());
    assert!(t.env().check(Some(Phase::Town)).is_ok());
}

/// The hook thread dies: its heartbeat goes stale and the gate denies.
#[test]
fn dead_heartbeat_thread_denies() {
    let t = harness();
    t.ready();
    let t = Arc::new(t);
    let t2 = t.clone();
    std::thread::spawn(move || {
        for _ in 0..3 {
            t2.root.hotkeys.heartbeat();
            std::thread::sleep(Duration::from_millis(20));
        }
    })
    .join()
    .expect("join");
    t.root.screen.recognized(Phase::Combat);
    assert!(t.env().check(Some(Phase::Combat)).is_ok());
    std::thread::sleep(HEARTBEAT_MAX_AGE + Duration::from_millis(50));
    t.root.screen.recognized(Phase::Combat);
    assert!(t.env().check(Some(Phase::Combat)).is_err());
}

#[test]
fn poisoned_locks_fail_closed() {
    let t = harness();
    t.ready();
    t.gate().poison_for_test();
    assert_eq!(t.gate().mode(), AssistMode::Stopped);
    assert!(
        t.root.stop.is_stopped(),
        "poisoned gate lock triggers the stop"
    );

    let t = harness();
    t.ready();
    t.env().poison_hotkeys_for_test();
    assert!(t.env().check(None).is_err());
    assert!(matches!(t.gate().cycle_mode(), ModeChange::Refused(_)));
}

#[test]
fn preconditions_lost_during_perform_stop_the_next_event() {
    struct LoseFocus<'a> {
        os: &'a FakeOs,
    }
    impl Actuator for LoseFocus<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::ButtonDown(MouseButton::Left))?;
            self.os.game_in_front.store(false, Ordering::SeqCst);
            exec.send(InputEvent::ButtonUp(MouseButton::Left))?;
            Ok(())
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let os = t.os.clone();
    let res = actuate(t.gate(), &mut LoseFocus { os: &os }, p, &legal);
    assert!(matches!(
        res,
        Err(ActuateError::Gate(GateError::Preconditions(_)))
    ));
    assert!(
        t.root.stop.is_stopped(),
        "lost precondition mid-action stops"
    );
    assert!(t.rec.still_held().is_empty());
}

#[test]
fn proposals_need_a_current_observation_of_this_clock() {
    let mut t = harness();
    t.ready();
    t.auto();
    let other = StateClock::new();
    let v = other.observe();
    let foreign = enforce_legal_at(
        vec![RankedAction::new(skill(), 1.0)],
        &[skill()],
        &Observation::empty(Phase::Combat),
        v,
    )
    .pop()
    .expect("legal")
    .legal;
    assert!(matches!(t.gate().propose(&foreign), GateDecision::Deny(_)));
    // Stale: a newer observation exists.
    let stale = t.legal(skill());
    let _ = t.root.state_clock.observe();
    assert!(matches!(t.gate().propose(&stale), GateDecision::Deny(_)));
    // Permit redeemed after a new observation: refused.
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let _ = t.root.state_clock.observe();
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::StateChanged))
    );
}

// ---------------------------------------------------------------------------
// Confirmation flow

#[test]
fn default_gate_is_conservative() {
    let mut t = harness();
    t.ready();
    let weird = t.legal(Action::new("teleport"));
    assert!(matches!(t.gate().propose(&weird), GateDecision::Deny(_)));
    t.single_step();
    let legal = t.legal(skill());
    assert!(matches!(
        t.gate().propose(&legal),
        GateDecision::NeedsConfirm(_)
    ));
    t.auto();
    let legal = t.legal(skill());
    assert!(matches!(t.gate().propose(&legal), GateDecision::Allow(_)));
    let legal = t.legal(Action::new("retreat"));
    assert!(matches!(
        t.gate().propose(&legal),
        GateDecision::NeedsConfirm(_)
    ));
    let weird = t.legal(Action::new("teleport"));
    assert!(matches!(t.gate().propose(&weird), GateDecision::Deny(_)));
    // A dungeon move in Auto still needs confirmation.
    t.root.screen.recognized(Phase::Dungeon);
    let walk = t.legal_in(Action::new("move"), Phase::Dungeon);
    assert!(matches!(
        t.gate().propose(&walk),
        GateDecision::NeedsConfirm(_)
    ));
}

#[test]
fn confirmed_action_runs_once_and_releases_held_input() {
    let mut t = harness();
    t.ready();
    t.single_step();
    let legal = t.legal(skill());
    let req = t.request(&legal);
    assert_eq!(req.action(), Some(&skill()));
    // Re-proposing returns the same live request (m-4).
    assert_eq!(t.request(&legal), req);
    let p = t.confirm(&req).expect("permit");
    actuate(t.gate(), &mut Clicker::default(), p, &legal).expect("runs");
    assert_eq!(
        t.rec.take(),
        [
            InputEvent::MoveTo { x: 10, y: 20 },
            InputEvent::ButtonDown(MouseButton::Left),
            InputEvent::ButtonUp(MouseButton::Left)
        ]
    );
    // Replay of the same (cloned) request: refused.
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&req, g).err(),
        Some(GateError::UnknownRequest)
    );
}

#[test]
fn confirm_needs_shown_request_dwell_and_fresh_unused_gesture() {
    let mut t = harness();
    t.ready();
    t.single_step();
    let legal = t.legal(skill());

    // Not shown.
    let req = t.request(&legal);
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&req, g).err(),
        Some(GateError::NotShown)
    );

    // Pressed before the request was shown.
    let req = t.request(&legal);
    let early = t.press();
    std::thread::sleep(Duration::from_millis(2));
    t.show_and_wait(&req);
    assert_eq!(
        t.gate().confirm_action(&req, early).err(),
        Some(GateError::StalePress)
    );

    // Pressed right after it was shown (inside the dwell).
    let req = t.request(&legal);
    t.gate().mark_shown(&req).expect("shown");
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&req, g).err(),
        Some(GateError::TooEarly)
    );

    // An older gesture after a newer one was used: refused.
    let req = t.request(&legal);
    t.show_and_wait(&req);
    let g1 = t.press();
    let g2 = t.press();
    let other = t.legal(Action::new("pass"));
    let req2 = t.request(&other);
    t.show_and_wait(&req2);
    let g3 = t.press();
    assert!(t.gate().confirm_action(&req2, g3).is_ok());
    let req3 = t.request(&t.legal(skill()));
    t.show_and_wait(&req3);
    assert_eq!(
        t.gate().confirm_action(&req3, g1).err(),
        Some(GateError::StalePress)
    );
    drop((g2, req));
}

#[test]
fn mismatched_action_state_or_gate_is_refused() {
    let mut t = harness();
    t.ready();
    t.single_step();
    // State moved on between showing and confirming.
    let legal = t.legal(skill());
    let req = t.request(&legal);
    let _ = t.root.state_clock.observe();
    assert_eq!(t.confirm(&req).err(), Some(GateError::StateChanged));
    // A newer request withdraws the older one.
    let legal = t.legal(skill());
    let old = t.request(&legal);
    let pass = t.legal(Action::new("pass"));
    let new = t.request(&pass);
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&old, g).err(),
        Some(GateError::UnknownRequest)
    );
    // Permit redeemed for another action.
    let p = t.confirm(&new).expect("permit");
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::ActionMismatch))
    );
    assert!(t.rec.take().is_empty());
    // Requests and permits of another gate are refused.
    let mut u = harness();
    u.ready();
    u.single_step();
    let legal = t.legal(skill());
    let req = t.request(&legal);
    t.show_and_wait(&req);
    let g = u.press();
    assert_eq!(
        u.gate().confirm_action(&req, g).err(),
        Some(GateError::UnknownRequest)
    );
    let p = t.confirm(&req).expect("permit");
    assert_eq!(
        actuate(u.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::UnknownRequest))
    );
}

#[test]
fn requests_expire_and_permits_never_outlive_them() {
    let mut t = harness_with(GateConfig::default().with_ttl(Duration::from_millis(40)));
    t.ready();
    t.single_step();
    let legal = t.legal(skill());
    let req = t.request(&legal);
    t.gate().mark_shown(&req).expect("shown");
    std::thread::sleep(Duration::from_millis(60));
    t.beat(Phase::Combat);
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&req, g).err(),
        Some(GateError::Expired)
    );
    // Permit capped at the request's expiry.
    let legal = t.legal(skill());
    let req = t.request(&legal);
    let p = t.confirm(&req).expect("permit");
    std::thread::sleep(Duration::from_millis(60));
    t.beat(Phase::Combat);
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::Expired))
    );
}

#[test]
fn concurrent_confirms_of_one_request_mint_one_permit() {
    let mut t = harness();
    t.ready();
    t.single_step();
    let legal = t.legal(skill());
    let req = t.request(&legal);
    t.show_and_wait(&req);
    let gestures: Vec<UserGesture> = (0..8).map(|_| t.press()).collect();
    let ok = AtomicUsize::new(0);
    let gate = t.gate();
    std::thread::scope(|s| {
        for g in gestures {
            let (req, ok) = (&req, &ok);
            s.spawn(move || {
                if gate.confirm_action(req, g).is_ok() {
                    ok.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    assert_eq!(ok.load(Ordering::SeqCst), 1);
}

#[test]
fn set_advice_and_invalidate_all_kill_permits_and_requests() {
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    t.gate().set_advice();
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::ModeChanged))
    );
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    t.gate().invalidate_all();
    assert_eq!(t.gate().mode(), AssistMode::Auto);
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::ModeChanged))
    );
    let legal = t.legal(Action::new("retreat"));
    let req = t.request(&legal);
    t.gate().invalidate_all();
    assert_eq!(
        t.gate().mark_shown(&req).err(),
        Some(GateError::UnknownRequest)
    );
    let g = t.press();
    assert_eq!(
        t.gate().confirm_action(&req, g).err(),
        Some(GateError::UnknownRequest)
    );
}

#[test]
fn confirm_auto_refuses_expired_stale_or_stopped() {
    let mut t = harness_with(GateConfig::default().with_ttl(Duration::from_millis(40)));
    t.ready();
    t.single_step();
    let ModeChange::NeedsConfirm(req) = t.gate().cycle_mode() else {
        panic!("needs confirm")
    };
    t.gate().mark_shown(&req).expect("shown");
    std::thread::sleep(Duration::from_millis(60));
    t.beat(Phase::Combat);
    let g = t.press();
    assert_eq!(
        t.gate().confirm_auto(&req, g).err(),
        Some(GateError::Expired)
    );

    let ModeChange::NeedsConfirm(req) = t.gate().cycle_mode() else {
        panic!("needs confirm")
    };
    let early = t.press();
    t.show_and_wait(&req);
    assert_eq!(
        t.gate().confirm_auto(&req, early).err(),
        Some(GateError::StalePress)
    );

    let ModeChange::NeedsConfirm(req) = t.gate().cycle_mode() else {
        panic!("needs confirm")
    };
    t.show_and_wait(&req);
    t.root.stop.trigger();
    let g = t.press();
    assert!(t.gate().confirm_auto(&req, g).is_err());
    assert_ne!(t.gate().mode(), AssistMode::Auto);
}

#[test]
fn propose_while_stopped_is_denied() {
    let mut t = harness();
    t.ready();
    t.auto();
    t.root.stop.trigger();
    let legal = t.legal(skill());
    assert!(matches!(t.gate().propose(&legal), GateDecision::Deny(_)));
    assert_eq!(t.gate().mode(), AssistMode::Stopped);
}

#[test]
fn stop_invalidates_permits_and_reset_returns_to_advice() {
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    t.root.stop.trigger();
    assert_eq!(t.gate().mode(), AssistMode::Stopped);
    assert!(matches!(t.gate().cycle_mode(), ModeChange::Refused(_)));
    reset(&mut t).expect("reset");
    assert!(!t.root.stop.is_stopped());
    assert_eq!(
        t.gate().mode(),
        AssistMode::Advice,
        "a reset never resumes automation"
    );
    assert_eq!(
        actuate(t.gate(), &mut Clicker::default(), p, &legal),
        Err(ActuateError::Gate(GateError::Stopped))
    );
    assert!(t.rec.take().is_empty());
}

#[test]
fn mode_cycle_never_skips_single_step_or_leaves_stopped() {
    assert_eq!(AssistMode::Advice.cycle(), AssistMode::SingleStep);
    assert_eq!(AssistMode::SingleStep.cycle(), AssistMode::Auto);
    assert_eq!(AssistMode::Stopped.cycle(), AssistMode::Stopped);
    let mut t = harness();
    t.ready();
    t.single_step();
    assert!(matches!(t.gate().cycle_mode(), ModeChange::NeedsConfirm(_)));
    assert_eq!(t.gate().mode(), AssistMode::SingleStep);
    // An action request cannot be used to enter auto, and vice versa.
    let legal = t.legal(skill());
    let req = t.request(&legal);
    t.show_and_wait(&req);
    let g = t.press();
    assert_eq!(
        t.gate().confirm_auto(&req, g).err(),
        Some(GateError::ActionMismatch)
    );
    let ModeChange::NeedsConfirm(auto_req) = t.gate().cycle_mode() else {
        panic!("needs confirm")
    };
    assert_eq!(t.confirm(&auto_req).err(), Some(GateError::ActionMismatch));
    assert_eq!(t.gate().mode(), AssistMode::SingleStep);
}

// ---------------------------------------------------------------------------
// B-4: gestures and reset

#[test]
fn only_hardware_confirm_presses_with_the_game_in_front_are_gestures() {
    let mut t = harness();
    t.ready();
    let injected = |vk, down| RawKeyEvent {
        injected: true,
        ..key(vk, down)
    };
    let tagged = |vk, down| RawKeyEvent {
        extra_info: OUR_EXTRA_INFO_TAG,
        ..key(vk, down)
    };
    // Fully injected F9.
    let chord = |f: &dyn Fn(u16, bool) -> RawKeyEvent| vec![f(VK_F9, true), f(VK_F9, false)];
    assert!(t.feed(&chord(&injected)).is_empty());
    assert!(t.feed(&chord(&tagged)).is_empty());
    // Injected F9 with any modifier combination (hardware or injected
    // modifiers) never confirms.
    for mods in [
        vec![],
        vec![VK_LCONTROL],
        vec![VK_LSHIFT],
        vec![VK_LCONTROL, VK_LSHIFT],
    ] {
        for hw_mods in [true, false] {
            let m = |vk, down| {
                if hw_mods {
                    key(vk, down)
                } else {
                    injected(vk, down)
                }
            };
            let mut evs: Vec<RawKeyEvent> = mods.iter().map(|&v| m(v, true)).collect();
            evs.push(injected(VK_F9, true));
            evs.push(injected(VK_F9, false));
            evs.extend(mods.iter().rev().map(|&v| m(v, false)));
            assert!(t.feed(&evs).is_empty(), "{mods:?} hw_mods={hw_mods}");
        }
    }
    // Accepted D-058 semantics: injected Ctrl/Shift held while the user
    // presses F9 on the hardware keyboard still confirms (only hardware
    // modifiers count; F9 takes none).
    for m in [VK_LCONTROL, VK_LSHIFT] {
        assert_eq!(
            t.feed(&[
                injected(m, true),
                key(VK_F9, true),
                key(VK_F9, false),
                injected(m, false)
            ])
            .len(),
            1,
            "injected {m:#x} + hardware F9"
        );
    }
    // An injected F9 key-up during a hardware hold does not re-arm: the
    // hardware auto-repeat after it yields no second gesture.
    assert_eq!(
        t.feed(&[
            key(VK_F9, true),
            injected(VK_F9, false),
            key(VK_F9, true),
            key(VK_F9, true),
            key(VK_F9, false),
        ])
        .len(),
        1
    );
    // Wrong modifiers: Ctrl+F9 or Shift+F9 held on the hardware keyboard.
    for m in [VK_LCONTROL, VK_LSHIFT] {
        assert!(
            t.feed(&[
                key(m, true),
                key(VK_F9, true),
                key(VK_F9, false),
                key(m, false)
            ])
            .is_empty()
        );
    }
    // Stale OS time.
    let old = Instant::now()
        .checked_sub(GESTURE_MAX_AGE + Duration::from_millis(100))
        .expect("old instant");
    assert!(
        t.feed(&[
            RawKeyEvent {
                at: old,
                ..key(VK_F9, true)
            },
            key(VK_F9, false),
        ])
        .is_empty()
    );
    // Auto-repeat gives one gesture.
    let g = t.feed(&[
        key(VK_F9, true),
        key(VK_F9, true),
        key(VK_F9, true),
        key(VK_F9, false),
    ]);
    assert_eq!(g.len(), 1);
    // Another app in front: no gesture.
    t.os.game_in_front.store(false, Ordering::SeqCst);
    assert!(t.feed(&chord(&key)).is_empty());
    t.os.game_in_front.store(true, Ordering::SeqCst);
    assert_eq!(t.feed(&chord(&key)).len(), 1);
}

#[test]
fn stop_chords_trigger_from_any_source() {
    for evs in [
        vec![RawKeyEvent {
            injected: true,
            ..key(VK_PAUSE, true)
        }],
        vec![key(VK_PAUSE, true)],
        vec![key(VK_LCONTROL, true), key(VK_CANCEL, true)],
        vec![
            key(VK_LCONTROL, true),
            key(VK_LSHIFT, true),
            key(VK_BACK, true),
        ],
    ] {
        let mut t = harness();
        t.ready();
        assert!(t.feed(&evs).is_empty());
        assert!(t.root.stop.is_stopped(), "{evs:?}");
    }
    // Plain Backspace is not a stop.
    let mut t = harness();
    t.feed(&[key(VK_BACK, true), key(VK_BACK, false)]);
    assert!(!t.root.stop.is_stopped());
}

fn reset(t: &mut T) -> Result<(), ResetError> {
    let ticket = {
        let g = t.press();
        t.root.reset.request(g)?
    };
    std::thread::sleep(reset_min_delay() + Duration::from_millis(2));
    let g = t.press();
    t.root.reset.confirm_by_user(ticket, g)
}

#[test]
fn reset_needs_two_spaced_gestures_and_no_held_stop_key() {
    let mut t = harness();
    t.ready();
    let g = t.press();
    assert_eq!(t.root.reset.request(g).err(), Some(ResetError::NotStopped));
    t.root.stop.trigger();
    // Back to back: refused.
    let g1 = t.press();
    let g2 = t.press();
    let ticket = t.root.reset.request(g1).expect("ticket");
    assert_eq!(
        t.root.reset.confirm_by_user(ticket, g2),
        Err(ResetError::TooSoon)
    );
    assert!(t.root.stop.is_stopped());
    // While a stop key is held: refused.
    t.feed(&[key(VK_PAUSE, true)]);
    let g = t.press();
    assert_eq!(t.root.reset.request(g).err(), Some(ResetError::StopKeyHeld));
    t.feed(&[key(VK_PAUSE, false)]);
    reset(&mut t).expect("reset");
    assert!(!t.root.stop.is_stopped());
}

#[test]
fn reset_cannot_swallow_a_newer_trigger() {
    let mut t = harness();
    t.ready();
    t.root.stop.trigger();
    let g = t.press();
    let ticket = t.root.reset.request(g).expect("stopped");
    t.root.stop.trigger(); // pressed again while the dialog was open
    std::thread::sleep(reset_min_delay() + Duration::from_millis(2));
    let g = t.press();
    assert_eq!(
        t.root.reset.confirm_by_user(ticket, g),
        Err(ResetError::TriggeredAgain)
    );
    assert!(t.root.stop.is_stopped());
    // Concurrent trigger during a reset: in every interleaving the stop
    // ends latched (trigger after reset, or reset refused). Review m-2: this
    // assertion fails for a reset that blindly stores "not stopped".
    for _ in 0..50 {
        let g = t.press();
        let ticket = t.root.reset.request(g).expect("stopped");
        std::thread::sleep(reset_min_delay() + Duration::from_millis(1));
        let g = t.press();
        let before = t.root.stop.epoch();
        let stop = t.root.stop.clone();
        let th = std::thread::spawn(move || stop.trigger());
        let _ = t.root.reset.confirm_by_user(ticket, g);
        th.join().expect("join");
        assert!(t.root.stop.is_stopped());
        assert_ne!(t.root.stop.epoch(), before);
    }
}

// ---------------------------------------------------------------------------
// B-6: held input, watchdog, forbidden keys, panic

/// `perform` blocks with a button held: a stop releases it within 100 ms
/// while `perform` is still blocked.
#[test]
fn stop_releases_held_input_while_perform_is_blocked() {
    struct Blocked<'a> {
        stop: &'a EmergencyStop,
        rec: &'a Recording,
        released_in: Option<Duration>,
    }
    impl Actuator for Blocked<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::ButtonDown(MouseButton::Left))?;
            let s = self.stop.clone();
            std::thread::spawn(move || s.trigger());
            let t0 = Instant::now();
            // "Blocked": never returns to the gate while waiting.
            while t0.elapsed() < Duration::from_millis(100) {
                if self.rec.still_held().is_empty() {
                    self.released_in = Some(t0.elapsed());
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            exec.send(InputEvent::ButtonUp(MouseButton::Left))
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let mut act = Blocked {
        stop: &t.root.stop,
        rec: &t.rec,
        released_in: None,
    };
    let res = actuate(t.gate(), &mut act, p, &legal);
    assert!(res.is_err());
    assert!(
        act.released_in.is_some(),
        "button still held 100 ms after the stop"
    );
}

/// Review A4 of PR #86: the console close / Ctrl+C path. A click is in
/// flight with its button held; `stop_and_wait_released` (called from
/// another thread, as the console handler is) latches the stop and does not
/// return before the click is over and the button is up. It never sends
/// input itself.
#[test]
fn a_console_close_stops_and_waits_until_the_held_button_is_released() {
    use std::sync::atomic::AtomicBool;
    struct Holding<'a> {
        down: &'a AtomicBool,
        stop: &'a EmergencyStop,
        rec: &'a Recording,
        ended_at: Option<Instant>,
    }
    impl Actuator for Holding<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::ButtonDown(MouseButton::Left))?;
            self.down.store(true, Ordering::SeqCst);
            // A blocked call: the click only ends well after the stop.
            let t0 = Instant::now();
            while !self.stop.is_stopped() && t0.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(20));
            self.ended_at = Some(Instant::now());
            let _ = self.rec; // the held button is released by the gate, not here
            Ok(())
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    assert!(!t.gate().input_in_flight());
    let down = AtomicBool::new(false);
    let stop = t.root.stop.clone();
    let mut act = Holding {
        down: &down,
        stop: &stop,
        rec: &t.rec,
        ended_at: None,
    };
    let gate = t.gate();
    let rec = &t.rec;
    let (idle, held, returned_at) = std::thread::scope(|s| {
        let closer = s.spawn(|| {
            let t0 = Instant::now();
            while !down.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                gate.input_in_flight(),
                "a running click counts as in flight"
            );
            let idle = gate.stop_and_wait_released(Duration::from_secs(2));
            (idle, rec.still_held().len(), Instant::now())
        });
        let _ = actuate(gate, &mut act, p, &legal);
        closer.join().expect("close thread")
    });
    assert!(idle, "the close did not see the gate idle");
    assert_eq!(held, 0, "button still held when the close returned");
    assert!(t.root.stop.is_stopped());
    // The close itself latched the stop. Without that, only the gate's own
    // perform deadline (150 ms in tests) would have stopped the click, and it
    // records a safety stop; none was recorded (review A-b, mutation M15).
    assert!(
        t.gate().view().last_safety_stop.is_none(),
        "the stop came from the deadline, not from the close"
    );
    let ended = act.ended_at.expect("perform ended");
    assert!(
        returned_at >= ended,
        "the close returned before the click was over"
    );
    assert!(!t.gate().input_in_flight());
    // Nothing in flight: the answer is immediate.
    assert!(t.gate().stop_and_wait_released(Duration::from_millis(50)));
}

/// `perform` hangs past the deadline: held input is released and the stop
/// latched without `perform` returning.
#[test]
fn deadline_releases_and_stops_a_hung_perform() {
    struct Hung<'a> {
        rec: &'a Recording,
        seen_release: bool,
    }
    impl Actuator for Hung<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::KeyDown(0x31))?;
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_millis(600) {
                if self.rec.still_held().is_empty() {
                    self.seen_release = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            // Waking up later: nothing more may go out.
            exec.send(InputEvent::KeyDown(0x32))
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let mut act = Hung {
        rec: &t.rec,
        seen_release: false,
    };
    let res = actuate(t.gate(), &mut act, p, &legal);
    assert!(act.seen_release, "held key not released at the deadline");
    assert!(res.is_err());
    assert!(t.root.stop.is_stopped());
    assert!(!t.rec.take().contains(&InputEvent::KeyDown(0x32)));
}

#[test]
fn forbidden_keys_are_refused_and_stop() {
    for vk in [
        0x10, 0x11, 0x12, 0xA2, 0xA3, 0x5B, VK_PAUSE, VK_CANCEL, VK_BACK,
        // D-058: our own F7-F11 (F9 = Confirm) and Steam's F12.
        0x76, 0x77, VK_F9, 0x79, 0x7A, 0x7B,
    ] {
        struct Sends(u16);
        impl Actuator for Sends {
            fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
                exec.send(InputEvent::KeyDown(self.0))
            }
        }
        let mut t = harness();
        t.ready();
        t.auto();
        let legal = t.legal(skill());
        let p = t.allow(&legal);
        assert_eq!(
            actuate(t.gate(), &mut Sends(vk), p, &legal),
            Err(ActuateError::Gate(GateError::ForbiddenInput)),
            "{vk:#x}"
        );
        assert!(t.rec.take().is_empty());
        assert!(t.root.stop.is_stopped());
    }
}

/// Review of #22: releasing one of our function keys is forbidden too, and
/// the neighbours F6 (0x75) and F13 (0x7C) are ordinary keys.
#[test]
fn function_key_ups_are_forbidden_and_neighbours_allowed() {
    struct Sends(InputEvent);
    impl Actuator for Sends {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(self.0)
        }
    }
    for vk in [0x76u16, 0x77, VK_F9, 0x79, 0x7A, 0x7B] {
        let mut t = harness();
        t.ready();
        t.auto();
        let legal = t.legal(skill());
        let p = t.allow(&legal);
        assert_eq!(
            actuate(t.gate(), &mut Sends(InputEvent::KeyUp(vk)), p, &legal),
            Err(ActuateError::Gate(GateError::ForbiddenInput)),
            "KeyUp {vk:#x}"
        );
    }
    for vk in [0x75u16, 0x7C] {
        let mut t = harness();
        t.ready();
        t.auto();
        let legal = t.legal(skill());
        let p = t.allow(&legal);
        assert_ne!(
            actuate(t.gate(), &mut Sends(InputEvent::KeyDown(vk)), p, &legal),
            Err(ActuateError::Gate(GateError::ForbiddenInput)),
            "{vk:#x} must not be forbidden"
        );
        assert!(!t.root.stop.is_stopped(), "{vk:#x}");
    }
}

#[test]
fn held_input_is_released_on_normal_return() {
    struct Forgets;
    impl Actuator for Forgets {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::KeyDown(0x31))?;
            exec.send(InputEvent::ButtonDown(MouseButton::Right))
        }
    }
    let mut t = harness();
    t.ready();
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    actuate(t.gate(), &mut Forgets, p, &legal).expect("runs");
    assert!(t.rec.still_held().is_empty());
}

#[test]
fn the_build_backend_sends_nothing() {
    let b = super::exec::NoInput;
    assert!(super::exec::Backend::send(&b, InputEvent::KeyDown(0x31)).is_err());
}

#[test]
fn panic_hook_triggers_the_stop() {
    let t = harness();
    install_panic_stop_for_test(&t.root.stop);
    let _ = std::thread::spawn(|| panic!("boom")).join();
    assert!(t.root.stop.is_stopped());
}

#[test]
fn safety_root_installs_once_per_process() {
    let first = SafetyRoot::install(GateConfig::default());
    assert!(first.is_ok());
    assert_eq!(
        SafetyRoot::install(GateConfig::default()).err(),
        Some(AlreadyInstalled)
    );
    // The live environment of a test host never satisfies the gate.
    let r = first.expect("root");
    assert!(matches!(r.gate.cycle_mode(), ModeChange::Refused(_)));
}

// ---------------------------------------------------------------------------
// B-5: test-slot guard

struct TempRemote(std::path::PathBuf);

impl TempRemote {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::temp_dir().join(format!(
            "dd-ui-slot-{}-{}-{}",
            std::process::id(),
            tag,
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let remote = base
            .join("userdata")
            .join("123")
            .join("262060")
            .join("remote");
        for p in 0..3 {
            let d = remote.join(format!("profile_{p}"));
            std::fs::create_dir_all(&d).expect("mkdir");
            std::fs::write(d.join("persist.game.json"), b"x").expect("write");
        }
        TempRemote(remote)
    }

    fn write(&self, profile: u8, file: &str, body: &[u8]) {
        std::fs::write(self.0.join(format!("profile_{profile}")).join(file), body).expect("write");
    }
}

impl Drop for TempRemote {
    fn drop(&mut self) {
        if let Some(base) = self.0.ancestors().nth(4) {
            let _ = std::fs::remove_dir_all(base);
        }
    }
}

use dd_save::ProfileId;

fn fs_lister() -> Arc<FsLister> {
    Arc::new(FsLister::default())
}

#[test]
fn slot_guard_refuses_profile_zero_and_foreign_folders() {
    let r = TempRemote::new("refuse");
    assert!(matches!(
        TestSlotGuard::arm_at(&r.0, ProfileId(0), fs_lister()),
        Err(SlotError::ProfileZero)
    ));
    assert!(matches!(
        TestSlotGuard::arm_at(r.0.parent().expect("parent"), ProfileId(1), fs_lister()),
        Err(SlotError::NotASaveFolder(_))
    ));
    assert!(TestSlotGuard::arm_at(&r.0, ProfileId(7), fs_lister()).is_err());
    #[cfg(unix)]
    {
        // A "profile_3" that is a link to profile_0.
        std::os::unix::fs::symlink(r.0.join("profile_0"), r.0.join("profile_3")).expect("link");
        assert!(TestSlotGuard::arm_at(&r.0, ProfileId(3), fs_lister()).is_err());
    }
}

#[test]
fn slot_guard_needs_a_game_write_and_stops_on_other_slots() {
    let r = TempRemote::new("writes");
    let mut g = TestSlotGuard::arm_at(&r.0, ProfileId(1), fs_lister()).expect("arm");
    assert_eq!(g.check(), SlotState::NotYetWritten);
    r.write(1, "persist.raid.json", b"dungeon");
    assert_eq!(g.check(), SlotState::Ready);
    r.write(0, "persist.game.json", b"real campaign touched");
    assert!(matches!(g.check(), SlotState::Violation(_)));

    let r = TempRemote::new("other");
    let mut g = TestSlotGuard::arm_at(&r.0, ProfileId(1), fs_lister()).expect("arm");
    r.write(2, "persist.map.json", b"other slot");
    assert!(matches!(g.check(), SlotState::Violation(_)));
}

#[test]
fn slot_violation_latches_the_stop() {
    let r = TempRemote::new("gate");
    let mut t = harness();
    t.ready();
    t.os.slot_ok.store(false, Ordering::SeqCst);
    t.env().arm_slot(Some(
        TestSlotGuard::arm_at(&r.0, ProfileId(1), fs_lister()).expect("arm"),
    ));
    assert!(matches!(t.gate().cycle_mode(), ModeChange::Refused(_)));
    assert!(
        !t.root.stop.is_stopped(),
        "not yet written is not a violation"
    );
    r.write(1, "persist.raid.json", b"dungeon");
    t.auto();
    r.write(0, "persist.game.json", b"real campaign touched");
    let legal = t.legal(skill());
    assert!(matches!(t.gate().propose(&legal), GateDecision::Deny(_)));
    assert!(t.root.stop.is_stopped());
    assert!(t.gate().view().last_safety_stop.is_some());
}

/// Security review B2 (PR #86): the guard lists only through its lister,
/// and the lister refuses after the D-064 expiry. Arming then fails, and an
/// armed guard denies (an error is not a violation: no stop latch, but the
/// gate's preconditions fail, so nothing is sent).
#[test]
fn slot_guard_denies_when_the_listing_is_refused_after_the_expiry() {
    let r = TempRemote::new("expiry");
    // Arming after the expiry fails, closed.
    let late = fs_lister();
    late.expired.store(true, Ordering::SeqCst);
    assert!(matches!(
        TestSlotGuard::arm_at(&r.0, ProfileId(1), late),
        Err(SlotError::Io(_))
    ));
    // An armed guard that can no longer list answers Error, never Ready.
    let lister = fs_lister();
    let mut g = TestSlotGuard::arm_at(&r.0, ProfileId(1), lister.clone()).expect("arm");
    r.write(1, "persist.raid.json", b"dungeon");
    assert_eq!(g.check(), SlotState::Ready);
    lister.expired.store(true, Ordering::SeqCst);
    assert!(matches!(g.check(), SlotState::Error(_)));
    // Through the gate: refused and nothing is allowed, the stop is not the
    // reason (an unlistable folder is not evidence of a write).
    let r = TempRemote::new("expiry-gate");
    let lister = fs_lister();
    let mut t = harness();
    t.ready();
    t.os.slot_ok.store(false, Ordering::SeqCst);
    t.env().arm_slot(Some(
        TestSlotGuard::arm_at(&r.0, ProfileId(1), lister.clone()).expect("arm"),
    ));
    r.write(1, "persist.raid.json", b"dungeon");
    t.auto();
    lister.expired.store(true, Ordering::SeqCst);
    let legal = t.legal(skill());
    assert!(matches!(t.gate().propose(&legal), GateDecision::Deny(_)));
}

/// Security review B2: the guard sees entry names and modification times
/// only. A same-size rewrite of an entry of another slot is still seen (by
/// its time), and the stamps carry no size field at all.
#[test]
fn slot_guard_stamps_are_times_only_and_see_a_same_size_rewrite() {
    let r = TempRemote::new("times");
    r.write(2, "persist.map.json", b"aaaa");
    let mut g = TestSlotGuard::arm_at(&r.0, ProfileId(1), fs_lister()).expect("arm");
    assert_eq!(g.check(), SlotState::NotYetWritten);
    // Same length, new time.
    std::thread::sleep(std::time::Duration::from_millis(30));
    r.write(2, "persist.map.json", b"bbbb");
    assert!(matches!(g.check(), SlotState::Violation(_)));
    // The listing type holds `Option<SystemTime>` and nothing else.
    let stamps: super::slot::SlotStamps = fs_lister().list(&r.0).expect("list");
    let _: &Option<std::time::SystemTime> = stamps.values().next().expect("one entry");
}

#[test]
fn slot_control_arms_through_dd_save_detection() {
    let r = TempRemote::new("control");
    let t = harness();
    let cfg = dd_save::steam::SteamConfig {
        remote_dir: Some(r.0.clone()),
        ..Default::default()
    };
    assert!(matches!(
        t.root.slot.arm(&cfg, ProfileId(0), fs_lister()),
        Err(SlotError::ProfileZero)
    ));
    t.root
        .slot
        .arm(&cfg, ProfileId(1), fs_lister())
        .expect("arm");
    t.root.slot.disarm();
}

// ---------------------------------------------------------------------------
// External input backend (`SafetyRoot::install_with_backend`, dd-act).

/// An externally supplied backend sees events only from a permitted
/// execution, and never a forbidden key.
#[test]
fn an_external_backend_gets_events_only_through_a_permitted_execution() {
    use super::exec::{Backend, External};

    struct Ext(Arc<Recording>);
    impl InputBackend for Ext {
        fn send(&self, _token: &SendToken, ev: InputEvent) -> Result<(), String> {
            Backend::send(&*self.0, ev)
        }
    }

    let os = Arc::new(FakeOs::default());
    let rec = Arc::new(Recording::default());
    let root = SafetyRoot::build(
        GateConfig::default(),
        Arc::new(Env::fake(os.clone())),
        Arc::new(External(Arc::new(Ext(rec.clone())))),
    );
    let mut t = T { root, os, rec };
    t.ready();
    // nothing is sent without a permit
    assert!(t.rec.take().is_empty());
    t.auto();
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    let mut act = Clicker::default();
    actuate(t.gate(), &mut act, p, &legal).expect("permitted click");
    let ev = t.rec.take();
    assert_eq!(
        ev,
        vec![
            InputEvent::MoveTo { x: 10, y: 20 },
            InputEvent::ButtonDown(MouseButton::Left),
            InputEvent::ButtonUp(MouseButton::Left),
        ]
    );
    // a forbidden key never reaches the external backend either
    struct Keys;
    impl Actuator for Keys {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.send(InputEvent::KeyDown(VK_F9))
        }
    }
    t.beat(Phase::Combat);
    let legal = t.legal(skill());
    let p = t.allow(&legal);
    assert!(actuate(t.gate(), &mut Keys, p, &legal).is_err());
    assert!(t.rec.take().is_empty());
}

/// D-083: the opt-in reversible tier is off by default, is exactly the
/// approved set when on, and never includes a kind that spends, consumes,
/// removes or commits (nor `camp`).
#[test]
fn d083_reversible_tier_is_off_by_default_and_exactly_the_approved_set() {
    use dd_core::ActionKind;
    let off = KindPolicy::default();
    let on = super::tier2_tests::policy(true);
    assert!(!off.reversible_auto());
    assert!(on.reversible_auto());
    let approved: Vec<(Action, Phase)> = vec![
        (
            Action::new("walk")
                .with("dir", "ahead")
                .with("room", "regular"),
            Phase::Dungeon,
        ),
        (
            Action::new("walk").with("rank", 2).with("room", "regular"),
            Phase::Dungeon,
        ),
        (Action::new("navigate").with("screen", "abbey"), Phase::Town),
        (Action::new("navigate").with("panel", "map"), Phase::Dungeon),
        (Action::new("choose_quest").with("quest", "q1"), Phase::Town),
        (
            Action::new("set_party").with("hero", "h1").with("slot", 1),
            Phase::Town,
        ),
        (
            Action::new("equip")
                .with("hero", "h1")
                .with("trinket", "t1"),
            Phase::Town,
        ),
    ];
    for (a, phase) in &approved {
        assert_eq!(off.classify(a, *phase), KindClass::AlwaysConfirm, "{a:?}");
        assert_eq!(on.classify(a, *phase), KindClass::AutoOk, "{a:?}");
        // a setting can still move it to the confirm side
        let kind = a.typed_kind().expect("kind");
        assert_eq!(
            on.clone().with_confirm(kind).classify(a, *phase),
            KindClass::AlwaysConfirm
        );
        // not in another phase
        for other in [Phase::Town, Phase::Dungeon, Phase::Combat] {
            if other != *phase && !(kind == ActionKind::Navigate && other != Phase::Combat) {
                assert_eq!(
                    on.classify(a, other),
                    KindClass::AlwaysConfirm,
                    "{a:?} {other:?}"
                );
            }
        }
    }
    // Negative tests, one per excluded kind: with the setting on, in every
    // phase and with the parameters of the approved kinds attached, it
    // still always confirms.
    let excluded = [
        ActionKind::Camp,
        ActionKind::CampSkill,
        ActionKind::UseItem,
        ActionKind::Interact,
        ActionKind::Retreat,
        ActionKind::Abandon,
        ActionKind::DiscardItem,
        ActionKind::EnterBoss,
        ActionKind::Embark,
        ActionKind::Recruit,
        ActionKind::DismissHero,
        ActionKind::Spend,
        ActionKind::Upgrade,
        ActionKind::SellItem,
        ActionKind::DialogChoice,
        ActionKind::Provision,
        ActionKind::Meal,
        ActionKind::EndCamp,
        ActionKind::Treat,
    ];
    for k in excluded {
        for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
            for a in [
                Action::new(k.name()),
                Action::new(k.name()).with("room", "regular"),
                Action::new(k.name()).with("screen", "abbey"),
                Action::new(k.name()).with("panel", "map"),
            ] {
                assert_eq!(
                    on.classify(&a, phase),
                    KindClass::AlwaysConfirm,
                    "{k:?} {phase:?}"
                );
            }
        }
    }
    // Whatever the kind, parameters and phase: auto-ok only in tier 1 or
    // for an action of the approved set.
    for k in ActionKind::ALL {
        for phase in [Phase::Town, Phase::Dungeon, Phase::Combat] {
            let a = Action::new(k.name())
                .with("room", "regular")
                .with("screen", "abbey");
            if on.classify(&a, phase) == KindClass::AutoOk {
                assert!(
                    (k.auto_eligible(phase) || a.reversible_auto_eligible(phase))
                        && !k.is_irreversible(),
                    "{k:?} {phase:?}"
                );
            }
        }
    }
    // the boss room and the shared bottom-centre pixel
    for (a, phase) in [
        (
            Action::new("walk")
                .with("dir", "ahead")
                .with("room", "boss"),
            Phase::Dungeon,
        ),
        (Action::new("walk").with("dir", "ahead"), Phase::Dungeon),
        (Action::new("navigate").with("screen", "prep"), Phase::Town),
        (Action::new("navigate").with("screen", "next"), Phase::Town),
        (Action::new("navigate").with("screen", "town"), Phase::Town),
        // the preparation stages end at a button that may share Embark's pixel
        (Action::new("navigate").with("screen", "party"), Phase::Town),
        (
            Action::new("navigate").with("screen", "provision"),
            Phase::Town,
        ),
    ] {
        assert_eq!(on.classify(&a, phase), KindClass::AlwaysConfirm, "{a:?}");
    }
}

/// D-083 on the gate: in Auto mode an approved reversible action is allowed
/// only with the setting on; a Commit kind or the boss room still asks.
#[test]
fn d083_the_gate_allows_a_reversible_action_only_when_the_setting_is_on() {
    let walk = Action::new("walk")
        .with("dir", "ahead")
        .with("room", "regular");
    let boss = Action::new("walk")
        .with("dir", "ahead")
        .with("room", "boss");
    for (on, want_allow) in [(false, false), (true, true)] {
        let mut t = harness_with(GateConfig::new(super::tier2_tests::policy(on)));
        t.ready();
        t.auto();
        t.beat(Phase::Dungeon);
        let l = t.legal_in(walk.clone(), Phase::Dungeon);
        let d = t.gate().propose(&l);
        assert_eq!(
            matches!(d, GateDecision::Allow(_)),
            want_allow,
            "on={on}: {d:?}"
        );
        if !want_allow {
            assert!(matches!(d, GateDecision::NeedsConfirm(_)), "{d:?}");
        }
        // never without a confirm: the boss room, camp, abandon, popups
        for a in [
            boss.clone(),
            Action::new("camp"),
            Action::new("abandon"),
            Action::new("enter_boss"),
            Action::new("dialog_choice").with("button", "close"),
        ] {
            t.beat(Phase::Dungeon);
            let l = t.legal_in(a.clone(), Phase::Dungeon);
            assert!(
                matches!(t.gate().propose(&l), GateDecision::NeedsConfirm(_)),
                "on={on} {a:?}"
            );
        }
    }
}
