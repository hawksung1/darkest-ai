//! The emergency stop, its two-gesture reset, and the process-wide
//! [`SafetyRoot`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dd_core::StateClock;

use super::env::{Env, HotkeyService, ScreenReporter};
use super::exec::{Backend, External, InputBackend, NoInput};
use super::gate::{Gate, GateConfig};
use super::gesture::{GESTURE_MAX_AGE, GestureFilter, GestureKind, GestureShared, UserGesture};
use super::scaled;
use super::slot::SlotControl;

/// State word: `epoch << 1 | stopped`. Every trigger increments the epoch,
/// so a reset can name exactly the trigger the user saw.
#[derive(Debug, Default)]
struct StopInner(AtomicU64);

/// The latched emergency stop. Cloned to every thread that might act; any
/// clone can trigger it; it stays triggered until the user resets it
/// through [`StopReset`]. There is no public constructor: the one instance
/// comes from [`SafetyRoot::install`], so no component can create a
/// private stop that no hotkey is wired to. Lock-free: triggering never
/// blocks, whatever another thread holds.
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
    pub(crate) fn new_unwired() -> Self {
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
            let next = (((v >> 1).wrapping_add(1)) << 1) | 1;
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

/// Minimum time between the two reset gestures (review B-4): a reset can
/// never come from one key press or from two calls in a row.
pub const RESET_MIN_DELAY: Duration = Duration::from_secs(1);

pub(crate) fn reset_min_delay() -> Duration {
    scaled(RESET_MIN_DELAY, Duration::from_millis(5))
}

/// The only way to clear the stop: held by the settings window, not
/// clonable. Two hardware gestures at least [`RESET_MIN_DELAY`] apart:
/// [`StopReset::request`] when the user opens "reset emergency stop",
/// [`StopReset::confirm_by_user`] when they confirm it. Refused while a
/// stop key is held.
#[derive(Debug)]
pub struct StopReset {
    stop: EmergencyStop,
    shared: Arc<GestureShared>,
}

/// A pending reset of one specific trigger (not clonable).
#[derive(Debug)]
pub struct ResetTicket {
    state: u64,
    opened_at: Instant,
    serial: u64,
}

/// Why a reset did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetError {
    /// The stop was triggered again after the dialog opened; the user must
    /// see and confirm the new trigger.
    TriggeredAgain,
    /// The stop is not latched.
    NotStopped,
    /// The confirming gesture came less than [`RESET_MIN_DELAY`] after the
    /// opening one, or is the same or an older gesture.
    TooSoon,
    /// The gesture is older than [`GESTURE_MAX_AGE`] or not a confirm
    /// gesture.
    StaleGesture,
    /// A stop key is held down.
    StopKeyHeld,
}

impl StopReset {
    fn gesture_ok(&self, g: &UserGesture) -> Result<(), ResetError> {
        let now = Instant::now();
        if g.kind() != GestureKind::Confirm
            || g.at() > now
            || now.saturating_duration_since(g.at()) > GESTURE_MAX_AGE
        {
            return Err(ResetError::StaleGesture);
        }
        if self.shared.stop_key_down.load(Ordering::SeqCst) {
            return Err(ResetError::StopKeyHeld);
        }
        Ok(())
    }

    /// Step 1: the user opened the reset dialog (one hardware gesture).
    pub fn request(&self, gesture: UserGesture) -> Result<ResetTicket, ResetError> {
        self.gesture_ok(&gesture)?;
        let e = self.stop.epoch();
        if !e.is_stopped() {
            return Err(ResetError::NotStopped);
        }
        Ok(ResetTicket {
            state: e.0,
            opened_at: gesture.at(),
            serial: gesture.serial(),
        })
    }

