//! Small invented content set for tests and benchmarks when no install is
//! present. Ids start with `syn_`; every number is made up and says nothing
//! about the real game. The text goes through the real `dd-data` parsers, so
//! the compile path is the same as for an install.

use dd_data::{Diagnostics, GameData};

use crate::content::Content;
use crate::rules::SimRules;
use crate::scenario::{HeroSpec, Scenario};

const GUARD: &str = r#"resistances: .stun 40% .poison 30% .bleed 30% .disease 20% .move 40% .debuff 30% .death_blow 60% .trap 10%
weapon: .name "syn_guard_w0" .atk 0% .dmg 6 11 .crit 4% .spd 1
weapon: .name "syn_guard_w1" .atk 2% .dmg 7 13 .crit 5% .spd 1
armour: .name "syn_guard_a0" .def 5% .prot 0 .hp 34 .spd 0
armour: .name "syn_guard_a1" .def 10% .prot 0 .hp 40 .spd 0
combat_skill: .id "strike" .level 0 .type "melee" .atk 85% .dmg 0% .crit 3% .launch 12 .target 12 .is_crit_valid True
combat_skill: .id "bash" .level 0 .type "melee" .atk 80% .dmg -40% .crit 1% .launch 12 .target 12 .is_crit_valid True .effect "Syn Stun"
combat_skill: .id "cover" .level 0 .type "ranged" .launch 12 .target @234 .effect "Syn Guard"
combat_skill: .id "rally" .level 0 .type "ranged" .launch 1234 .target ~@1234 .effect "Syn Stress Heal" .per_battle_limit 2
combat_move_skill: .id "move" .type "move" .move 1 1 .launch 4321
riposte_skill: .id "riposte1" .atk 70% .dmg -20% .crit 0%
deaths_door: .buffs syn_dd_acc syn_dd_spd .recovery_buffs syn_rec_acc .recovery_heart_attack_buffs syn_rec_acc
"#;

const HEALER: &str = r#"resistances: .stun 30% .poison 30% .bleed 30% .disease 30% .move 20% .debuff 30% .death_blow 60% .trap 10%
weapon: .name "syn_healer_w0" .atk 0% .dmg 4 8 .crit 1% .spd 4
armour: .name "syn_healer_a0" .def 5% .prot 0 .hp 24 .spd 0
combat_skill: .id "smite" .level 0 .type "melee" .atk 85% .dmg -25% .crit 1% .launch 234 .target 12 .is_crit_valid True
combat_skill: .id "mend" .level 0 .type "ranged" .heal 4 6 .launch 34 .target @1234
combat_skill: .id "purge" .level 0 .type "ranged" .launch 1234 .target ~@1234 .effect "Syn Cure"
combat_skill: .id "zap" .level 0 .type "ranged" .atk 90% .dmg -50% .crit 2% .launch 34 .target 34 .effect "Syn Blight"
combat_move_skill: .id "move" .type "move" .move 1 1 .launch 4321
deaths_door: .buffs syn_dd_acc .recovery_buffs syn_rec_acc
"#;

const ARCHER: &str = r#"resistances: .stun 30% .poison 40% .bleed 30% .disease 30% .move 20% .debuff 30% .death_blow 55% .trap 30%
weapon: .name "syn_archer_w0" .atk 0% .dmg 5 10 .crit 7% .spd 3
armour: .name "syn_archer_a0" .def 10% .prot 0 .hp 26 .spd 0
combat_skill: .id "shot" .level 0 .type "ranged" .atk 90% .dmg 0% .crit 6% .launch 34 .target 234 .is_crit_valid True
combat_skill: .id "flag" .level 0 .type "ranged" .atk 95% .dmg -80% .crit 0% .launch 234 .target 1234 .effect "Syn Mark" "Syn Debuff"
combat_skill: .id "volley" .level 0 .type "ranged" .atk 80% .dmg -50% .crit 1% .launch 34 .target ~34 .is_crit_valid True
combat_skill: .id "parry" .level 0 .type "melee" .launch 1234 .target .effect "Syn Riposte"
combat_move_skill: .id "move" .type "move" .move 1 1 .launch 4321
riposte_skill: .id "riposte1" .atk 80% .dmg -30% .crit 2%
deaths_door: .buffs syn_dd_acc .recovery_buffs syn_rec_acc
"#;

