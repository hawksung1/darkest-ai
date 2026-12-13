//! Mechanic-level unit tests on the synthetic content.

use crate::action::{self, MOVE_BASE, PASS, RETREAT};
use crate::content::{Content, Side};
use crate::rng::Seed;
use crate::scenario::{Scenario, compile};
use crate::sim;
use crate::state::{BattleState, NO_SLOT, Outcome, flag};
use crate::synthetic;

fn fight(c: &Content, monsters: &[&str]) -> BattleState {
    let mut sc: Scenario = synthetic::scenarios().remove(0);
    sc.monsters = monsters.iter().map(|s| (*s).to_owned()).collect();
    compile(c, &sc, true).expect("compiles").template
}

#[test]
fn synthetic_content_compiles_without_unsupported_mechanics() {
    let c = synthetic::content();
    assert!(c.report.missing_rules.len() < 20, "{:?}", c.report);
    for sc in synthetic::scenarios() {
        let cs = compile(&c, &sc, true).expect("strict compile");
        assert!(cs.report.unsupported.is_empty());
    }
    let guard = &c.heroes[c.hero("syn_guard").unwrap() as usize];
    assert_eq!(guard.move_range, Some((1, 1)));
    assert!(guard.dd_buffs.as_ref().is_some_and(|b| b.len() == 2));
    let brute = &c.monsters[c.monster("syn_brute").unwrap() as usize];
    assert_eq!((brute.size, brute.turns_per_round), (2, 2));
    let grunt = &c.monsters[c.monster("syn_grunt").unwrap() as usize];
    assert_eq!(grunt.corpse, c.monster("syn_corpse").unwrap());
    assert_eq!(c.rules.miss_streak_bonus, 0.03);
}

#[test]
fn hit_chance_follows_formula_and_clamps() {
    let c = synthetic::content();
    let s = fight(&c, &["syn_grunt"]);
    // guard "strike": 85% skill + 0% weapon - 7.5% dodge + 5% hidden.
    let strike = s.skills[0][0];
    let p = sim::hit_chance(&c, &s, 0, strike, 4);
    assert!((p - 0.825).abs() < 1e-5, "{p}");
    let mut s2 = s;
    s2.stats[4].dodge = 2.0;
    assert_eq!(sim::hit_chance(&c, &s2, 0, strike, 4), c.rules.hit_floor);
    s2.stats[4].dodge = -2.0;
    assert_eq!(sim::hit_chance(&c, &s2, 0, strike, 4), c.rules.hit_ceiling);
    s2.stats[4].dodge = 0.075;
    s2.miss_streak[0] = 3;
    let p = sim::hit_chance(&c, &s2, 0, strike, 4);
    assert!((p - (0.825 + 2.0 * 0.03)).abs() < 1e-5, "{p}");
}

#[test]
fn protection_and_rounding() {
    let c = synthetic::content();
    assert_eq!(sim::final_damage(&c.rules, 10.0, 0.8), 8);
    assert_eq!(sim::final_damage(&c.rules, 0.2, 0.2), 1);
    assert_eq!(sim::final_damage(&c.rules, 0.0, 1.0), 0);
    let s = fight(&c, &["syn_brute"]);
    let strike = s.skills[0][0];
    assert!((sim::prot_factor(&c, &s, strike, 4) - 0.8).abs() < 1e-6);
}

#[test]
fn deaths_door_deathblow_and_recovery() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    s.hp[1] = 3;
    sim::apply_damage(&c, &mut s, 1, 5, 4, sim::KillCause::Hit);
    assert_eq!(s.hp[1], 0);
    assert!(s.has(1, flag::DEATHS_DOOR));
    // Companions took Death's Door stress (synthetic rule: 6, always).
    assert_eq!(s.stress[0], 6);
    // DD penalties come from class buffs: -10% acc for the rogue? The rogue has
    // no deaths_door record, so the fallback is used.
    assert!(c.heroes[s.class[1] as usize].dd_buffs.is_none());
    assert!((sim::stat_mod(&c, &s, 1, crate::content::StatKind::Acc) + 0.10).abs() < 1e-6);
    sim::heal(&mut s, 1, 4);
    assert!(!s.has(1, flag::DEATHS_DOOR) && s.has(1, flag::DD_RECOVERY));
    assert_eq!(s.hp[1], 4);
    // Repeated hits at DD eventually kill (deathblow resist 60% < 100%).
    s.hp[1] = 0;
    s.flags[1] |= flag::DEATHS_DOOR;
    for _ in 0..100 {
        sim::apply_damage(&c, &mut s, 1, 1, 4, sim::KillCause::Hit);
    }
    assert!(!s.occupied(1));
    assert_eq!(s.line_len[0], 3);
    assert!((0..3).all(|i| s.line[0][i] != 1));
}

