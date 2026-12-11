//! Mechanics added for real first-dungeon fights (design 5 and 11.1), on
//! the invented mechanics fixture (`synthetic::mechanics_*`).

use dd_data::{Diagnostics, GameData};
use dd_sim::content::{Cond, Op, StatKind};
use dd_sim::sim;
use dd_sim::state::{BattleState, NO_SLOT, PERMANENT, TORCH_UNKNOWN, flag};
use dd_sim::{
    Content, DefaultReward, Pcg32, Scenario, ScenarioError, Seed, SimRules, compile, mask,
    random_legal, step, synthetic,
};

fn content() -> Content {
    synthetic::mechanics_content()
}

fn content_with(rules: SimRules, edit: impl FnOnce(&mut GameData)) -> Content {
    let mut g = synthetic::mechanics_game_data();
    edit(&mut g);
    Content::from_game_data(&g, rules)
}

fn set_effect(g: &mut GameData, text: &str) {
    let mut d = Diagnostics::new();
    for e in dd_data::effects::parse_effects(text, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
}

fn effect(c: &Content, name: &str) -> u16 {
    c.effects
        .iter()
        .position(|e| e.name == name)
        .unwrap_or_else(|| panic!("effect {name}")) as u16
}

fn scenario(i: usize) -> Scenario {
    synthetic::mechanics_scenarios().remove(i)
}

/// Template of a fight (heroes 0-3, monsters from slot 4 in list order).
fn state(c: &Content, monsters: &[&str]) -> BattleState {
    let mut sc = scenario(0);
    sc.monsters = monsters.iter().map(|m| (*m).to_owned()).collect();
    compile(c, &sc, true).expect("compiles").template
}

fn skill_of(c: &Content, s: &BattleState, slot: usize, id: &str) -> (usize, u16) {
    (0..8)
        .find_map(|e| {
            let k = s.skills[slot][e];
            (k != dd_sim::content::NONE16 && c.skills[k as usize].id == id).then_some((e, k))
        })
        .unwrap_or_else(|| panic!("skill {id}"))
}

#[test]
fn mechanics_fixture_compiles_in_strict_mode() {
    let c = content();
    for sc in synthetic::mechanics_scenarios() {
        let cs = compile(&c, &sc, true).expect("strict compile");
        let a = &cs.report.approximated;
        assert!(
            a.iter().any(|x| x.contains("darkness.range_table")),
            "{a:?}"
        );
        assert!(a.iter().any(|x| x.contains("buff lasts 3 rounds")), "{a:?}");
    }
    // The lord is in fight 0, so the imp's life link is reported there.
    let cs = compile(&c, &scenario(0), true).unwrap();
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|x| x.contains("syn_imp: life link")),
        "{:?}",
        cs.report.approximated
    );
}

#[test]
fn conditional_damage_bonus_applies_only_against_the_named_type() {
    let c = content();
    let s = state(&c, &["syn_ghost", "syn_imp"]);
    let (_, hallow) = skill_of(&c, &s, 1, "hallow");
    let vs_unholy = sim::damage_range(&c, &s, 1, hallow, 4).unwrap();
    let vs_beast = sim::damage_range(&c, &s, 1, hallow, 5).unwrap();
    // Weapon 5-9, +50% vs the unholy ghost only.
    assert!((vs_beast.0 - 5.0).abs() < 1e-4 && (vs_beast.1 - 9.0).abs() < 1e-4);
    assert!((vs_unholy.0 - 7.5).abs() < 1e-4 && (vs_unholy.1 - 13.5).abs() < 1e-4);
    // The bonus effect is never applied as a lasting buff.
    let e = &c.effects[effect(&c, "Syn Hallow Bonus") as usize];
    assert!(matches!(e.bonus, Some(Cond::MonsterType(_))));
    let mut s2 = s;
    sim::use_skill(&c, &mut s2, 1, skill_of(&c, &s, 1, "hallow").0, 4);
    assert_eq!(s2.buff_sum(1, StatKind::DmgLow), 0.0);
    // Forced non-crit hits on the ghost (PROT 10%): the HP loss lies in the
    // bonus range (8-14 rolled, x0.9, rounded: 7-13) and goes above the
    // 5-9 range's maximum of 8 for some seed (review test note).
    let mut c2 = c.clone();
    c2.skills[hallow as usize].crit_valid = false;
    let mut above = false;
    for seed in 0..60 {
        let mut t = s;
        t.rng = dd_sim::rng::Streams::from_seed(Seed::single(seed));
        t.stats[4].dodge = -10.0;
        t.hp[4] = 999;
        sim::use_skill(&c2, &mut t, 1, skill_of(&c2, &s, 1, "hallow").0, 4);
        let loss = 999 - t.hp[4];
        assert!((7..=13).contains(&loss), "seed {seed}: {loss}");
        above |= loss > 8;
    }
    assert!(above);
}

