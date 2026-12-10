//! Turn loop and skill resolution (design doc sections 4-5).
//!
//! Everything here works on `&Content` and `&mut BattleState` with fixed-size
//! locals only: no heap allocation.

use crate::content::{Content, MAX_MONSTER_SKILLS, NONE16, Op, ResistKind, Side, StatKind};
use crate::rules::{DamageRounding, DurationTick, SimRules};
use crate::state::{
    BattleState, BuffInst, Dot, MAX_BUFFS, MAX_DOTS, MAX_QUEUE, NO_SLOT, Outcome, PERMANENT, SIDE,
    SLOTS, flag,
};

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
            if d.stat == stat {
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

/// Buff plus status change of a stat.
#[inline]
pub fn stat_mod(c: &Content, s: &BattleState, slot: usize, stat: StatKind) -> f32 {
    s.buff_sum(slot, stat) + status_delta(c, s, slot, stat)
}

/// Effective speed.
pub fn speed(c: &Content, s: &BattleState, slot: usize) -> i32 {
    i32::from(s.stats[slot].spd) + stat_mod(c, s, slot, StatKind::Spd).round() as i32
}

/// Hit chance of `skill` from `perf` against `target` (design 5).
pub fn hit_chance(c: &Content, s: &BattleState, perf: usize, skill: u16, target: usize) -> f32 {
    let sk = &c.skills[skill as usize];
    if !sk.attack {
        return 1.0;
    }
    let r = &c.rules;
    let acc = sk.atk + s.stats[perf].acc + stat_mod(c, s, perf, StatKind::Acc);
    let dodge = s.stats[target].dodge + stat_mod(c, s, target, StatKind::Dodge);
    let streak = f32::from(s.miss_streak[perf].saturating_sub(1)) * r.miss_streak_bonus;
    (acc - dodge + r.hidden_acc_bonus + streak).clamp(r.hit_floor, r.hit_ceiling)
}

/// Crit chance of `skill` from `perf`.
pub fn crit_chance(c: &Content, s: &BattleState, perf: usize, skill: u16) -> f32 {
    let sk = &c.skills[skill as usize];
    if !sk.crit_valid {
        return 0.0;
    }
    (sk.crit + s.stats[perf].crit + stat_mod(c, s, perf, StatKind::Crit)).clamp(0.0, 1.0)
}

/// Pre-protection damage range of `skill` from `perf`, or `None` if it deals
/// no damage.
pub fn damage_range(c: &Content, s: &BattleState, perf: usize, skill: u16) -> Option<(f32, f32)> {
    let sk = &c.skills[skill as usize];
    if !sk.attack {
        return None;
    }
    let lo_m = 1.0 + stat_mod(c, s, perf, StatKind::DmgLow);
    let hi_m = 1.0 + stat_mod(c, s, perf, StatKind::DmgHigh);
    let (lo, hi, m) = if s.has(perf, flag::HERO) {
        let (lo, hi) = s.stats[perf].dmg;
        (f32::from(lo), f32::from(hi), 1.0 + sk.dmg_mod)
    } else {
        let (lo, hi) = sk.dmg?;
        (f32::from(lo), f32::from(hi), 1.0)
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
            if sk.side == Side::Ally && !sk.area && !sk.self_target_valid {
                m &= !s.rank_mask_of(perf);
            }
            if sk.area { u8::from(m != 0) } else { m }
        }
    }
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
    s.buffs[slot] = [None; MAX_BUFFS];
    for g in 0..SLOTS {
        if s.guard_by[g] as usize == slot {
            s.guard_by[g] = NO_SLOT;
            s.guard_rounds[g] = 0;
        }
    }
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
}

// ------------------------------------------------------------- stress ----

