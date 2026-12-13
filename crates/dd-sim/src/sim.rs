//! Turn loop and skill resolution (design doc sections 4-5).
//!
//! Everything here works on `&Content` and `&mut BattleState` with fixed-size
//! locals only: no heap allocation.

use crate::affliction;
use crate::content::{
    Cond, Content, MAX_MONSTER_SKILLS, MAX_SUMMON_TABLE, NONE16, Op, ResistKind, Side, StatKind,
};
use crate::rules::{DamageRounding, DurationTick, LightBand, SimRules};
use crate::state::{
    BattleState, BuffInst, Dot, MAX_BUFFS, MAX_DOTS, MAX_QUEUE, NO_SLOT, Outcome, PERMANENT, SIDE,
    SLOTS, TORCH_MAX, TORCH_UNKNOWN, flag,
};
use crate::surprise::Surprise;

// ---------------------------------------------------------------- stats ----

/// Stat change from Death's Door / recovery states of a hero.
fn status_delta(c: &Content, s: &BattleState, slot: usize, stat: StatKind) -> f32 {
    if !s.has(slot, flag::HERO) {
        return 0.0;
    }
    let h = &c.heroes[s.class[slot] as usize];
    let mut sum = 0.0;
    let add = |list: &[crate::content::BuffDelta], sum: &mut f32| {
        for d in list {
            if d.stat == stat && d.stress_above.is_none_or(|x| s.stress[slot] > x) {
                *sum += d.amount;
            }
        }
    };
    if s.has(slot, flag::DEATHS_DOOR) {
        match &h.dd_buffs {
            Some(list) => add(list, &mut sum),
            None => {
                let f = c.rules.dd_fallback;
                sum += match stat {
                    StatKind::Acc => f[0],
                    StatKind::DmgLow | StatKind::DmgHigh => f[1],
                    StatKind::Spd => f[2],
                    StatKind::StressMult => f[3],
                    _ => 0.0,
                };
            }
        }
    }
    if s.has(slot, flag::DD_RECOVERY) {
        add(&h.dd_recovery, &mut sum);
    }
    if s.has(slot, flag::HA_RECOVERY) {
        add(&h.ha_recovery, &mut sum);
    }
    sum
}

/// Stat change a monster gets from the auras of the other living monsters
/// of its side (`MonsterDef::aura`, [unverified reading]).
fn aura_delta(c: &Content, s: &BattleState, slot: usize, stat: StatKind) -> f32 {
    if !c.has_auras || s.has(slot, flag::HERO) || !s.active(slot) {
        return 0.0;
    }
    let mut sum = 0.0;
    for m in SIDE..SLOTS {
        if m == slot || !s.active(m) {
            continue;
        }
        for d in &c.monsters[s.class[m] as usize].aura {
            if d.stat == stat && d.stress_above.is_none() {
                sum += d.amount;
            }
        }
    }
    sum
}

/// Buff plus status change of a stat.
#[inline]
pub fn stat_mod(c: &Content, s: &BattleState, slot: usize, stat: StatKind) -> f32 {
    s.buff_sum(slot, stat) + status_delta(c, s, slot, stat) + aura_delta(c, s, slot, stat)
}

/// The light band of the current torch level (`None` if the torch is
/// unknown or the data has no band for it).
#[inline]
pub fn light<'a>(c: &'a Content, s: &BattleState) -> Option<&'a LightBand> {
    if s.torch == TORCH_UNKNOWN {
        None
    } else {
        c.rules.light_band(s.torch)
    }
}

/// True if attacks on `slot` never miss (`MonsterDef::never_missed`).
#[inline]
fn never_missed(c: &Content, s: &BattleState, slot: usize) -> bool {
    !s.has(slot, flag::HERO) && s.occupied(slot) && c.monsters[s.class[slot] as usize].never_missed
}

/// Effective speed.
pub fn speed(c: &Content, s: &BattleState, slot: usize) -> i32 {
    i32::from(s.stats[slot].spd) + stat_mod(c, s, slot, StatKind::Spd).round() as i32
}

/// True if `target` meets a conditional-bonus condition.
pub fn cond_met(c: &Content, s: &BattleState, cond: Cond, target: usize) -> bool {
    if !s.occupied(target) {
        return false;
    }
    let dot = |d: &[Dot; MAX_DOTS]| d.iter().any(|x| x.rounds > 0 && x.amount > 0);
    match cond {
        Cond::Marked => s.mark[target] > 0,
        Cond::Blighted => dot(&s.blight[target]),
        Cond::Bleeding => dot(&s.bleed[target]),
        Cond::Stunned => s.has(target, flag::STUNNED),
        // Heroes have no enemy type [unverified].
        Cond::MonsterType(i) => {
            !s.has(target, flag::HERO)
                && c.monsters[s.class[target] as usize].types & (1u32 << i) != 0
        }
    }
}

/// Sum of the conditional attack bonuses (`EffectDef::bonus`) of `skill`
/// for a stat when it attacks `target` (design 5): they change only this
/// attack and draw no random numbers.
pub fn attack_bonus(
    c: &Content,
    s: &BattleState,
    skill: u16,
    target: usize,
    stat: StatKind,
) -> f32 {
    let sk = &c.skills[skill as usize];
    let mut sum = 0.0;
    for &e in &sk.effects[..sk.n_effects as usize] {
        let ed = &c.effects[e as usize];
        let Some(cond) = ed.bonus else { continue };
        if !cond_met(c, s, cond, target) {
            continue;
        }
        for op in &ed.ops[..ed.n_ops as usize] {
            if let Op::Buff { delta, .. } = *op
                && delta.stat == stat
            {
                sum += delta.amount;
            }
        }
    }
    sum
}

/// Hit chance of `skill` from `perf` against `target` (design 5).
pub fn hit_chance(c: &Content, s: &BattleState, perf: usize, skill: u16, target: usize) -> f32 {
    let sk = &c.skills[skill as usize];
    if !sk.attack {
        return 1.0;
    }
    if never_missed(c, s, target) {
        return 1.0;
    }
    let r = &c.rules;
    let lb = light(c, s);
    let light_acc = match lb {
        Some(b) if !s.has(perf, flag::HERO) => b.monster_acc,
        _ => 0.0,
    };
    let light_dodge = match lb {
        Some(b) if s.has(target, flag::HERO) => b.hero_dodge,
        _ => 0.0,
    };
    let acc = sk.atk
        + s.stats[perf].acc
        + stat_mod(c, s, perf, StatKind::Acc)
        + attack_bonus(c, s, skill, target, StatKind::Acc)
        + light_acc;
    let dodge = s.stats[target].dodge + stat_mod(c, s, target, StatKind::Dodge) + light_dodge;
    let streak = f32::from(s.miss_streak[perf].saturating_sub(1)) * r.miss_streak_bonus;
    (acc - dodge + r.hidden_acc_bonus + streak).clamp(r.hit_floor, r.hit_ceiling)
}

