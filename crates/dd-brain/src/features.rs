//! Per-action consequence features and the observation encoder used by the
//! rule Brain, the model Brain and the trainer (design `docs/design/dd-brain.md`).
//!
//! Everything here is a closed-form reading of a `dd_sim::BattleState` (no
//! sampling, no allocation). [`action_info`] is shared by [`crate::RuleBrain`]
//! and [`FeatureEncoder`], so the teacher and the student see the same numbers.

use dd_sim::NUM_ACTIONS;
use dd_sim::action::{SimAction, mask};
use dd_sim::content::{Content, NONE16, Op, ResistKind, Side, StatKind};
use dd_sim::obs::{ObsEncoder, preview};
use dd_sim::sim::stat_mod;
use dd_sim::state::{BattleState, NO_SLOT, SIDE, SLOTS, TORCH_MAX, TORCH_UNKNOWN, flag};

/// Closed-form consequences of one action for the acting hero.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ActionInfo {
    /// The action is in the legality mask.
    pub legal: bool,
    /// Chance to hit the first target (1 for non-attacks).
    pub hit: f32,
    /// Chance to crit given a hit.
    pub crit: f32,
    /// Expected HP damage to the first target / its max HP.
    pub dmg_frac: f32,
    /// Chance the first target dies (or a hero enters/dies at Death's Door).
    pub kill: f32,
    /// Chance to stun the first target (hit x effect chance after resistance);
    /// zero if it is already stunned.
    pub stun: f32,
    /// Chance to mark an unmarked first target.
    pub mark: f32,
    /// Expected bleed+blight total damage applied / target max HP.
    pub dot_frac: f32,
    /// Expected HP healed on the first target / its max HP, capped by the
    /// missing HP.
    pub heal_frac: f32,
    /// Expected stress healed on the first target (points / 100), capped by
    /// its stress.
    pub stress_heal: f32,
    /// The skill guards its target.
    pub guard: bool,
    /// Bleed or blight removed (target has some).
    pub cure: bool,
    /// Number of targets (area skills hit several).
    pub targets: u8,
    /// First target slot, or `NO_SLOT`.
    pub target: u8,
    /// The skill is an area skill.
    pub area: bool,
    /// Skill on the enemy side (attack or debuff).
    pub offensive: bool,
    /// The action uses an item.
    pub item: bool,
    /// Items only: the worth of using the item now (`dd_sim::items::gain`:
    /// the light-band improvement of a torch, a share of the modelled
    /// benefit of a supply on its target hero).
    pub item_gain: f32,
}

/// Effective effect chance against a target (opponents roll resistance).
/// Uses the simulator's own `resist_of` (base + buffs/debuffs), so the
/// ranking and the rollouts agree (review 2026-12-12 m-5); a resistance at
/// or above the chance gives 0.
fn effect_chance(
    c: &Content,
    s: &BattleState,
    perf: usize,
    target: usize,
    chance: f32,
    k: ResistKind,
) -> f32 {
    let opponent = BattleState::side_of(perf) != BattleState::side_of(target);
    let resist = if opponent {
        dd_sim::sim::resist_of(c, s, target, k)
    } else {
        0.0
    };
    (chance - resist).clamp(0.0, 1.0)
}

fn dot_total(d: &[dd_sim::state::Dot]) -> i32 {
    d.iter()
        .filter(|x| x.rounds > 0)
        .map(|x| i32::from(x.amount) * i32::from(x.rounds))
        .sum()
}

