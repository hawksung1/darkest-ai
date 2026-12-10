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
    assert_eq!(sim::final_damage(10.0, 0.8), 8);
    assert_eq!(sim::final_damage(0.2, 0.2), 1);
    assert_eq!(sim::final_damage(0.0, 1.0), 0);
    let c = synthetic::content();
    let s = fight(&c, &["syn_brute"]);
    let strike = s.skills[0][0];
    assert!((sim::prot_factor(&c, &s, strike, 4) - 0.8).abs() < 1e-6);
}

#[test]
fn deaths_door_deathblow_and_recovery() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    s.hp[1] = 3;
    sim::apply_damage(&c, &mut s, 1, 5, 4);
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
        sim::apply_damage(&c, &mut s, 1, 1, 4);
    }
    assert!(!s.occupied(1));
    assert_eq!(s.line_len[0], 3);
    assert!((0..3).all(|i| s.line[0][i] != 1));
}

#[test]
fn monster_death_leaves_corpse_and_victory_ignores_corpses() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt", "syn_caster"]);
    sim::apply_damage(&c, &mut s, 4, 100, 0);
    assert!(s.has(4, flag::CORPSE) && s.occupied(4));
    assert_eq!(s.hp[4], 8);
    assert_eq!(s.rank_of(4), 1);
    sim::apply_damage(&c, &mut s, 5, 100, 0);
    sim::check_end(&mut s);
    assert_eq!(s.outcome, Outcome::Victory);
    // Destroying a corpse removes it and shifts the line.
    let mut s = fight(&c, &["syn_grunt", "syn_caster"]);
    sim::apply_damage(&c, &mut s, 4, 100, 0);
    sim::apply_damage(&c, &mut s, 4, 100, 0);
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
fn stress_resolve_check_and_heart_attack() {
    let c = synthetic::content();
    let mut s = fight(&c, &["syn_grunt"]);
    sim::add_stress(&c, &mut s, 0, 100);
    assert!(s.has(0, flag::AFFLICTED) || s.has(0, flag::VIRTUOUS));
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
