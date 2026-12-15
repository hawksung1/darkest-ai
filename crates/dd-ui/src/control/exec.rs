//! Executing one permitted action: the only path to an input backend, the
//! gate-owned held-input registry and the release watchdog (reviews B-3,
//! B-6, M-2, M-3).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dd_core::{Action, LegalAction};

use super::gate::{Gate, GateError, Permit};
use super::scaled;
use super::stop::StopEpoch;
use crate::hotkeys::{VK_BACK, VK_CANCEL, VK_F7, VK_F12, VK_PAUSE};
use crate::i18n::Message;

/// One `perform` may take at most this long. When it is exceeded the
/// watchdog releases every held key and button and latches the stop, even
/// if `perform` is blocked.
pub const PERFORM_DEADLINE: Duration = Duration::from_secs(2);

/// How often the watchdog looks at the stop, the mode and the deadline.
const WATCHDOG_POLL: Duration = Duration::from_millis(2);

fn perform_deadline() -> Duration {
    scaled(PERFORM_DEADLINE, Duration::from_millis(150))
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// One input event an Actuator asks for. The Actuator only describes
/// events; [`Execution::send`] decides whether they go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// Move the pointer to screen pixel `(x, y)`.
    MoveTo {
        x: i32,
        y: i32,
    },
    ButtonDown(MouseButton),
    ButtonUp(MouseButton),
    /// Win32 virtual-key code.
    KeyDown(u16),
    KeyUp(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    Key(u16),
    Button(MouseButton),
}

impl Held {
    fn release(self) -> InputEvent {
        match self {
            Held::Key(vk) => InputEvent::KeyUp(vk),
            Held::Button(b) => InputEvent::ButtonUp(b),
        }
    }
}

/// Keys an execution may never press: modifiers and Windows keys (so no
/// modifier chord of ours can be formed, e.g. the stop chords), the stop
/// keys themselves (review B-4), and our own function keys F7-F11 (D-058:
/// Confirm/single step is a bare F9, so an execution must never press it;
/// injected presses are also refused as gestures, this is the second
/// layer). F12 is Steam's and not ours to press either.
fn forbidden(ev: InputEvent) -> bool {
    match ev {
        InputEvent::KeyDown(vk) | InputEvent::KeyUp(vk) => {
            matches!(
                vk,
                0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C
            ) || (VK_F7..=VK_F12).contains(&vk)
                || vk == VK_PAUSE
                || vk == VK_CANCEL
                || vk == VK_BACK
        }
        _ => false,
    }
}

/// The input backend. Sealed (crate-private): the only implementation in
/// this build refuses every event. A real backend (the Win32 input-injection call, tagging
/// events with `OUR_EXTRA_INFO_TAG`) is Phase 3 work and needs the
/// independent re-review.
pub(crate) trait Backend: Send + Sync {
    fn send(&self, ev: InputEvent) -> Result<(), String>;
}

/// An externally supplied input backend (the `dd-act` crate's Win32
/// Win32 mouse-injection implementation). The trait is public only so that one other
/// crate can implement it; the gate keeps the only handle to the backend,
/// and the only call site is [`Execution::send`], which runs the stop,
/// mode-generation, precondition and forbidden-key checks first. There is
/// no way to call `send` on a backend from outside this module.
/// [`super::SafetyRoot::install_with_backend`] is the only place that
/// accepts one. CI limits implementations of this trait to `dd-ui` tests and `dd-act`.
pub trait InputBackend: Send + Sync {
    /// Performs one event (a click is `MoveTo`, `ButtonDown`, `ButtonUp`).
    /// Must refuse (return `Err`) anything it does not implement. The
    /// token proves the call comes from [`Execution::send`] or the release
    /// path of this module; nobody else can make one.
    fn send(&self, token: &SendToken, ev: InputEvent) -> Result<(), String>;
}

/// Proof that an event comes through the gate. Only this module makes one
/// (private field, private constructor), so no code outside `dd-ui` can
/// call [`InputBackend::send`], even if it obtains a backend value.
///
/// ```compile_fail,E0423
/// let _ = dd_ui::control::SendToken(());
/// ```
#[derive(Debug)]
pub struct SendToken(());

/// Adapter: the sealed internal trait over an external backend.
pub(crate) struct External(pub(crate) Arc<dyn InputBackend>);

impl std::fmt::Debug for External {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("External(..)")
    }
}

impl Backend for External {
    fn send(&self, ev: InputEvent) -> Result<(), String> {
        self.0.send(&SendToken(()), ev)
    }
}

/// This build's default backend: no input, ever.
#[derive(Debug)]
pub(crate) struct NoInput;

impl Backend for NoInput {
    fn send(&self, _ev: InputEvent) -> Result<(), String> {
        Err("no input backend in this build".into())
    }
}

