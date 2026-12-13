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
effect: .name "Syn Mark" .target "target" .chance 100% .tag 1 .duration 3 .on_hit true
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
 "player_crit": {"relief_chance": 1.0, "stress_relief": 3, "companion_relief_chance": 0.25, "companion_stress_relief": 2},
 "darkness": {"lowest_excluded": true, "range_table": [
  {"range": {"lower": 50, "upper": 3.402823e+38}, "value": {"monster_attack_increase": 0, "monster_damage_increase": 0, "monster_crit_increase": 0, "player_crit_increase": 0, "player_def_increase": 3.0, "stress_damage_increase": 0, "stress_chance_increase": 0, "loot_increase_gold": 0}},
  {"range": {"lower": 0, "upper": 50}, "value": {"monster_attack_increase": 10.0, "monster_damage_increase": 20.0, "monster_crit_increase": 4.0, "player_crit_increase": 2.0, "player_def_increase": 0, "stress_damage_increase": 25.0, "stress_chance_increase": 5.0, "loot_increase_gold": 10.0}},
  {"range": {"lower": -3.402823e+38, "upper": 0}, "value": {"monster_attack_increase": 15.0, "monster_damage_increase": 30.0, "monster_crit_increase": 6.0, "player_crit_increase": 3.0, "player_def_increase": 0, "stress_damage_increase": 40.0, "stress_chance_increase": 10.0, "loot_increase_gold": 20.0}}
 ]}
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
        torch: None,
    };
    vec![
        fight(&["syn_grunt", "syn_grunt", "syn_caster", "syn_caster"]),
        fight(&["syn_brute", "syn_caster", "syn_summoner"]),
        fight(&["syn_grunt", "syn_brute", "syn_caster"]),
        fight(&["syn_grunt", "syn_summoner", "syn_caster", "syn_grunt"]),
    ]
}

// ------------------------------------------------- mechanics fixture ----
// A second invented set on top of the first, for the mechanics added for
// real first-dungeon fights (design 11.1): conditional attack bonuses,
// stat-key buffs with the default duration, crit received, torch changes,
// horror, battle-long debuffs, diseases, life links, weighted summons,
// extra targets, self-kill. Every id and number is invented.

const PRIEST: &str = r#"resistances: .stun 30% .poison 30% .bleed 30% .disease 30% .move 20% .debuff 30% .death_blow 60% .trap 10%
weapon: .name "syn_priest_w0" .atk 0% .dmg 5 9 .crit 3% .spd 2
armour: .name "syn_priest_a0" .def 5% .prot 0 .hp 28 .spd 0
combat_skill: .id "hallow" .level 0 .type "melee" .atk 85% .dmg 0% .crit 2% .launch 123 .target 12 .is_crit_valid True .effect "Syn Hallow Bonus"
combat_skill: .id "glow" .level 0 .type "ranged" .launch 1234 .target .effect "Syn Light"
combat_skill: .id "pin" .level 0 .type "ranged" .atk 90% .dmg -50% .crit 1% .launch 234 .target 1234 .is_crit_valid True .effect "Syn Acc Down" "Syn Exposed" "Syn Bleed Weak" "Syn Pin Marked"
combat_skill: .id "haste" .level 0 .type "ranged" .launch 1234 .target .effect "Syn Haste"
combat_skill: .id "ward" .level 0 .type "melee" .atk 0% .dmg 0% .crit 0% .self_target_valid false .launch 4321 .target @1234 .is_crit_valid True  .effect "Syn Clear Guard Performer" "Syn Clear Guard Target" "Syn Ward" "Syn Ward Self"
combat_move_skill: .id "move" .type "move" .move 1 1 .launch 4321
deaths_door: .buffs syn_dd_acc .recovery_buffs syn_rec_acc
"#;

const LORD: &str = r#"display: .size 1
enemy_type: .id syn_unholy
stats: .hp 20 .def 5% .prot 0 .spd 5 .stun_resist 30% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 30%
skill: .id "gloom" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target .effect "Syn Dark"
skill: .id "pack" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target .effect "Syn Call Pack"
skill: .id "lash" .type "ranged" .atk 80% .dmg 2 4 .crit 4% .launch 1234 .target 1234 .is_crit_valid True .effect "Syn Wail"
monster_brain: .id syn_lord_brain
initiative: .number_of_turns_per_round 1
"#;

