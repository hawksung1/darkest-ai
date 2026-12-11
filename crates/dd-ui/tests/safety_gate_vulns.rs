//! Public-API checks for the safety-gate review
//! `docs/reviews/2026-12-11-safety-gate-review.md`. The eight scenario
//! tests that used to be `#[ignore]`d here now pass as `vuln_*` unit tests
//! in `crates/dd-ui/src/control/tests.rs`: after the fix they cannot be
//! written against the public API any more, because outside code can no
//! longer build a gate, satisfy a precondition, forge a gesture, a permit,
//! a state version or a legal action (B-3; `compile_fail` doctests in
//! `dd_ui::control` and `dd_core`). This file checks what an outside crate
//! (a future Actuator, the app's auto loop) can still attempt.
//! No input is sent.

use std::sync::OnceLock;
use std::time::Duration;

use dd_core::{Action, ActionKind, Observation, Phase, RankedAction, StateClock, enforce_legal_at};
use dd_ui::control::{
    AssistMode, DEFAULT_TTL, GateConfig, GateDecision, KindClass, KindPolicy, MIN_TTL, ModeChange,
    SafetyRoot,
};

/// One root per process; installed with a huge TTL (m-1).
fn root() -> &'static SafetyRoot {
    static ROOT: OnceLock<SafetyRoot> = OnceLock::new();
    ROOT.get_or_init(|| {
        SafetyRoot::install(GateConfig::default().with_ttl(Duration::MAX)).expect("first install")
    })
}

fn legal(clock: &StateClock, a: Action) -> dd_core::LegalAction {
    let v = clock.observe();
    enforce_legal_at(
        vec![RankedAction::new(a.clone(), 1.0)],
        &[a],
        &Observation::empty(Phase::Combat),
        v,
    )
    .pop()
    .expect("legal")
    .legal
}

/// B-3/B-5/M-7: without the real environment (hook, stop hotkeys, DD1 in
/// front, test slot, recognized screen) the one gate never leaves Advice.
#[test]
fn outside_code_cannot_open_the_gate() {
    let r = root();
    assert!(matches!(r.gate.cycle_mode(), ModeChange::Refused(_)));
    assert_eq!(r.gate.mode(), AssistMode::Advice);
    r.hotkeys.heartbeat();
    r.screen.recognized(Phase::Combat);
    assert!(matches!(r.gate.cycle_mode(), ModeChange::Refused(_)));
    let a = legal(&r.state_clock, Action::new("skill"));
    assert!(matches!(r.gate.propose(&a), GateDecision::Deny(_)));
    assert!(SafetyRoot::install(GateConfig::default()).is_err());
}

/// M-4: no spelling of an irreversible kind is auto-ok; there is no
/// public way to make any kind auto-ok.
#[test]
fn floor_is_not_bypassed_by_spelling() {
    let p = KindPolicy::default();
    for s in ["Retreat", "retreat ", "RETREAT", "dismiss-hero"] {
        assert_eq!(
            p.classify(&Action::new(s), Phase::Combat),
            KindClass::Unknown
        );
    }
    for k in ActionKind::ALL.iter().filter(|k| k.is_irreversible()) {
        assert_eq!(
            p.classify(&Action::new(k.name()), Phase::Combat),
            KindClass::AlwaysConfirm,
            "{k:?}"
        );
    }
}

/// m-1: TTLs are clamped; the installed root used `Duration::MAX` and
/// still proposes without panicking.
#[test]
fn huge_ttl_is_clamped() {
    assert_eq!(
        GateConfig::default().with_ttl(Duration::MAX).ttl(),
        DEFAULT_TTL
    );
    assert_eq!(
        GateConfig::default().with_ttl(Duration::ZERO).ttl(),
        MIN_TTL
    );
    let r = root();
    let a = legal(&r.state_clock, Action::new("skill"));
    let _ = r.gate.propose(&a);
    assert!(!r.stop.is_stopped());
}

/// B-2: versions of a clock only go forward, and another clock's versions
/// are refused by the gate.
#[test]
fn state_versions_are_monotonic_and_per_clock() {
    let c = StateClock::new();
    let a = c.observe();
    let b = c.observe();
    assert!(b.seq() > a.seq());
    let foreign = legal(&StateClock::new(), Action::new("skill"));
    assert!(matches!(
        root().gate.propose(&foreign),
        GateDecision::Deny(_)
    ));
}
