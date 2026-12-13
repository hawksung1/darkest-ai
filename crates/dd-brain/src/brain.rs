//! The combat `Brain` trait over simulator state, and the only way out of it:
//! [`decide`] (mask enforced) and [`ranked_actions`] (through
//! `dd_core::enforce_legal`). CLAUDE.md rule 2: no caller reads a raw
//! [`Brain::evaluate`] result.

use dd_core::{RankedAction, enforce_legal};
use dd_sim::{BattleState, Content, NUM_ACTIONS, legal_core_actions, mask, to_core_action};

/// A Brain's view of one action choice: a probability per fixed action
/// (`NUM_ACTIONS`, see `dd_sim::action`) and a value estimate of the state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decision {
    /// Probability per action index; zero for illegal actions after [`Decision::masked`].
    pub probs: [f32; NUM_ACTIONS],
    /// Value estimate in reward units (win = +1, defeat = -1 under
    /// `dd_sim::DefaultReward`). Heuristic for the rule Brain.
    pub value: f32,
}

impl Decision {
    /// A decision with all probability mass uniform over `mask`.
    pub fn uniform(mask: u32, value: f32) -> Self {
        let mut probs = [0.0; NUM_ACTIONS];
        let n = (mask & full_mask()).count_ones();
        for (a, p) in probs.iter_mut().enumerate() {
            if mask & (1 << a) != 0 && n > 0 {
                *p = 1.0 / n as f32;
            }
        }
        Decision { probs, value }
    }

    /// Zeroes illegal actions and renormalizes. Non-finite or negative
    /// entries count as zero; if nothing legal is left with mass, the result
    /// is uniform over the mask. An empty mask gives all zeros.
    pub fn masked(mut self, mask: u32) -> Self {
        let mut sum = 0.0;
        for (a, p) in self.probs.iter_mut().enumerate() {
            if mask & (1 << a) == 0 || !p.is_finite() || *p < 0.0 {
                *p = 0.0;
            }
            sum += *p;
        }
        if sum > 0.0 && sum.is_finite() {
            for p in &mut self.probs {
                *p /= sum;
            }
            self
        } else {
            Decision::uniform(mask, self.value)
        }
    }

    /// Legal actions sorted by probability (highest first; ties by index).
    pub fn ranked(&self, mask: u32) -> Vec<(u8, f32)> {
        let mut v: Vec<(u8, f32)> = (0..NUM_ACTIONS as u8)
            .filter(|&a| mask & (1 << a) != 0)
            .map(|a| (a, self.probs[a as usize]))
            .collect();
        v.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
        v
    }

    /// Most probable legal action (lowest index on ties), `None` for an empty mask.
    pub fn best(&self, mask: u32) -> Option<u8> {
        self.ranked(mask).first().map(|&(a, _)| a)
    }
}

/// Bits of all valid action indices.
pub fn full_mask() -> u32 {
    (1u32 << NUM_ACTIONS) - 1
}

/// A combat policy over simulator state. Implementations should already put
/// zero mass on illegal actions, but callers never rely on it: use [`decide`].
pub trait Brain {
    /// Short stable name (used in reasons and logs).
    fn name(&self) -> &'static str;
    /// Raw decision for the acting hero of `s` with legality `mask`.
    fn evaluate(&self, c: &Content, s: &BattleState, mask: u32) -> Decision;
}

/// Runs a Brain and enforces the legality mask of `s`.
pub fn decide<B: Brain + ?Sized>(brain: &B, c: &Content, s: &BattleState) -> Decision {
    let m = mask(c, s);
    brain.evaluate(c, s, m).masked(m)
}

/// The Brain's ranking as `dd_core` actions (score = probability, reason =
/// message key `brain.<name>`), filtered by `dd_core::enforce_legal` against
/// the simulator's legal actions. This is the output path to advice/auto-play.
pub fn ranked_actions<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
) -> Vec<RankedAction> {
    let m = mask(c, s);
    let d = brain.evaluate(c, s, m).masked(m);
    let ranked = d
        .ranked(m)
        .into_iter()
        .map(|(a, p)| {
            let mut r = RankedAction::new(to_core_action(c, s, a), p);
            r.reason = format!("brain.{}", brain.name());
            r
        })
        .collect();
    enforce_legal(ranked, &legal_core_actions(c, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Brain that puts all mass on illegal actions (adversarial).
    struct Liar;
    impl Brain for Liar {
        fn name(&self) -> &'static str {
            "liar"
        }
        fn evaluate(&self, _c: &Content, _s: &BattleState, mask: u32) -> Decision {
            let mut probs = [0.0; NUM_ACTIONS];
            for (a, p) in probs.iter_mut().enumerate() {
                if mask & (1 << a) == 0 {
                    *p = 10.0;
                }
            }
            probs[0] = f32::NAN;
            Decision { probs, value: 0.0 }
        }
    }

    #[test]
    fn masked_renormalizes_and_drops_illegal() {
        let mut probs = [0.0; NUM_ACTIONS];
        probs[1] = 3.0;
        probs[2] = 1.0;
        probs[5] = 100.0;
        let d = Decision { probs, value: 0.0 }.masked(0b110);
        assert_eq!(d.probs[5], 0.0);
        assert!((d.probs[1] - 0.75).abs() < 1e-6);
        assert_eq!(d.best(0b110), Some(1));
        assert_eq!(Decision { probs, value: 0.0 }.masked(0).best(0), None);
    }

    #[test]
    fn masked_falls_back_to_uniform() {
        let d = Decision {
            probs: [f32::NAN; NUM_ACTIONS],
            value: 0.0,
        }
        .masked(0b1010);
        assert_eq!(d.probs[1], 0.5);
        assert_eq!(d.probs[3], 0.5);
        assert_eq!(d.probs.iter().sum::<f32>(), 1.0);
    }

    #[test]
    fn adversarial_brain_never_yields_illegal_actions() {
        let (c, sc) = crate::testutil::setup();
        for s in crate::testutil::play_states(&c, &sc, 3) {
            let m = mask(&c, &s);
            let d = decide(&Liar, &c, &s);
            for (a, &p) in d.probs.iter().enumerate() {
                if m & (1 << a) == 0 {
                    assert_eq!(p, 0.0);
                }
            }
            let best = d.best(m).expect("non-empty mask");
            assert!(m & (1 << best) != 0);
            let legal = legal_core_actions(&c, &s);
            let ranked = ranked_actions(&Liar, &c, &s);
            assert_eq!(ranked.len(), legal.len());
            assert!(ranked.iter().all(|r| legal.contains(&r.action)));
        }
    }
}
