//! Combat advice -> [`HudModel`]: runs a Brain on a simulator state, takes
//! its ranking only through `dd_brain::ranked_actions` (which applies
//! `dd_core::enforce_legal`, CLAUDE.md rule 2), and fills the HUD rows,
//! highlights and the fight win probability (simulator rollouts, labeled as
//! such and uncalibrated).

use std::time::Instant;

use dd_brain::{Brain, decide, ranked_actions};
use dd_sim::action::SimAction;
use dd_sim::content::Side;
use dd_sim::rng::Streams;
use dd_sim::{BattleState, Content, DefaultReward, Outcome, Seed, mask, step, to_core_action};
use dd_ui::model::{EstimateSource, HudAction, HudModel, Scope, ScoreKind, WinEstimate};
use dd_ui::{AnchorId, Message};

/// Options for [`combat_model`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdviceOptions {
    /// Rows in the box (design 11.1 default 8).
    pub top_n: usize,
    /// Simulator rollouts for the fight win probability (0 = none, "n/a").
    pub rollouts: u32,
    /// Base seed of the rollouts.
    pub seed: u64,
}

impl Default for AdviceOptions {
    fn default() -> Self {
        AdviceOptions {
            top_n: 8,
            rollouts: 200,
            seed: 1,
        }
    }
}

fn skill_side(c: &Content, id: &str) -> Option<Side> {
    c.skills.iter().find(|k| k.id == id).map(|k| k.side)
}

/// Screen elements for simulator action `a` in state `s`.
fn anchors_for(c: &Content, s: &BattleState, a: u8) -> Vec<AnchorId> {
    match SimAction::decode(a) {
        Some(SimAction::Skill { entry, target }) => {
            let mut v = vec![AnchorId::SkillSlot(entry + 1)];
            let core = to_core_action(c, s, a);
            let id = match core.params.get("id") {
                Some(dd_core::ParamValue::Str(id)) => id.clone(),
                _ => String::new(),
            };
            let targeted =
                matches!(core.params.get("target"), Some(dd_core::ParamValue::Int(t)) if *t > 0);
            match skill_side(c, &id) {
                Some(Side::Enemy) if targeted => v.push(AnchorId::EnemyRank(target + 1)),
                Some(Side::Ally) if targeted => v.push(AnchorId::HeroRank(target + 1)),
                _ => {}
            }
            v
        }
        Some(SimAction::Move { rank }) => vec![AnchorId::MoveButton, AnchorId::HeroRank(rank)],
        Some(SimAction::Pass) => vec![AnchorId::PassButton],
        Some(SimAction::Retreat) | None => Vec::new(),
    }
}

/// Fraction of `n` rollouts from `s` (greedy `brain` for the heroes) that
/// end in victory. `None` for `n == 0`.
pub fn rollout_win_rate<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    n: u32,
    seed: u64,
) -> Option<f32> {
    if n == 0 {
        return None;
    }
    let reward = DefaultReward::default();
    let mut wins = 0u32;
    for k in 0..n {
        let mut st = *s;
        st.rng = Streams::from_seed(Seed {
            run: seed,
            env: k,
            episode: 1,
        });
        while !st.outcome.is_over() {
            let m = mask(c, &st);
            let Some(a) = decide(brain, c, &st).best(m) else {
                break;
            };
            if step(c, &mut st, a, &reward).is_err() {
                break;
            }
        }
        wins += u32::from(st.outcome == Outcome::Victory);
    }
    Some(wins as f32 / n as f32)
}

/// The HUD model for the acting hero of `s`.
pub fn combat_model<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    opts: AdviceOptions,
) -> HudModel {
    let t0 = Instant::now();
    let ranked = ranked_actions(brain, c, s);
    let latency_ms = t0.elapsed().as_secs_f32() * 1000.0;
    let d = decide(brain, c, s);
    let m = mask(c, s);

    let mut actions = HudAction::from_ranked(&ranked, ScoreKind::Probability, opts.top_n);
    for (row, r) in actions.iter_mut().zip(&ranked) {
        // The simulator index of this (legal) action, for its anchors and
        // the explicit target side in the label.
        if let Some(a) = (0..dd_sim::NUM_ACTIONS as u8)
            .filter(|a| m & (1 << a) != 0)
            .find(|&a| to_core_action(c, s, a) == r.action)
        {
            row.highlights = anchors_for(c, s, a);
            if r.action.kind == "skill" {
                let id = match r.action.params.get("id") {
                    Some(dd_core::ParamValue::Str(id)) => id.as_str(),
                    _ => "",
                };
                let side = match skill_side(c, id) {
                    Some(Side::Enemy) => Some("enemy"),
                    Some(Side::Ally) => Some("ally"),
                    _ => None,
                };
                if let Some(side) = side {
                    row.label = dd_ui::model::action_label(&r.action.clone().with("side", side));
                }
            }
        }
    }

    let fight = rollout_win_rate(brain, c, s, opts.rollouts, opts.seed);
    let mut model = HudModel::empty();
    model.win = vec![
        WinEstimate {
            scope: Scope::Fight,
            p: fight,
            calibrated: false,
            source: fight.map(|_| EstimateSource::SimRollout { n: opts.rollouts }),
        },
        WinEstimate {
            scope: Scope::Expedition,
            p: None,
            calibrated: false,
            source: None,
        },
        WinEstimate {
            scope: Scope::Campaign,
            p: None,
            calibrated: false,
            source: None,
        },
    ];
    model.actions = actions;
    model.value = Some(d.value);
    model.latency_ms = Some(latency_ms);
    model.notes = vec![Message::new("note-demo")];
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_brain::RuleBrain;
    use dd_sim::{compile, synthetic};

    fn state() -> (Content, BattleState) {
        let c = synthetic::content();
        let sc = compile(&c, &synthetic::scenarios()[0], true).expect("compiles");
        let s = sc.spawn(&c, Seed::single(1));
        (c, s)
    }

    #[test]
    fn model_rows_are_legal_ranked_and_labeled() {
        let (c, s) = state();
        let model = combat_model(
            &RuleBrain::default(),
            &c,
            &s,
            AdviceOptions {
                rollouts: 20,
                ..Default::default()
            },
        );
        assert!(!model.actions.is_empty());
        assert!(model.actions.len() <= 8);
        let probs: Vec<f32> = model
            .actions
            .iter()
            .map(|a| a.prob.expect("prob"))
            .collect();
        assert!(probs.windows(2).all(|w| w[0] >= w[1]));
        assert!(probs.iter().sum::<f32>() <= 1.0 + 1e-4);
        let cat = dd_ui::Catalog::english();
        for a in &model.actions {
            assert!(cat.has(&a.label.key));
        }
        let p = model.win[0].p.expect("rollouts");
        assert!((0.0..=1.0).contains(&p));
        assert!(!model.win[0].calibrated);
        assert_eq!(model.win[1].p, None);
    }

    #[test]
    fn rollouts_are_deterministic_and_zero_means_none() {
        let (c, s) = state();
        let b = RuleBrain::default();
        assert_eq!(
            rollout_win_rate(&b, &c, &s, 16, 7),
            rollout_win_rate(&b, &c, &s, 16, 7)
        );
        assert_eq!(rollout_win_rate(&b, &c, &s, 0, 7), None);
    }
}