/// Crit chance of `skill` from `perf` against `target` (conditional bonuses
/// and the target's crit-received modifier included).
pub fn crit_chance(c: &Content, s: &BattleState, perf: usize, skill: u16, target: usize) -> f32 {
    let sk = &c.skills[skill as usize];
    if !sk.crit_valid {
        return 0.0;
    }
    let recv = if target < SLOTS {
        stat_mod(c, s, target, StatKind::CritReceived)
            + attack_bonus(c, s, skill, target, StatKind::Crit)
    } else {
        0.0
    };
    let light_crit = match light(c, s) {
        Some(b) if s.has(perf, flag::HERO) => b.hero_crit,
        Some(b) => b.monster_crit,
        None => 0.0,
    };
    (sk.crit + s.stats[perf].crit + stat_mod(c, s, perf, StatKind::Crit) + recv + light_crit)
        .clamp(0.0, 1.0)
}

/// Pre-protection damage range of `skill` from `perf` against `target`
/// (`NO_SLOT` as usize: no conditional bonus), or `None` if it deals no
/// damage. Conditional bonuses add to the buff multipliers.
pub fn damage_range(
    c: &Content,
    s: &BattleState,
    perf: usize,
    skill: u16,
    target: usize,
) -> Option<(f32, f32)> {
    let sk = &c.skills[skill as usize];
    if !sk.attack {
        return None;
    }
    let (b_lo, b_hi) = if target < SLOTS {
        (
            attack_bonus(c, s, skill, target, StatKind::DmgLow),
            attack_bonus(c, s, skill, target, StatKind::DmgHigh),
        )
    } else {
        (0.0, 0.0)
    };
    let lo_m = 1.0 + stat_mod(c, s, perf, StatKind::DmgLow) + b_lo;
    let hi_m = 1.0 + stat_mod(c, s, perf, StatKind::DmgHigh) + b_hi;
    let (lo, hi, m) = if s.has(perf, flag::HERO) {
        let (lo, hi) = s.stats[perf].dmg;
        (f32::from(lo), f32::from(hi), 1.0 + sk.dmg_mod)
    } else {
        let (lo, hi) = sk.dmg?;
        let light_dmg = light(c, s).map_or(0.0, |b| b.monster_dmg);
        (f32::from(lo), f32::from(hi), 1.0 + light_dmg)
    };
    if hi <= 0.0 {
        return None;
    }
    Some(((lo * m * lo_m).max(0.0), (hi * m * hi_m).max(0.0)))
}

/// Protection multiplier of a target against a skill.
pub fn prot_factor(c: &Content, s: &BattleState, skill: u16, target: usize) -> f32 {
    if c.skills[skill as usize].ignore_prot {
        return 1.0;
    }
    let p = s.stats[target].prot + stat_mod(c, s, target, StatKind::Prot);
    1.0 - p.clamp(0.0, c.rules.prot_cap)
}

/// Final integer damage from a pre-protection amount: rounding and minimum
/// from [`SimRules::damage_rounding`] / [`SimRules::min_damage`] (both
/// [unverified] switches).
#[inline]
pub fn final_damage(r: &SimRules, raw: f32, factor: f32) -> i16 {
    if raw <= 0.0 {
        return 0;
    }
    let x = raw * factor;
    let v = match r.damage_rounding {
        DamageRounding::Nearest => x.round(),
        // The epsilon keeps f32 noise (7.9999995 for 8) from losing a point.
        DamageRounding::Floor => (x + 1e-4).floor(),
    };
    (v as i16).max(r.min_damage)
}

fn crit_mult(c: &Content, s: &BattleState, perf: usize) -> f32 {
    if s.has(perf, flag::HERO) {
        c.rules.hero_crit_mult
    } else {
        c.rules.monster_crit_mult
    }
}

// --------------------------------------------------------- targets/mask ----

/// Valid target choices of a skill for `perf`, as a 4-bit mask over target
/// indices (bit r-1 = rank r; area and self skills use bit 0 only). Zero if
/// the skill cannot be used now.
pub fn skill_target_mask(c: &Content, s: &BattleState, perf: usize, entry: usize) -> u8 {
    let skill = s.skills[perf][entry];
    if skill == NONE16 {
        return 0;
    }
    let sk = &c.skills[skill as usize];
    if s.rank_mask_of(perf) & sk.launch == 0 {
        return 0;
    }
    if sk.per_battle_limit > 0 && s.uses[perf][entry] >= sk.per_battle_limit {
        return 0;
    }
    if s.ready_round[perf][entry] > s.round {
        return 0;
    }
    let own = BattleState::side_of(perf);
    match sk.side {
        Side::SelfOnly => 1,
        Side::Enemy | Side::Ally => {
            let side = if sk.side == Side::Enemy { 1 - own } else { own };
            let mut m = sk.target & s.occupied_ranks(side);
            if sk.side == Side::Ally {
                m &= friendly_ranks(c, s, side);
            }
            if sk.side == Side::Ally && !sk.area && !sk.self_target_valid {
                m &= !s.rank_mask_of(perf);
            }
            if sk.area { u8::from(m != 0) } else { m }
        }
    }
}

/// True if ally skills of its own side may target `slot`
/// (`MonsterDef::friendly_target`; heroes always).
#[inline]
pub fn friendly_ok(c: &Content, s: &BattleState, slot: usize) -> bool {
    s.has(slot, flag::HERO) || c.monsters[s.class[slot] as usize].friendly_target
}

/// Ranks of `side` held by units ally skills may target.
fn friendly_ranks(c: &Content, s: &BattleState, side: usize) -> u8 {
    let mut m = 0u8;
    for rank in 1..=4u8 {
        let t = s.at_rank(side, rank);
        if t != NO_SLOT && friendly_ok(c, s, t as usize) {
            m |= 1 << (rank - 1);
        }
    }
    m
}

/// Move targets (rank bit mask) for a hero, from its class move skill.
pub fn move_mask(c: &Content, s: &BattleState, slot: usize) -> u8 {
    let Some((back, fwd)) = c.heroes[s.class[slot] as usize].move_range else {
        return 0;
    };
    let r = s.rank_of(slot);
    let used = s.ranks_used(BattleState::side_of(slot));
    let mut m = 0u8;
    for t in 1..=used {
        let ok = (t > r && t - r <= back) || (t < r && r - t <= fwd);
        if ok {
            m |= 1 << (t - 1);
        }
    }
    m
}

// ------------------------------------------------------------ lineups ----

