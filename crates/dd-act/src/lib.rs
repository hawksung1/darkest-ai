//! The Actuator of DD-Advisor: from one legalized action to gated mouse
//! clicks on the Darkest Dungeon window. Design and threat analysis:
//! `docs/design/dd-act.md`.
//!
//! ```text
//! enforce_legal_at -> LegalAction --build_plan--> ClickPlan (trusted kind->click map)
//!   -> gate.propose (ConfirmGate: confirm / single step / auto) -> Permit
//!   -> Actuator::perform: every check, one click --> dd_ui::control::actuate
//!   -> Execution::send (stop, generation, preconditions, release) -> InputBackend
//! ```
//!
//! What this crate adds on top of `dd_ui::control` (the gate, the stop, the
//! gestures, the test-slot guard, which already exist):
//! - [`target`]: the click-target inventory and the verified-registry
//!   lookup; every target of this crate's own table is unmeasured and
//!   refused until a measurement is recorded.
//! - [`geometry`]: layout space to physical screen pixels, measured sizes
//!   only.
//! - [`plan`]: the only mapping from an action to clicks.
//! - [`actuator`]: the checks before every click (STOP file, consent, spare
//!   slot, fresh observation, screen and sub-screen, foreground window of
//!   the bound game process, DPI, point ownership, badge shown with its
//!   number and dwell, user away, rate limit, one click in flight).
//! - `win` (Windows only): the Win32 mouse-injection backend and the window
//!   facts.
//!
//! Nothing here sends input unless a `dd-app` wiring installs the backend
//! with `SafetyRoot::install_with_backend`; no such wiring exists yet.

/// The click path is sealed: the executing method and the sink are crate
/// private, so a caller can only click through [`Actuator::perform`], which
/// needs a gate `Permit`.
///
/// ```compile_fail,E0624
/// fn bypass(a: &dd_act::Actuator, r: &dd_act::ClickRequest<'_>) {
///     let _ = a.execute(r, Some(1), &());
/// }
/// ```
///
/// ```compile_fail,E0432
/// use dd_act::Sink;
/// ```
pub mod actuator;
pub mod error;
pub mod geometry;
pub mod host;
pub mod limits;
pub mod plan;
#[cfg(test)]
mod plan_tier2_tests;
pub mod target;
#[cfg(any(windows, feature = "win32-typecheck"))]
pub mod win;

pub use actuator::{Actuator, ClickReport, ClickRequest, Config, Deps, PendingStep, Preview};
pub use error::Refusal;
pub use geometry::{ClientGeometry, ScreenRect, normalize_absolute};
pub use host::{
    BadgeProof, BadgeSource, HardPress, Host, NoConsent, NoMouseHook, NoPress, ScreenProbe,
    ScreenRead, StartConsent, StopFile, StopSignal, UserMouse, WindowFacts,
};
pub use plan::{ClickPlan, ClickStep, Lookups, PlanContext, SkillInfo, SkillSide, build_plan};
pub use target::{ClickTarget, Dd1Layout, Effect, Layout, Own, SubScreen, TargetId};
