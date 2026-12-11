//! Demonstrations of safety-gate weaknesses found in the independent review
//! `docs/reviews/2026-12-11-safety-gate-review.md` (finding IDs in each
//! test). Every test asserts the **secure** behaviour, so each one FAILS
//! against the current `dd_ui::control` and is marked `#[ignore]`. When a
//! finding is fixed, remove its `#[ignore]` (the test then guards the fix).
//! Run them with `cargo test -p dd-ui --test safety_gate_vulns -- --ignored`.
//!
//! These tests use only the public API, i.e. what any other crate (a
//! future Actuator, the app's auto loop) can do. No input is sent.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use dd_core::Action;
use dd_ui::Catalog;
use dd_ui::control::{
    ActuateError, Actuator, AssistMode, ConfirmRequest, DEFAULT_TTL, EmergencyStop, Execution,
    Gate, GateDecision, KindClass, KindPolicy, ModeChange, SafetyPreconditions, SafetyRoot,
    StateVersion, actuate,
};
use dd_ui::i18n::Message;

/// `SafetyRoot::install` works once per process, so the tests share one
/// root and run one at a time; each starts with the stop cleared.
fn root() -> (&'static SafetyRoot, MutexGuard<'static, ()>) {
    static ROOT: OnceLock<SafetyRoot> = OnceLock::new();
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let r = ROOT.get_or_init(|| SafetyRoot::install().expect("first install"));
    if let Some(t) = r.reset.request() {
        r.reset.confirm_by_user(t).expect("reset");
    }
    (r, guard)
}

/// Any crate can implement the public precondition trait as "always ok"
/// (finding B-3): the tests rely on exactly that bypass.
struct AlwaysReady;
impl SafetyPreconditions for AlwaysReady {
    fn check(&self, _now: Instant) -> Result<(), Message> {
        Ok(())
    }
}

fn gate_with_ttl(stop: &EmergencyStop, ttl: Duration) -> Gate {
    Gate::new(
        stop.clone(),
        KindPolicy::default(),
        Arc::new(AlwaysReady),
        ttl,
    )
}

fn gate(stop: &EmergencyStop) -> Gate {
    gate_with_ttl(stop, DEFAULT_TTL)
}

fn skill() -> Action {
    Action::new("skill").with("id", "smite").with("target", 1)
}

fn to_auto(g: &Gate, r: &SafetyRoot, now: Instant) {
    assert!(matches!(
        g.cycle_mode(now),
        ModeChange::Changed(AssistMode::SingleStep)
    ));
    let ModeChange::NeedsConfirm(req) = g.cycle_mode(now) else {
        panic!("auto needs confirm")
    };
    g.confirm_auto(&req, r.confirm_key.press(now), now)
        .expect("auto");
    assert_eq!(g.mode(), AssistMode::Auto);
}

#[derive(Default)]
struct Recorder {
    events: usize,
}

impl Actuator for Recorder {
    fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
        exec.before_input().map_err(ActuateError::Gate)?;
        self.events += 1;
        Ok(())
    }
    fn release_all_held(&mut self) {}
}

/// B-1: a permit minted by `Allow` in Auto stays redeemable after the user
/// leaves Auto and comes back to SingleStep (Auto -> Advice -> SingleStep
/// within the TTL). The stale auto permit then runs in SingleStep without
/// the per-action confirmation SingleStep promises. Permits are not bound
/// to a mode generation.
#[test]
#[ignore = "demonstrates review finding B-1 (permit survives mode change)"]
fn auto_permit_must_not_run_after_mode_change() {
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate(&r.stop);
    to_auto(&g, r, now);
    let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
        panic!("allow")
    };
    // User presses the cycle key twice: Auto -> Advice -> SingleStep.
    assert!(matches!(
        g.cycle_mode(now),
        ModeChange::Changed(AssistMode::Advice)
    ));
    assert!(matches!(
        g.cycle_mode(now),
        ModeChange::Changed(AssistMode::SingleStep)
    ));
    let mut act = Recorder::default();
    let res = actuate(&g, &mut act, p, &skill(), StateVersion(1), now);
    assert!(
        res.is_err(),
        "an Auto permit ran in SingleStep without a confirm press"
    );
    assert_eq!(act.events, 0);
}

/// B-2: "single use" is per permit object, not per state. Proposing the
/// same action twice for the same state version yields two permits, and
/// both execute. With saves-only state reading the version may not change
/// after an action (battle-time save timing is unknown, E3/E4), so the
/// auto loop could repeat an action on a state it has not re-observed.
#[test]
#[ignore = "demonstrates review finding B-2 (two executions per state version)"]
fn at_most_one_execution_per_state_version() {
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate(&r.stop);
    to_auto(&g, r, now);
    let GateDecision::Allow(p1) = g.propose(&skill(), StateVersion(5), now) else {
        panic!("allow")
    };
    let GateDecision::Allow(p2) = g.propose(&skill(), StateVersion(5), now) else {
        panic!("allow")
    };
    let mut act = Recorder::default();
    actuate(&g, &mut act, p1, &skill(), StateVersion(5), now).expect("first runs");
    let second = actuate(&g, &mut act, p2, &skill(), StateVersion(5), now);
    assert!(
        second.is_err(),
        "second execution on the same state version"
    );
    // And the version must not go backwards either.
    let older = g.propose(&skill(), StateVersion(4), now);
    assert!(
        matches!(older, GateDecision::Deny(_)),
        "older state version accepted"
    );
}