/// Moves a unit `delta` lineup steps (positive = back), clamped.
pub fn shift(s: &mut BattleState, slot: usize, delta: i32) {
    let side = BattleState::side_of(slot);
    let Some(mut pos) = s.line_pos(slot) else {
        return;
    };
    let len = s.line_len[side] as usize;
    let mut left = delta;
    while left > 0 && pos + 1 < len {
        s.line[side].swap(pos, pos + 1);
        pos += 1;
        left -= 1;
    }
    while left < 0 && pos > 0 {
        s.line[side].swap(pos, pos - 1);
        pos -= 1;
        left += 1;
    }
}

fn remove_from_line(s: &mut BattleState, slot: usize) {
    let side = BattleState::side_of(slot);
    if let Some(pos) = s.line_pos(slot) {
        let len = s.line_len[side] as usize;
        for i in pos..len - 1 {
            s.line[side][i] = s.line[side][i + 1];
        }
        s.line[side][len - 1] = NO_SLOT;
        s.line_len[side] -= 1;
    }
}

fn clear_status(s: &mut BattleState, slot: usize) {
    s.mark[slot] = 0;
    s.guard_by[slot] = NO_SLOT;
    s.guard_rounds[slot] = 0;
    s.riposte[slot] = 0;
    s.miss_streak[slot] = 0;
    s.bleed[slot] = [Dot::default(); MAX_DOTS];
    s.blight[slot] = [Dot::default(); MAX_DOTS];
    s.horror[slot] = [Dot::default(); MAX_DOTS];
    s.buffs[slot] = [None; MAX_BUFFS];
    s.life_rounds[slot] = 0;
    s.diseases[slot] = 0;
    clear_guarding(s, slot);
}

/// Ends every guard `slot` gives.
fn clear_guarding(s: &mut BattleState, slot: usize) {
    for g in 0..SLOTS {
        if s.guard_by[g] as usize == slot {
            s.guard_by[g] = NO_SLOT;
            s.guard_rounds[g] = 0;
        }
    }
}

/// Ends the guard `slot` receives.
fn clear_guarded(s: &mut BattleState, slot: usize) {
    s.guard_by[slot] = NO_SLOT;
    s.guard_rounds[slot] = 0;
}

/// Puts monster `m` into a free monster slot at the back; false if no room.
pub fn spawn_monster(c: &Content, s: &mut BattleState, m: u16) -> bool {
    let def = &c.monsters[m as usize];
    let Some(hp) = def.hp else { return false };
    if s.ranks_used(1) + def.size > 4 {
        return false;
    }
    let Some(slot) = (SIDE..SLOTS).find(|&x| !s.occupied(x)) else {
        return false;
    };
    init_monster(c, s, slot, m, hp);
    s.flags[slot] |= flag::SPAWNED;
    let len = s.line_len[1] as usize;
    s.line[1][len] = slot as u8;
    s.line_len[1] += 1;
    true
}

/// Fills a monster slot (not the lineup).
pub fn init_monster(c: &Content, s: &mut BattleState, slot: usize, m: u16, hp: i16) {
    let def = &c.monsters[m as usize];
    s.class[slot] = m;
    s.hp[slot] = hp;
    s.max_hp[slot] = hp;
    s.stress[slot] = 0;
    s.flags[slot] = flag::OCCUPIED;
    s.size[slot] = def.size;
    s.stats[slot] = crate::state::Stats {
        acc: 0.0,
        crit: 0.0,
        dodge: def.dodge,
        prot: def.prot,
        spd: def.spd,
        dmg: (0, 0),
        resist: def.resist,
        deathblow: 0.0,
    };
    s.skills[slot] = [NONE16; 8];
    s.skills[slot][..MAX_MONSTER_SKILLS].copy_from_slice(&def.skills);
    s.uses[slot] = [0; 8];
    s.ready_round[slot] = [0; 8];
    clear_status(s, slot);
    s.life_rounds[slot] = def.life_rounds;
}

// ------------------------------------------------------------- stress ----

/// Adds stress to a hero (negative = relief), with thresholds.
pub fn add_stress(c: &Content, s: &mut BattleState, slot: usize, amount: i16) {
    if amount == 0 || !s.has(slot, flag::HERO) || !s.occupied(slot) {
        return;
    }
    let r = &c.rules;
    let amount = if amount > 0 {
        let light_stress = light(c, s).map_or(0.0, |b| b.hero_stress);
        let m = 1.0 + stat_mod(c, s, slot, StatKind::StressMult) + light_stress;
        (f32::from(amount) * m.max(0.0)).round() as i16
    } else {
        amount
    };
    let before = s.stress[slot];
    let after = (before.saturating_add(amount)).clamp(0, r.max_stress);
    s.stress[slot] = after;
    if before < r.resolve_threshold
        && after >= r.resolve_threshold
        && !s.has(slot, flag::AFFLICTED | flag::VIRTUOUS)
    {
        let (lo, hi) = r.virtue_chance_range;
        let virtue = (r.virtue_chance + stat_mod(c, s, slot, StatKind::VirtueChance)).clamp(lo, hi);
        if s.rng.combat.chance(virtue) {
            s.flags[slot] |= flag::VIRTUOUS;
            s.stress[slot] = r.virtue_stress.min(after);
            // The rest of the party gets a small stress heal [wiki].
            if r.virtue_party_relief > 0 {
                for h in 0..SIDE {
                    if h != slot && s.occupied(h) {
                        add_stress(c, s, h, -r.virtue_party_relief);
                    }
                }
            }
        } else {
            s.flags[slot] |= flag::AFFLICTED;
        }
    }
    if s.stress[slot] >= r.max_stress {
        // A virtuous hero has no heart attack: the virtue breaks and stress
        // drops [wiki].
        if s.has(slot, flag::VIRTUOUS) {
            s.flags[slot] &= !flag::VIRTUOUS;
            s.stress[slot] = r.virtue_break_stress;
            return;
        }
        s.stress[slot] = r.heart_attack_stress;
        s.flags[slot] |= flag::HA_RECOVERY;
        if s.has(slot, flag::DEATHS_DOOR) {
            kill_hero(c, s, slot);
        } else {
            s.hp[slot] = 0;
            enter_deaths_door(c, s, slot);
        }
    }
}

fn stress_others(c: &Content, s: &mut BattleState, except: usize, ca: crate::rules::ChanceAmount) {
    if ca.amount == 0 {
        return;
    }
    for h in 0..SIDE {
        if h != except && s.occupied(h) && s.rng.combat.chance(ca.chance) {
            add_stress(c, s, h, ca.amount);
        }
    }
}

// ------------------------------------------------------- damage/death ----

fn enter_deaths_door(c: &Content, s: &mut BattleState, slot: usize) {
    s.flags[slot] |= flag::DEATHS_DOOR;
    let r = c.rules;
    if r.dd_self_stress.amount != 0 && s.rng.combat.chance(r.dd_self_stress.chance) {
        add_stress(c, s, slot, r.dd_self_stress.amount);
    }
    stress_others(c, s, slot, r.dd_companion_stress);
}

