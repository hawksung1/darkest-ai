//! The gate's sealed preconditions (reviews B-3, B-5, M-7). There is no
//! public trait: the gate checks these facts itself, and each fact has one
//! writer, which is either this crate's Win32 layer or the OS read live at
//! the time of the check.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::Phase;

use super::slot::{SlotState, TestSlotGuard};
use crate::i18n::Message;

/// Heartbeats older than this count as a dead hotkey/hook thread.
pub const HEARTBEAT_MAX_AGE: Duration = Duration::from_millis(500);

/// A recognized-screen report older than this does not count.
pub const SCREEN_MAX_AGE: Duration = Duration::from_millis(1000);

/// File names (ASCII case ignored) of DD1's process image. [unverified:
/// the Steam build's executable is believed to be `Darkest.exe`; E6 on the
/// user's PC confirms it.]
pub const GAME_PROCESS_NAMES: &[&str] = &["darkest.exe"];

#[derive(Debug, Default)]
struct HotkeyFacts {
    /// Every emergency-stop chord registered (`RegisterHotKey`), set by
    /// `win32::safety::StopHotkeys` only.
    stop_registered: bool,
    /// The low-level keyboard hook that produces Confirm gestures is
    /// installed, set by `win32::safety::KeyboardHook` only.
    gesture_hook: bool,
    heartbeat: Option<Instant>,
}

#[derive(Debug, Clone, Copy)]
struct ScreenFacts {
    phase: Phase,
    at: Instant,
}

/// Fakes for the OS probes (unit tests only).
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub(crate) struct FakeOs {
    pub(crate) game_in_front: std::sync::atomic::AtomicBool,
    pub(crate) not_elevated: std::sync::atomic::AtomicBool,
    /// Used only while no real slot guard is armed.
    pub(crate) slot_ok: std::sync::atomic::AtomicBool,
    /// The profile number reported as designated while no real guard is
    /// armed (0 = none).
    pub(crate) slot_number: std::sync::atomic::AtomicU8,
}

#[derive(Debug)]
enum Os {
    Live,
    #[cfg(any(test, feature = "test-support"))]
    Fake(Arc<FakeOs>),
}

/// The facts behind the preconditions.
#[derive(Debug)]
pub(crate) struct Env {
    hotkeys: Mutex<HotkeyFacts>,
    screen: Mutex<Option<ScreenFacts>>,
    slot: Mutex<Option<TestSlotGuard>>,
    os: Os,
}

/// Why a check failed. `violation` means a safety rule was broken (not just
/// "not ready"): the caller latches the stop.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fail {
    pub(crate) message: Message,
    pub(crate) violation: bool,
}

fn deny(reason: &str) -> Fail {
    Fail {
        message: Message::new("gate-denied-preconditions").arg("reason", reason),
        violation: false,
    }
}

