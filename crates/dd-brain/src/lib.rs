//! Brains: rule Brain, model Brain (burn inference), optional LLM Brain.
//! Placeholder with one trivial rule Brain to exercise the pipeline.

use dd_core::{Action, Brain, Observation, RankedAction};

/// Ranks legal actions in the order given (first = best). Baseline only.
#[derive(Debug, Default)]
pub struct FirstLegalBrain;

impl Brain for FirstLegalBrain {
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
    use dd_core::{Phase, enforce_legal};

    #[test]
    fn output_passes_enforce_legal_unchanged() {
        let legal = vec![Action::new("skill").with("target", 1), Action::new("pass")];
        let obs = Observation::empty(Phase::Combat);
        let ranked = FirstLegalBrain.rank(&obs, &legal);
        assert_eq!(enforce_legal(ranked.clone(), &legal), ranked);
        assert!(ranked[0].score > ranked[1].score);
    }
}