#[test]
fn marked_bonus_changes_hit_and_crit_of_that_attack() {
    let c = content();
    let mut s = state(&c, &["syn_imp", "syn_lord"]);
    let (_, pin) = skill_of(&c, &s, 1, "pin");
    // A high dodge keeps both chances clear of the ceiling, so the +10
    // accuracy shows (review test note).
    s.stats[4].dodge = 0.5;
    let hit0 = sim::hit_chance(&c, &s, 1, pin, 4);
    let crit0 = sim::crit_chance(&c, &s, 1, pin, 4);
    s.mark[4] = 2;
    let hit1 = sim::hit_chance(&c, &s, 1, pin, 4);
    let crit1 = sim::crit_chance(&c, &s, 1, pin, 4);
    assert!(hit0 + 0.10 < c.rules.hit_ceiling, "{hit0}");
    assert!((hit1 - hit0 - 0.10).abs() < 1e-4, "{hit0} {hit1}");
    assert!((crit1 - crit0 - 0.20).abs() < 1e-4);
    // Another unit, not marked: no bonus.
    assert!((sim::crit_chance(&c, &s, 1, pin, 5) - crit0).abs() < 1e-6);
}

#[test]
fn stat_keys_become_buffs_and_absent_duration_uses_the_switch() {
    let c = content();
    let e = &c.effects[effect(&c, "Syn Acc Down") as usize];
    assert!(e.unsupported.is_empty(), "{:?}", e.unsupported);
    match e.ops[0] {
        Op::Buff { delta, rounds } => {
            assert_eq!(delta.stat, StatKind::Acc);
            assert!((delta.amount + 0.10).abs() < 1e-6);
            assert_eq!(rounds, 3);
        }
        other => panic!("{other:?}"),
    }
    let haste = &c.effects[effect(&c, "Syn Haste") as usize];
    assert!(
        matches!(haste.ops[0], Op::Buff { delta, rounds: 2 } if delta.stat == StatKind::Spd && (delta.amount - 3.0).abs() < 1e-6)
    );
    // Switch off: the absent duration is a strict rejection again.
    let mut r = SimRules::fallback();
    r.default_buff_duration = None;
    let c2 = content_with(r, |_| {});
    let e2 = &c2.effects[effect(&c2, "Syn Acc Down") as usize];
    assert!(e2.unsupported.iter().any(|w| w.contains("no .duration")));
    match compile(&c2, &scenario(0), true) {
        Err(ScenarioError::Unsupported(why)) => {
            assert!(why.iter().any(|w| w.contains("Syn Acc Down")), "{why:?}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn crit_received_and_resistance_buffs_change_the_rolls() {
    let c = content();
    let mut s = state(&c, &["syn_imp"]);
    let (_, shot) = skill_of(&c, &s, 2, "shot");
    let before = sim::crit_chance(&c, &s, 2, shot, 4);
    let bleed_before = sim::resist_of(&c, &s, 4, dd_sim::content::ResistKind::Bleed);
    // Force the debuffs on: no debuff resist roll can fail at chance >= 2.
    let mut c2 = c.clone();
    for name in ["Syn Exposed", "Syn Bleed Weak"] {
        let i = effect(&c2, name) as usize;
        c2.effects[i].chance = 5.0;
        sim::apply_effect(&c2, &mut s, 1, 4, i as u16);
    }
    let after = sim::crit_chance(&c2, &s, 2, shot, 4);
    assert!((after - before - 0.10).abs() < 1e-5, "{before} {after}");
    let bleed_after = sim::resist_of(&c2, &s, 4, dd_sim::content::ResistKind::Bleed);
    assert!((bleed_before - bleed_after - 0.20).abs() < 1e-5);
}

#[test]
fn torch_changes_are_clamped_and_unknown_stays_unknown() {
    let c = content();
    let mut s = state(&c, &["syn_imp"]);
    let light = effect(&c, "Syn Light");
    let dark = effect(&c, "Syn Dark");
    assert_eq!(s.torch, 60);
    sim::apply_effect(&c, &mut s, 1, 1, light);
    assert_eq!(s.torch, 70);
    for _ in 0..10 {
        sim::apply_effect(&c, &mut s, 1, 1, light);
    }
    assert_eq!(s.torch, 100);
    for _ in 0..10 {
        sim::apply_effect(&c, &mut s, 4, 4, dark);
    }
    assert_eq!(s.torch, 0);
    let mut u = compile(&c, &scenario(2), true).unwrap().template;
    assert_eq!(u.torch, TORCH_UNKNOWN);
    sim::apply_effect(&c, &mut u, 1, 1, light);
    assert_eq!(u.torch, TORCH_UNKNOWN);
    // A torch skill used by the hero changes the level once per use.
    let mut s = state(&c, &["syn_imp"]);
    let (entry, _) = skill_of(&c, &s, 1, "glow");
    sim::use_skill(&c, &mut s, 1, entry, NO_SLOT as usize);
    assert_eq!(s.torch, 70);
}

#[test]
fn horror_ticks_stress_and_battle_long_debuffs_never_expire() {
    let mut c = content();
    let mut s = state(&c, &["syn_ghost"]);
    let wail = effect(&c, "Syn Wail");
    let doom = effect(&c, "Syn Doom");
    // No resistance roll may fail here.
    c.effects[doom as usize].chance = 5.0;
    sim::apply_effect(&c, &mut s, 4, 0, wail);
    sim::apply_effect(&c, &mut s, 4, 0, doom);
    let b = s.buffs[0]
        .iter()
        .flatten()
        .find(|b| b.stat == StatKind::StressMult);
    assert_eq!(b.map(|b| b.rounds), Some(PERMANENT));
    for _ in 0..10 {
        sim::tick_durations(&mut s, 0);
    }
    assert!(s.buff_sum(0, StatKind::StressMult) > 0.19);
    assert_eq!(s.horror[0][0].amount, 3);
    assert_eq!(s.horror[0][0].rounds, 3);
    // Switch off: `-1` is rejected again.
    let mut r = SimRules::fallback();
    r.negative_duration_is_battle = false;
    let c2 = content_with(r, |_| {});
    let e = &c2.effects[effect(&c2, "Syn Doom") as usize];
    assert!(e.unsupported.iter().any(|w| w.contains("duration -1")));
}

#[test]
fn horror_adds_stress_at_the_start_of_the_heros_turn() {
    let c = content();
    let cs = compile(&c, &scenario(0), true).unwrap();
    let wail = effect(&c, "Syn Wail");
    let mut seen = false;
    for seed in 0..40 {
        let mut s = cs.spawn(&c, Seed::single(seed));
        let Some(hero) = (s.actor != NO_SLOT).then_some(s.actor as usize) else {
            continue;
        };
        // Give the acting hero horror and pass; at its next turn start the
        // stress rises by exactly 3 (the stress multiplier is 0 here) unless
        // something else stressed it in between.
        sim::apply_effect(&c, &mut s, 4, hero, wail);
        let before = s.stress[hero];
        step(&c, &mut s, dd_sim::action::PASS, &DefaultReward::default()).unwrap();
        while !s.outcome.is_over() && s.actor as usize != hero {
            let a = random_legal(mask(&c, &s), &mut Pcg32::new(seed, 1)).unwrap();
            step(&c, &mut s, a, &DefaultReward::default()).unwrap();
        }
        if s.outcome.is_over() {
            continue;
        }
        // Passed-turn stress is 2 in the fixture rules.
        let gained = s.stress[hero] - before;
        if gained == 3 + c.rules.passed_turn_stress && s.horror[hero][0].rounds == 2 {
            seen = true;
            break;
        }
    }
    assert!(seen, "no seed showed a clean horror tick");
}

#[test]
fn diseases_last_the_battle_and_scale_max_hp() {
    let c = content();
    assert_eq!(c.diseases.len(), 2, "{:?}", c.diseases);
    let jitters = c.diseases.iter().find(|d| d.id == "syn_jitters").unwrap();
    // The camp-only buff is dropped, the stress-gated one kept.
    assert_eq!(jitters.deltas.len(), 1);
    assert_eq!(jitters.deltas[0].stress_above, Some(50));
    let mut s = state(&c, &["syn_ghost"]);
    // Ask for a specific disease (effects compile when a skill uses them,
    // so the fixture's `Syn Sick` is redefined).
    let with = |id: &str| {
        content_with(SimRules::fallback(), |g| {
            set_effect(
                g,
                &format!(
                    r#"effect: .name "Syn Sick" .target "target" .chance 500% .disease {id} .on_hit true"#
                ),
            );
        })
    };
    let ague = with("syn_ague");
    let jit = with("syn_jitters");
    let max0 = s.max_hp[0];
    sim::apply_effect(&ague, &mut s, 4, 0, effect(&ague, "Syn Sick"));
    assert_eq!(s.max_hp[0], (f32::from(max0) * 0.75).round() as i16);
    assert!(s.hp[0] <= s.max_hp[0]);
    assert!((s.buff_sum(0, StatKind::DmgLow) + 0.10).abs() < 1e-6);
    sim::apply_effect(&jit, &mut s, 4, 1, effect(&jit, "Syn Sick"));
    s.stress[1] = 40;
    assert_eq!(s.buff_sum(1, StatKind::Acc), 0.0);
    s.stress[1] = 60;
    assert!((s.buff_sum(1, StatKind::Acc) + 0.2).abs() < 1e-6);
    // Monsters never catch one.
    let before = s.buffs[4];
    sim::apply_effect(&ague, &mut s, 0, 4, effect(&ague, "Syn Sick"));
    assert_eq!(s.buffs[4], before);
}

#[test]
fn an_unmodelled_disease_rejects_disease_any() {
    let c = content_with(SimRules::fallback(), |g| {
        let mut d = Diagnostics::new();
        for b in dd_data::buffs::parse_buffs(
            r#"{"buffs": [{"id": "syn_odd", "stat_type": "scouting_chance", "stat_sub_type": "", "amount": 0.1, "rule_type": "always"}]}"#,
            &mut d,
        ) {
            g.buffs.insert(b.id.clone(), b);
        }
        for q in dd_data::quirks::parse_quirks(
            r#"{"quirks": [{"id": "syn_odd_pox", "is_disease": true, "buffs": ["syn_odd"], "random_chance": 1}]}"#,
            &mut d,
        ) {
            g.quirks.insert(q.id.clone(), q);
        }
    });
    let e = &c.effects[effect(&c, "Syn Sick") as usize];
    assert!(
        e.unsupported.iter().any(|w| w.contains("syn_odd_pox")),
        "{:?}",
        e.unsupported
    );
    assert!(matches!(
        compile(&c, &scenario(0), true),
        Err(ScenarioError::Unsupported(_))
    ));
}

#[test]
fn life_link_removes_linked_units_when_the_base_dies() {
    let c = content();
    let mut s = state(&c, &["syn_imp", "syn_lord", "syn_imp"]);
    assert!(s.active(4) && s.active(6));
    sim::apply_damage(&c, &mut s, 5, 999, 0, sim::KillCause::Hit);
    assert!(!s.occupied(5));
    assert!(!s.occupied(4) && !s.occupied(6), "linked imps removed");
    sim::check_end(&mut s);
    assert_eq!(s.outcome, dd_sim::Outcome::Victory);
    // Killing an imp first leaves the lord alone.
    let mut s = state(&c, &["syn_imp", "syn_lord"]);
    sim::apply_damage(&c, &mut s, 4, 999, 0, sim::KillCause::Hit);
    assert!(s.active(5));
    // Switch off: a fight where the link can trigger is rejected ...
    let mut r = SimRules::fallback();
    r.life_link = false;
    let c2 = content_with(r, |_| {});
    match compile(&c2, &scenario(0), true) {
        Err(ScenarioError::Unsupported(why)) => {
            assert!(why.iter().any(|w| w.contains("life link")), "{why:?}")
        }
        other => panic!("{other:?}"),
    }
    // ... and one without the base family is not affected by the link.
    let mut sc = scenario(0);
    sc.monsters = vec!["syn_imp".into(), "syn_ghost".into()];
    let cs = compile(&c2, &sc, true).expect("no base family, link inert");
    assert!(
        !cs.report
            .approximated
            .iter()
            .any(|x| x.contains("life link"))
    );
}

#[test]
fn weighted_summon_table_and_summoned_units_are_checked() {
    let c = content();
    let e = &c.effects[effect(&c, "Syn Call Pack") as usize];
    assert!(e.unsupported.is_empty(), "{:?}", e.unsupported);
    let Op::SummonTable(t) = e.ops[0] else {
        panic!("{:?}", e.ops[0])
    };
    let table = &c.summon_tables[t as usize];
    assert_eq!(table.len(), 2);
    assert!((table[0].1 - 2.0).abs() < 1e-6 && (table[1].1 - 1.0).abs() < 1e-6);
    // Both entries spawn over many draws, in about a 2:1 ratio.
    let imp = c.monster("syn_imp").unwrap();
    let mut counts = [0u32; 2];
    for seed in 0..600 {
        let mut s = state(&c, &["syn_lord"]);
        s.rng = dd_dim_seed(seed);
        sim::apply_effect(&c, &mut s, 4, 4, effect(&c, "Syn Call Pack"));
        let k = (5..8).find(|&x| s.occupied(x)).expect("spawned");
        counts[usize::from(s.class[k] != imp)] += 1;
    }
    assert!(counts[0] > 330 && counts[1] > 130, "{counts:?}");
    // The table is checked when a weight is missing.
    let c2 = content_with(SimRules::fallback(), |g| {
        set_effect(
            g,
            r#"effect: .name "Syn Call Pack" .target "performer" .chance 100% .summon_count 1 .summon_monsters syn_imp syn_grunt .summon_chances 2.0"#,
        );
    });
    let e2 = &c2.effects[effect(&c2, "Syn Call Pack") as usize];
    assert!(e2.unsupported.iter().any(|w| w.contains("summon_chances")));
}

fn dd_dim_seed(seed: u64) -> dd_sim::rng::Streams {
    dd_sim::rng::Streams::from_seed(Seed::single(seed))
}

#[test]
fn extra_targets_and_self_kill() {
    let c = content();
    let imp = c.monster("syn_imp").unwrap() as usize;
    assert_eq!(
        c.skills[c.monsters[imp].skills[0] as usize].extra_targets,
        1
    );
    let mut multi = 0;
    for seed in 0..200 {
        let mut s = state(&c, &["syn_imp"]);
        s.rng = dd_dim_seed(seed);
        // Make every attack hit so the count shows on the HP bars.
        for st in s.stats.iter_mut().take(4) {
            st.dodge = -5.0;
        }
        let hp0 = s.hp;
        sim::use_skill(&c, &mut s, 4, 0, 0);
        let hit = (0..4)
            .filter(|&h| s.hp[h] < hp0[h] || s.has(h, flag::DEATHS_DOOR))
            .count();
        assert!((1..=2).contains(&hit), "{hit}");
        multi += usize::from(hit == 2);
    }
    assert!((60..140).contains(&multi), "{multi} of 200 with chance 0.5");
    // `burst` kills its user after the attack.
    let mut s = state(&c, &["syn_imp", "syn_ghost"]);
    sim::use_skill(&c, &mut s, 4, 1, 0);
    assert!(!s.occupied(4));
    assert!(s.active(5));
}

#[test]
fn strict_mode_still_rejects_unknown_shapes() {
    for text in [
        // Condition on something that is not a performer stat bonus.
        r#"effect: .name "Syn Wail" .target "target" .chance 100% .keyStatus "tagged" .stun 1"#,
        // Unknown keyStatus.
        r#"effect: .name "Syn Wail" .target "performer" .chance 100% .keyStatus "hexed" .combat_stat_buff 1 .crit_chance_add 5%"#,
        // Conditional bonus with a chance roll.
        r#"effect: .name "Syn Wail" .target "performer" .chance 50% .keyStatus "tagged" .combat_stat_buff 1 .crit_chance_add 5%"#,
        // Unknown buff_type.
        r#"effect: .name "Syn Wail" .target "target" .chance 100% .buff_type scouting .buff_amount 5% .duration 2"#,
        // Global effect that is not a torch change.
        r#"effect: .name "Syn Wail" .target "global" .chance 100% .stress 5"#,
        // Horror without a duration.
        r#"effect: .name "Syn Wail" .target "target" .chance 100% .dotStress 3"#,
    ] {
        let c = content_with(SimRules::fallback(), |g| set_effect(g, text));
        let e = &c.effects[effect(&c, "Syn Wail") as usize];
        assert!(!e.unsupported.is_empty(), "{text}");
        assert!(
            matches!(
                compile(&c, &scenario(0), true),
                Err(ScenarioError::Unsupported(_))
            ),
            "{text}"
        );
    }
}
