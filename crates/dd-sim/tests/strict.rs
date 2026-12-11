//! Strict mode (D-031, review B-1 and M-4): everything that can enter a fight
//! is checked, and absent values are reported instead of read as defaults.

use dd_data::{Diagnostics, GameData};
use dd_sim::rules::DATA_RULE_KEYS;
use dd_sim::{Content, Scenario, ScenarioError, SimRules, compile, synthetic};

fn content_with(edit: impl FnOnce(&mut GameData)) -> Content {
    let mut g = synthetic::game_data();
    edit(&mut g);
    Content::from_game_data(&g, SimRules::fallback())
}

fn add_monster(g: &mut GameData, id: &str, text: &str) {
    let mut d = Diagnostics::new();
    g.monsters
        .insert(id.into(), dd_data::monster::parse_monster(id, text, &mut d));
}

fn set_effect(g: &mut GameData, text: &str) {
    let mut d = Diagnostics::new();
    for e in dd_data::effects::parse_effects(text, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
}

fn fight(monsters: &[&str]) -> Scenario {
    let mut sc = synthetic::scenarios().remove(0);
    sc.monsters = monsters.iter().map(|m| (*m).to_owned()).collect();
    sc
}

fn rejected(c: &Content, sc: &Scenario) -> Vec<String> {
    match compile(c, sc, true) {
        Err(ScenarioError::Unsupported(why)) => why,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

fn effect_reasons(c: &Content, name: &str) -> Vec<String> {
    c.effects
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("effect {name}"))
        .unsupported
        .clone()
}

fn monster_reasons(c: &Content, id: &str) -> Vec<String> {
    c.monsters[c.monster(id).expect("monster") as usize]
        .unsupported
        .clone()
}

const BAD_SPAWN: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 10 .def 0% .prot 0 .spd 1 .stun_resist 0% .poison_resist 0% .bleed_resist 0% .debuff_resist 0% .move_resist 0%
skill: .id "spray" .type "ranged" .atk 80% .dmg 1 2 .crit 0% .launch 1234 .target ?1234 .is_crit_valid True
initiative: .number_of_turns_per_round 1
"#;

#[test]
fn a_summon_with_an_unsupported_skill_rejects_the_summoner() {
    let c = content_with(|g| {
        add_monster(g, "syn_bad_spawn", BAD_SPAWN);
        set_effect(
            g,
            r#"effect: .name "Syn Summon" .target "performer" .chance 100% .summon_monsters "syn_bad_spawn" .summon_count 1"#,
        );
    });
    let why = rejected(&c, &fight(&["syn_summoner"]));
    assert!(
        why.iter()
            .any(|w| w.starts_with("summoned syn_bad_spawn/spray") && w.contains("random-target")),
        "{why:?}"
    );
    // Without the summoner the same content is fine.
    assert!(compile(&c, &fight(&["syn_grunt"]), true).is_ok());
}

#[test]
fn summon_counts_ranks_chances_and_limits_are_not_benign() {
    for extra in [
        ".summon_count 2",
        ".summon_count 1 .summon_ranks 4",
        ".summon_count 1 .summon_chances 0.5",
        ".summon_count 1 .summon_limits 2",
        "",
    ] {
        let text = format!(
            r#"effect: .name "Syn Summon" .target "performer" .chance 100% .summon_monsters "syn_grunt" {extra}"#
        );
        let c = content_with(|g| set_effect(g, &text));
        assert!(
            !effect_reasons(&c, "Syn Summon").is_empty(),
            "{extra} must be unsupported"
        );
        rejected(&c, &fight(&["syn_summoner"]));
    }
}

#[test]
fn monster_riposte_skills_are_unsupported() {
    let text = format!(
        "{}riposte_skill: .id \"counter\" .atk 80% .dmg 0% .crit 0%\n",
        BAD_SPAWN.replace(".target ?1234", ".target 1234")
    );
    let c = content_with(|g| add_monster(g, "syn_riposter", &text));
    let why = rejected(&c, &fight(&["syn_riposter"]));
    assert!(why.iter().any(|w| w.contains("monster riposte")), "{why:?}");
}

#[test]
fn missing_rules_json_rejects_until_allow_listed() {
    let mut c = content_with(|g| g.rules = None);
    assert_eq!(c.report.missing_rules, DATA_RULE_KEYS);
    assert!(c.report.fallback_rules.contains(&"combat_retreat_chance"));
    let sc = fight(&["syn_grunt"]);
    let why = rejected(&c, &sc);
    assert_eq!(why.len(), DATA_RULE_KEYS.len(), "{why:?}");
    c.allowed_missing_rules = DATA_RULE_KEYS.iter().map(|k| (*k).to_owned()).collect();
    let cs = compile(&c, &sc, true).expect("allow-listed");
    assert!(
        cs.report
            .approximated
            .iter()
            .any(|a| a.contains("combat_retreat_chance"))
    );
}

#[test]
fn incomplete_crit_stress_records_count_as_missing() {
    let c = content_with(|g| {
        let r = g.rules.as_mut().unwrap();
        r.monster_crit.as_mut().unwrap().companion_amount = None;
    });
    assert_eq!(c.report.missing_rules, ["monster_crit"]);
}

#[test]
fn effects_without_chance_amount_or_duration_are_unsupported() {
    let text = r#"effect: .name "Syn Stun" .target "target" .stun 1 .on_hit true"#;
    // Default rules: an absent `.chance` is the documented 100% (reported).
    let c = content_with(|g| set_effect(g, text));
    let stun = c.effects.iter().find(|e| e.name == "Syn Stun").unwrap();
    assert!(stun.unsupported.is_empty(), "{:?}", stun.unsupported);
    assert!(stun.approximated.iter().any(|a| a.contains("no .chance")));
    assert!((stun.chance - 1.0).abs() < 1e-6);
    // With the switch off, every case below is a strict rejection.
    let mut rules = SimRules::fallback();
    rules.absent_effect_chance = None;
    let mut g = synthetic::game_data();
    {
        let g = &mut g;
        set_effect(
            g,
            r#"effect: .name "Syn Stun" .target "target" .stun 1 .on_hit true
effect: .name "Syn Bleed" .target "target" .chance 100% .dotBleed .duration 3 .on_hit true
effect: .name "Syn Mark" .target "target" .chance 100% .tag 1 .duration -1 .on_hit true
effect: .name "Syn Guard" .target "target" .chance 100% .guard 1
effect: .name "Syn Debuff" .target "target" .chance 100% .buff_ids syn_def_down .duration 2 .buff_duration_type "quest_end""#,
        );
    }
    let c = Content::from_game_data(&g, rules);
    let has = |name: &str, what: &str| {
        let why = effect_reasons(&c, name);
        assert!(why.iter().any(|w| w.contains(what)), "{name}: {why:?}");
    };
    has("Syn Stun", "no .chance");
    has("Syn Bleed", "dotBleed without an integer value");
    has("Syn Mark", "duration -1");
    has("Syn Guard", "no .duration");
    has("Syn Debuff", "buff_duration_type");
    // The default party uses every one of them.
    rejected(&c, &fight(&["syn_grunt"]));
}

#[test]
fn monsters_with_absent_numbers_are_unsupported() {
    let c = content_with(|g| {
        let m = g.monsters.get_mut("syn_grunt").unwrap();
        let st = m.stats.as_mut().unwrap();
        st.prot = None;
        st.move_resist = None;
        m.number_of_turns_per_round = None;
        let b = g.brains.get_mut("syn_grunt_brain").unwrap();
        b.skill_selection_desires[0].data.base_chance = None;
        let b = g.brains.get_mut("syn_caster_brain").unwrap();
        b.skill_cooldowns[0].amount = None;
    });
    let why = monster_reasons(&c, "syn_grunt");
    for what in [
        "stats .prot missing",
        "stats .move_resist missing",
        "turns per round None",
        "without base_chance",
    ] {
        assert!(why.iter().any(|w| w.contains(what)), "{what}: {why:?}");
    }
    let why = monster_reasons(&c, "syn_caster");
    assert!(
        why.iter().any(|w| w.contains("cooldown of patch")),
        "{why:?}"
    );
}

#[test]
fn hero_levels_with_absent_numbers_are_missing_data() {
    let c = content_with(|g| {
        g.heroes.get_mut("syn_guard").unwrap().weapons[0].atk = None;
    });
    assert!(matches!(
        compile(&c, &fight(&["syn_grunt"]), true),
        Err(ScenarioError::MissingData(_))
    ));
    let c = content_with(|g| {
        let h = g.heroes.get_mut("syn_rogue").unwrap();
        h.resistances.as_mut().unwrap().bleed = None;
    });
    let why = rejected(&c, &fight(&["syn_grunt"]));
    assert!(
        why.iter().any(|w| w.contains("resistance bleed missing")),
        "{why:?}"
    );
}

#[test]
fn the_unmodified_synthetic_set_is_still_fully_supported() {
    let c = synthetic::content();
    assert!(c.report.missing_rules.is_empty(), "{:?}", c.report);
    for sc in synthetic::scenarios() {
        let cs = compile(&c, &sc, true).expect("strict");
        assert!(cs.report.unsupported.is_empty());
    }
}

#[test]
fn a_curio_result_type_label_does_not_reject_an_effect() {
    let c = content_with(|g| {
        set_effect(
            g,
            r#"effect: .name "Syn Labelled Stun" .target "target" .curio_result_type "negative" .chance 100% .stun 1 .on_hit true .on_miss false"#,
        );
        add_monster(
            g,
            "syn_labeller",
            &BAD_SPAWN.replace(
                ".target ?1234 .is_crit_valid True",
                ".target 1234 .is_crit_valid True .effect \"Syn Labelled Stun\"",
            ),
        );
    });
    assert!(effect_reasons(&c, "Syn Labelled Stun").is_empty());
}