const IMP: &str = r#"display: .size 1
enemy_type: .id syn_beast
stats: .hp 8 .def 10% .prot 0 .spd 6 .stun_resist 10% .poison_resist 10% .bleed_resist 10% .debuff_resist 10% .move_resist 10%
skill: .id "bite" .type "melee" .atk 80% .dmg 2 4 .crit 5% .launch 1234 .target 1234 .is_crit_valid True .effect "Syn Bite Marked" "Syn Sick" .extra_targets_count 1 .extra_targets_chance 0.5
skill: .id "burst" .type "ranged" .atk 85% .dmg 3 5 .crit 0% .launch 1234 .target ~123 .is_crit_valid False .effect "Syn Burst"
monster_brain: .id syn_imp_brain
initiative: .number_of_turns_per_round 1
life_link: .base_class "syn_lord"
"#;

const GHOST: &str = r#"display: .size 1
enemy_type: .id syn_unholy
enemy_type: .id syn_beast
stats: .hp 14 .def 15% .prot 0.1 .spd 4 .stun_resist 20% .poison_resist 50% .bleed_resist 50% .debuff_resist 20% .move_resist 20%
skill: .id "wail" .type "ranged" .atk 85% .dmg 1 3 .crit 3% .launch 1234 .target 1234 .is_crit_valid True .effect "Syn Wail" "Syn Doom" "Syn Sick"
skill: .id "drain" .type "melee" .atk 80% .dmg 2 5 .crit 5% .launch 12 .target 12 .is_crit_valid True .effect "Syn Drain Self"
monster_brain: .id syn_ghost_brain
initiative: .number_of_turns_per_round 1
"#;

// Shaped like the real guard monsters (octotank `octo_guard`), corpses
// (`corpse_A`: battle modifiers, `life_time`, `crit`) and a death class with
// `.is_valid_on_crit False` (review B-1, M-1); invented names and numbers.
const WARDEN: &str = r#"display: .size 1
enemy_type: .id syn_beast
stats: .hp 18 .def 5% .prot 0.2 .spd 3 .stun_resist 40% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 40%
skill: .id "shelter" .type "" .atk 0% .dmg 0 0 .crit 0%  .effect "Syn Clear Guard Performer" "Syn Clear Guard Target" "Syn Ward" "Syn Ward Self" .launch 4321 .target @4321 .self_target_valid False .is_crit_valid False
skill: .id "stab" .type "melee" .atk 80% .dmg 2 4 .crit 2%  .effect "Syn Stab Haste" "Syn Dark Hit" .launch 1234 .target 1234
personality: .prefskill -1
monster_brain: .id syn_ghost_brain
initiative: .number_of_turns_per_round 1
battle_modifier: .can_surprise True .can_be_surprised True .always_surprise False .always_be_surprised False .disabled_act_out_combat_start_turn_types retreat_from_combat .living_other_enemy_buffs syn_rally_dmg
death_class: .monster_class_id syn_husk .is_valid_on_crit False .type "corpse"
"#;

const HUSK: &str = r#"display: .size 1
enemy_type: .id "corpse"
stats: .hp 7 .def -20% .prot 0 .spd 0 .stun_resist 200% .poison_resist 0% .bleed_resist 0% .debuff_resist 200% .move_resist 200%
personality: .prefskill -1
initiative: .number_of_turns_per_round 0
battle_modifier: .can_surprise True .can_be_surprised True .always_surprise False .always_be_surprised False .can_be_random_target False .is_valid_friendly_target False .can_relieve_stress_from_killing_blow False .can_be_summon_rank True .does_count_as_monster_size_for_monster_brain False .does_count_as_guardable_for_monster_brain False .does_count_towards_stall_penalty False .can_relieve_stress_from_crit False  .can_be_missed False .can_be_guarded False
life_time: .alive_round_limit 3 .does_check_for_loot false
additional_effect: .is_valid_trinket_target false .is_valid_trinket_attacker false
crit: .is_valid_effects_target false
"#;

