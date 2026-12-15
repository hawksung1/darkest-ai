//! A safety root with a fake OS, for the tests of other crates (enable the
//! `test-support` feature in `[dev-dependencies]` only; CI fails when a
//! shipped binary enables it). The gate, stop, gestures and execution are
//! the production code; only the OS probes (foreground, elevation, slot) and
//! the input backend are swapped. Gestures are made from simulated
//! hardware key events exactly as in this crate's own tests.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::{
    Action, LegalAction, Observation, Phase, RankedAction, StateClock, enforce_legal_at,
};

use super::env::{Env, FakeOs};
use super::gate::min_dwell;
use super::gesture::RawKeyEvent;
use super::{
    AssistMode, ConfirmRequest, EmergencyStop, Gate, GateConfig, GateDecision, GestureFilter,
    HotkeyService, InputBackend, InputEvent, ModeChange, Permit, SafetyRoot, ScreenReporter,
    SendToken, SlotControl, StopReset, UserGesture,
};
use crate::control::exec::External;
use crate::hotkeys::VK_F9;

/// An input backend that records every event it is handed and sends nothing
/// anywhere. For tests of the wiring in other crates (the CI rule that names
/// `InputBackend` outside dd-ui and dd-act is why this lives here).
#[derive(Debug, Default)]
pub struct RecordingBackend {
    events: Mutex<Vec<InputEvent>>,
}

impl RecordingBackend {
    pub fn new() -> Arc<RecordingBackend> {
        Arc::new(RecordingBackend::default())
    }

    /// Every event received so far, oldest first.
    pub fn events(&self) -> Vec<InputEvent> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

impl InputBackend for RecordingBackend {
    fn send(&self, _token: &SendToken, ev: InputEvent) -> Result<(), String> {
        if let Ok(mut e) = self.events.lock() {
            e.push(ev);
        }
        Ok(())
    }
}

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

    /// A root whose input is recorded, and the recorder.
    pub fn recording() -> (Harness, Arc<RecordingBackend>) {
        let rec = RecordingBackend::new();
        (Harness::new(rec.clone()), rec)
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

/// The capabilities of a [`Harness`] root, taken apart so a wiring module
/// can own the ones it needs (as the shipped entry point does) while the
/// test keeps the fake OS and the "hardware" keyboard in [`Remote`].
pub struct Detached {
    pub stop: EmergencyStop,
    pub reset: StopReset,
    pub gate: Arc<Gate>,
    pub clock: StateClock,
    pub slot: SlotControl,
    pub screen: ScreenReporter,
    pub remote: Remote,
}

impl std::fmt::Debug for Detached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Detached(..)")
    }
}

/// What the test keeps of the root: the fake OS, the heartbeat and the
/// hardware key filter.
pub struct Remote {
    os: Arc<FakeOs>,
    hotkeys: HotkeyService,
    gestures: GestureFilter,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Remote(..)")
    }
}

impl Remote {
    /// Game in front, not elevated, a spare slot designated, stop keys and
    /// gesture hook registered, fresh heartbeat. (The recognized screen is
    /// reported by the code under test.)
    pub fn ready(&self) {
        self.os.game_in_front.store(true, Ordering::SeqCst);
        self.os.not_elevated.store(true, Ordering::SeqCst);
        self.os.slot_ok.store(true, Ordering::SeqCst);
        self.os.slot_number.store(1, Ordering::SeqCst);
        self.hotkeys.env.set_stop_registered(true);
        self.hotkeys.env.set_gesture_hook(true);
        self.hotkeys.heartbeat();
    }

    /// A fresh heartbeat.
    pub fn beat(&self) {
        self.hotkeys.heartbeat();
    }

    /// Designates profile number `n` (0 = none) as the armed spare slot.
    pub fn set_slot_number(&self, n: u8) {
        self.os.slot_number.store(n, Ordering::SeqCst);
    }

    pub fn set_game_in_front(&self, v: bool) {
        self.os.game_in_front.store(v, Ordering::SeqCst);
    }

    /// The user presses F9 on the hardware keyboard.
    pub fn press(&mut self) -> UserGesture {
        let mut g: Vec<UserGesture> = [key(VK_F9, true), key(VK_F9, false)]
            .into_iter()
            .filter_map(|e| self.gestures.on_key(e))
            .collect();
        g.pop().expect("one hardware confirm press")
    }

    /// The user presses F9; `None` when the hardware filter yields no
    /// gesture (for example the game is not in front).
    pub fn try_press(&mut self) -> Option<UserGesture> {
        [key(VK_F9, true), key(VK_F9, false)]
            .into_iter()
            .filter_map(|e| self.gestures.on_key(e))
            .last()
    }

    /// An F9 key event with the injected flag set (software input): the
    /// filter must produce no gesture.
    pub fn press_injected(&mut self) -> usize {
        [(VK_F9, true), (VK_F9, false)]
            .into_iter()
            .filter_map(|(vk, down)| {
                self.gestures.on_key(RawKeyEvent {
                    vk,
                    down,
                    injected: true,
                    extra_info: 0,
                    at: Instant::now(),
                })
            })
            .count()
    }
}

impl Harness {
    /// Takes the root apart (see [`Detached`]).
    pub fn detach(self) -> Detached {
        let Harness { root, os } = self;
        let SafetyRoot {
            stop,
            reset,
            gate,
            state_clock,
            hotkeys,
            gestures,
            slot,
            screen,
        } = root;
        Detached {
            stop,
            reset,
            gate,
            clock: state_clock,
            slot,
            screen,
            remote: Remote {
                os,
                hotkeys,
                gestures,
            },
        }
    }
}
