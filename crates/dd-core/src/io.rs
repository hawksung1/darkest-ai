//! Boundaries to the outside world. Implementations come in later phases.

use crate::action::{Action, RankedAction};
use crate::state::Observation;

/// Reads the game. Must be read-only (CLAUDE.md rule 1).
pub trait StateSource {
    /// Current observation, or `None` when nothing could be read.
    fn read(&mut self) -> Option<Observation>;
    /// Actions that are legal in `obs`.
    fn legal_actions(&self, obs: &Observation) -> Vec<Action>;
}

/// Ranks legal actions. Its output must go through [`crate::enforce_legal`].
pub trait Brain {
    /// Ranks the supplied legal actions for the current observation.
    fn rank(&mut self, obs: &Observation, legal: &[Action]) -> Vec<RankedAction>;
}

/// Advice display or automatic input.
pub trait Output {
    /// Emits ranked advice or passes it to the configured input mechanism.
    fn emit(&mut self, ranked: &[RankedAction]);
}