const ROGUE: &str = r#"resistances: .stun 30% .poison 30% .bleed 30% .disease 30% .move 30% .debuff 30% .death_blow 60% .trap 40%
weapon: .name "syn_rogue_w0" .atk 0% .dmg 5 9 .crit 5% .spd 5
armour: .name "syn_rogue_a0" .def 12% .prot 0 .hp 25 .spd 0
combat_skill: .id "cut" .level 0 .type "melee" .atk 85% .dmg 0% .crit 5% .launch 123 .target 12 .is_crit_valid True .effect "Syn Bleed"
combat_skill: .id "lunge" .level 0 .type "melee" .atk 90% .dmg 20% .crit 4% .launch 4 .target 123 .is_crit_valid True .move 0 2
combat_skill: .id "shove" .level 0 .type "melee" .atk 90% .dmg -60% .crit 0% .launch 12 .target 12 .effect "Syn Push"
combat_skill: .id "hook" .level 0 .type "ranged" .atk 90% .dmg -60% .crit 0% .launch 234 .target 34 .effect "Syn Pull"
combat_move_skill: .id "move" .type "move" .move 1 1 .launch 4321
"#;

const GRUNT: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 15 .def 7.5% .prot 0 .spd 3 .stun_resist 25% .poison_resist 20% .bleed_resist 20% .debuff_resist 15% .move_resist 20%
skill: .id "club" .type "melee" .atk 75% .dmg 3 6 .crit 6% .launch 12 .target 12 .is_crit_valid True
skill: .id "jab" .type "ranged" .atk 70% .dmg 2 4 .crit 3% .launch 1234 .target 1234 .is_crit_valid True
monster_brain: .id syn_grunt_brain
initiative: .number_of_turns_per_round 1
death_class: .monster_class_id syn_corpse
"#;

const CASTER: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 12 .def 10% .prot 0 .spd 6 .stun_resist 20% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 10%
skill: .id "hex" .type "ranged" .atk 80% .dmg 1 3 .crit 5% .launch 234 .target 1234 .is_crit_valid True .effect "Syn Horror"
skill: .id "patch" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .heal 2 4 .launch 1234 .target @1234
monster_brain: .id syn_caster_brain
initiative: .number_of_turns_per_round 1
death_class: .monster_class_id syn_corpse
"#;

const BRUTE: &str = r#"display: .size 2
enemy_type: .id synthetic
stats: .hp 40 .def 0% .prot 0.2 .spd 2 .stun_resist 50% .poison_resist 30% .bleed_resist 30% .debuff_resist 30% .move_resist 80%
skill: .id "slam" .type "melee" .atk 80% .dmg 4 8 .crit 5% .launch 12 .target ~12 .is_crit_valid True .effect "Syn Stun"
skill: .id "smash" .type "melee" .atk 85% .dmg 6 10 .crit 8% .launch 12 .target 1 .is_crit_valid True
monster_brain: .id syn_brute_brain
initiative: .number_of_turns_per_round 2
"#;

const SUMMONER: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 18 .def 5% .prot 0 .spd 4 .stun_resist 20% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 20%
skill: .id "call" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target .effect "Syn Summon"
skill: .id "poke" .type "ranged" .atk 75% .dmg 2 3 .crit 2% .launch 1234 .target 1234 .is_crit_valid True .effect "Syn Bleed"
monster_brain: .id syn_summoner_brain
initiative: .number_of_turns_per_round 1
"#;

const CORPSE: &str = r#"display: .size 1
enemy_type: .id corpse
stats: .hp 8 .def 0% .prot 0 .spd 0 .stun_resist 200% .poison_resist 200% .bleed_resist 200% .debuff_resist 200% .move_resist 0%
"#;

const EFFECTS: &str = r#"effect: .name "Syn Stun" .target "target" .chance 100% .stun 1 .on_hit true .on_miss false
effect: .name "Syn Bleed" .target "target" .chance 100% .dotBleed 2 .duration 3 .on_hit true
effect: .name "Syn Blight" .target "target" .chance 100% .dotPoison 3 .duration 3 .on_hit true
effect: .name "Syn Mark" .target "target" .chance 100% .tag 1 .keyStatus "tagged" .duration 3 .on_hit true
effect: .name "Syn Guard" .target "target" .chance 100% .guard 1 .duration 2
effect: .name "Syn Riposte" .target "performer" .chance 100% .riposte 1 .duration 2
effect: .name "Syn Push" .target "target" .chance 100% .push 1 .on_hit true
effect: .name "Syn Pull" .target "target" .chance 100% .pull 2 .on_hit true
effect: .name "Syn Horror" .target "target" .chance 100% .stress 8 .on_hit true
effect: .name "Syn Stress Heal" .target "target" .chance 100% .healstress 6
effect: .name "Syn Cure" .target "target" .chance 100% .cure 1
effect: .name "Syn Summon" .target "performer" .chance 100% .summon_monsters "syn_grunt" .summon_count 1
effect: .name "Syn Debuff" .target "target" .chance 100% .buff_ids syn_def_down .duration 2 .on_hit true
"#;