/// Slots hit by skill `skill` of `perf` aimed at target index `target`
/// (mirrors the simulator's target rules, including guard redirects).
fn target_slots(
    c: &Content,
    s: &BattleState,
    perf: usize,
    skill: u16,
    target: u8,
) -> ([u8; SIDE], usize) {
    let sk = &c.skills[skill as usize];
    let mut out = [NO_SLOT; SIDE];
    let mut n = 0;
    let own = BattleState::side_of(perf);
    match sk.side {
        Side::SelfOnly => {
            out[0] = perf as u8;
            n = 1;
        }
        Side::Enemy | Side::Ally => {
            let side = if sk.side == Side::Enemy { 1 - own } else { own };
            if sk.area {
                for rank in 1..=4u8 {
                    if sk.target & (1 << (rank - 1)) == 0 {
                        continue;
                    }
                    let t = s.at_rank(side, rank);
                    if t != NO_SLOT && !out[..n].contains(&t) {
                        out[n] = t;
                        n += 1;
                    }
                }
            } else {
                let mut t = s.at_rank(side, target + 1);
                if t != NO_SLOT {
                    let g = s.guard_by[t as usize];
                    if sk.side == Side::Enemy
                        && !sk.ignore_guard
                        && g != NO_SLOT
                        && s.active(g as usize)
                    {
                        t = g;
                    }
                    out[0] = t;
                    n = 1;
                }
            }
        }
    }
    (out, n)
}

/// Consequences of action `a` for the current actor. Non-skill actions and
/// illegal actions get `legal` only (and default values otherwise).
pub fn action_info(c: &Content, s: &BattleState, a: u8) -> ActionInfo {
    let m = mask(c, s);
    let mut info = ActionInfo {
        legal: (a as usize) < NUM_ACTIONS && m & (1 << a) != 0,
        target: NO_SLOT,
        ..ActionInfo::default()
    };
    if !info.legal || s.actor == NO_SLOT {
        return info;
    }
    let actor = s.actor as usize;
    let (entry, target) = match SimAction::decode(a) {
        Some(SimAction::Skill { entry, target }) => (entry, target),
        Some(SimAction::UseItem { item }) => {
            info.item = true;
            info.hit = 1.0;
            info.item_gain = dd_sim::items::gain(c, s, item);
            return info;
        }
        _ => return info,
    };
    let skill = s.skills[actor][entry as usize];
    if skill == NONE16 {
        return info;
    }
    let sk = &c.skills[skill as usize];
    let (slots, n) = target_slots(c, s, actor, skill, target);
    info.area = sk.area;
    info.offensive = sk.side == Side::Enemy;
    info.targets = n as u8;
    info.hit = 1.0;
    if n == 0 {
        return info;
    }
    let t = slots[0] as usize;
    info.target = t as u8;
    let max_hp = f32::from(s.max_hp[t].max(1));
    if let Some(p) = preview(c, s, a) {
        info.hit = p.hit;
        info.crit = p.crit;
        info.dmg_frac = p.expected_damage / max_hp;
        info.kill = p.kill;
    }
    if let Some((lo, hi)) = sk.heal {
        let avg = (f32::from(lo) + f32::from(hi)) / 2.0;
        let missing = f32::from((s.max_hp[t] - s.hp[t]).max(0));
        info.heal_frac = avg.min(missing) / max_hp;
    }
    // Effects on the target (performer effects are self-buffs, ignored here).
    for &e in &sk.effects[..sk.n_effects as usize] {
        let ed = &c.effects[e as usize];
        if ed.on_performer {
            continue;
        }
        let land = if sk.attack {
            let on = if ed.on_hit { info.hit } else { 0.0 };
            let off = if ed.on_miss { 1.0 - info.hit } else { 0.0 };
            on + off
        } else {
            1.0
        };
        let p = land * effect_chance(c, s, actor, t, ed.chance, ed.resist);
        for op in &ed.ops[..ed.n_ops as usize] {
            match *op {
                Op::Stun if !s.has(t, flag::STUNNED) => info.stun = info.stun.max(p),
                Op::Mark { .. } if s.mark[t] == 0 => info.mark = info.mark.max(p),
                Op::Bleed { amount, rounds } | Op::Blight { amount, rounds } => {
                    info.dot_frac += p * f32::from(amount) * f32::from(rounds) / max_hp;
                }
                Op::Heal(h) => {
                    let missing = f32::from((s.max_hp[t] - s.hp[t]).max(0));
                    info.heal_frac += p * f32::from(h).min(missing) / max_hp;
                }
                Op::StressHeal(x) => {
                    info.stress_heal += p * f32::from(x).min(f32::from(s.stress[t])) / 100.0;
                }
                Op::Guard { .. } => info.guard = true,
                Op::Cure => {
                    info.cure = dot_total(&s.bleed[t]) + dot_total(&s.blight[t]) > 0;
                }
                _ => {}
            }
        }
    }
    info
}