/// M-1: the gate trusts the caller's `now`. A loop that captured `now`
/// once keeps an expired permit alive indefinitely.
#[test]
#[ignore = "demonstrates review finding M-1 (caller-supplied clock defeats expiry)"]
fn expired_permit_with_stale_caller_clock() {
    let (r, _g) = root();
    let ttl = Duration::from_millis(5);
    let g = gate_with_ttl(&r.stop, ttl);
    let t0 = Instant::now();
    to_auto(&g, r, t0);
    let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), t0) else {
        panic!("allow")
    };
    std::thread::sleep(ttl * 10);
    let mut act = Recorder::default();
    // Real time is past the expiry; the caller passes its stale `t0`.
    let res = actuate(&g, &mut act, p, &skill(), StateVersion(1), t0);
    assert!(res.is_err(), "expired permit redeemed with a stale clock");
}

/// m-1: `Gate::new` accepts any TTL; `now + ttl` panics on overflow inside
/// `propose` while the gate lock is held. (Fail-closed by accident: the
/// poisoned lock then triggers the stop.) A constructor should reject or
/// clamp the TTL instead of panicking on the first proposal.
#[test]
#[ignore = "demonstrates review finding m-1 (TTL overflow panics in propose)"]
fn huge_ttl_does_not_panic() {
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate_with_ttl(&r.stop, Duration::MAX);
    assert!(matches!(
        g.cycle_mode(now),
        ModeChange::Changed(AssistMode::SingleStep)
    ));
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = g.propose(&skill(), StateVersion(1), now);
    }));
    assert!(
        res.is_ok(),
        "propose panicked on Instant + Duration overflow"
    );
}

/// M-4: the irreversible floor compares exact strings. A settings entry or
/// a legal-action enumerator that spells a kind differently ("Retreat")
/// is not on the floor and can be made auto-ok.
#[test]
#[ignore = "demonstrates review finding M-4 (floor bypass by spelling)"]
fn floor_is_not_bypassed_by_spelling() {
    let p = KindPolicy::default().with_auto("Retreat");
    assert_eq!(p.classify("Retreat"), KindClass::AlwaysConfirm);
    let p = KindPolicy::default().with_auto("retreat ");
    assert_eq!(p.classify("retreat "), KindClass::AlwaysConfirm);
}

/// M-5: the confirmation text shows only the action kind. The request is
/// bound to kind + params, but the user confirms "skill" without seeing
/// which skill or which target.
#[test]
#[ignore = "demonstrates review finding M-5 (confirm text omits skill and target)"]
fn confirm_text_shows_what_will_run() {
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate(&r.stop);
    assert!(matches!(
        g.cycle_mode(now),
        ModeChange::Changed(AssistMode::SingleStep)
    ));
    let GateDecision::NeedsConfirm(req) = g.propose(&skill(), StateVersion(1), now) else {
        panic!("needs confirm")
    };
    let req: ConfirmRequest = req;
    let text = Catalog::english().tr(req.message());
    assert!(
        text.contains("smite") && text.contains('1'),
        "user is asked to confirm {text:?}"
    );
}

/// M-2: switching to Advice (cycle key or `set_advice`) while an action is
/// being performed does not stop it: `Execution::before_input` checks the
/// stop epoch and preconditions, not the mode.
#[test]
#[ignore = "demonstrates review finding M-2 (mode change does not halt a running action)"]
fn leaving_auto_halts_the_running_action() {
    struct Multi<'a> {
        gate: &'a Gate,
        events: usize,
    }
    impl Actuator for Multi<'_> {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            for i in 0..5 {
                exec.before_input().map_err(ActuateError::Gate)?;
                self.events += 1;
                if i == 0 {
                    self.gate.set_advice(); // the user leaves auto-play
                }
            }
            Ok(())
        }
        fn release_all_held(&mut self) {}
    }
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate(&r.stop);
    to_auto(&g, r, now);
    let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
        panic!("allow")
    };
    let mut act = Multi {
        gate: &g,
        events: 0,
    };
    let res = actuate(&g, &mut act, p, &skill(), StateVersion(1), now);
    assert!(res.is_err());
    assert_eq!(act.events, 1, "input continued after the user left Auto");
}

/// M-3: an Actuator failure (partial input may have been sent) leaves the
/// gate in Auto, and a panic in `perform` does not latch the stop unless
/// the app remembered `install_panic_stop`. The game state is then unknown
/// but automation may continue.
#[test]
#[ignore = "demonstrates review finding M-3 (actuator failure or panic does not stop)"]
fn actuator_failure_or_panic_stops_automation() {
    struct Fails;
    impl Actuator for Fails {
        fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError> {
            exec.before_input().map_err(ActuateError::Gate)?;
            Err(ActuateError::Failed("SendInput returned 0".into()))
        }
        fn release_all_held(&mut self) {}
    }
    struct Panics;
    impl Actuator for Panics {
        fn perform(&mut self, _exec: &Execution<'_>) -> Result<(), ActuateError> {
            panic!("actuator bug")
        }
        fn release_all_held(&mut self) {}
    }
    let (r, _g) = root();
    let now = Instant::now();
    let g = gate(&r.stop);
    to_auto(&g, r, now);
    let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
        panic!("allow")
    };
    let _ = actuate(&g, &mut Fails, p, &skill(), StateVersion(1), now);
    assert_ne!(
        g.mode(),
        AssistMode::Auto,
        "still in Auto after a failed actuation"
    );

    // Panic path, without a panic hook installed.
    if let Some(t) = r.reset.request() {
        r.reset.confirm_by_user(t).expect("reset");
    }
    let g = gate(&r.stop);
    to_auto(&g, r, now);
    let GateDecision::Allow(p) = g.propose(&skill(), StateVersion(1), now) else {
        panic!("allow")
    };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        actuate(&g, &mut Panics, p, &skill(), StateVersion(1), now)
    }));
    assert!(
        r.stop.is_stopped(),
        "a panic in perform did not latch the stop"
    );
}
