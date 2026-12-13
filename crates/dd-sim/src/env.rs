//! Single-env API and simple policies (design 9).

use crate::action::{self, ActionError, NUM_ACTIONS};
use crate::content::{Content, NONE16, Side};
use crate::obs::preview;
use crate::reward::RewardFn;
use crate::rng::{Pcg32, Seed};
use crate::scenario::CompiledScenario;
use crate::sim;
use crate::state::{BattleState, NO_SLOT, Outcome, SIDE};

/// Result of one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepResult {
    /// Reward of the transition.
    pub reward: f32,
    /// Episode over (terminal or truncated).
    pub done: bool,
    /// Ended by the round cap (bootstrap the value; not a true terminal).
    pub truncated: bool,
    /// Outcome after the step.
    pub outcome: Outcome,
}

/// Applies a hero action, runs monsters until the next hero decision, and
/// scores the transition. No allocation.
pub fn step<R: RewardFn + ?Sized>(
    c: &Content,
    s: &mut BattleState,
    a: u8,
    reward: &R,
) -> Result<StepResult, ActionError> {
    let prev = *s;
    action::apply(c, s, a)?;
    // A turn-keeping item use leaves the hero acting (`SimRules::
    // item_ends_turn` off): the next decision is the same hero's.
    if s.actor == crate::state::NO_SLOT {
        sim::advance(c, s);
    }
    Ok(StepResult {
        reward: reward.reward(c, &prev, s),
        done: s.outcome.is_over(),
        truncated: s.outcome == Outcome::Truncated,
        outcome: s.outcome,
    })
}

/// One battle bound to its content and scenario.
#[derive(Debug, Clone)]
pub struct Env<'a> {
    /// Content.
    pub content: &'a Content,
    /// Scenario.
    pub scenario: &'a CompiledScenario,
    /// Current state.
    pub state: BattleState,
}

impl<'a> Env<'a> {
    /// A new env, reset with `seed`.
    pub fn new(content: &'a Content, scenario: &'a CompiledScenario, seed: Seed) -> Self {
        Env {
            content,
            scenario,
            state: scenario.spawn(content, seed),
        }
    }

    /// Restarts the battle.
    pub fn reset(&mut self, seed: Seed) {
        self.state = self.scenario.spawn(self.content, seed);
    }

    /// Legal-action mask.
    pub fn mask(&self) -> u32 {
        action::mask(self.content, &self.state)
    }

    /// Takes one action.
    pub fn step<R: RewardFn + ?Sized>(
        &mut self,
        a: u8,
        reward: &R,
    ) -> Result<StepResult, ActionError> {
        step(self.content, &mut self.state, a, reward)
    }
}

/// Uniformly random legal action from a mask (`None` if the mask is empty).
pub fn random_legal(mask: u32, rng: &mut Pcg32) -> Option<u8> {
    let n = mask.count_ones();
    if n == 0 {
        return None;
    }
    let mut k = rng.below(n);
    for a in 0..NUM_ACTIONS as u8 {
        if mask & (1 << a) != 0 {
            if k == 0 {
                return Some(a);
            }
            k -= 1;
        }
    }
    None
}

/// Deterministic test policy: heal a hero below 40% HP if possible, else the
/// attack with the highest kill chance then expected damage, else the first
/// other skill, else pass.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptedPolicy;

impl ScriptedPolicy {
    /// Picks an action; `None` if no hero is acting.
    pub fn act(&self, c: &Content, s: &BattleState) -> Option<u8> {
        let m = action::mask(c, s);
        if m == 0 || s.actor == NO_SLOT {
            return None;
        }
        let actor = s.actor as usize;
        // Heal.
        let low = (0..SIDE)
            .filter(|&h| s.active(h) && f32::from(s.hp[h]) < 0.4 * f32::from(s.max_hp[h]))
            .min_by_key(|&h| s.hp[h]);
        if let Some(h) = low {
            let rank = s.rank_of(h);
            for entry in 0..4u8 {
                let idx = s.skills[actor][entry as usize];
                if idx == NONE16 {
                    continue;
                }
                let sk = &c.skills[idx as usize];
                if sk.heal.is_none() || sk.side != Side::Ally {
                    continue;
                }
                let t = if sk.area { 0 } else { rank - 1 };
                let a = entry * 4 + t;
                if m & (1 << a) != 0 {
                    return Some(a);
                }
            }
        }
        // Best attack.
        let mut best: Option<(u8, f32, f32)> = None;
        for a in 0..16u8 {
            if m & (1 << a) == 0 {
                continue;
            }
            if let Some(p) = preview(c, s, a) {
                let better = match best {
                    None => true,
                    Some((_, k, d)) => p.kill > k || (p.kill == k && p.expected_damage > d),
                };
                if better {
                    best = Some((a, p.kill, p.expected_damage));
                }
            }
        }
        if let Some((a, _, d)) = best
            && d > 0.0
        {
            return Some(a);
        }
        (0..16u8).find(|a| m & (1 << a) != 0).or(Some(action::PASS))
    }
}