#[test]
fn monster_death_leaves_corpse_and_victory_ignores_corpses() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt", "syn_caster"]);
    sim::apply_damage(&c, &mut s, 4, 100, 0, sim::KillCause::Hit);
    assert!(s.has(4, flag::CORPSE) && s.occupied(4));
    assert_eq!(s.hp[4], 8);
    assert_eq!(s.rank_of(4), 1);
    sim::apply_damage(&c, &mut s, 5, 100, 0, sim::KillCause::Hit);
    sim::check_end(&mut s);
    assert_eq!(s.outcome, Outcome::Victory);
    // Destroying a corpse removes it and shifts the line.
    let mut s = fight(&c, &["syn_grunt", "syn_caster"]);
    sim::apply_damage(&c, &mut s, 4, 100, 0, sim::KillCause::Hit);
    sim::apply_damage(&c, &mut s, 4, 100, 0, sim::KillCause::Hit);
    assert!(!s.occupied(4));
    assert_eq!(s.rank_of(5), 1);
}

#[test]
fn lineup_shift_and_size_two_ranks() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt", "syn_brute", "syn_caster"]);
    assert_eq!(s.rank_of(5), 2);
    assert_eq!(s.rank_mask_of(5), 0b0110);
    assert_eq!(s.at_rank(1, 3), 5);
    assert_eq!(s.rank_of(6), 4);
    assert_eq!(s.ranks_used(1), 4);
    sim::shift(&mut s, 4, 1);
    assert_eq!((s.rank_of(5), s.rank_of(4)), (1, 3));
    sim::shift(&mut s, 0, 10);
    assert_eq!(s.rank_of(0), 4);
    sim::shift(&mut s, 0, -10);
    assert_eq!(s.rank_of(0), 1);
}

#[test]
fn resolve_check_outcome_follows_virtue_chance() {
    let mut c = synthetic::content();
    // Forced affliction: no virtue, stress stays at 100.
    c.rules.virtue_chance = 0.0;
    let mut s = fight(&c, &["syn_grunt"]);
    sim::add_stress(&c, &mut s, 0, 100);
    assert!(s.has(0, flag::AFFLICTED) && !s.has(0, flag::VIRTUOUS));
    assert_eq!(s.stress[0], 100);
    // Forced virtue: stress set to 45, the others get the party relief.
    c.rules.virtue_chance = 1.0;
    let mut s = fight(&c, &["syn_grunt"]);
    s.stress[1] = 20;
    sim::add_stress(&c, &mut s, 0, 100);
    assert!(s.has(0, flag::VIRTUOUS) && !s.has(0, flag::AFFLICTED));
    assert_eq!(s.stress[0], c.rules.virtue_stress);
    assert_eq!(s.stress[1], 20 - c.rules.virtue_party_relief);
    assert_eq!(s.stress[2], 0, "relief never goes below zero");
}

#[test]
fn virtuous_hero_at_max_stress_loses_the_virtue_instead_of_a_heart_attack() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    s.flags[1] |= flag::VIRTUOUS;
    s.stress[1] = 190;
    let hp = s.hp[1];
    sim::add_stress(&c, &mut s, 1, 30);
    assert!(!s.has(1, flag::VIRTUOUS));
    assert_eq!(s.stress[1], c.rules.virtue_break_stress);
    assert_eq!(s.hp[1], hp, "no heart attack");
    assert!(!s.has(1, flag::DEATHS_DOOR | flag::HA_RECOVERY));
    // A virtuous hero already at Death's Door survives too.
    let mut s = fight(&c, &["syn_grunt"]);
    s.flags[1] |= flag::VIRTUOUS | flag::DEATHS_DOOR;
    s.hp[1] = 0;
    s.stress[1] = 199;
    sim::add_stress(&c, &mut s, 1, 5);
    assert!(s.occupied(1) && s.stress[1] == 0);
}