fn kill_hero(c: &Content, s: &mut BattleState, slot: usize) {
    if !s.occupied(slot) {
        return;
    }
    remove_from_line(s, slot);
    clear_status(s, slot);
    s.flags[slot] = 0;
    s.hp[slot] = 0;
    stress_others(c, s, slot, c.rules.death_party_stress);
}

/// Removes a monster slot outright (no corpse, no stress).
fn remove_monster(s: &mut BattleState, slot: usize) {
    remove_from_line(s, slot);
    clear_status(s, slot);
    s.flags[slot] = 0;
    s.hp[slot] = 0;
}

/// Life link (design 5): after a unit of `family` died, if no active unit
/// of that family is left, every active monster linked to it is removed
/// (no corpse, no killing-blow relief [unverified]). Chains are followed.
fn life_link_check(c: &Content, s: &mut BattleState, family: u16) {
    if family == NONE16 || !c.rules.life_link {
        return;
    }
    let alive =
        (SIDE..SLOTS).any(|x| s.active(x) && c.monsters[s.class[x] as usize].family == family);
    if alive {
        return;
    }
    for x in SIDE..SLOTS {
        if s.active(x) && c.monsters[s.class[x] as usize].life_link == family {
            let f = c.monsters[s.class[x] as usize].family;
            remove_monster(s, x);
            life_link_check(c, s, f);
        }
    }
}

/// What killed a unit (the death class may depend on it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillCause {
    /// A non-crit hit, or an effect.
    Hit,
    /// A crit.
    Crit,
    /// Bleed or blight.
    Dot,
}

fn kill_monster(c: &Content, s: &mut BattleState, slot: usize, killer: usize, cause: KillCause) {
    let was_corpse = s.has(slot, flag::CORPSE);
    let def = &c.monsters[s.class[slot] as usize];
    let family = def.family;
    let corpse = def.corpse;
    let relief = def.kill_relief;
    let leaves = match cause {
        KillCause::Hit => true,
        KillCause::Crit => def.corpse_on_crit,
        KillCause::Dot => def.corpse_on_dot,
    };
    if !was_corpse
        && leaves
        && corpse != NONE16
        && let Some(hp) = c.monsters[corpse as usize].hp
    {
        let size = s.size[slot];
        init_monster(c, s, slot, corpse, hp);
        s.size[slot] = size;
        s.flags[slot] |= flag::CORPSE;
    } else {
        remove_monster(s, slot);
    }
    if !was_corpse && relief && killer < SIDE && s.occupied(killer) {
        let kr = c.rules.kill_relief;
        if kr.amount != 0 && s.rng.combat.chance(kr.chance) {
            add_stress(c, s, killer, -kr.amount);
        }
    }
    if !was_corpse {
        life_link_check(c, s, family);
    }
}

/// Applies `dmg` to `target`; `killer` is the source slot (or NO_SLOT for DoT).
pub fn apply_damage(
    c: &Content,
    s: &mut BattleState,
    target: usize,
    dmg: i16,
    killer: usize,
    cause: KillCause,
) {
    if dmg <= 0 || !s.occupied(target) {
        return;
    }
    if s.has(target, flag::HERO) {
        if s.has(target, flag::DEATHS_DOOR) {
            let resist = (s.stats[target].deathblow
                + stat_mod(c, s, target, StatKind::ResDeathblow))
            .clamp(0.0, c.rules.deathblow_cap);
            if !s.rng.combat.chance(resist) {
                kill_hero(c, s, target);
            }
            return;
        }
        s.hp[target] -= dmg;
        if s.hp[target] <= 0 {
            s.hp[target] = 0;
            enter_deaths_door(c, s, target);
        }
    } else {
        s.hp[target] -= dmg;
        if s.hp[target] <= 0 {
            kill_monster(c, s, target, killer, cause);
        }
    }
}

/// Heal amount after the target's heal-received modifier
/// (`hp_heal_received_percent`; rounding [unverified]).
pub fn heal_received(c: &Content, s: &BattleState, target: usize, amount: i16) -> i16 {
    let m = 1.0 + stat_mod(c, s, target, StatKind::HealReceived);
    (f32::from(amount) * m.max(0.0)).round() as i16
}

/// Heals a unit; healing a hero at Death's Door ends it.
pub fn heal(s: &mut BattleState, target: usize, amount: i16) {
    if amount <= 0 || !s.occupied(target) || s.has(target, flag::CORPSE) {
        return;
    }
    s.hp[target] = (s.hp[target] + amount).min(s.max_hp[target]);
    if s.has(target, flag::DEATHS_DOOR) && s.hp[target] > 0 {
        s.flags[target] &= !flag::DEATHS_DOOR;
        s.flags[target] |= flag::DD_RECOVERY;
    }
}

// ------------------------------------------------------------ effects ----

fn push_dot(stacks: &mut [Dot; MAX_DOTS], amount: i16, rounds: u8) {
    if amount <= 0 || rounds == 0 {
        return;
    }
    let i = stacks
        .iter()
        .position(|d| d.rounds == 0)
        .unwrap_or_else(|| {
            let mut best = 0;
            for (j, d) in stacks.iter().enumerate() {
                if d.rounds < stacks[best].rounds {
                    best = j;
                }
            }
            best
        });
    stacks[i] = Dot { amount, rounds };
}

/// Adds a buff to a unit (full: replaces the timed buff closest to expiry,
/// or drops it and counts it in `buffs_dropped`).
pub fn push_buff(s: &mut BattleState, slot: usize, b: BuffInst) {
    let buffs = &mut s.buffs[slot];
    // Full: replace the timed buff closest to expiry; permanent ones stay.
    // If all are permanent, the new buff is dropped and counted (m-5).
    let i = buffs.iter().position(Option::is_none).or_else(|| {
        let mut best = None;
        let mut left = u8::MAX;
        for (j, x) in buffs.iter().enumerate() {
            if let Some(x) = x
                && x.rounds != PERMANENT
                && x.rounds < left
            {
                left = x.rounds;
                best = Some(j);
            }
        }
        best
    });
    match i {
        Some(i) => buffs[i] = Some(b),
        None => s.buffs_dropped = s.buffs_dropped.saturating_add(1),
    }
}

/// Resistance of a unit, buffs included.
pub fn resist_of(c: &Content, s: &BattleState, slot: usize, k: ResistKind) -> f32 {
    let r = s.stats[slot].resist;
    let (base, stat) = match k {
        ResistKind::None => return 0.0,
        ResistKind::Stun => (r.stun, StatKind::ResStun),
        ResistKind::Bleed => (r.bleed, StatKind::ResBleed),
        ResistKind::Blight => (r.blight, StatKind::ResBlight),
        ResistKind::Move => (r.mov, StatKind::ResMove),
        ResistKind::Debuff => (r.debuff, StatKind::ResDebuff),
    };
    base + stat_mod(c, s, slot, stat)
}