/// Global features at the start of the vector.
pub const GLOBAL_FEATURES: usize = 10;
/// Features per unit slot.
pub const SLOT_FEATURES: usize = 24;
/// Features per action.
pub const ACTION_FEATURES: usize = 14;
/// Offset of the per-action block.
pub const ACTION_OFFSET: usize = GLOBAL_FEATURES + SLOTS * SLOT_FEATURES;
/// Total observation width of [`FeatureEncoder`].
pub const OBS_DIM: usize = ACTION_OFFSET + NUM_ACTIONS * ACTION_FEATURES;

/// True if `slot` still has a turn later in the current round.
pub fn acts_later(s: &BattleState, slot: usize) -> bool {
    let pos = s.queue_pos as usize;
    let len = (s.queue_len as usize).min(s.queue.len());
    pos < len && s.queue[pos..len].contains(&(slot as u8))
}

/// Observation encoder v1 (layout in `docs/design/dd-brain.md`): global
/// features, 8 unit slots, `NUM_ACTIONS` actions with [`action_info`] consequences.
/// Class identity is not encoded (no embedding yet).
#[derive(Debug, Clone, Copy, Default)]
pub struct FeatureEncoder;

impl ObsEncoder for FeatureEncoder {
    fn dim(&self) -> usize {
        OBS_DIM
    }