/// Adds stress to a hero (negative = relief), with thresholds.
pub fn add_stress(c: &Content, s: &mut BattleState, slot: usize, amount: i16) {
    if amount == 0 || !s.has(slot, flag::HERO) || !s.occupied(slot) {
        return;
    }
    let r = &c.rules;
    let amount = if amount > 0 {
        let m = 1.0 + stat_mod(c, s, slot, StatKind::StressMult);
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
        if s.rng.combat.chance(r.virtue_chance) {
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

fn kill_monster(c: &Content, s: &mut BattleState, slot: usize, killer: usize) {
    let was_corpse = s.has(slot, flag::CORPSE);
    let corpse = c.monsters[s.class[slot] as usize].corpse;
    if !was_corpse
        && corpse != NONE16
        && let Some(hp) = c.monsters[corpse as usize].hp
    {
        let size = s.size[slot];
        init_monster(c, s, slot, corpse, hp);
        s.size[slot] = size;
        s.flags[slot] |= flag::CORPSE;
    } else {
        remove_from_line(s, slot);
        clear_status(s, slot);
        s.flags[slot] = 0;
        s.hp[slot] = 0;
    }
    if !was_corpse && killer < SIDE && s.occupied(killer) {
        let kr = c.rules.kill_relief;
        if kr.amount != 0 && s.rng.combat.chance(kr.chance) {
            add_stress(c, s, killer, -kr.amount);
        }
    }
}

/// Applies `dmg` to `target`; `killer` is the source slot (or NO_SLOT for DoT).
pub fn apply_damage(c: &Content, s: &mut BattleState, target: usize, dmg: i16, killer: usize) {
    if dmg <= 0 || !s.occupied(target) {
        return;
    }
    if s.has(target, flag::HERO) {
        if s.has(target, flag::DEATHS_DOOR) {
            let resist = (s.stats[target].deathblow).clamp(0.0, c.rules.deathblow_cap);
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
            kill_monster(c, s, target, killer);
        }
    }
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

fn push_buff(s: &mut BattleState, slot: usize, b: BuffInst) {
    let buffs = &mut s.buffs[slot];
    let i = buffs.iter().position(Option::is_none).unwrap_or(0);
    buffs[i] = Some(b);
}

fn resist_of(s: &BattleState, slot: usize, k: ResistKind) -> f32 {
    let r = s.stats[slot].resist;
    match k {
        ResistKind::None => 0.0,
        ResistKind::Stun => r.stun,
        ResistKind::Bleed => r.bleed,
        ResistKind::Blight => r.blight,
        ResistKind::Move => r.mov,
        ResistKind::Debuff => r.debuff,
    }
}

/// Rolls and applies one effect from `perf` to `target`.
pub fn apply_effect(c: &Content, s: &mut BattleState, perf: usize, target: usize, effect: u16) {
    let e = &c.effects[effect as usize];
    let opponent = BattleState::side_of(perf) != BattleState::side_of(target);
    let resist = if opponent {
        resist_of(s, target, e.resist)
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
            Op::Stun => s.flags[target] |= flag::STUNNED,
            Op::Bleed { amount, rounds } => push_dot(&mut s.bleed[target], amount, rounds),
            Op::Blight { amount, rounds } => push_dot(&mut s.blight[target], amount, rounds),
            Op::Push(n) => shift(s, target, i32::from(n)),
            Op::Pull(n) => shift(s, target, -i32::from(n)),
            Op::Mark { rounds } => s.mark[target] = s.mark[target].max(rounds),
            Op::Guard { rounds } => {
                if target != perf {
                    s.guard_by[target] = perf as u8;
                    s.guard_rounds[target] = rounds;
                }
            }
            Op::Riposte { rounds } => s.riposte[target] = s.riposte[target].max(rounds),
            Op::Heal(n) => heal(s, target, n),
            Op::Stress(n) => add_stress(c, s, target, n),
            Op::StressHeal(n) => add_stress(c, s, target, -n),
            Op::Buff { delta, rounds } => push_buff(
                s,
                target,
                BuffInst {
                    stat: delta.stat,
                    amount: delta.amount,
                    rounds,
                },
            ),
            Op::Summon(m) => {
                spawn_monster(c, s, m);
            }
            Op::Cure => {
                s.bleed[target] = [Dot::default(); MAX_DOTS];
                s.blight[target] = [Dot::default(); MAX_DOTS];
            }
        }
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
                    if t != NO_SLOT && !out[..n].contains(&t) {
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

fn attack_one(c: &Content, s: &mut BattleState, perf: usize, skill: u16, t: usize) {
    let sk = &c.skills[skill as usize];
    let damaging = damage_range(c, s, perf, skill).is_some();
    let p_hit = hit_chance(c, s, perf, skill, t);
    let hit = s.rng.combat.chance(p_hit);
    if !hit {
        s.miss_streak[perf] = s.miss_streak[perf].saturating_add(1);
        riposte(c, s, perf, skill, t, damaging);
        for &e in &sk.effects[..sk.n_effects as usize] {
            let ed = &c.effects[e as usize];
            if !ed.on_performer && ed.on_miss && s.active(perf) && s.occupied(t) {
                apply_effect(c, s, perf, t, e);
            }
        }
        return;
    }
    s.miss_streak[perf] = 0;
    let corpse_before = s.has(t, flag::CORPSE);
    let crit = sk.crit_valid && s.rng.combat.chance(crit_chance(c, s, perf, skill));
    if let Some((lo, hi)) = damage_range(c, s, perf, skill) {
        let rolled = s.rng.combat.range_i32(lo.round() as i32, hi.round() as i32) as f32;
        let raw = if crit {
            hi * crit_mult(c, s, perf)
        } else {
            rolled
        };
        let dmg = final_damage(&c.rules, raw, prot_factor(c, s, skill, t));
        apply_damage(c, s, t, dmg, perf);
    }
    if crit {
        let hero_attacker = s.has(perf, flag::HERO);
        let r = c.rules;
        if hero_attacker {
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
        if !ed.on_performer && ed.on_hit && !killed && s.occupied(t) && s.active(perf) {
            apply_effect(c, s, perf, t, e);
        }
    }
}

/// Uses skill entry `entry` of `perf` aimed at slot `aim`.
pub fn use_skill(c: &Content, s: &mut BattleState, perf: usize, entry: usize, aim: usize) {
    let skill = s.skills[perf][entry];
    let sk = &c.skills[skill as usize];
    let (tgts, n) = targets(c, s, perf, skill, aim);
    s.uses[perf][entry] = s.uses[perf][entry].saturating_add(1);
    if !s.has(perf, flag::HERO) {
        let def = &c.monsters[s.class[perf] as usize];
        let cd = def.brain.cooldown.get(entry).copied().unwrap_or(0);
        s.ready_round[perf][entry] = s.round.saturating_add(u16::from(cd));
    }
    for &t in &tgts[..n] {
        let t = t as usize;
        // A performer killed mid-skill (by a riposte) stops [unverified].
        if !s.active(perf) {
            break;
        }
        if !s.occupied(t) {
            continue;
        }
        if sk.attack {
            attack_one(c, s, perf, skill, t);
        } else {
            if let Some((lo, hi)) = sk.heal {
                let amt = s.rng.combat.range_i32(i32::from(lo), i32::from(hi)) as i16;
                heal(s, t, amt);
            }
            for &e in &sk.effects[..sk.n_effects as usize] {
                if !c.effects[e as usize].on_performer && s.occupied(t) {
                    apply_effect(c, s, perf, t, e);
                }
            }
        }
    }
    for &e in &sk.effects[..sk.n_effects as usize] {
        if c.effects[e as usize].on_performer && s.active(perf) {
            apply_effect(c, s, perf, perf, e);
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

fn start_round(c: &Content, s: &mut BattleState) {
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
            let key = |e: (i32, u8, u8, u8)| (-e.0, e.1, e.2, e.3);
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

fn tick_dots(c: &Content, s: &mut BattleState, slot: usize) {
    let mut total = 0i16;
    for d in s.bleed[slot].iter_mut().chain(s.blight[slot].iter_mut()) {
        if d.rounds > 0 {
            total = total.saturating_add(d.amount);
            d.rounds -= 1;
        }
    }
    if total > 0 {
        apply_damage(c, s, slot, total, NO_SLOT as usize);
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