/// Rolls and applies one effect from `perf` to `target`.
pub fn apply_effect(c: &Content, s: &mut BattleState, perf: usize, target: usize, effect: u16) {
    let e = &c.effects[effect as usize];
    let opponent = BattleState::side_of(perf) != BattleState::side_of(target);
    let disease = e.ops[..e.n_ops as usize]
        .iter()
        .any(|o| matches!(o, Op::Disease(_)));
    let resist = if disease && e.resist == ResistKind::None {
        // Disease resistance (heroes), also against an ally's effect.
        s.stats[target].resist.disease + stat_mod(c, s, target, StatKind::ResDisease)
    } else if opponent {
        resist_of(c, s, target, e.resist)
    } else {
        0.0
    };
    if !s.rng.combat.chance(e.chance - resist) || !s.occupied(target) {
        return;
    }
    for op in &e.ops[..e.n_ops as usize] {
        if !s.occupied(target) {
            return;
        }
        match *op {
            Op::Nop => {}
            Op::Stun => {
                s.flags[target] |= flag::STUNNED;
                // A stun on the guarding unit ends its guard [wiki Guard, S22].
                clear_guarding(s, target);
            }
            Op::Bleed { amount, rounds } => push_dot(&mut s.bleed[target], amount, rounds),
            Op::Blight { amount, rounds } => push_dot(&mut s.blight[target], amount, rounds),
            Op::Push(n) => shift(s, target, i32::from(n)),
            Op::Pull(n) => shift(s, target, -i32::from(n)),
            Op::Mark { rounds } => s.mark[target] = s.mark[target].max(rounds),
            Op::Guard { rounds } => {
                let guardable =
                    s.has(target, flag::HERO) || c.monsters[s.class[target] as usize].guardable;
                if target != perf && guardable {
                    s.guard_by[target] = perf as u8;
                    s.guard_rounds[target] = rounds;
                }
            }
            Op::Riposte { rounds } => s.riposte[target] = s.riposte[target].max(rounds),
            Op::Heal(n) => {
                let n = heal_received(c, s, target, n);
                heal(s, target, n);
            }
            Op::Stress(n) => add_stress(c, s, target, n),
            Op::StressHeal(n) => add_stress(c, s, target, -n),
            Op::Buff { delta, rounds } => push_buff(
                s,
                target,
                BuffInst {
                    stat: delta.stat,
                    amount: delta.amount,
                    rounds,
                    stress_above: delta.stress_above.unwrap_or(i16::MIN),
                },
            ),
            Op::Summon(m) => {
                spawn_monster(c, s, m);
            }
            Op::Cure => {
                s.bleed[target] = [Dot::default(); MAX_DOTS];
                s.blight[target] = [Dot::default(); MAX_DOTS];
            }
            Op::CureBleed => crate::items::cure_bleed(s, target),
            Op::CureBlight => crate::items::cure_blight(s, target),
            Op::ClearDebuff => crate::items::clear_debuffs(s, target),
            Op::Horror { amount, rounds } => push_dot(&mut s.horror[target], amount, rounds),
            Op::Torch(d) => {
                if s.torch != TORCH_UNKNOWN {
                    s.torch = (i16::from(s.torch) + d).clamp(0, i16::from(TORCH_MAX)) as u8;
                }
            }
            Op::Kill => {
                if s.has(target, flag::HERO) {
                    kill_hero(c, s, target);
                } else {
                    kill_monster(c, s, target, NO_SLOT as usize, KillCause::Hit);
                }
            }
            Op::Untag => s.mark[target] = 0,
            Op::ClearGuarding => clear_guarding(s, target),
            Op::ClearGuarded => clear_guarded(s, target),
            Op::SummonTable(t) => {
                // One extra combat draw picks the monster (design 3).
                let table = &c.summon_tables[t as usize];
                let mut w = [0f32; MAX_SUMMON_TABLE];
                let mut total = 0.0;
                for (i, x) in table.iter().take(MAX_SUMMON_TABLE).enumerate() {
                    w[i] = x.1;
                    total += x.1;
                }
                // Compile rejects longer tables (m-7).
                let n = table.len().min(MAX_SUMMON_TABLE);
                let i = pick(&w[..n], total, s.rng.combat.next_u32());
                spawn_monster(c, s, table[i].0);
            }
            Op::Disease(d) => {
                if s.has(target, flag::HERO) {
                    give_disease(c, s, target, d);
                }
            }
        }
    }
}

/// Gives hero `slot` disease `d` (or a random one for `NONE16`: one extra
/// combat draw, weighted by `random_chance` [unverified]). Its stat changes
/// last the whole battle; a max-HP change scales max HP at once and caps
/// current HP [unverified].
fn give_disease(c: &Content, s: &mut BattleState, slot: usize, d: u16) {
    let idx = if d == NONE16 {
        let n = c.diseases.len();
        if n == 0 {
            return;
        }
        let total: f32 = c.diseases.iter().map(|x| x.weight).sum();
        let x = (f64::from(s.rng.combat.next_u32()) / 4_294_967_296.0) as f32 * total;
        let mut acc = 0.0;
        let mut pickd = n - 1;
        for (i, dd) in c.diseases.iter().enumerate() {
            if dd.weight <= 0.0 {
                continue;
            }
            acc += dd.weight;
            pickd = i;
            if x < acc {
                break;
            }
        }
        pickd
    } else {
        d as usize
    };
    // A disease the hero already has is not caught again (m-3; diseases
    // past the 64th are never tracked and so never caught).
    if idx >= 64 || s.diseases[slot] & (1u64 << idx) != 0 {
        return;
    }
    s.diseases[slot] |= 1u64 << idx;
    for delta in &c.diseases[idx].deltas {
        if delta.stat == StatKind::MaxHp {
            let m = (f32::from(s.max_hp[slot]) * (1.0 + delta.amount)).round() as i16;
            s.max_hp[slot] = m.max(1);
            s.hp[slot] = s.hp[slot].min(s.max_hp[slot]);
            continue;
        }
        push_buff(
            s,
            slot,
            BuffInst {
                stat: delta.stat,
                amount: delta.amount,
                rounds: PERMANENT,
                stress_above: delta.stress_above.unwrap_or(i16::MIN),
            },
        );
    }
}

// ------------------------------------------------------- skill resolution ----