    /// Step 2: the user confirmed with a second, later gesture. Clears the
    /// stop only if nothing triggered it since step 1 (compare-and-swap on
    /// the epoch), so a reset can never swallow a newer trigger.
    pub fn confirm_by_user(
        &self,
        ticket: ResetTicket,
        gesture: UserGesture,
    ) -> Result<(), ResetError> {
        self.gesture_ok(&gesture)?;
        if ticket.state & 1 == 0 {
            return Err(ResetError::NotStopped);
        }
        if gesture.serial() <= ticket.serial || gesture.at() < ticket.opened_at + reset_min_delay()
        {
            return Err(ResetError::TooSoon);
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

/// The process-wide safety handles. Created once by [`SafetyRoot::install`];
/// hand each field to the one component that owns it.
#[derive(Debug)]
pub struct SafetyRoot {
    /// Clone to everything that may act or detect a stop.
    pub stop: EmergencyStop,
    /// Settings window only.
    pub reset: StopReset,
    /// The one gate of this process (HUD and auto loop share it).
    pub gate: Arc<Gate>,
    /// Observation pipeline only: advance once per new observation.
    pub state_clock: StateClock,
    /// Hotkey thread: heartbeat.
    pub hotkeys: HotkeyService,
    /// Low-level hook thread: turns hardware key events into gestures.
    pub gestures: GestureFilter,
    /// Settings: designate the test save slot.
    pub slot: SlotControl,
    /// Screen recognizer: which screen is in front.
    pub screen: ScreenReporter,
}

/// [`SafetyRoot::install`] was already called in this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlreadyInstalled;

static SAFETY_ROOT_INSTALLED: AtomicBool = AtomicBool::new(false);

impl SafetyRoot {
    /// Creates the stop, the gate and the capabilities, and installs the
    /// panic hook that latches the stop. A second call in the same process
    /// fails. The gate reads the live environment; the input backend of
    /// this build refuses every event.
    pub fn install(config: GateConfig) -> Result<SafetyRoot, AlreadyInstalled> {
        if SAFETY_ROOT_INSTALLED.swap(true, Ordering::SeqCst) {
            return Err(AlreadyInstalled);
        }
        let root = SafetyRoot::build(config, Arc::new(Env::live()), Arc::new(NoInput));
        install_panic_stop(&root.stop);
        Ok(root)
    }

    /// Like [`SafetyRoot::install`], with an input backend supplied by the
    /// caller (`dd-act`'s Win32 backend). Everything else is identical: the
    /// same gate, stop, preconditions and release logic stand between any
    /// action and the backend. A second call in the same process fails.
    pub fn install_with_backend(
        config: GateConfig,
        backend: Arc<dyn InputBackend>,
    ) -> Result<SafetyRoot, AlreadyInstalled> {
        if SAFETY_ROOT_INSTALLED.swap(true, Ordering::SeqCst) {
            return Err(AlreadyInstalled);
        }
        let root = SafetyRoot::build(config, Arc::new(Env::live()), Arc::new(External(backend)));
        install_panic_stop(&root.stop);
        Ok(root)
    }

    pub(crate) fn build(config: GateConfig, env: Arc<Env>, backend: Arc<dyn Backend>) -> Self {
        let stop = EmergencyStop::new_unwired();
        let shared = Arc::new(GestureShared::default());
        let clock = StateClock::new();
        let gate = Arc::new(Gate::new(
            stop.clone(),
            config,
            env.clone(),
            clock.watch(),
            backend,
        ));
        SafetyRoot {
            reset: StopReset {
                stop: stop.clone(),
                shared: shared.clone(),
            },
            gestures: GestureFilter::new(stop.clone(), shared, env.clone()),
            hotkeys: HotkeyService::new(env.clone()),
            slot: SlotControl::new(env.clone()),
            screen: ScreenReporter::new(env),
            gate,
            state_clock: clock,
            stop,
        }
    }
}

/// Chains a panic hook that triggers `stop` before running the previous
/// hook, so a panic on any thread halts automation. [`SafetyRoot::install`]
/// calls it. A later `std::panic::set_hook` elsewhere replaces it (std
/// cannot prevent that); the actuation drop guard latches the stop on a
/// panic of the acting thread independently of any hook.
fn install_panic_stop(stop: &EmergencyStop) {
    let stop = stop.clone();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        stop.trigger();
        prev(info);
    }));
}

#[cfg(test)]
pub(crate) fn install_panic_stop_for_test(stop: &EmergencyStop) {
    install_panic_stop(stop);
}
