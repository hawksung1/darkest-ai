//! Assist modes, the ConfirmGate, permits, the emergency stop and the
//! hardware-gesture path (design.md 7, D-050, reviews 2026-12-10 M-7 and
//! 2026-12-11 B-1..B-6/M-1..M-7). **Interfaces and conservative defaults
//! only**: nothing here sends input. The only input backend in this build
//! refuses every event, and no Actuator exists (CLAUDE.md rule 6). An
//! independent opus/high re-review of this module together with the first
//! Actuator is required before any input automation.
//!
//! How the pieces fit:
//! - [`SafetyRoot::install`] runs once per process. It creates the one
//!   [`EmergencyStop`], the one [`Gate`] (there is no other way to build a
//!   gate), the [`StopReset`] capability (settings window), the
//!   [`GestureFilter`] (low-level hook thread), the [`HotkeyService`]
//!   (hotkey thread: heartbeat), the [`SlotControl`] (test-slot guard),
//!   the [`ScreenReporter`] (screen recognizer) and the observation
//!   pipeline's [`StateClock`](dd_core::StateClock). It also installs a
//!   panic hook that latches the stop.
//! - Preconditions are sealed: the gate checks the crate's own facts
//!   (stop chords registered and gesture hook installed by the Win32
//!   layer, a fresh heartbeat, this process not elevated, DD1's process in
//!   the foreground and not elevated, a test slot guard that has seen the
//!   game write only the designated slot, a fresh recognized screen of the
//!   action's phase). Foreground and elevation are read live from the OS
//!   at every check, never cached. Outside Windows none of these can hold,
//!   so the gate never opens.
//! - [`Gate::propose`] takes only a [`LegalAction`] (proof that
//!   `enforce_legal` ran for the current observation, CLAUDE.md rule 2)
//!   and returns `Allow(Permit)`, `NeedsConfirm(ConfirmRequest)` or
//!   `Deny`. Requests and permits are bound to the gate, the action, the
//!   state version, the stop epoch and the **mode generation** (bumped on
//!   every mode change, stop and [`Gate::invalidate_all`]). At most one
//!   permit is issued and at most one action executed per state version;
//!   versions come from the observation clock and cannot be forged or
//!   rewound. The gate reads its own monotonic clock; no method takes a
//!   caller-supplied time.
//! - A confirmation needs a [`UserGesture`]. Only the [`GestureFilter`]
//!   makes those, from key events that only the Win32 low-level hook can
//!   feed in, and it rejects injected events (`LLKHF_INJECTED`,
//!   `LLKHF_LOWER_IL_INJECTED`, our own `dwExtraInfo` tag) and gestures
//!   while DD1 is not in front. The request must have been shown
//!   ([`Gate::mark_shown`]) at least [`MIN_CONFIRM_DWELL`] before the
//!   press. Each gesture is consumed once.
//! - [`actuate`] redeems a permit and runs the [`Actuator`] with an
//!   [`Execution`]. [`Execution::send`] is the only path to an input
//!   backend: it re-checks stop, mode generation and preconditions before
//!   **every** event, refuses modifier, Windows and stop keys (so our own
//!   chords can never be produced), and records held keys/buttons in a
//!   gate-owned registry. A watchdog thread releases held input on a stop,
//!   a mode change, or a deadline ([`PERFORM_DEADLINE`]) even while
//!   `perform` hangs; the drop guard releases on return and on unwind and
//!   latches the stop on a panic. An actuator failure or panic latches the
//!   stop.

mod env;
mod exec;
mod gate;
mod gesture;
mod policy;
mod slot;
mod start_key;
mod stop;
#[cfg(test)]
mod test_lister;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tier2_tests;
mod user_mouse;

pub use dd_core::{LegalAction, StateVersion};
pub use env::{
    GAME_PROCESS_NAMES, HEARTBEAT_MAX_AGE, HotkeyService, SCREEN_MAX_AGE, ScreenReporter,
};
pub use exec::{
    ActuateError, Actuator, Execution, InputBackend, InputEvent, MouseButton, PERFORM_DEADLINE,
    SendToken, actuate,
};
pub use gate::{
    ConfirmRequest, DEFAULT_TTL, Gate, GateConfig, GateDecision, GateError, GateView,
    MIN_CONFIRM_DWELL, MIN_TTL, ModeChange, PERMIT_TTL_MAX, Permit,
};
pub use gesture::{GESTURE_MAX_AGE, GestureFilter, GestureKind, OUR_EXTRA_INFO_TAG, UserGesture};
pub use policy::{KindClass, KindPolicy};
pub use slot::{SlotControl, SlotError, SlotLister, SlotStamps};
pub use start_key::{START_PRESS_MAX_AGE, StartKeyEvent, StartPress};
pub use stop::{
    AlreadyInstalled, EmergencyStop, RESET_MIN_DELAY, ResetError, ResetTicket, SafetyRoot,
    StopEpoch, StopReset,
};
pub use user_mouse::{MOUSE_HOOK_BEAT_MAX, UserMouseWatch};

// Used by the Win32 hook and hotkey layer (and the unit tests).
#[cfg(any(windows, feature = "win32-typecheck"))]
pub(crate) use env::Env;
#[cfg(any(windows, feature = "win32-typecheck"))]
pub(crate) use gesture::{RawKeyEvent, is_relevant_vk};
#[cfg(any(windows, feature = "win32-typecheck"))]
pub(crate) use start_key::StartKeyFilter;
#[cfg(any(windows, feature = "win32-typecheck"))]
pub(crate) use user_mouse::RawMouseEvent;

// Held keys and buttons are released on unwind (drop guard), which a
// `panic = "abort"` build would silently remove (review B-6).
#[cfg(panic = "abort")]
compile_error!("dd-ui's safety layer needs panic = \"unwind\" to release held input on a panic");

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
    /// gesture to enter `Auto`.
    pub fn cycle(self) -> Self {
        match self {
            AssistMode::Advice => AssistMode::SingleStep,
            AssistMode::SingleStep => AssistMode::Auto,
            AssistMode::Auto => AssistMode::Advice,
            AssistMode::Stopped => AssistMode::Stopped,
        }
    }
}

/// Short durations used by the unit tests instead of the production
/// values, so the suite does not sleep for seconds. Production code always
/// uses the public constants.
pub(crate) fn scaled(
    production: std::time::Duration,
    test: std::time::Duration,
) -> std::time::Duration {
    if cfg!(test) { test } else { production }
}
