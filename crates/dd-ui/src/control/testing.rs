//! A safety root with a fake OS, for the tests of other crates (enable the
//! `test-support` feature in `[dev-dependencies]` only; CI fails when a
//! shipped binary enables it). The gate, stop, gestures and execution are
//! the production code; only the OS probes (foreground, elevation, slot) and
//! the input backend are swapped. Gestures are made from simulated
//! hardware key events exactly as in this crate's own tests.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dd_core::{Action, LegalAction, Observation, Phase, RankedAction, enforce_legal_at};

use super::env::{Env, FakeOs};
use super::gate::min_dwell;
use super::gesture::RawKeyEvent;
use super::{
    AssistMode, ConfirmRequest, GateConfig, GateDecision, InputBackend, ModeChange, Permit,
    SafetyRoot, UserGesture,
};
use crate::control::exec::External;
use crate::hotkeys::VK_F9;

/// The fake-OS root.
pub struct Harness {
    pub root: SafetyRoot,
    os: Arc<FakeOs>,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Harness(..)")
    }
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

/// A handle to the fake OS's "game window in front" switch, for a backend
/// that wants to simulate the window losing focus in the middle of a click.
#[derive(Clone)]
pub struct FrontSwitch(Arc<FakeOs>);

impl std::fmt::Debug for FrontSwitch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FrontSwitch(..)")
    }
}

impl FrontSwitch {
    pub fn set(&self, in_front: bool) {
        self.0.game_in_front.store(in_front, Ordering::SeqCst);
    }
}

impl Harness {
    /// The switch of the fake OS's foreground state (see [`FrontSwitch`]).
    pub fn front_switch(&self) -> FrontSwitch {
        FrontSwitch(self.os.clone())
    }

    /// A root whose input goes to `backend`.
    pub fn new(backend: Arc<dyn InputBackend>) -> Harness {
        let os = Arc::new(FakeOs::default());
        let root = SafetyRoot::build(
            GateConfig::default(),
            Arc::new(Env::fake(os.clone())),
            Arc::new(External(backend)),
        );
        Harness { root, os }
    }

    /// Every precondition satisfied: game in front, not elevated, spare
    /// slot 1 designated, stop keys and hook registered, fresh heartbeat
    /// and a combat screen.
    pub fn ready(&self) {
        self.os.game_in_front.store(true, Ordering::SeqCst);
        self.os.not_elevated.store(true, Ordering::SeqCst);
        self.os.slot_ok.store(true, Ordering::SeqCst);
        self.os.slot_number.store(1, Ordering::SeqCst);
        self.root.hotkeys.env.set_stop_registered(true);
        self.root.hotkeys.env.set_gesture_hook(true);
        self.beat(Phase::Combat);
    }

    /// Designates profile number `n` (0 = none) as the armed spare slot.
    pub fn set_slot_number(&self, n: u8) {
        self.os.slot_number.store(n, Ordering::SeqCst);
    }

    /// The game window leaves or returns to the foreground.
    pub fn set_game_in_front(&self, v: bool) {
        self.os.game_in_front.store(v, Ordering::SeqCst);
    }

    /// A fresh heartbeat and a recognized screen of `phase`.
    pub fn beat(&self, phase: Phase) {
        self.root.hotkeys.heartbeat();
        self.root.screen.recognized(phase);
    }

    /// The user presses F9 on the hardware keyboard.
    pub fn press(&mut self) -> UserGesture {
        let mut g: Vec<UserGesture> = [key(VK_F9, true), key(VK_F9, false)]
            .into_iter()
            .filter_map(|e| self.root.gestures.on_key(e))
            .collect();
        g.pop().expect("one hardware confirm press")
    }

    fn show_and_wait(&self, req: &ConfirmRequest) {
        self.root.gate.mark_shown(req).expect("shown");
        std::thread::sleep(min_dwell() + Duration::from_millis(5));
    }

    /// Advice -> single step -> auto, with the confirm gesture.
    pub fn enter_auto(&mut self) {
        self.beat(Phase::Combat);
        if self.root.gate.mode() == AssistMode::Advice {
            assert!(matches!(
                self.root.gate.cycle_mode(),
                ModeChange::Changed(AssistMode::SingleStep)
            ));
        }
        let ModeChange::NeedsConfirm(req) = self.root.gate.cycle_mode() else {
            panic!("entering auto needs a confirm gesture")
        };
        self.show_and_wait(&req);
        let g = self.press();
        self.root.gate.confirm_auto(&req, g).expect("auto");
    }

    /// Single step mode.
    pub fn enter_single_step(&self) {
        assert!(matches!(
            self.root.gate.cycle_mode(),
            ModeChange::Changed(AssistMode::SingleStep)
        ));
    }

    /// A new observation of `phase` in which `a` is legal.
    pub fn legal(&self, a: Action, phase: Phase) -> LegalAction {
        let v = self.root.state_clock.observe();
        let obs = Observation::empty(phase);
        enforce_legal_at(vec![RankedAction::new(a.clone(), 1.0)], &[a], &obs, v)
            .pop()
            .expect("legal")
            .legal
    }

    /// The permit for `legal` in auto mode (panics when the gate does not
    /// allow it).
    pub fn allow(&self, legal: &LegalAction) -> Permit {
        match self.root.gate.propose(legal) {
            GateDecision::Allow(p) => p,
            other => panic!("expected Allow, got {other:?}"),
        }
    }

    /// The permit for `legal` after the user's hardware confirm.
    pub fn confirmed(&mut self, legal: &LegalAction) -> Permit {
        let GateDecision::NeedsConfirm(req) = self.root.gate.propose(legal) else {
            panic!("expected NeedsConfirm")
        };
        self.show_and_wait(&req);
        self.beat(legal.phase());
        let g = self.press();
        self.root.gate.confirm_action(&req, g).expect("permit")
    }
}