/// Registry and flags of one running execution, shared with the watchdog.
#[derive(Debug, Default)]
pub(crate) struct RunState {
    held: Mutex<BTreeSet<Held>>,
    /// Set (under the `held` lock) when the execution is over or aborted:
    /// no further events.
    closed: AtomicBool,
    abort: Mutex<Option<GateError>>,
    sent: AtomicUsize,
    done: AtomicBool,
}

impl RunState {
    /// Closes the execution and sends a release for everything held. Safe
    /// to call more than once and from any thread.
    fn release_all(&self, backend: &dyn Backend, why: Option<GateError>) {
        let held = {
            let mut h = self.held.lock().unwrap_or_else(|p| p.into_inner());
            self.closed.store(true, Ordering::SeqCst);
            std::mem::take(&mut *h)
        };
        if let Some(why) = why {
            let mut a = self.abort.lock().unwrap_or_else(|p| p.into_inner());
            a.get_or_insert(why);
        }
        for h in held.into_iter().rev() {
            let _ = backend.send(h.release());
        }
    }

    fn abort_reason(&self) -> Option<GateError> {
        self.abort.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// One permitted action being executed.
#[derive(Debug)]
pub struct Execution<'g> {
    gate: &'g Gate,
    legal: LegalAction,
    epoch: StopEpoch,
    generation: u64,
    run: Arc<RunState>,
}

impl<'g> Execution<'g> {
    pub(crate) fn new(
        gate: &'g Gate,
        legal: LegalAction,
        epoch: StopEpoch,
        generation: u64,
        run: Arc<RunState>,
    ) -> Self {
        Execution {
            gate,
            legal,
            epoch,
            generation,
            run,
        }
    }

    /// The only action the Actuator may perform.
    pub fn action(&self) -> &Action {
        self.legal.action()
    }

    /// The checks [`Execution::send`] makes before every event (stop,
    /// mode generation, preconditions read now). For Actuators that want
    /// to check before expensive work; sending does it anyway.
    pub fn before_input(&self) -> Result<(), GateError> {
        if self.run.closed.load(Ordering::SeqCst) {
            return Err(self.run.abort_reason().unwrap_or(GateError::Aborted));
        }
        self.gate
            .check_event(self.epoch, self.generation, self.legal.phase())
    }

    /// Sends one event, the only way to reach the input backend. Refuses
    /// forbidden keys, re-checks everything before the event, and records
    /// held keys and buttons so the gate can release them on any exit.
    pub fn send(&self, ev: InputEvent) -> Result<(), ActuateError> {
        if forbidden(ev) {
            return Err(ActuateError::Gate(GateError::ForbiddenInput));
        }
        self.before_input().map_err(ActuateError::Gate)?;
        let pressed = match ev {
            InputEvent::KeyDown(vk) => Some(Held::Key(vk)),
            InputEvent::ButtonDown(b) => Some(Held::Button(b)),
            _ => None,
        };
        if let Some(h) = pressed {
            // Record before sending, so a concurrent release knows about it.
            let mut held = self.run.held.lock().unwrap_or_else(|p| p.into_inner());
            if self.run.closed.load(Ordering::SeqCst) {
                return Err(ActuateError::Gate(GateError::Aborted));
            }
            held.insert(h);
        }
        let backend = self.gate.backend.as_ref();
        let sent = backend.send(ev);
        if let Some(h) = pressed {
            // A release may have run while the down was in flight: then
            // the down could land after it, so release it again here.
            if self.run.closed.load(Ordering::SeqCst) {
                let _ = backend.send(h.release());
            }
        }
        match ev {
            InputEvent::KeyUp(vk) => {
                self.run
                    .held
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&Held::Key(vk));
            }
            InputEvent::ButtonUp(b) => {
                self.run
                    .held
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&Held::Button(b));
            }
            _ => {}
        }
        sent.map_err(ActuateError::Failed)?;
        self.run.sent.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Why an actuation ended without success.
#[derive(Debug, Clone, PartialEq)]
pub enum ActuateError {
    /// The permit was not redeemable, or a check before an input event
    /// failed.
    Gate(GateError),
    /// The Actuator or the backend failed (its description).
    Failed(String),
}

/// Something that turns one permitted action into input events, described
/// through [`Execution::send`]. Phase 3; nothing in this crate implements
/// it for real input. The gate, not the Actuator, releases held input.
pub trait Actuator {
    /// Performs `exec.action()` by calling `exec.send(..)?` per event and
    /// stopping at the first error.
    fn perform(&mut self, exec: &Execution<'_>) -> Result<(), ActuateError>;
}

/// Marks an execution as over when dropped (after its release).
struct InFlight<'a>(&'a Gate);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.execution_over();
    }
}

