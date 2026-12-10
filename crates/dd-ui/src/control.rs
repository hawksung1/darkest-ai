//! Interfaces for assist modes, the ConfirmGate and the emergency stop.
//! **Interfaces and conservative defaults only**: nothing here sends input
//! (no Actuator exists yet, CLAUDE.md rule 6). These pieces are
//! safety-critical and need an independent review before an Actuator uses
//! them (design 7, roadmap Phase 3).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dd_core::Action;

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

    /// The next mode for the "cycle assist mode" hotkey. Never leaves
    /// `Stopped` (only an explicit user reset of the emergency stop does) and
    /// never jumps to `Auto` without passing `SingleStep` (design 11.6).
    pub fn cycle(self) -> Self {
        match self {
            AssistMode::Advice => AssistMode::SingleStep,
            AssistMode::SingleStep => AssistMode::Auto,
            AssistMode::Auto => AssistMode::Advice,
            AssistMode::Stopped => AssistMode::Stopped,
        }
    }
}

/// The gate's verdict for one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// May run without asking.
    Allow,
    /// Runs only after the user confirms (shown as this message).
    NeedsConfirm(Message),
    /// Must not run; the message says why.
    Deny(Message),
}

/// Decides whether an action may be executed automatically.
pub trait ConfirmGate {
    fn check(&self, action: &Action, mode: AssistMode, stop: &EmergencyStop) -> GateDecision;
}

/// Default policy (design 7, roadmap Phase 3): emergency stop and
/// advice/stopped modes deny everything; unknown action kinds are denied;
/// kinds on the confirm list (irreversible ones) always need confirmation;
/// in single-step mode every action needs confirmation; only known,
/// reversible-enough combat kinds may run in auto mode.
#[derive(Debug, Clone)]
pub struct DefaultGate {
    /// Kinds that may run in auto mode without asking.
    pub auto_ok: Vec<String>,
    /// Kinds that always need confirmation (irreversible).
    pub confirm: Vec<String>,
}

impl Default for DefaultGate {
    fn default() -> Self {
        DefaultGate {
            auto_ok: ["skill", "move", "pass"].map(String::from).to_vec(),
            confirm: ["retreat", "dismiss_hero", "embark", "spend", "abandon"]
                .map(String::from)
                .to_vec(),
        }
    }
}

impl ConfirmGate for DefaultGate {
    fn check(&self, action: &Action, mode: AssistMode, stop: &EmergencyStop) -> GateDecision {
        if stop.is_stopped() {
            return GateDecision::Deny("gate-denied-stopped".into());
        }
        if matches!(mode, AssistMode::Advice | AssistMode::Stopped) {
            return GateDecision::Deny("gate-denied-mode".into());
        }
        let kind = action.kind.as_str();
        let known_confirm = self.confirm.iter().any(|k| k == kind);
        let known_auto = self.auto_ok.iter().any(|k| k == kind);
        if !known_confirm && !known_auto {
            return GateDecision::Deny(Message::new("gate-denied-unknown").arg("kind", kind));
        }
        if known_confirm || mode == AssistMode::SingleStep {
            return GateDecision::NeedsConfirm(
                Message::new("gate-needs-confirm").arg("action", kind),
            );
        }
        GateDecision::Allow
    }
}

/// A latched emergency stop shared between the hotkey/hook thread and
/// everything that might act. Once triggered it stays triggered until the
/// user resets it explicitly.
#[derive(Debug, Clone, Default)]
pub struct EmergencyStop(Arc<AtomicBool>);

impl EmergencyStop {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn trigger(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Only from an explicit user action (settings window), never automatic.
    pub fn reset_by_user(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_gate_is_conservative() {
        let g = DefaultGate::default();
        let stop = EmergencyStop::new();
        let skill = Action::new("skill").with("id", "smite");
        let retreat = Action::new("retreat");
        let weird = Action::new("teleport");
        assert!(matches!(
            g.check(&skill, AssistMode::Advice, &stop),
            GateDecision::Deny(_)
        ));
        assert!(matches!(
            g.check(&skill, AssistMode::SingleStep, &stop),
            GateDecision::NeedsConfirm(_)
        ));
        assert_eq!(
            g.check(&skill, AssistMode::Auto, &stop),
            GateDecision::Allow
        );
        assert!(matches!(
            g.check(&retreat, AssistMode::Auto, &stop),
            GateDecision::NeedsConfirm(_)
        ));
        assert!(matches!(
            g.check(&weird, AssistMode::Auto, &stop),
            GateDecision::Deny(_)
        ));
        stop.trigger();
        let other = stop.clone();
        assert!(other.is_stopped());
        assert!(matches!(
            g.check(&skill, AssistMode::Auto, &stop),
            GateDecision::Deny(_)
        ));
        other.reset_by_user();
        assert!(!stop.is_stopped());
    }

    #[test]
    fn mode_cycle_never_skips_single_step_or_leaves_stopped() {
        assert_eq!(AssistMode::Advice.cycle(), AssistMode::SingleStep);
        assert_eq!(AssistMode::SingleStep.cycle(), AssistMode::Auto);
        assert_eq!(AssistMode::Stopped.cycle(), AssistMode::Stopped);
    }
}
