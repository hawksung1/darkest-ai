//! Observation hooks and per-action consequence previews (design 7).

use crate::action::{NUM_ACTIONS, SimAction};
use crate::content::{Content, NONE16, Side, StatKind};
use crate::sim::{crit_chance, damage_range, final_damage, hit_chance, prot_factor, stat_mod};
use crate::state::{BattleState, NO_SLOT, SLOTS, flag};

/// Closed-form consequences of one action (no sampling).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Preview {
    /// Chance to hit the (first) target.
    pub hit: f32,
    /// Chance to crit given a hit.
    pub crit: f32,
    /// Expected HP damage to the (first) target.
    pub expected_damage: f32,
    /// Chance the target dies (monsters) or enters/dies at Death's Door
    /// (heroes) from this action's direct damage.
    pub kill: f32,
    /// Target slot, or `NO_SLOT`.
    pub target: u8,
}

/// Preview of action `a` for the current actor; `None` for non-attacks.
pub fn preview(c: &Content, s: &BattleState, a: u8) -> Option<Preview> {
    let actor = s.actor;
    if actor == NO_SLOT {
        return None;
    }
    let actor = actor as usize;
    let SimAction::Skill { entry, target } = SimAction::decode(a)? else {
        return None;
    };
    let skill = s.skills[actor][entry as usize];
    if skill == NONE16 {
        return None;
    }
    let sk = &c.skills[skill as usize];
    if !sk.attack || sk.side != Side::Enemy {
        return None;
    }
    let mut t = if sk.area {
        (1..=4u8)
            .filter(|r| sk.target & (1 << (r - 1)) != 0)
            .map(|r| s.at_rank(1, r))
            .find(|&x| x != NO_SLOT)?
    } else {
        s.at_rank(1, target + 1)
    } as usize;
    if t >= SLOTS || !s.occupied(t) {
        return None;
    }
    let g = s.guard_by[t];
    if !sk.area && !sk.ignore_guard && g != NO_SLOT && s.active(g as usize) {
        t = g as usize;
    }
    let hit = hit_chance(c, s, actor, skill, t);
    let crit = crit_chance(c, s, actor, skill);
    let mut p = Preview {
        hit,
        crit,
        target: t as u8,
        ..Preview::default()
    };
    let Some((lo, hi)) = damage_range(c, s, actor, skill) else {
        return Some(p);
    };
    let f = prot_factor(c, s, skill, t);
    let mult = if s.has(actor, flag::HERO) {
        c.rules.hero_crit_mult
    } else {
        c.rules.monster_crit_mult
    };
    let crit_dmg = final_damage(hi * mult, f);
    let hp = s.hp[t];
    let (lo_i, hi_i) = (lo.round() as i32, hi.round() as i32);
    let n = (hi_i - lo_i).max(0) + 1;
    let mut sum = 0.0;
    let mut lethal = 0;
    for v in lo_i..=lo_i + n - 1 {
        let d = final_damage(v as f32, f);
        sum += f32::from(d.min(hp.max(0)));
        if d >= hp {
            lethal += 1;
        }
    }
    let at_dd = s.has(t, flag::DEATHS_DOOR);
    let normal_kill = if at_dd { 1.0 } else { lethal as f32 / n as f32 };
    let crit_kill = if at_dd || crit_dmg >= hp { 1.0 } else { 0.0 };
    let dd_factor = if at_dd {
        1.0 - s.stats[t].deathblow.clamp(0.0, c.rules.deathblow_cap)
    } else {
        1.0
    };
    p.expected_damage =
        hit * (crit * f32::from(crit_dmg.min(hp.max(0))) + (1.0 - crit) * sum / n as f32);
    p.kill = hit * (crit * crit_kill + (1.0 - crit) * normal_kill) * dd_factor;
    Some(p)
}

