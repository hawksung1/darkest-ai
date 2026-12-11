//! Which actions may run without a per-action confirmation (review M-4).
//! Kinds are typed ([`ActionKind`]) and matched only in their canonical
//! spelling; the auto side is fixed in code (combat skill/move/pass in
//! combat, `ActionKind::auto_eligible`), and settings can only move kinds
//! to the confirm side.
//!
//! ```compile_fail
//! // There is no way to make a kind auto-ok from outside the code.
//! let _ = dd_ui::control::KindPolicy::default().with_auto(dd_core::ActionKind::Retreat);
//! ```

use std::collections::BTreeSet;

use dd_core::{Action, ActionKind, Phase};

/// How an action is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindClass {
    /// Runs only after the user's confirm gesture, in every mode.
    AlwaysConfirm,
    /// May run in Auto without a per-action confirmation.
    AutoOk,
    /// Not a known kind in canonical spelling: denied.
    Unknown,
}

/// Settings: kinds that always need confirmation in addition to the floor.
/// The floor is everything that is not `auto_eligible` (every irreversible
/// kind of design.md 7 included); it cannot be shrunk.
#[derive(Debug, Clone, Default)]
pub struct KindPolicy {
    extra_confirm: BTreeSet<ActionKind>,
}

impl KindPolicy {
    /// Always confirm `kind` too (safe direction).
    pub fn with_confirm(mut self, kind: ActionKind) -> Self {
        self.extra_confirm.insert(kind);
        self
    }

    /// The class of `action` in `phase`.
    pub fn classify(&self, action: &Action, phase: Phase) -> KindClass {
        let Some(kind) = action.typed_kind() else {
            return KindClass::Unknown;
        };
        if kind.auto_eligible(phase)
            && !kind.is_irreversible()
            && !self.extra_confirm.contains(&kind)
        {
            KindClass::AutoOk
        } else {
            KindClass::AlwaysConfirm
        }
    }
}