/// Releases on every exit of `perform` (return or unwind) and latches the
/// stop on a panic.
struct ExecGuard<'a> {
    gate: &'a Gate,
    run: &'a RunState,
}

impl Drop for ExecGuard<'_> {
    fn drop(&mut self) {
        self.run.done.store(true, Ordering::SeqCst);
        if std::thread::panicking() {
            self.gate
                .safety_stop(Message::new("safety-stop-actuator-panic"));
            self.run
                .release_all(self.gate.backend.as_ref(), Some(GateError::Stopped));
        } else {
            self.run.release_all(self.gate.backend.as_ref(), None);
        }
    }
}

fn watchdog(gate: &Gate, run: &RunState, epoch: StopEpoch, generation: u64, deadline: Instant) {
    loop {
        if run.done.load(Ordering::SeqCst) {
            return;
        }
        let why = if gate.stop.epoch() != epoch {
            Some(GateError::Stopped)
        } else if gate.current_generation() != generation {
            Some(GateError::ModeChanged)
        } else if Instant::now() >= deadline {
            gate.safety_stop(Message::new("safety-stop-deadline"));
            Some(GateError::Stopped)
        } else {
            None
        };
        if let Some(why) = why {
            run.release_all(gate.backend.as_ref(), Some(why));
            return;
        }
        std::thread::sleep(WATCHDOG_POLL);
    }
}

/// Redeems `permit` and runs it on `actuator`. `expected` is the action
/// the caller is about to run (the current advice, with its observation):
/// it must be exactly what was permitted. A watchdog thread releases held
/// input on a stop, a mode change or after [`PERFORM_DEADLINE`] even if
/// `perform` blocks; held input is also released when `perform` returns
/// or unwinds. An actuator failure, a precondition lost after the first
/// event, a forbidden event, a missed deadline or a panic latch the stop.
pub fn actuate<A: Actuator + ?Sized>(
    gate: &Gate,
    actuator: &mut A,
    permit: Permit,
    expected: &LegalAction,
) -> Result<(), ActuateError> {
    let exec = gate.begin(permit, expected).map_err(ActuateError::Gate)?;
    // Counted until the held input is released (the guard below releases it
    // first, this one is dropped last).
    gate.execution_started();
    let _in_flight = InFlight(gate);
    let run = exec.run.clone();
    let deadline = Instant::now() + perform_deadline();
    let (epoch, generation) = (exec.epoch, exec.generation);
    let result = std::thread::scope(|s| {
        s.spawn(|| watchdog(gate, &run, epoch, generation, deadline));
        let guard = ExecGuard { gate, run: &run };
        let r = actuator.perform(&exec);
        drop(guard);
        r
    });
    let aborted = run.abort_reason();
    match &result {
        Err(ActuateError::Failed(_)) => {
            gate.safety_stop(Message::new("safety-stop-actuator-failed"));
        }
        Err(ActuateError::Gate(GateError::ForbiddenInput)) => {
            gate.safety_stop(Message::new("safety-stop-forbidden-input"));
        }
        Err(ActuateError::Gate(GateError::Preconditions(m)))
            if run.sent.load(Ordering::SeqCst) > 0 =>
        {
            gate.safety_stop(m.clone());
        }
        _ => {}
    }
    match (result, aborted) {
        (Ok(()), Some(why)) => Err(ActuateError::Gate(why)),
        (r, _) => r,
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Records events instead of sending input; optionally blocks inside
    /// `send` to simulate a hung backend call.
    #[derive(Debug, Default)]
    pub(crate) struct Recording {
        pub(crate) events: Mutex<Vec<InputEvent>>,
        pub(crate) fail: AtomicBool,
    }

    impl Backend for Recording {
        fn send(&self, ev: InputEvent) -> Result<(), String> {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(ev);
            if self.fail.load(Ordering::SeqCst) {
                return Err("input backend refused the event".into());
            }
            Ok(())
        }
    }

    impl Recording {
        pub(crate) fn take(&self) -> Vec<InputEvent> {
            std::mem::take(&mut *self.events.lock().unwrap_or_else(|p| p.into_inner()))
        }

        /// Keys/buttons down at the end of the recorded stream.
        pub(crate) fn still_held(&self) -> Vec<InputEvent> {
            let mut held: Vec<InputEvent> = Vec::new();
            for ev in self.events.lock().unwrap_or_else(|p| p.into_inner()).iter() {
                match *ev {
                    InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) => held.push(*ev),
                    InputEvent::KeyUp(vk) => held.retain(|e| *e != InputEvent::KeyDown(vk)),
                    InputEvent::ButtonUp(b) => held.retain(|e| *e != InputEvent::ButtonDown(b)),
                    InputEvent::MoveTo { .. } => {}
                }
            }
            held
        }
    }
}