const MECH_EFFECTS: &str = r#"effect: .name "Syn Hallow Bonus" .target "performer" .chance 100% .monsterType "syn_unholy" .combat_stat_buff 1 .damage_low_multiply 50% .damage_high_multiply 50% .on_hit true .on_miss false
effect: .name "Syn Pin Marked" .target "performer" .chance 100% .keyStatus "tagged" .combat_stat_buff 1 .attack_rating_add 10% .crit_chance_add 20% .on_hit true .on_miss false
effect: .name "Syn Bite Marked" .target "performer" .chance 100% .keyStatus "tagged" .combat_stat_buff 1 .damage_low_multiply 100% .damage_high_multiply 100% .on_hit true .on_miss false
effect: .name "Syn Acc Down" .target "target" .chance 100% .combat_stat_buff 1 .attack_rating_add -10% .on_hit true .on_miss false
effect: .name "Syn Exposed" .target "target" .chance 100% .buff_type crit_received_chance .buff_amount 10% .duration 3 .on_hit true .on_miss false
effect: .name "Syn Bleed Weak" .target "target" .chance 100% .buff_ids syn_bleedres_down .duration 3 .on_hit true .on_miss false
effect: .name "Syn Haste" .target "performer" .chance 100% .combat_stat_buff 1 .speed_rating_add 3 .duration 2
effect: .name "Syn Drain Self" .target "performer" .chance 100% .combat_stat_buff 1 .protection_rating_add 10% .defense_rating_add 5% .on_hit true .on_miss true .queue true
effect: .name "Syn Light" .target "global" .chance 100% .torch_increase 10 .on_hit true .on_miss true .apply_once true
effect: .name "Syn Dark" .target "global" .chance 100% .torch_decrease 15 .on_hit true .on_miss true .apply_once true
effect: .name "Syn Wail" .target "target" .chance 100% .dotStress 3 .duration 3 .on_hit true .on_miss false .queue true
effect: .name "Syn Doom" .target "target" .chance 100% .buff_ids syn_stress_up .duration -1 .on_hit true .on_miss false
effect: .name "Syn Sick" .target "target" .chance 40% .disease any .on_hit true .on_miss false .crit_doesnt_apply_to_roll true
effect: .name "Syn Call Pack" .target "performer" .chance 100% .summon_count 1 .summon_can_spawn_loot false .summon_monsters syn_imp syn_grunt .summon_chances 2.0 1.0 .on_hit true .on_miss true .apply_once true
effect: .name "Syn Burst" .target "performer" .chance 100% .kill 1 .on_hit true .on_miss true .apply_once true .queue true
effect: .name "Syn Clear Guard Performer" .target "performer" .chance 100% .clearguarding 1 .clearguarded 1 .on_hit true .on_miss true .has_description false
effect: .name "Syn Clear Guard Target" .target "target" .chance 100% .clearguarding 1 .clearguarded 1 .on_hit true .on_miss true .has_description false
effect: .name "Syn Clear Guarded Target" .target "target" .chance 100% .clearguarded 1 .on_hit true .on_miss true
effect: .name "Syn Ward" .target "target" .curio_result_type "positive" .guard 1 .on_hit true .on_miss true .duration 2
effect: .name "Syn Ward Self" .target "performer" .chance 100% .combat_stat_buff 1 .protection_rating_add 20% .duration 3 .on_hit true .on_miss true .queue true
effect: .name "Syn Stab Haste" .target "performer" .curio_result_type "positive" .chance 100% .combat_stat_buff 1 .speed_rating_add 2 .on_hit true .on_miss false .queue true .apply_once true
effect: .name "Syn Dark Hit" .target "global" .chance 100% .torch_decrease 10 .on_hit true .on_miss false .apply_once true .queue true
"#;

const MECH_BUFFS: &str = r#"{"buffs": [
 {"id": "syn_stress_up", "stat_type": "stress_dmg_received_percent", "stat_sub_type": "", "amount": 0.2, "rule_type": "always"},
 {"id": "syn_bleedres_down", "stat_type": "resistance", "stat_sub_type": "bleed", "amount": -0.2, "rule_type": "always"},
 {"id": "syn_sick_dmg", "stat_type": "combat_stat_multiply", "stat_sub_type": "damage_low", "amount": -0.1, "rule_type": "always"},
 {"id": "syn_sick_hp", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": -0.25, "rule_type": "always"},
 {"id": "syn_jitter_acc", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": -0.2, "rule_type": "stress_above", "rule_data": {"float": 50, "string": ""}},
 {"id": "syn_camp_heal", "stat_type": "hp_heal_percent", "stat_sub_type": "", "amount": -0.2, "rule_type": "in_camp"},
 {"id": "syn_rally_dmg", "stat_type": "combat_stat_multiply", "stat_sub_type": "damage_low", "amount": 0.25, "rule_type": "always"}
]}"#;