/// Writes an observation of a battle into a caller-owned slice.
pub trait ObsEncoder: Sync {
    /// Length of the slice `encode` fills.
    fn dim(&self) -> usize;
    /// Encodes `s` into `out` (`out.len() == self.dim()`), no allocation.
    fn encode(&self, c: &Content, s: &BattleState, out: &mut [f32]);
}

/// Features per slot in [`BasicEncoder`].
pub const SLOT_FEATURES: usize = 25;
/// Features per action in [`BasicEncoder`].
pub const ACTION_FEATURES: usize = 3;

/// v0 encoder: per-slot numbers, round, actor one-hot, per-action previews.
/// Feature 24 of each slot is the class index, meant for an embedding lookup,
/// not as a magnitude.
#[derive(Debug, Clone, Copy, Default)]
pub struct BasicEncoder;

impl ObsEncoder for BasicEncoder {
    fn dim(&self) -> usize {
        SLOTS * SLOT_FEATURES + 1 + 4 + NUM_ACTIONS * ACTION_FEATURES
    }

    fn encode(&self, c: &Content, s: &BattleState, out: &mut [f32]) {
        debug_assert_eq!(out.len(), self.dim());
        out.fill(0.0);
        for slot in 0..SLOTS {
            let o = &mut out[slot * SLOT_FEATURES..(slot + 1) * SLOT_FEATURES];
            if !s.occupied(slot) {
                continue;
            }
            let b = |x: bool| if x { 1.0 } else { 0.0 };
            o[0] = 1.0;
            o[1] = b(s.has(slot, flag::HERO));
            o[2] = b(s.has(slot, flag::CORPSE));
            let r = s.rank_of(slot);
            if (1..=4).contains(&r) {
                o[2 + r as usize] = 1.0;
            }
            o[7] = b(s.size[slot] == 2);
            o[8] = f32::from(s.hp[slot]) / f32::from(s.max_hp[slot].max(1));
            o[9] = f32::from(s.max_hp[slot]) / 100.0;
            o[10] = f32::from(s.stress[slot]) / 200.0;
            o[11] = b(s.has(slot, flag::DEATHS_DOOR));
            o[12] = b(s.has(slot, flag::STUNNED));
            o[13] = b(s.mark[slot] > 0);
            o[14] = b(s.guard_by[slot] != NO_SLOT);
            o[15] = b(s.riposte[slot] > 0);
            let dot = |d: &[crate::state::Dot]| {
                d.iter()
                    .filter(|x| x.rounds > 0)
                    .map(|x| f32::from(x.amount))
                    .sum::<f32>()
                    / 10.0
            };
            o[16] = dot(&s.bleed[slot]);
            o[17] = dot(&s.blight[slot]);
            o[18] = s.stats[slot].acc + stat_mod(c, s, slot, StatKind::Acc);
            o[19] = s.stats[slot].dodge + stat_mod(c, s, slot, StatKind::Dodge);
            o[20] = s.stats[slot].prot + stat_mod(c, s, slot, StatKind::Prot);
            o[21] = (f32::from(s.stats[slot].spd) + stat_mod(c, s, slot, StatKind::Spd)) / 10.0;
            o[22] = b(s.has(slot, flag::AFFLICTED));
            o[23] = b(s.has(slot, flag::VIRTUOUS));
            o[24] = f32::from(s.class[slot]);
        }
        let mut i = SLOTS * SLOT_FEATURES;
        out[i] = f32::from(s.round) / f32::from(s.max_rounds.max(1));
        i += 1;
        if (s.actor as usize) < 4 {
            out[i + s.actor as usize] = 1.0;
        }
        i += 4;
        let m = crate::action::mask(c, s);
        for a in 0..NUM_ACTIONS as u8 {
            if m & (1 << a) != 0
                && let Some(p) = preview(c, s, a)
            {
                let hp = f32::from(s.hp[p.target as usize].max(1));
                out[i] = p.hit;
                out[i + 1] = p.expected_damage / hp;
                out[i + 2] = p.kill;
            }
            i += ACTION_FEATURES;
        }
    }
}