#[test]
fn stress_resolve_check_and_heart_attack() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    s.stress[2] = 150;
    s.flags[2] |= flag::AFFLICTED;
    sim::add_stress(&c, &mut s, 2, 80);
    assert!(s.has(2, flag::DEATHS_DOOR) && s.hp[2] == 0);
    assert_eq!(s.stress[2], c.rules.heart_attack_stress);
    s.stress[2] = 199;
    sim::add_stress(&c, &mut s, 2, 5);
    assert!(!s.occupied(2), "second heart attack at Death's Door kills");
    // Stress relief never goes below zero.
    sim::add_stress(&c, &mut s, 0, -500);
    assert_eq!(s.stress[0], 0);
}

#[test]
fn summon_needs_room_and_waits_a_round() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_summoner"]);
    let grunt = c.monster("syn_grunt").unwrap();
    assert!(sim::spawn_monster(&c, &mut s, grunt));
    let new = s.line[1][1] as usize;
    assert!(s.has(new, flag::SPAWNED));
    for _ in 0..2 {
        assert!(sim::spawn_monster(&c, &mut s, grunt));
    }
    assert!(!sim::spawn_monster(&c, &mut s, grunt), "four ranks used");
}

#[test]
fn mask_always_has_pass_and_area_skills_use_index_zero() {
    let c = synthetic::content();
    let cs = compile(&c, &synthetic::scenarios()[0], true).unwrap();
    for seed in 0..50 {
        let s = cs.spawn(&c, Seed::single(seed));
        if s.outcome != Outcome::Ongoing {
            continue;
        }
        let m = action::mask(&c, &s);
        assert!(m & (1 << PASS) != 0 && m & (1 << RETREAT) != 0);
        let actor = s.actor as usize;
        for e in 0..4 {
            let sk = &c.skills[s.skills[actor][e] as usize];
            let bits = (m >> (e * 4)) & 0xf;
            if sk.area || sk.side == Side::SelfOnly {
                assert!(bits <= 1, "area/self skill uses index 0 only");
            }
        }
        // Heroes of size 1 never move to their own rank.
        let own = s.rank_of(actor);
        assert_eq!(m & (1 << (MOVE_BASE + own - 1)), 0);
    }
}

#[test]
fn monster_cooldown_blocks_reuse() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_summoner"]);
    s.round = 1;
    let entry = 0; // "call", cooldown 3
    assert_ne!(sim::skill_target_mask(&c, &s, 4, entry), 0);
    sim::use_skill(&c, &mut s, 4, entry, 4);
    assert_eq!(sim::skill_target_mask(&c, &s, 4, entry), 0);
    s.round = 4;
    assert_ne!(sim::skill_target_mask(&c, &s, 4, entry), 0);
}

#[test]
fn guard_redirects_single_target_attacks() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    s.guard_by[1] = 0;
    s.guard_rounds[1] = 2;
    s.actor = NO_SLOT;
    // Monster "club" (entry 0) aimed at the rogue (slot 1) hits the guard.
    let hp = (s.hp[0], s.hp[1]);
    for _ in 0..4 {
        sim::use_skill(&c, &mut s, 4, 0, 1);
    }
    assert_eq!(s.hp[1], hp.1);
    assert!(s.hp[0] < hp.0 || s.has(0, flag::DEATHS_DOOR));
}

#[test]
fn summoned_unit_waits_for_the_next_round() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_summoner"]);
    s.round = 1;
    // A queue that still names a freed monster slot.
    let free = 5;
    s.queue[0] = free as u8;
    s.queue_len = 1;
    s.queue_pos = 0;
    assert!(sim::spawn_monster(
        &c,
        &mut s,
        c.monster("syn_grunt").unwrap()
    ));
    assert!(s.occupied(free) && s.has(free, flag::SPAWNED));
    sim::advance(&c, &mut s);
    assert!(
        s.round >= 2,
        "the stale entry was skipped and a new round began"
    );
    assert!(!s.has(free, flag::SPAWNED));
    assert!(s.queue[..s.queue_len as usize].contains(&(free as u8)));
}

// ------------------------------------------------------------- riposte ----