const MECH_QUIRKS: &str = r#"{"quirks": [
 {"id": "syn_ague", "is_positive": false, "is_disease": true, "classification": "physical", "buffs": ["syn_sick_dmg", "syn_sick_hp"], "incompatible_quirks": [], "random_chance": 1},
 {"id": "syn_jitters", "is_positive": false, "is_disease": true, "classification": "mental", "buffs": ["syn_jitter_acc", "syn_camp_heal"], "incompatible_quirks": [], "random_chance": 3},
 {"id": "syn_brave", "is_positive": true, "is_disease": false, "classification": "mental", "buffs": [], "incompatible_quirks": [], "random_chance": 1}
]}"#;

const MECH_BRAINS: &str = r#"{"monster_brains": [
 {"id": "syn_lord_brain", "skill_cooldowns": [{"combat_skill_id": "pack", "amount": 2}],
  "skill_selection_desires": [{"type": "random_skill", "data": {"base_chance": 1}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]},
 {"id": "syn_imp_brain", "skill_cooldowns": [],
  "skill_selection_desires": [
   {"type": "specific_skill", "data": {"combat_skill_id": "bite", "base_chance": 4}},
   {"type": "specific_skill", "data": {"combat_skill_id": "burst", "base_chance": 1}}],
  "target_selection_desires": [
   {"type": "random_target", "data": {"base_chance": 1}},
   {"type": "marked_target", "data": {"base_chance": 2}}]},
 {"id": "syn_ghost_brain", "skill_cooldowns": [],
  "skill_selection_desires": [{"type": "random_skill", "data": {"base_chance": 1}}],
  "target_selection_desires": [{"type": "random_target", "data": {"base_chance": 1}}]}
]}"#;