    fn encode(&self, c: &Content, s: &BattleState, out: &mut [f32]) {
        assert_eq!(out.len(), OBS_DIM, "observation slice width");
        out.fill(0.0);
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        // Global.
        out[0] = f32::from(s.round) / f32::from(s.max_rounds.max(1));
        if (s.actor as usize) < SIDE {
            out[1 + s.actor as usize] = 1.0;
        }
        out[5] = s.active_count(0) as f32 / SIDE as f32;
        out[6] = s.active_count(1) as f32 / SIDE as f32;
        let heroes = (0..SIDE).filter(|&h| s.active(h));
        let (n, stress) = heroes.fold((0.0f32, 0.0f32), |(n, st), h| {
            (n + 1.0, st + f32::from(s.stress[h]))
        });
        out[7] = if n > 0.0 { stress / n / 200.0 } else { 0.0 };
        // Torch level (0-1) and an "unknown" bit: the light bands change hit,
        // crit, damage and stress, so the policy sees the level (review m-E).
        if s.torch == TORCH_UNKNOWN {
            out[9] = 1.0;
        } else {
            out[8] = f32::from(s.torch.min(TORCH_MAX)) / f32::from(TORCH_MAX);
        }
        // Slots.
        for slot in 0..SLOTS {
            let o = GLOBAL_FEATURES + slot * SLOT_FEATURES;
            let o = &mut out[o..o + SLOT_FEATURES];
            if !s.occupied(slot) {
                continue;
            }
            o[0] = 1.0;
            o[1] = b(s.has(slot, flag::HERO));
            o[2] = b(s.has(slot, flag::CORPSE));
            let r = s.rank_of(slot);
            if (1..=4).contains(&r) {
                o[2 + r as usize] = 1.0;
            }
            o[7] = b(s.size[slot] == 2);
            o[8] = f32::from(s.hp[slot].max(0)) / f32::from(s.max_hp[slot].max(1));
            o[9] = f32::from(s.max_hp[slot]) / 100.0;
            o[10] = f32::from(s.stress[slot]) / 200.0;
            o[11] = b(s.has(slot, flag::DEATHS_DOOR));
            o[12] = b(s.has(slot, flag::STUNNED));
            o[13] = b(s.mark[slot] > 0);
            o[14] = b(s.guard_by[slot] != NO_SLOT);
            o[15] = b(s.riposte[slot] > 0);
            o[16] = dot_total(&s.bleed[slot]) as f32 / 20.0;
            o[17] = dot_total(&s.blight[slot]) as f32 / 20.0;
            o[18] = s.stats[slot].acc + stat_mod(c, s, slot, StatKind::Acc);
            o[19] = s.stats[slot].dodge + stat_mod(c, s, slot, StatKind::Dodge);
            o[20] = s.stats[slot].prot + stat_mod(c, s, slot, StatKind::Prot);
            o[21] = (f32::from(s.stats[slot].spd) + stat_mod(c, s, slot, StatKind::Spd)) / 10.0;
            o[22] = b(acts_later(s, slot));
            o[23] = b(s.has(slot, flag::AFFLICTED));
        }
        // Actions.
        for a in 0..NUM_ACTIONS {
            let o = ACTION_OFFSET + a * ACTION_FEATURES;
            let o = &mut out[o..o + ACTION_FEATURES];
            let i = action_info(c, s, a as u8);
            if !i.legal {
                continue;
            }
            o[0] = 1.0;
            o[1] = i.hit;
            o[2] = i.crit;
            o[3] = i.dmg_frac.min(2.0);
            o[4] = i.kill;
            o[5] = i.stun;
            o[6] = i.mark;
            o[7] = i.dot_frac.min(2.0);
            o[8] = i.heal_frac;
            o[9] = i.stress_heal;
            o[10] = if (i.target as usize) < SLOTS {
                let t = i.target as usize;
                f32::from(s.hp[t].max(0)) / f32::from(s.max_hp[t].max(1))
            } else {
                0.0
            };
            o[11] = f32::from(i.targets) / SIDE as f32;
            o[12] = b(i.item);
            o[13] = i.item_gain.clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{play_states, setup};

    #[test]
    fn dim_matches_layout() {
        assert_eq!(
            FeatureEncoder.dim(),
            GLOBAL_FEATURES + 8 * 24 + NUM_ACTIONS * ACTION_FEATURES
        );
    }

    #[test]
    fn legal_bits_match_mask_and_values_are_finite() {
        let (c, sc) = setup();
        let mut out = vec![0.0; OBS_DIM];
        for s in play_states(&c, &sc, 6) {
            FeatureEncoder.encode(&c, &s, &mut out);
            assert!(out.iter().all(|x| x.is_finite()));
            let m = mask(&c, &s);
            for a in 0..NUM_ACTIONS {
                let legal = out[ACTION_OFFSET + a * ACTION_FEATURES];
                assert_eq!(legal == 1.0, m & (1 << a) != 0, "action {a}");
            }
        }
    }

    #[test]
    fn the_torch_level_and_an_unknown_bit_are_in_the_global_block() {
        let (c, sc) = setup();
        let mut s = play_states(&c, &sc, 1)[0];
        let mut out = vec![0.0; OBS_DIM];
        s.torch = 25;
        FeatureEncoder.encode(&c, &s, &mut out);
        assert_eq!((out[8], out[9]), (0.25, 0.0));
        s.torch = TORCH_UNKNOWN;
        FeatureEncoder.encode(&c, &s, &mut out);
        assert_eq!((out[8], out[9]), (0.0, 1.0));
    }

    #[test]
    fn action_info_agrees_with_sim_preview() {
        let (c, sc) = setup();
        let mut checked = 0;
        for s in play_states(&c, &sc, 4) {
            for a in 0..16u8 {
                let i = action_info(&c, &s, a);
                if let (true, Some(p)) = (i.legal, preview(&c, &s, a)) {
                    assert_eq!(i.hit, p.hit);
                    assert_eq!(i.kill, p.kill);
                    assert_eq!(i.target, p.target);
                    assert!((0.0..=1.0).contains(&i.stun));
                    checked += 1;
                }
            }
        }
        assert!(checked > 10, "too few attack previews checked: {checked}");
    }

    #[test]
    fn illegal_actions_have_no_features() {
        let (c, sc) = setup();
        let s = play_states(&c, &sc, 1)[0];
        let m = mask(&c, &s);
        for a in 0..NUM_ACTIONS as u8 {
            if m & (1 << a) == 0 {
                let i = action_info(&c, &s, a);
                assert!(!i.legal);
                assert_eq!(i.dmg_frac, 0.0);
            }
        }
        assert!(!action_info(&c, &s, 200).legal);
    }
}