impl Env {
    pub(crate) fn live() -> Self {
        Env {
            hotkeys: Mutex::default(),
            screen: Mutex::default(),
            slot: Mutex::default(),
            os: Os::Live,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fake(os: Arc<FakeOs>) -> Self {
        Env {
            os: Os::Fake(os),
            ..Env::live()
        }
    }

    /// DD1's process owns the foreground window, is not minimized and is
    /// not elevated. Read from the OS now; never cached.
    pub(crate) fn game_in_front(&self) -> bool {
        match &self.os {
            Os::Live => live_game_in_front().is_ok(),
            #[cfg(any(test, feature = "test-support"))]
            Os::Fake(f) => f.game_in_front.load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    fn not_elevated(&self) -> bool {
        match &self.os {
            Os::Live => live_process_elevated() == Some(false),
            #[cfg(any(test, feature = "test-support"))]
            Os::Fake(f) => f.not_elevated.load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    #[cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]
    pub(crate) fn set_stop_registered(&self, v: bool) {
        if let Ok(mut h) = self.hotkeys.lock() {
            h.stop_registered = v;
        }
    }

    #[cfg_attr(not(any(windows, test, feature = "win32-typecheck")), allow(dead_code))]
    pub(crate) fn set_gesture_hook(&self, v: bool) {
        if let Ok(mut h) = self.hotkeys.lock() {
            h.gesture_hook = v;
        }
    }

    pub(crate) fn arm_slot(&self, guard: Option<TestSlotGuard>) {
        if let Ok(mut s) = self.slot.lock() {
            *s = guard;
        }
    }

    /// Poisons the hotkey-status lock (tests of the fail-closed path).
    #[cfg(test)]
    pub(crate) fn poison_hotkeys_for_test(&self) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = self.hotkeys.lock();
            panic!("poison the status lock");
        }));
    }

    /// Every precondition, read now. `phase` is the phase of the action
    /// about to run; `None` for mode changes (no screen check).
    pub(crate) fn check(&self, phase: Option<Phase>) -> Result<(), Fail> {
        let now = Instant::now();
        {
            let Ok(h) = self.hotkeys.lock() else {
                return Err(deny("hotkey status lock poisoned"));
            };
            if !h.stop_registered {
                return Err(deny("emergency stop keys not registered"));
            }
            if !h.gesture_hook {
                return Err(deny("confirm gesture hook not installed"));
            }
            match h.heartbeat {
                Some(t) if t <= now && now.duration_since(t) <= HEARTBEAT_MAX_AGE => {}
                _ => return Err(deny("hotkey service heartbeat missing")),
            }
        }
        if !self.not_elevated() {
            return Err(deny("tool elevation not confirmed off"));
        }
        if !self.game_in_front() {
            return Err(deny("game not in the foreground (or elevated)"));
        }
        self.check_slot()?;
        if let Some(phase) = phase {
            let Ok(s) = self.screen.lock() else {
                return Err(deny("screen status lock poisoned"));
            };
            match *s {
                Some(f)
                    if f.at <= now
                        && now.duration_since(f.at) <= SCREEN_MAX_AGE
                        && f.phase == phase => {}
                Some(f) if f.phase != phase => {
                    return Err(deny("recognized screen is not the expected one"));
                }
                _ => return Err(deny("no fresh recognized screen")),
            }
        }
        Ok(())
    }

    /// The profile number of the armed test-slot guard (never 0), `None`
    /// when no slot is designated.
    pub(crate) fn designated_slot(&self) -> Option<u8> {
        let slot = self.slot.lock().ok()?;
        match slot.as_ref() {
            Some(g) => g.slot_number(),
            #[cfg(any(test, feature = "test-support"))]
            None => match &self.os {
                Os::Fake(f) => Some(f.slot_number.load(std::sync::atomic::Ordering::SeqCst))
                    .filter(|n| *n != 0),
                Os::Live => None,
            },
            #[cfg(not(any(test, feature = "test-support")))]
            None => None,
        }
    }

    fn check_slot(&self) -> Result<(), Fail> {
        let Ok(mut slot) = self.slot.lock() else {
            return Err(deny("test slot lock poisoned"));
        };
        match slot.as_mut() {
            Some(guard) => match guard.check() {
                SlotState::Ready => Ok(()),
                SlotState::NotYetWritten => Err(deny("the game has not written the test slot yet")),
                SlotState::Error(e) => Err(Fail {
                    message: Message::new("gate-denied-preconditions")
                        .arg("reason", format!("test slot check failed: {e}")),
                    violation: false,
                }),
                SlotState::Violation(what) => Err(Fail {
                    message: Message::new("safety-stop-slot").arg("detail", what),
                    violation: true,
                }),
            },
            None => {
                #[cfg(any(test, feature = "test-support"))]
                if let Os::Fake(f) = &self.os
                    && f.slot_ok.load(std::sync::atomic::Ordering::SeqCst)
                {
                    return Ok(());
                }
                Err(deny("no test slot designated"))
            }
        }
    }
}

/// The hotkey thread's capability (not clonable). Registration facts are
/// set by the Win32 layer itself; this handle only beats.
#[derive(Debug)]
pub struct HotkeyService {
    pub(crate) env: Arc<Env>,
}

impl HotkeyService {
    pub(crate) fn new(env: Arc<Env>) -> Self {
        HotkeyService { env }
    }

    /// The hotkey/hook thread is alive (stamped with the gate's own
    /// clock). Call at least every [`HEARTBEAT_MAX_AGE`] / 2.
    pub fn heartbeat(&self) {
        if let Ok(mut h) = self.env.hotkeys.lock() {
            h.heartbeat = Some(Instant::now());
        }
    }

    /// The thread is going away: preconditions fail at once.
    pub fn stopped(&self) {
        if let Ok(mut h) = self.env.hotkeys.lock() {
            h.heartbeat = None;
        }
    }
}

/// The screen recognizer's capability (not clonable): which screen is in
/// front now. Every action needs a report younger than [`SCREEN_MAX_AGE`]
/// for its own phase. No recognizer exists yet, so this precondition never
/// holds in this build.
#[derive(Debug)]
pub struct ScreenReporter {
    env: Arc<Env>,
}

impl ScreenReporter {
    pub(crate) fn new(env: Arc<Env>) -> Self {
        ScreenReporter { env }
    }

    /// The recognizer just identified a screen of `phase`.
    pub fn recognized(&self, phase: Phase) {
        if let Ok(mut s) = self.env.screen.lock() {
            *s = Some(ScreenFacts {
                phase,
                at: Instant::now(),
            });
        }
    }

    /// Recognition failed or is unsure.
    pub fn unknown(&self) {
        if let Ok(mut s) = self.env.screen.lock() {
            *s = None;
        }
    }
}

#[cfg(windows)]
fn live_game_in_front() -> Result<(), &'static str> {
    crate::win32::safety::game_in_front()
}

#[cfg(not(windows))]
fn live_game_in_front() -> Result<(), &'static str> {
    Err("no foreground check on this platform")
}

#[cfg(windows)]
fn live_process_elevated() -> Option<bool> {
    crate::win32::safety::current_process_elevated()
}

#[cfg(not(windows))]
fn live_process_elevated() -> Option<bool> {
    None
}
