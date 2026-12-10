//! Reward hooks (design 7).

use crate::content::Content;
use crate::state::{BattleState, Outcome, SIDE, SLOTS, flag};

/// Computes the reward of a transition.
pub trait RewardFn: Sync {
    /// Reward for going from `prev` to `next`.
    fn reward(&self, c: &Content, prev: &BattleState, next: &BattleState) -> f32;
}

/// Terminal reward plus potential-based shaping
/// `gamma * phi(next) - phi(prev)` (keeps the optimal policy unchanged).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefaultReward {
    /// Reward for a victory.
    pub win: f32,
    /// Reward for a defeat.
    pub loss: f32,
    /// Reward for a retreat.
    pub retreat: f32,
    /// Discount used in the shaping term.
    pub gamma: f32,
    /// Weight of the party HP fraction.
    pub w_hp: f32,
    /// Weight of the enemy HP fraction (subtracted).
    pub w_enemy_hp: f32,
    /// Weight of mean stress / 200 (subtracted).
    pub w_stress: f32,
    /// Weight per hero at Death's Door (subtracted).
    pub w_deaths_door: f32,
}

impl Default for DefaultReward {
    fn default() -> Self {
        DefaultReward {
            win: 1.0,
            loss: -1.0,
            retreat: -0.5,
            gamma: 0.99,
            w_hp: 0.2,
            w_enemy_hp: 0.2,
            w_stress: 0.1,
            w_deaths_door: 0.05,
        }
    }
}

impl DefaultReward {
    /// The shaping potential of a state.
    pub fn potential(&self, s: &BattleState) -> f32 {
        let (mut hp, mut max, mut ehp, mut emax, mut stress, mut dd) =
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for slot in 0..SLOTS {
            let hero = slot < SIDE;
            if hero {
                // Dead heroes count with zero HP against their last max HP.
                max += f32::from(s.max_hp[slot]);
            }
            if !s.active(slot) {
                continue;
            }
            if hero {
                hp += f32::from(s.hp[slot]);
                stress += f32::from(s.stress[slot]) / 200.0;
                if s.has(slot, flag::DEATHS_DOOR) {
                    dd += 1.0;
                }
            } else {
                ehp += f32::from(s.hp[slot]);
                emax += f32::from(s.max_hp[slot]);
            }
        }
        let hp_frac = if max > 0.0 { hp / max } else { 0.0 };
        let e_frac = if emax > 0.0 { ehp / emax } else { 0.0 };
        self.w_hp * hp_frac
            - self.w_enemy_hp * e_frac
            - self.w_stress * stress / SIDE as f32
            - self.w_deaths_door * dd
    }
}

impl RewardFn for DefaultReward {
    fn reward(&self, _c: &Content, prev: &BattleState, next: &BattleState) -> f32 {
        let terminal = match next.outcome {
            Outcome::Victory => self.win,
            Outcome::Defeat => self.loss,
            Outcome::Retreat => self.retreat,
            Outcome::Ongoing | Outcome::Truncated => 0.0,
        };
        // On a true terminal state the next potential is defined as 0.
        let next_phi = match next.outcome {
            Outcome::Victory | Outcome::Defeat | Outcome::Retreat => 0.0,
            _ => self.potential(next),
        };
        terminal + self.gamma * next_phi - self.potential(prev)
    }
}
