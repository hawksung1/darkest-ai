//! Compiling the `dd-data` fixture install (invented files shaped like the
//! real ones) and playing a fight on it.

use dd_sim::{
    Content, DefaultReward, HeroSpec, Outcome, Scenario, ScenarioError, ScriptedPolicy, Seed,
    SimRules, compile, step,
};

fn content() -> Content {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../dd-data/tests/fixtures/install_min"
    );
    let data = dd_data::load_dir(dir).expect("fixture loads");
    Content::from_game_data(&data, SimRules::fallback())
}

#[test]
fn fixture_rules_override_fallbacks() {
    let c = content();
    assert_eq!(c.rules.passed_turn_stress, 3);
    assert_eq!(c.rules.monster_crit_stress.0.amount, 10);
    assert!((c.rules.retreat_chance - 0.7).abs() < 1e-6);
    assert!(
        c.report
            .missing_rules
            .contains(&"killing_blow_relief_chance")
    );
    assert_eq!(c.rules.kill_relief.amount, 0, "absent rule stays disabled");
}

#[test]
fn missing_rule_keys_and_dangling_corpses_are_rejected_in_strict_mode() {
    let c = content();
    let sc = Scenario {
        heroes: vec![HeroSpec::new(
            "test_knight",
            &["smash", "sweep", "mend", "brace"],
        )],
        monsters: vec!["test_bone_A".into(), "test_bone_B".into()],
        max_rounds: Some(30),
        allow_retreat: true,
        torch: None,
    };
    // The fixture rules.json lacks the kill/Death's Door/death stress keys:
    // those rules would be off, so strict mode refuses (review B-1).
    match compile(&c, &sc, true) {
        Err(ScenarioError::Unsupported(why)) => {
            for k in [
                "deaths_door_companion_stress_dmg",
                "death_party_stress_damage",
                "killing_blow_stress_relief",
            ] {
                assert!(why.iter().any(|w| w.contains(k)), "{k}: {why:?}");
            }
            // test_bone_A names a corpse class that does not exist.
            assert!(
                why.iter()
                    .any(|w| w.contains("death_class test_corpse_A unknown")),
                "{why:?}"
            );
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

#[test]
fn supported_fixture_fight_runs_to_the_end() {
    let mut c = content();
    // Explicit allow-list: the user accepts these rules as switched off.
    c.allowed_missing_rules = c
        .report
        .missing_rules
        .iter()
        .map(|k| (*k).to_owned())
        .collect();
    let sc = Scenario {
        heroes: vec![HeroSpec::new(
            "test_knight",
            &["smash", "sweep", "mend", "brace"],
        )],
        monsters: vec!["test_bone_B".into(), "test_bone_B".into()],
        max_rounds: Some(30),
        allow_retreat: true,
        torch: None,
    };
    let cs = compile(&c, &sc, true).expect("strict compile");
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|a| a.contains("ally_alive") || a.contains("AllyAlive"))
    );
    // Fallback numbers are reported, never silent.
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|a| a.contains("heart attack")),
        "{:?}",
        cs.report.approximated
    );
    let reward = DefaultReward::default();
    for seed in 0..20 {
        let mut s = cs.spawn(&c, Seed::single(seed));
        while !s.outcome.is_over() {
            let a = ScriptedPolicy.act(&c, &s).unwrap();
            step(&c, &mut s, a, &reward).unwrap();
        }
        assert_ne!(s.outcome, Outcome::Ongoing);
    }
}

#[test]
fn boss_summons_with_rank_lists_are_unsupported() {
    let c = content();
    let summon = c
        .effects
        .iter()
        .find(|e| e.name == "Test Summon")
        .expect("fixture effect");
    // `summon_chances` is modelled (weighted table); ranks and limits not.
    for k in ["summon_ranks", "summon_limits"] {
        assert!(
            summon.unsupported.iter().any(|w| w.contains(k)),
            "{k}: {:?}",
            summon.unsupported
        );
    }
}

#[test]
fn unsupported_mechanics_are_rejected_in_strict_mode() {
    let c = content();
    // `lunge` targets `?1234`; `rally` has an unmodelled hp-range field.
    let sc = Scenario {
        heroes: vec![HeroSpec::new("test_knight", &["lunge", "rally"])],
        monsters: vec!["test_bone_A".into()],
        max_rounds: None,
        allow_retreat: true,
        torch: None,
    };
    match compile(&c, &sc, true) {
        Err(ScenarioError::Unsupported(why)) => {
            assert!(why.iter().any(|w| w.contains("random-target")), "{why:?}");
            assert!(
                why.iter()
                    .any(|w| w.contains("required_performer_hp_range")),
                "{why:?}"
            );
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
    assert!(
        compile(&c, &sc, false).is_ok(),
        "non-strict compiles and reports"
    );
    // Life-linked boss and hero modes are unsupported too.
    let boss = Scenario {
        heroes: vec![HeroSpec::new("test_knight", &["smash"])],
        monsters: vec!["test_boss_A".into()],
        max_rounds: None,
        allow_retreat: true,
        torch: None,
    };
    assert!(matches!(
        compile(&c, &boss, true),
        Err(ScenarioError::Unsupported(_))
    ));
    let mage = Scenario {
        heroes: vec![HeroSpec::new("test_mage", &["bolt"])],
        monsters: vec!["test_bone_A".into()],
        max_rounds: None,
        allow_retreat: true,
        torch: None,
    };
    assert!(matches!(
        compile(&c, &mage, true),
        Err(ScenarioError::Unsupported(_))
    ));
}

#[test]
fn unknown_ids_are_errors_not_defaults() {
    let c = content();
    let sc = Scenario {
        heroes: vec![HeroSpec::new("nobody", &[])],
        monsters: vec!["test_bone_A".into()],
        max_rounds: None,
        allow_retreat: true,
        torch: None,
    };
    assert!(matches!(
        compile(&c, &sc, false),
        Err(ScenarioError::UnknownHero(_))
    ));
    let sc = Scenario {
        heroes: vec![HeroSpec::new("test_knight", &["no_such_skill"])],
        monsters: vec!["test_bone_A".into()],
        max_rounds: None,
        allow_retreat: true,
        torch: None,
    };
    assert!(matches!(
        compile(&c, &sc, false),
        Err(ScenarioError::UnknownSkill(..))
    ));
}