/// Guard (slot 0) with riposte up; `miss_streak[0]` is a sentinel that any
/// riposte roll (hit resets it, miss increments it) changes.
fn riposte_ready(c: &Content, monsters: &[&str]) -> BattleState {
    let mut s = fight(c, monsters);
    s.riposte[0] = 2;
    s.miss_streak[0] = 5;
    s
}

fn skill_of(s: &BattleState, slot: usize, entry: usize) -> usize {
    s.skills[slot][entry] as usize
}

#[test]
fn damaging_attacks_are_riposted_even_when_dodged() {
    let c = synthetic::content();
    for _ in 0..20 {
        let mut s = riposte_ready(&c, &["syn_grunt"]);
        sim::use_skill(&c, &mut s, 4, 0, 0); // club on the guard
        assert_ne!(s.miss_streak[0], 5, "riposte rolled");
    }
}

#[test]
fn stunned_units_do_not_riposte() {
    let c = synthetic::content();
    let mut s = riposte_ready(&c, &["syn_grunt"]);
    s.flags[0] |= flag::STUNNED;
    sim::use_skill(&c, &mut s, 4, 0, 0);
    assert_eq!(s.miss_streak[0], 5, "no riposte while stunned");
}

#[test]
fn non_damaging_attacks_do_not_trigger_riposte() {
    let mut c = synthetic::content();
    let s0 = riposte_ready(&c, &["syn_grunt"]);
    let club = skill_of(&s0, 4, 0);
    c.skills[club].dmg = Some((0, 0));
    let mut s = s0;
    sim::use_skill(&c, &mut s, 4, 0, 0);
    assert_eq!(
        s.miss_streak[0], 5,
        "no riposte against a zero-damage attack"
    );
}

#[test]
fn riposte_resolves_before_the_attacks_on_hit_effects() {
    let mut c = synthetic::content();
    // A slam that always hits and always stuns: the riposte still happens,
    // because it resolves before the stun lands.
    let s0 = riposte_ready(&c, &["syn_brute"]);
    let slam = skill_of(&s0, 4, 0);
    c.skills[slam].atk = 5.0;
    let stun = c.effects.iter().position(|e| e.name == "Syn Stun").unwrap();
    c.effects[stun].chance = 5.0;
    let mut s = s0;
    sim::use_skill(&c, &mut s, 4, 0, 0);
    assert!(s.has(0, flag::STUNNED));
    assert_ne!(s.miss_streak[0], 5, "riposte before the stun");

    // A riposte that kills the attacker stops its on-hit effects (the hex
    // stress effect never lands).
    let mut c = synthetic::content();
    let mut s = riposte_ready(&c, &["syn_caster"]);
    let hex = skill_of(&s, 4, 0);
    c.skills[hex].atk = 5.0;
    c.skills[hex].crit_valid = false;
    let rip = c.heroes[s.class[0] as usize].riposte as usize;
    c.skills[rip].atk = 5.0;
    s.hp[4] = 1;
    sim::use_skill(&c, &mut s, 4, 0, 0);
    assert!(!s.active(4), "the riposte killed the caster");
    assert_eq!(s.stress[0], 0, "no stress from the hex");
}

// ----------------------------------------------------------- durations ----

#[test]
fn guard_with_duration_one_redirects_the_next_enemy_attack() {
    for tick in [crate::DurationTick::TurnStart, crate::DurationTick::TurnEnd] {
        let mut c = synthetic::content();
        c.rules.duration_tick = tick;
        let g = c
            .effects
            .iter()
            .position(|e| e.name == "Syn Guard")
            .unwrap();
        c.effects[g].ops[0] = crate::content::Op::Guard { rounds: 1 };
        let mut s = fight(&c, &["syn_grunt"]);
        s.actor = 0;
        s.round = 1;
        // "cover" (entry 2) on the rogue at rank 2 (target index 1).
        let a = 2 * 4 + 1;
        assert_ne!(action::mask(&c, &s) & (1 << a), 0);
        action::apply(&c, &mut s, a).unwrap();
        let club = s.skills[4][0];
        let (t, n) = sim::targets(&c, &s, 4, club, 1);
        if tick == crate::DurationTick::TurnStart {
            assert_eq!((s.guard_by[1], s.guard_rounds[1]), (0, 1));
            assert_eq!((t[0], n), (0, 1), "the guard takes the hit");
            // It expires when the guard's next turn starts.
            sim::tick_durations(&mut s, 0);
            assert_eq!(s.guard_by[1], NO_SLOT);
        } else {
            // v0 rule kept behind the switch: gone in the same turn.
            assert_eq!(s.guard_by[1], NO_SLOT);
            assert_eq!((t[0], n), (1, 1));
        }
    }
}

