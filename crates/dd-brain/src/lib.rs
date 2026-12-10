//! Brains: the combat [`Brain`] trait over simulator state, the heuristic
//! [`RuleBrain`] (teacher and no-ML fallback), the observation encoder
//! [`FeatureEncoder`], and (feature `model`) the burn policy network and
//! [`model::ModelBrain`]. Design: `docs/design/dd-brain.md`.
//!
//! Every Brain output reaches the outside only through [`decide`] (mask
//! enforced) or [`ranked_actions`] (`dd_core::enforce_legal`), CLAUDE.md rule 2.

pub mod brain;
pub mod features;
pub mod fused;
#[cfg(feature = "model")]
pub mod model;
pub mod rule;
#[cfg(test)]
pub(crate) mod testutil;

pub use brain::{Brain, Decision, decide, full_mask, ranked_actions};
pub use features::{ActionInfo, FeatureEncoder, OBS_DIM, action_info};
pub use rule::RuleBrain;

use dd_core::{Action, Observation, RankedAction};

/// Ranks legal `dd_core` actions in the order given (first = best). Baseline
/// for the `dd_core::Brain` pipeline, which has no simulator state yet.
#[derive(Debug, Default)]
pub struct FirstLegalBrain;

impl dd_core::Brain for FirstLegalBrain {
    fn rank(&mut self, _obs: &Observation, legal: &[Action]) -> Vec<RankedAction> {
        let n = legal.len().max(1) as f32;
        legal
            .iter()
            .enumerate()
            .map(|(i, a)| RankedAction::new(a.clone(), 1.0 - i as f32 / n))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_core::{Brain as _, Phase, enforce_legal};

    #[test]
    fn output_passes_enforce_legal_unchanged() {
        let legal = vec![Action::new("skill").with("target", 1), Action::new("pass")];
        let obs = Observation::empty(Phase::Combat);
        let ranked = FirstLegalBrain.rank(&obs, &legal);
        assert_eq!(enforce_legal(ranked.clone(), &legal), ranked);
        assert!(ranked[0].score > ranked[1].score);
    }
}
