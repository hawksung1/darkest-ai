//! Which actions may run without a per-action confirmation (review M-4).
//! Kinds are typed ([`ActionKind`]) and matched only in their canonical
//! spelling; the auto side is fixed in code and settings can only move
//! kinds to the confirm side, with one exception that is itself fixed in
//! code: the **opt-in reversible tier** (D-083). Tier 1 (always on): combat
//! skill/move/pass in combat, `ActionKind::auto_eligible`. Tier 2 (only when
//! the user turns the off-by-default setting on,
//! [`KindPolicy::with_reversible_auto`]): `Action::reversible_auto_eligible`
//! (dungeon walking that is not into the boss room, panel and building
//! switches, quest choice, party, trinket equip). Nothing that spends,
//! consumes, removes or commits is in either tier, and `camp` is not.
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
/// The floor is everything that is not in tier 1 (`auto_eligible`) or, when
/// the setting is on, tier 2 (every irreversible kind of design.md 7
/// included, `camp` too); it cannot be shrunk.
#[derive(Debug, Clone, Default)]
pub struct KindPolicy {
    extra_confirm: BTreeSet<ActionKind>,
    /// The user's setting for the opt-in reversible tier. Off by default.
    reversible_auto: bool,
}

impl KindPolicy {
    /// Turns the opt-in reversible tier on or off (D-083, off by default):
    /// the user's "auto-run reversible actions" setting. Only the fixed set
    /// of `Action::reversible_auto_eligible` can ever become auto-ok; no
    /// kind or parameter is chosen by the caller.
    pub fn with_reversible_auto(mut self, on: bool) -> Self {
        self.reversible_auto = on;
        self
    }

    /// Whether the opt-in reversible tier is on.
    pub fn reversible_auto(&self) -> bool {
        self.reversible_auto
    }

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
        let tier1 = kind.auto_eligible(phase);
        let tier2 = self.reversible_auto && action.reversible_auto_eligible(phase);
        if (tier1 || tier2) && !kind.is_irreversible() && !self.extra_confirm.contains(&kind) {
            KindClass::AutoOk
        } else {
            KindClass::AlwaysConfirm
        }
    }
}