#[test]
fn self_applied_riposte_survives_its_own_turn() {
    let mut c = synthetic::content();
    let r = c
        .effects
        .iter()
        .position(|e| e.name == "Syn Riposte")
        .unwrap();
    c.effects[r].ops[0] = crate::content::Op::Riposte { rounds: 1 };
    let mut s = fight(&c, &["syn_grunt"]);
    s.actor = 2; // archer, "parry" is entry 3 (self skill, index 0)
    s.round = 1;
    action::apply(&c, &mut s, 3 * 4).unwrap();
    assert_eq!(s.riposte[2], 1, "still up for the enemies' turns");
    sim::tick_durations(&mut s, 2);
    assert_eq!(s.riposte[2], 0);
}

#[test]
fn durations_tick_when_the_owner_starts_its_turn() {
    let (mut c, _) = (synthetic::content(), ());
    c.rules.allow_retreat = false;
    let cs = compile(&c, &synthetic::scenarios()[0], true).unwrap();
    let reward = crate::DefaultReward::default();
    for seed in 0..20 {
        let mut s = cs.spawn(&c, Seed::single(seed));
        let me = s.actor as usize;
        s.mark[me] = 1;
        // The mark survives the owner's own turn ...
        let mut t = s;
        action::apply(&c, &mut t, PASS).unwrap();
        assert_eq!(t.mark[me], 1);
        // ... and is gone when the owner's next turn starts.
        while !s.outcome.is_over() {
            crate::step(&c, &mut s, PASS, &reward).unwrap();
            if s.actor as usize == me {
                assert_eq!(s.mark[me], 0, "seed {seed}");
                break;
            }
        }
    }
}

// ------------------------------------------------------- rule switches ----

#[test]
fn damage_rounding_is_a_switch() {
    let mut c = synthetic::content();
    assert_eq!(c.rules.damage_rounding, crate::DamageRounding::Nearest);
    assert_eq!(sim::final_damage(&c.rules, 10.0, 0.75), 8);
    c.rules.damage_rounding = crate::DamageRounding::Floor;
    assert_eq!(sim::final_damage(&c.rules, 10.0, 0.75), 7);
    // f32 noise does not lose a point under Floor.
    assert_eq!(sim::final_damage(&c.rules, 10.0, 1.0 - 0.2), 8);
    c.rules.min_damage = 0;
    assert_eq!(sim::final_damage(&c.rules, 1.0, 0.9), 0);
}

#[test]
fn retreat_is_a_per_fight_flag() {
    let c = synthetic::content();
    let mut sc = synthetic::scenarios().remove(0);
    for allow in [true, false] {
        sc.allow_retreat = allow;
        let cs = compile(&c, &sc, true).unwrap();
        let s = cs.spawn(&c, Seed::single(1));
        assert!(s.outcome == Outcome::Ongoing);
        let m = action::mask(&c, &s);
        assert_eq!(m & (1 << RETREAT) != 0, allow);
        assert_ne!(m & (1 << PASS), 0);
        if !allow {
            let mut t = s;
            assert!(action::apply(&c, &mut t, RETREAT).is_err());
        }
    }
}

#[test]
fn round_cap_near_u16_max_is_rejected() {
    let c = synthetic::content();
    let mut sc = synthetic::scenarios().remove(0);
    sc.max_rounds = Some(u16::MAX);
    assert!(matches!(
        compile(&c, &sc, true),
        Err(crate::ScenarioError::BadShape(_))
    ));
}

#[test]
fn action_targets_match_resolution_including_guard() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt", "syn_caster"]);
    s.actor = 0;
    s.round = 1;
    // Caster (slot 5) guarded by the grunt (slot 4): "strike" at rank 2
    // (action 1) hits the grunt.
    s.guard_by[5] = 4;
    s.guard_rounds[5] = 2;
    let (t, n) = action::action_targets(&c, &s, 1);
    assert_eq!((t[0], n), (4, 1));
    let skill = s.skills[0][0];
    assert_eq!(sim::targets(&c, &s, 0, skill, 5), (t, n));
    // Non-skill actions have no targets.
    assert_eq!(action::action_targets(&c, &s, PASS).1, 0);
}