/// Units hit by a use of `skill` by `perf` aimed at slot `aim` (ignored for
/// area and self skills), after guard redirection: the exact list
/// resolution uses. `out[..n]` are slots.
pub fn targets(
    c: &Content,
    s: &BattleState,
    perf: usize,
    skill: u16,
    aim: usize,
) -> ([u8; 4], usize) {
    let sk = &c.skills[skill as usize];
    let mut out = [NO_SLOT; 4];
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
                    if t != NO_SLOT
                        && !out[..n].contains(&t)
                        && (sk.side == Side::Enemy || friendly_ok(c, s, t as usize))
                    {
                        out[n] = t;
                        n += 1;
                    }
                }
            } else if aim < SLOTS && s.occupied(aim) {
                let mut t = aim;
                let g = s.guard_by[aim];
                if sk.side == Side::Enemy
                    && !sk.ignore_guard
                    && g != NO_SLOT
                    && s.active(g as usize)
                {
                    t = g as usize;
                }
                out[0] = t as u8;
                n = 1;
            }
        }
    }
    (out, n)
}

/// Riposte of `t` against `attacker` after an attack with `skill` [wiki]:
/// only against damaging attacks that can be riposted, also when the attack
/// missed, never by a stunned unit. It resolves before the attack's on-hit
/// effects (the wiki says a riposte that kills the attacker stops them; the
/// order for stuns is inferred from that) [unverified order].
fn riposte(
    c: &Content,
    s: &mut BattleState,
    attacker: usize,
    skill: u16,
    t: usize,
    damaging: bool,
) {
    let sk = &c.skills[skill as usize];
    if !sk.can_be_riposted || !damaging {
        return;
    }
    if BattleState::side_of(attacker) == BattleState::side_of(t)
        || !s.active(attacker)
        || !s.active(t)
        || s.riposte[t] == 0
        || s.has(t, flag::STUNNED)
    {
        return;
    }
    let rip = if s.has(t, flag::HERO) {
        c.heroes[s.class[t] as usize].riposte
    } else {
        c.monsters[s.class[t] as usize].riposte
    };
    if rip != NONE16 {
        // Riposte skills cannot be riposted, so this recurses once at most.
        attack_one(c, s, t, rip, attacker);
    }
}

/// Resolves one attack on `t`; true if it hit.
fn attack_one(c: &Content, s: &mut BattleState, perf: usize, skill: u16, t: usize) -> bool {
    let sk = &c.skills[skill as usize];
    let damaging = damage_range(c, s, perf, skill, t).is_some();
    let p_hit = hit_chance(c, s, perf, skill, t);
    let hit = s.rng.combat.chance(p_hit);
    if !hit {
        s.miss_streak[perf] = s.miss_streak[perf].saturating_add(1);
        riposte(c, s, perf, skill, t, damaging);
        for &e in &sk.effects[..sk.n_effects as usize] {
            let ed = &c.effects[e as usize];
            if !ed.on_performer && !ed.global && ed.on_miss && s.active(perf) && s.occupied(t) {
                apply_effect(c, s, perf, t, e);
            }
        }
        return false;
    }
    s.miss_streak[perf] = 0;
    let corpse_before = s.has(t, flag::CORPSE);
    let target_crit_relief = s.has(t, flag::HERO) || c.monsters[s.class[t] as usize].crit_relief;
    let crit = sk.crit_valid && s.rng.combat.chance(crit_chance(c, s, perf, skill, t));
    if let Some((lo, hi)) = damage_range(c, s, perf, skill, t) {
        let rolled = s.rng.combat.range_i32(lo.round() as i32, hi.round() as i32) as f32;
        let raw = if crit {
            hi * crit_mult(c, s, perf)
        } else {
            rolled
        };
        let dmg = final_damage(&c.rules, raw, prot_factor(c, s, skill, t));
        let cause = if crit {
            KillCause::Crit
        } else {
            KillCause::Hit
        };
        apply_damage(c, s, t, dmg, perf, cause);
    }
    // Crit stress relief needs a target that allows it (corpses do not:
    // `can_relieve_stress_from_crit False`, review M-1); read from the
    // target's class before the hit (a killed target's slot may be empty).
    if crit {
        let hero_attacker = s.has(perf, flag::HERO);
        let r = c.rules;
        if hero_attacker && !target_crit_relief {
            // No relief, no draws.
        } else if hero_attacker {
            let (me, comp) = r.hero_crit_relief;
            if me.amount != 0 && s.rng.combat.chance(me.chance) {
                add_stress(c, s, perf, -me.amount);
            }
            stress_others(
                c,
                s,
                perf,
                crate::rules::ChanceAmount {
                    chance: comp.chance,
                    amount: -comp.amount,
                },
            );
        } else if s.has(t, flag::HERO) {
            let (me, comp) = r.monster_crit_stress;
            if me.amount != 0 && s.rng.combat.chance(me.chance) {
                add_stress(c, s, t, me.amount);
            }
            stress_others(c, s, t, comp);
        }
    }
    riposte(c, s, perf, skill, t, damaging);
    // A unit killed by this hit (gone, or now a corpse) takes no effects; an
    // attacker killed by the riposte applies none [wiki].
    let killed = !s.occupied(t) || (!corpse_before && s.has(t, flag::CORPSE));
    for &e in &sk.effects[..sk.n_effects as usize] {
        let ed = &c.effects[e as usize];
        if !ed.on_performer && !ed.global && ed.on_hit && !killed && s.occupied(t) && s.active(perf)
        {
            apply_effect(c, s, perf, t, e);
        }
    }
    true
}

