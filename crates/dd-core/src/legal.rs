//! The mandatory legal-action filter (CLAUDE.md rule 2).

use crate::action::{Action, RankedAction};
use std::collections::HashSet;

/// Drop anything a Brain proposes that is not currently legal.
///
/// Applies to every Brain, including an optional LLM that may invent actions.
/// Every Brain output must pass through this before reaching an `Output`.
pub fn enforce_legal(ranked: Vec<RankedAction>, legal: &[Action]) -> Vec<RankedAction> {
    let legal_keys: HashSet<_> = legal.iter().map(Action::key).collect();
    ranked
        .into_iter()
        .filter(|r| legal_keys.contains(&r.action.key()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smite(target: i64) -> Action {
        Action::new("skill")
            .with("id", "smite")
            .with("target", target)
    }

    #[test]
    fn enforce_legal_drops_invented_actions() {
        let legal = vec![smite(1)];
        let ranked = vec![
            RankedAction::new(smite(1), 0.9),
            RankedAction::new(smite(4), 0.8),
        ];
        let out = enforce_legal(ranked, &legal);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].action.params["target"], 1.into());
    }

    #[test]
    fn enforce_legal_ignores_labels() {
        let mut labelled = smite(2);
        labelled.label = "advice.skill.smite".into();
        let out = enforce_legal(vec![RankedAction::new(labelled, 1.0)], &[smite(2)]);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn enforce_legal_keeps_order_and_handles_empty_legal_set() {
        let ranked = vec![
            RankedAction::new(smite(2), 0.1),
            RankedAction::new(smite(1), 0.9),
        ];
        let out = enforce_legal(ranked.clone(), &[smite(1), smite(2)]);
        assert_eq!(out, ranked);
        assert!(enforce_legal(ranked, &[]).is_empty());
    }
}