/// The first invented set plus the mechanics fixture.
pub fn mechanics_game_data() -> GameData {
    let mut d = Diagnostics::new();
    let mut g = game_data();
    g.heroes.insert(
        "syn_priest".into(),
        dd_data::hero::parse_hero("syn_priest", PRIEST, &mut d),
    );
    for (id, text) in [
        ("syn_lord", LORD),
        ("syn_imp", IMP),
        ("syn_ghost", GHOST),
        ("syn_warden", WARDEN),
        ("syn_husk", HUSK),
    ] {
        let mut m = dd_data::monster::parse_monster(id, text, &mut d);
        // The loader takes the family from the folder name; set it here.
        m.family = Some(id.to_owned());
        g.monsters.insert(id.into(), m);
    }
    for e in dd_data::effects::parse_effects(MECH_EFFECTS, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
    for b in dd_data::buffs::parse_buffs(MECH_BUFFS, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    for q in dd_data::quirks::parse_quirks(MECH_QUIRKS, &mut d) {
        g.quirks.insert(q.id.clone(), q);
    }
    for b in dd_data::brains::parse_brains(MECH_BRAINS, &mut d) {
        g.brains.insert(b.id.clone(), b);
    }
    g
}

/// Compiled mechanics fixture with fallback rules.
pub fn mechanics_content() -> Content {
    Content::from_game_data(&mechanics_game_data(), SimRules::fallback())
}

/// Fights over the mechanics fixture (torch known, so torch skills act).
pub fn mechanics_scenarios() -> Vec<Scenario> {
    let party = || {
        vec![
            HeroSpec::new("syn_guard", &["strike", "bash", "cover", "rally"]),
            HeroSpec::new("syn_priest", &["hallow", "glow", "pin", "haste"]),
            HeroSpec::new("syn_archer", &["shot", "flag", "volley", "parry"]),
            HeroSpec::new("syn_healer", &["smite", "mend", "purge", "zap"]),
        ]
    };
    let fight = |m: &[&str], torch: Option<u8>| Scenario {
        heroes: party(),
        monsters: m.iter().map(|s| (*s).to_owned()).collect(),
        max_rounds: None,
        allow_retreat: true,
        torch,
    };
    vec![
        fight(&["syn_imp", "syn_lord", "syn_ghost"], Some(60)),
        fight(&["syn_ghost", "syn_imp", "syn_imp", "syn_lord"], Some(20)),
        fight(&["syn_ghost", "syn_grunt", "syn_caster"], None),
        fight(&["syn_warden", "syn_ghost", "syn_warden"], Some(40)),
    ]
}

// ------------------------------------------------------- supply items ----
// Invented `effect:` records in the shape the install's combat supplies have
// (named after the item id, flagged `.item`; format measured 2026-12-13, no
// value copied): used to test that item effects come from the loaded data.

const SUPPLY_EFFECTS: &str = r#"effect: .name "bandage" .target "target" .chance 100% .item true .cure_bleed true
effect: .name "antivenom" .target "target" .chance 100% .item true .cure_poison true
effect: .name "medicinal_herbs" .target "target" .chance 100% .item true .clear_debuff true
effect: .name "laudanum" .target "target" .chance 100% .item true .clear true
effect: .name "holy_water" .target "target" .chance 100% .item true .duration 4 .buff_ids "syn_holy_dodge"
effect: .name "dog_treats" .target "target" .chance 100% .item true .duration 3 .combat_stat_buff true .attack_rating_add 10% .damage_low_multiply 15% .damage_high_multiply 15%
effect: .name "spice" .target "target" .chance 100% .item true .sequential_use_effects "spice_0" "spice_1" "spice_2"
effect: .name "quinine" .target "target" .chance 50% .item true .cure_bleed true
effect: .name "mystery_salve" .target "target" .chance 100% .item true .cure_bleed true .mystery_key 5
effect: .name "own_tonic" .target "performer" .chance 100% .item true .cure_poison true
effect: .name "district_bandage_override" .target "target" .chance 100% .item true .cure_bleed true
effect: .name "not_an_item" .target "target" .chance 100% .cure_bleed true
effect: .name "no_target_salve" .chance 100% .item true .cure_bleed true
effect: .name "no_chance_salve" .target "target" .item true .cure_poison true
effect: .name "Syn Skill Cure Bleed" .target "target" .chance 100% .cure_bleed true
effect: .name "Syn Skill Cure Poison" .target "target" .chance 100% .cure_poison true
effect: .name "Syn Skill Clear Debuff" .target "target" .chance 100% .clear_debuff true
"#;

/// A monster whose skills use the item operation keys outside an item:
/// they must stay unsupported (the keys are read only for item effects).
const MEDIC: &str = r#"display: .size 1
enemy_type: .id synthetic
stats: .hp 10 .def 5% .prot 0 .spd 3 .stun_resist 20% .poison_resist 20% .bleed_resist 20% .debuff_resist 20% .move_resist 20%
skill: .id "tend_bleed" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target @1234 .effect "Syn Skill Cure Bleed"
skill: .id "tend_poison" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target @1234 .effect "Syn Skill Cure Poison"
skill: .id "tend_debuff" .type "ranged" .atk 0% .dmg 0 0 .crit 0% .launch 1234 .target @1234 .effect "Syn Skill Clear Debuff"
monster_brain: .id syn_grunt_brain
initiative: .number_of_turns_per_round 1
"#;

const SUPPLY_BUFFS: &str = r#"{"buffs": [
 {"id": "syn_holy_dodge", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": 0.1, "rule_type": "always"}
]}"#;

/// The mechanics fixture plus the invented supply effects.
pub fn supply_game_data() -> GameData {
    let mut d = Diagnostics::new();
    let mut g = mechanics_game_data();
    for e in dd_data::effects::parse_effects(SUPPLY_EFFECTS, &mut d).0 {
        g.effects.insert(e.name.clone(), e);
    }
    for b in dd_data::buffs::parse_buffs(SUPPLY_BUFFS, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    let mut m = dd_data::monster::parse_monster("syn_medic", MEDIC, &mut d);
    m.family = Some("syn_medic".to_owned());
    g.monsters.insert("syn_medic".into(), m);
    g
}

/// Compiled supply fixture with fallback rules.
pub fn supply_content() -> Content {
    Content::from_game_data(&supply_game_data(), SimRules::fallback())
}