/// Uses skill entry `entry` of `perf` aimed at slot `aim`.
pub fn use_skill(c: &Content, s: &mut BattleState, perf: usize, entry: usize, aim: usize) {
    let skill = s.skills[perf][entry];
    let sk = &c.skills[skill as usize];
    let (mut tgts, mut n) = targets(c, s, perf, skill, aim);
    // Extra random targets (monster skills): one combat draw for the
    // chance, then one draw per extra target among the other units on the
    // skill's target ranks [unverified reading of the two fields].
    if sk.extra_targets > 0 && n == 1 && s.rng.combat.chance(sk.extra_targets_chance) {
        let side = if sk.side == Side::Enemy {
            1 - BattleState::side_of(perf)
        } else {
            BattleState::side_of(perf)
        };
        for _ in 0..sk.extra_targets {
            let mut cand = [NO_SLOT; 4];
            let mut m = 0;
            for rank in 1..=4u8 {
                if sk.target & (1 << (rank - 1)) == 0 {
                    continue;
                }
                let t = s.at_rank(side, rank);
                if t == NO_SLOT {
                    continue;
                }
                // `.can_be_random_target False` units (corpses) are skipped.
                let random_ok = s.has(t as usize, flag::HERO)
                    || c.monsters[s.class[t as usize] as usize].random_target;
                if random_ok && !tgts[..n].contains(&t) && !cand[..m].contains(&t) {
                    cand[m] = t;
                    m += 1;
                }
            }
            if m == 0 || n == 4 {
                break;
            }
            let i = s.rng.combat.range_i32(0, m as i32 - 1) as usize;
            tgts[n] = cand[i];
            n += 1;
        }
    }
    s.uses[perf][entry] = s.uses[perf][entry].saturating_add(1);
    if sk.stall_invalidating && s.has(perf, flag::HERO) {
        s.stall.invalidating_used = s.stall.invalidating_used.saturating_add(1);
    }
    if !s.has(perf, flag::HERO) {
        let def = &c.monsters[s.class[perf] as usize];
        let cd = def.brain.cooldown.get(entry).copied().unwrap_or(0);
        s.ready_round[perf][entry] = s.round.saturating_add(u16::from(cd));
    }
    // Effects apply in data order with `.queue true` ones last
    // (`SkillDef::effects` is stored that way; review B-1). Attacks: per
    // target hit, damage and that target's effects; then the performer and
    // global effects once, gated by `.on_hit`/`.on_miss` on whether any
    // target was hit (review M-3; an area attack counts as a hit if one
    // target was hit [unverified]). Other skills count as a hit: per target
    // the heal, then each effect in order, once for the performer or global,
    // else once per target.
    let mut any_hit = !sk.attack;
    if sk.attack {
        for &t in &tgts[..n] {
            let t = t as usize;
            // A performer killed mid-skill (by a riposte) stops [unverified].
            if !s.active(perf) {
                break;
            }
            if s.occupied(t) && attack_one(c, s, perf, skill, t) {
                any_hit = true;
            }
        }
    } else {
        if let Some((lo, hi)) = sk.heal {
            for &t in &tgts[..n] {
                let t = t as usize;
                if !s.occupied(t) {
                    continue;
                }
                let amt = s.rng.combat.range_i32(i32::from(lo), i32::from(hi)) as i16;
                let amt = heal_received(c, s, t, amt);
                heal(s, t, amt);
            }
        }
        for &e in &sk.effects[..sk.n_effects as usize] {
            let ed = &c.effects[e as usize];
            if ed.on_performer || ed.global {
                if ed.bonus.is_none() && s.active(perf) {
                    apply_effect(c, s, perf, perf, e);
                }
                continue;
            }
            for &t in &tgts[..n] {
                if s.active(perf) && s.occupied(t as usize) {
                    apply_effect(c, s, perf, t as usize, e);
                }
            }
        }
    }
    if sk.attack {
        for &e in &sk.effects[..sk.n_effects as usize] {
            let ed = &c.effects[e as usize];
            let gate = if any_hit { ed.on_hit } else { ed.on_miss };
            if (ed.on_performer || ed.global) && ed.bonus.is_none() && gate && s.active(perf) {
                apply_effect(c, s, perf, perf, e);
            }
        }
    }
    if s.active(perf) {
        let d = i32::from(sk.self_back) - i32::from(sk.self_fwd);
        if d != 0 {
            shift(s, perf, d);
        }
    }
}

// --------------------------------------------------------- monster brain ----

/// Picks a skill entry and target slot for a monster; `None` if it has none.
pub fn monster_choice(c: &Content, s: &mut BattleState, slot: usize) -> Option<(usize, usize)> {
    let def = &c.monsters[s.class[slot] as usize];
    let brain = &def.brain;
    let mut w = [0f32; MAX_MONSTER_SKILLS];
    let mut masks = [0u8; MAX_MONSTER_SKILLS];
    let mut total = 0.0;
    let mut usable = 0;
    for i in 0..def.n_skills as usize {
        masks[i] = skill_target_mask(c, s, slot, i);
        if masks[i] != 0 {
            usable += 1;
            w[i] = (brain.skill_weight[i] + brain.random_skill_weight).max(0.0);
            total += w[i];
        }
    }
    if usable == 0 {
        return None;
    }
    if total <= 0.0 {
        for i in 0..def.n_skills as usize {
            w[i] = if masks[i] != 0 { 1.0 } else { 0.0 };
        }
        total = usable as f32;
    }
    let entry = pick(&w[..def.n_skills as usize], total, s.rng.brain.next_u32());
    let skill = s.skills[slot][entry];
    let sk = &c.skills[skill as usize];
    let own = BattleState::side_of(slot);
    // Candidate target units.
    let mut tw = [0f32; 4];
    let mut tslot = [NO_SLOT; 4];
    let mut n = 0;
    let mut ttotal = 0.0;
    if sk.side == Side::SelfOnly || sk.area {
        tslot[0] = slot as u8;
        tw[0] = 1.0;
        n = 1;
        ttotal = 1.0;
    } else {
        let side = if sk.side == Side::Enemy { 1 - own } else { own };
        for rank in 1..=4u8 {
            if masks[entry] & (1 << (rank - 1)) == 0 {
                continue;
            }
            let t = s.at_rank(side, rank);
            if t == NO_SLOT || tslot[..n].contains(&t) {
                continue;
            }
            let marked = s.mark[t as usize] > 0;
            let wt = brain.random_target + if marked { brain.marked_target } else { 0.0 };
            tslot[n] = t;
            tw[n] = wt.max(0.0);
            ttotal += tw[n];
            n += 1;
        }
        if ttotal <= 0.0 {
            tw = [1.0; 4];
            ttotal = n as f32;
        }
    }
    let ti = pick(&tw[..n], ttotal, s.rng.brain.next_u32());
    Some((entry, tslot[ti] as usize))
}

/// Weighted pick with one pre-drawn u32.
fn pick(w: &[f32], total: f32, draw: u32) -> usize {
    let x = (f64::from(draw) / 4_294_967_296.0) as f32 * total;
    let mut acc = 0.0;
    let mut last = 0;
    for (i, &wi) in w.iter().enumerate() {
        if wi <= 0.0 {
            continue;
        }
        acc += wi;
        last = i;
        if x < acc {
            return i;
        }
    }
    last
}

// ----------------------------------------------------------- turn loop ----

/// Sets the outcome if one side is gone.
pub fn check_end(s: &mut BattleState) {
    if s.outcome != Outcome::Ongoing {
        return;
    }
    if s.active_count(0) == 0 {
        s.outcome = Outcome::Defeat;
    } else if s.active_count(1) == 0 {
        s.outcome = Outcome::Victory;
    }
}