fn trinket_content() -> Content {
    let mut g = synthetic::game_data();
    let mut d = dd_data::Diagnostics::new();
    let buffs = r#"{"buffs": [
     {"id": "t_hp10", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.1, "rule_type": "always"},
     {"id": "t_hp05", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": 0.05, "rule_type": "always"}
    ]}"#;
    for b in dd_data::buffs::parse_buffs(buffs, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    let trinkets = r#"{"entries": [
     {"id": "t_ring", "buffs": ["t_hp10"], "hero_class_requirements": []},
     {"id": "t_charm", "buffs": ["t_hp05"], "hero_class_requirements": []},
     {"id": "t_broken", "buffs": 5, "hero_class_requirements": []},
     {"id": "t_noclass", "buffs": []}
    ]}"#;
    for t in dd_data::trinkets::parse_trinkets(trinkets, &mut d) {
        g.trinkets.insert(t.id.clone(), t);
    }
    let mut c = Content::from_game_data(&g, crate::SimRules::fallback());
    let i = c.hero("syn_guard").unwrap() as usize;
    c.heroes[i].armours[0].as_mut().unwrap().hp = 33;
    c
}

fn guard_scenario(
    c: &Content,
    trinkets: &[&str],
    level: Option<u8>,
) -> Result<crate::CompiledScenario, crate::ScenarioError> {
    let mut sc: Scenario = synthetic::scenarios().remove(0);
    sc.heroes[0].trinkets = trinkets.iter().map(|s| (*s).to_owned()).collect();
    sc.heroes[0].level = level;
    compile(c, &sc, false)
}

#[test]
fn trinket_max_hp_sums_and_rounds_to_nearest() {
    let c = trinket_content();
    assert_eq!(
        guard_scenario(&c, &[], Some(0)).unwrap().template.max_hp[0],
        33
    );
    // 33 x 1.1 = 36.3
    let one = guard_scenario(&c, &["t_ring"], Some(0)).unwrap();
    assert_eq!(one.template.max_hp[0], 36);
    // 33 x 1.15 = 37.95
    let two = guard_scenario(&c, &["t_ring", "t_charm"], Some(0)).unwrap();
    assert_eq!(two.template.max_hp[0], 38);
    assert!(two.report.unsupported.is_empty());
}

#[test]
fn more_than_two_trinkets_and_level_above_six_are_errors() {
    let c = trinket_content();
    assert!(matches!(
        guard_scenario(&c, &["t_ring", "t_charm", "t_ring"], Some(0)),
        Err(crate::ScenarioError::BadShape(_))
    ));
    assert!(matches!(
        guard_scenario(&c, &[], Some(7)),
        Err(crate::ScenarioError::BadShape(_))
    ));
}

#[test]
fn unknown_unreadable_and_unrestricted_trinkets_are_reported() {
    let c = trinket_content();
    for id in ["t_nope", "t_broken", "t_noclass"] {
        let r = guard_scenario(&c, &[id], Some(0)).unwrap().report;
        assert!(
            r.unsupported.iter().any(|u| u.contains(id)),
            "{id}: {:?}",
            r.unsupported
        );
    }
    // An unresolved trinket adds nothing to max HP.
    let s = guard_scenario(&c, &["t_broken"], Some(0)).unwrap().template;
    assert_eq!(s.max_hp[0], 33);
}

#[test]
fn resolve_level_adds_resistance_and_a_note_only_above_zero() {
    let c = trinket_content();
    let base = guard_scenario(&c, &[], Some(0)).unwrap();
    assert!(
        !base
            .report
            .approximated
            .iter()
            .any(|a| a.contains("growth"))
    );
    let l2 = guard_scenario(&c, &[], Some(2)).unwrap();
    let (r0, r2) = (base.template.stats[0].resist, l2.template.stats[0].resist);
    assert!((r2.stun - r0.stun - 0.2).abs() < 1e-5);
    assert!((r2.disease - r0.disease).abs() < 1e-6);
    assert!(l2.report.approximated.iter().any(|a| a.contains("growth")));
    let unknown = guard_scenario(&c, &[], None).unwrap();
    assert!(
        unknown
            .report
            .approximated
            .iter()
            .any(|a| a.contains("level unknown"))
    );
}