const BUFFS: &str = r#"{"buffs": [
 {"id": "syn_dd_acc", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": -0.1},
 {"id": "syn_dd_spd", "stat_type": "combat_stat_add", "stat_sub_type": "speed_rating", "amount": -3},
 {"id": "syn_rec_acc", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": -0.03},
 {"id": "syn_def_down", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": -0.1}
]}"#;

const BRAINS: &str = r#"{"monster_brains": [
 {"id": "syn_grunt_brain", "skill_cooldowns": [],
  "skill_selection_desires": [
   {"type": "specific_skill", "data": {"combat_skill_id": "club", "base_chance": 3}},
   {"type": "specific_skill", "data": {"combat_skill_id": "jab", "base_chance": 1}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]},
 {"id": "syn_caster_brain", "skill_cooldowns": [{"combat_skill_id": "patch", "amount": 2}],
  "skill_selection_desires": [
   {"type": "specific_skill", "data": {"combat_skill_id": "hex", "base_chance": 3}},
   {"type": "specific_skill", "data": {"combat_skill_id": "patch", "base_chance": 1}}],
  "target_selection_desires": [
   {"type": "random_target", "data": {"base_chance": 1}},
   {"type": "marked_target", "data": {"base_chance": 3}}]},
 {"id": "syn_brute_brain", "skill_cooldowns": [],
  "skill_selection_desires": [{"type": "random_skill", "data": {"base_chance": 1}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]},
 {"id": "syn_summoner_brain", "skill_cooldowns": [{"combat_skill_id": "call", "amount": 3}],
  "skill_selection_desires": [
   {"type": "specific_skill", "data": {"combat_skill_id": "call", "base_chance": 1}},
   {"type": "specific_skill", "data": {"combat_skill_id": "poke", "base_chance": 2}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]}
]}"#;

const RULES: &str = r#"{
 "consecutive_miss_reduction_acc_buff": 0.03,
 "passed_turn_stress_dmg": 2,
 "killing_blow_relief_chance": 0.5, "killing_blow_stress_relief": 2,
 "deaths_door_companion_stress_chance": 1.0, "deaths_door_companion_stress_dmg": 6,
 "deaths_door_self_stress_chance": 0.0, "deaths_door_self_stress_dmg": 0,
 "death_party_stress_chance": 1.0, "death_party_stress_damage": 12,
 "player_crit_multiplier_table": [{"value": 1.5}],
 "monster_crit_multiplier_table": [{"value": 1.5}],
 "monster_crit": {"stress_chance": 1.0, "stress_damage": 8, "companion_stress_chance": 0.5, "companion_stress_damage": 3},
 "player_crit": {"relief_chance": 1.0, "stress_relief": 3, "companion_relief_chance": 0.25, "companion_stress_relief": 2}
}"#;

/// The invented data as a [`GameData`] (no files involved).
pub fn game_data() -> GameData {
    let mut d = Diagnostics::new();
    let mut g = GameData::default();
    for (id, text) in [
        ("syn_guard", GUARD),
        ("syn_healer", HEALER),
        ("syn_archer", ARCHER),
        ("syn_rogue", ROGUE),
    ] {
        g.heroes
            .insert(id.into(), dd_data::hero::parse_hero(id, text, &mut d));
    }
    for (id, text) in [
        ("syn_grunt", GRUNT),
        ("syn_caster", CASTER),
        ("syn_brute", BRUTE),
        ("syn_summoner", SUMMONER),
        ("syn_corpse", CORPSE),
    ] {
        g.monsters
            .insert(id.into(), dd_data::monster::parse_monster(id, text, &mut d));
    }
    for e in dd_data::effects::parse_effects(EFFECTS, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
    for b in dd_data::buffs::parse_buffs(BUFFS, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    for b in dd_data::brains::parse_brains(BRAINS, &mut d) {
        g.brains.insert(b.id.clone(), b);
    }
    g.rules = dd_data::rules::parse_rules(RULES, &mut d);
    g
}

/// Compiled synthetic content with fallback rules.
pub fn content() -> Content {
    Content::from_game_data(&game_data(), SimRules::fallback())
}

/// A few fights over the synthetic content.
pub fn scenarios() -> Vec<Scenario> {
    let party = || {
        vec![
            HeroSpec::new("syn_guard", &["strike", "bash", "cover", "rally"]),
            HeroSpec::new("syn_rogue", &["cut", "lunge", "shove", "hook"]),
            HeroSpec::new("syn_archer", &["shot", "flag", "volley", "parry"]),
            HeroSpec::new("syn_healer", &["smite", "mend", "purge", "zap"]),
        ]
    };
    let fight = |m: &[&str]| Scenario {
        heroes: party(),
        monsters: m.iter().map(|s| (*s).to_owned()).collect(),
        max_rounds: None,
        allow_retreat: true,
    };
    vec![
        fight(&["syn_grunt", "syn_grunt", "syn_caster", "syn_caster"]),
        fight(&["syn_brute", "syn_caster", "syn_summoner"]),
        fight(&["syn_grunt", "syn_brute", "syn_caster"]),
        fight(&["syn_grunt", "syn_summoner", "syn_caster", "syn_grunt"]),
    ]
}