/// Starts a new round: removes units whose `life_time` ran out, then rolls
/// initiative (design 4). Public for tests and replay tools; `advance` calls
/// it.
pub fn start_round(c: &Content, s: &mut BattleState) {
    s.round += 1;
    if s.round > s.max_rounds {
        s.outcome = Outcome::Truncated;
        return;
    }
    // (roll, hero first, rank, slot)
    let mut entries = [(0i32, 0u8, 0u8, 0u8); MAX_QUEUE];
    let mut n = 0;
    for f in s.flags.iter_mut() {
        *f &= !flag::SPAWNED;
    }
    // `life_time` (corpses): a unit leaves after this many round starts
    // [unverified timing]; no stress, no life link (review M-1).
    for slot in SIDE..SLOTS {
        if s.occupied(slot) && s.life_rounds[slot] > 0 {
            s.life_rounds[slot] -= 1;
            if s.life_rounds[slot] == 0 {
                let was_active = s.active(slot);
                let family = c.monsters[s.class[slot] as usize].family;
                remove_monster(s, slot);
                if was_active {
                    life_link_check(c, s, family);
                }
            }
        }
    }
    if s.round >= 2 && c.rules.stall.active {
        stall_round(c, s);
    }
    check_end(s);
    if s.outcome != Outcome::Ongoing {
        return;
    }
    // Round 1 with surprised monsters: they act after every hero
    // (`surprise` module, wiki: "enemies act last on the first turn").
    let monsters_late = s.round == 1 && s.surprise == Surprise::Monsters.code();
    for slot in 0..SLOTS {
        if !s.active(slot) {
            continue;
        }
        let turns = if s.has(slot, flag::HERO) {
            1
        } else {
            c.monsters[s.class[slot] as usize].turns_per_round
        };
        for _ in 0..turns {
            if n == MAX_QUEUE {
                break;
            }
            let roll = speed(c, s, slot) + s.rng.init.range_i32(1, c.rules.initiative_die);
            let hero = u8::from(!s.has(slot, flag::HERO));
            entries[n] = (roll, hero, s.rank_of(slot), slot as u8);
            n += 1;
        }
    }
    // Insertion sort: roll desc, heroes first, lower rank, lower slot.
    for i in 1..n {
        let mut j = i;
        while j > 0 {
            let (a, b) = (entries[j - 1], entries[j]);
            let key =
                |e: (i32, u8, u8, u8)| (u8::from(monsters_late && e.1 == 1), -e.0, e.1, e.2, e.3);
            if key(b) < key(a) {
                entries.swap(j - 1, j);
                j -= 1;
            } else {
                break;
            }
        }
    }
    for (i, e) in entries[..n].iter().enumerate() {
        s.queue[i] = e.3;
    }
    s.queue_len = n as u8;
    s.queue_pos = 0;
}

/// Stall penalty update at a round start (round 2 on, model enabled only;
/// `stall` module, [unverified] reading). The stress effect is applied to
/// every living hero only when `StallRules::stress_amount` is set.
fn stall_round(c: &Content, s: &mut BattleState) {
    let mut counting = 0u8;
    let mut all = 0u8;
    let mut living = 0u8;
    for slot in SIDE..SLOTS {
        if s.active(slot) {
            living += 1;
            if c.monsters[s.class[slot] as usize].stall_counts {
                all += 1;
                counting = counting.saturating_add(s.size[slot]);
            }
        }
    }
    let fx = crate::stall::on_round_start(
        &c.rules.stall,
        &mut s.stall,
        counting,
        living > 0 && all == living,
    );
    if fx.stress
        && let Some(amount) = c.rules.stall.stress_amount
    {
        for slot in 0..SIDE {
            if s.active(slot) {
                add_stress(c, s, slot, amount);
            }
        }
    }
}

fn tick_dots(c: &Content, s: &mut BattleState, slot: usize) {
    let mut total = 0i16;
    for d in s.bleed[slot].iter_mut().chain(s.blight[slot].iter_mut()) {
        if d.rounds > 0 {
            total = total.saturating_add(d.amount);
            d.rounds -= 1;
        }
    }
    // Horror: stress per turn, ticked with the DoTs [unverified timing].
    let mut horror = 0i16;
    for d in s.horror[slot].iter_mut() {
        if d.rounds > 0 {
            horror = horror.saturating_add(d.amount);
            d.rounds -= 1;
        }
    }
    if total > 0 {
        apply_damage(c, s, slot, total, NO_SLOT as usize, KillCause::Dot);
    }
    if horror > 0 && s.occupied(slot) {
        add_stress(c, s, slot, horror);
    }
}

/// Counts down the buffs, mark and riposte of `slot` and the guards it
/// gives; called once per turn of `slot` at the point
/// [`SimRules::duration_tick`] names.
pub fn tick_durations(s: &mut BattleState, slot: usize) {
    if s.occupied(slot) {
        for b in s.buffs[slot].iter_mut() {
            if let Some(x) = b {
                if x.rounds != PERMANENT {
                    x.rounds = x.rounds.saturating_sub(1);
                }
                if x.rounds == 0 {
                    *b = None;
                }
            }
        }
        s.mark[slot] = s.mark[slot].saturating_sub(1);
        s.riposte[slot] = s.riposte[slot].saturating_sub(1);
    }
    for g in 0..SLOTS {
        if s.guard_by[g] as usize == slot {
            s.guard_rounds[g] = s.guard_rounds[g].saturating_sub(1);
            if s.guard_rounds[g] == 0 {
                s.guard_by[g] = NO_SLOT;
            }
        }
    }
}

/// End-of-turn hook of `slot` (ticks durations under
/// [`DurationTick::TurnEnd`]).
pub fn end_turn(c: &Content, s: &mut BattleState, slot: usize) {
    if c.rules.duration_tick == DurationTick::TurnEnd {
        tick_durations(s, slot);
    }
}

/// Runs the battle forward until a hero must act or the battle ends.
pub fn advance(c: &Content, s: &mut BattleState) {
    s.actor = NO_SLOT;
    check_end(s);
    while s.outcome == Outcome::Ongoing {
        if s.queue_pos >= s.queue_len {
            start_round(c, s);
            continue;
        }
        let slot = s.queue[s.queue_pos as usize] as usize;
        s.queue_pos += 1;
        if !s.active(slot) || s.has(slot, flag::SPAWNED) {
            continue;
        }
        tick_dots(c, s, slot);
        check_end(s);
        if s.outcome != Outcome::Ongoing {
            break;
        }
        if !s.active(slot) {
            continue;
        }
        if c.rules.duration_tick == DurationTick::TurnStart {
            tick_durations(s, slot);
        }
        if s.has(slot, flag::STUNNED) {
            s.flags[slot] &= !flag::STUNNED;
            end_turn(c, s, slot);
            continue;
        }
        // Affliction/virtue hook (A7a): onset sync and turn-start act-outs;
        // a no-op unless `SimRules::affliction.enabled`.
        if affliction::before_turn(c, s, slot) == affliction::TurnFlow::Done {
            continue;
        }
        if s.has(slot, flag::HERO) {
            s.actor = slot as u8;
            return;
        }
        if let Some((entry, aim)) = monster_choice(c, s, slot) {
            use_skill(c, s, slot, entry, aim);
        }
        end_turn(c, s, slot);
        check_end(s);
    }
}
