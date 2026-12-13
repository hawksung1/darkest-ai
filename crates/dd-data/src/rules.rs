//! Global combat constants: `shared/rules.json`.
//!
//! The file is mostly flat numbers (hit-chance cutoffs, stress values, retreat
//! chances, camp constants) plus a few tables. All top-level numbers and
//! booleans are kept in [`Rules::scalars`] / [`Rules::flags`] under their
//! original key; the known tables are typed; every other key is in
//! [`Rules::other`]. Keys outside [`KNOWN_RULE_KEYS`] are reported as unknown.

use std::collections::BTreeMap;

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, parse_root};

/// An entry of `player_crit_multiplier_table` / `monster_crit_multiplier_table`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CritMultiplier {
    /// `value`
    pub value: Option<f64>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// `monster_crit` or `player_crit`: stress dealt/relieved on a crit.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CritStress {
    /// `stress_chance` (monster) or `relief_chance` (player)
    pub chance: Option<f64>,
    /// `stress_damage` (monster) or `stress_relief` (player)
    pub amount: Option<f64>,
    /// `companion_stress_chance` or `companion_relief_chance`
    pub companion_chance: Option<f64>,
    /// `companion_stress_damage` or `companion_stress_relief`
    pub companion_amount: Option<f64>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// A band of `darkness.range_table`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DarknessBand {
    /// `range.lower`
    pub lower: Option<f64>,
    /// `range.upper`
    pub upper: Option<f64>,
    /// Every numeric key of `value` (for example `monster_attack_increase`).
    pub values: BTreeMap<String, f64>,
    /// Unmodelled keys of the band or its `range`.
    pub extra: JsonMap,
}

/// A row of `meals_table`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Meal {
    /// `type`
    pub kind: Option<String>,
    /// `rations_per`
    pub rations_per: Option<f64>,
    /// `healing`
    pub healing: Option<f64>,
    /// `stress`
    pub stress: Option<f64>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// Parsed `shared/rules.json`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rules {
    /// Top-level numbers, for example `cutoffAlwaysHit`.
    pub scalars: BTreeMap<String, f64>,
    /// Top-level booleans, for example `stun_ends_turn`.
    pub flags: BTreeMap<String, bool>,
    /// `player_crit_multiplier_table`
    pub player_crit_multiplier_table: Vec<CritMultiplier>,
    /// `monster_crit_multiplier_table`
    pub monster_crit_multiplier_table: Vec<CritMultiplier>,
    /// `monster_crit`
    pub monster_crit: Option<CritStress>,
    /// `player_crit`
    pub player_crit: Option<CritStress>,
    /// `darkness.range_table`
    pub darkness_range_table: Vec<DarknessBand>,
    /// `darkness.lowest_excluded`: a band's `lower` bound is outside the
    /// band (the band is `(lower, upper]`); `None` if absent.
    pub darkness_lowest_excluded: Option<bool>,
    /// `meals_table`
    pub meals_table: Vec<Meal>,
    /// `effectiveDifficultyAfflictionOnsetModifiers`
    pub affliction_onset_modifiers: Vec<f64>,
    /// `stun_recovery_buffs`
    pub stun_recovery_buffs: Vec<String>,
    /// Everything else at the top level (arrays, objects, strings), verbatim.
    pub other: JsonMap,
}

impl Rules {
    /// A top-level number by its key in the file.
    pub fn scalar(&self, key: &str) -> Option<f64> {
        self.scalars.get(key).copied()
    }

    /// A top-level boolean by its key in the file.
    pub fn flag(&self, key: &str) -> Option<bool> {
        self.flags.get(key).copied()
    }
}

/// Top-level keys seen in third-party documentation of the file.
pub const KNOWN_RULE_KEYS: &[&str] = &[
    "cutoffAlwaysMiss",
    "cutoffAlwaysHit",
    "excessCritMult",
    "exessCritMult",
    "excessCritMax",
    "passed_turn_stress_dmg",
    "initiative_base",
    "deaths_door_self_stress_chance",
    "deaths_door_self_stress_dmg",
    "death_party_stress_chance",
    "death_party_stress_damage",
    "effect_crit_roll_mod",
    "deaths_door_companion_stress_chance",
    "deaths_door_companion_stress_dmg",
    "deathblow_chance",
    "affliction_base_onset_chance",
    "affliction_critical_success_chance",
    "affliction_min_chance",
    "affliction_max_chance",
    "stress_affliction_resisted",
    "stress_affliction_critically_resisted",
    "killing_blow_relief_chance",
    "killing_blow_stress_relief",
    "stall_enemy_size_threshold",
    "stall_round_stress_effect_threshold",
    "stall_round_summon_effect_threshold",
    "stall_party_size_threshold",
    "stall_number_of_invalidating_skills_threshold",
    "stall_extra_round_size_threshold",
    "stall_extra_round_size_amount",
    "stall_round_reset_threshold",
    "stall_round_accelerated_only_increment",
    "stall_round_accelerated_only_consecutive_increment",
    "consecutive_miss_reduction_acc_buff",
    "dotHallwayStepRatio",
    "health_damage_blocks_max",
    "camp_start_camping_points",
    "camp_rest_point_threshold",
    "camp_rest_number_of_hero_threshold",
    "camp_relieve_stress",
    "camp_restore_torch",
    "ambush_camping_base_chance",
    "provision_hp_heal",
    "max_provisions_before_full",
    "negStress0Success",
    "posStress0Success",
    "negStress100Success",
    "posStress100Success",
    "negStress0Failure",
    "posStress0Failure",
    "negStress100Failure",
    "posStress100Failure",
    "disease_after_quest_min_resolve_level",
    "disease_after_quest_min_chance",
    "disease_max_chance",
    "disease_hero_disease_resist_weight",
    "quirks_max_positive",
    "quirks_max_negative",
    "quirks_max_diseases",
    "combat_retreat_stress",
    "combat_retreat_chance",
    "combat_retreat_bonus_chance_per_attempt",
    "surprise_corridor_party_base_chance",
    "surprise_corridor_monsters_base_chance",
    "surprise_room_party_base_chance",
    "surprise_room_monsters_base_chance",
    "surprise_known_corridor_party_base_chance",
    "surprise_known_corridor_monsters_base_chance",
    "surprise_known_room_party_base_chance",
    "surprise_known_room_monsters_base_chance",
    "surprise_max_party_surprised_chance",
    "surprise_max_monsters_surprised_chance",
    "surprise_ambush_party_base_chance",
    "surprise_ambush_monsters_base_chance",
    "player_crit_multiplier_table",
    "monster_crit_multiplier_table",
    "monster_crit",
    "player_crit",
    "darkness",
    "meals_table",
    "effectiveDifficultyAfflictionOnsetModifiers",
    "stun_ends_turn",
    "stun_recovery_buffs",
    "tile_light_loss",
    "corridor_return_content",
    "camp_relieve_stress",
    "ambush_torch_reduction",
];

pub(crate) const SCOPE: &str = "rules";

fn read_crit(obj: &JsonMap, path: &str, player: bool, diag: &mut Diagnostics) -> CritStress {
    let (c, a, cc, ca) = if player {
        (
            "relief_chance",
            "stress_relief",
            "companion_relief_chance",
            "companion_stress_relief",
        )
    } else {
        (
            "stress_chance",
            "stress_damage",
            "companion_stress_chance",
            "companion_stress_damage",
        )
    };
    let mut r = JReader::new(obj, path.to_owned(), "rules.crit", diag);
    CritStress {
        chance: r.f64(c),
        amount: r.f64(a),
        companion_chance: r.f64(cc),
        companion_amount: r.f64(ca),
        extra: r.finish(),
    }
}

fn read_crit_table(r: &mut JReader<'_, '_>, key: &str) -> Vec<CritMultiplier> {
    let mut out = Vec::new();
    for (i, o) in r.objects(key) {
        let mut e = JReader::new(o, r.index_path(key, i), "rules.crit_table", r.diag());
        out.push(CritMultiplier {
            value: e.f64("value"),
            extra: e.finish(),
        });
    }
    out
}

/// Parses `shared/rules.json`. Returns `None` only if the file is not a JSON
/// object.
pub fn parse_rules(text: &str, diag: &mut Diagnostics) -> Option<Rules> {
    let root = parse_root(text, diag)?;
    let mut rules = Rules::default();
    let mut r = JReader::new(&root, "$".to_owned(), SCOPE, diag);
    rules.player_crit_multiplier_table = read_crit_table(&mut r, "player_crit_multiplier_table");
    rules.monster_crit_multiplier_table = read_crit_table(&mut r, "monster_crit_multiplier_table");
    if let Some(o) = r.object("monster_crit") {
        let p = r.child_path("monster_crit");
        rules.monster_crit = Some(read_crit(o, &p, false, r.diag()));
    }
    if let Some(o) = r.object("player_crit") {
        let p = r.child_path("player_crit");
        rules.player_crit = Some(read_crit(o, &p, true, r.diag()));
    }
    if let Some(dark) = r.object("darkness") {
        let dpath = r.child_path("darkness");
        let mut dr = JReader::new(dark, dpath.clone(), "rules.darkness", r.diag());
        rules.darkness_lowest_excluded = dr.bool("lowest_excluded");
        for (i, band) in dr.objects("range_table") {
            let bpath = dr.index_path("range_table", i);
            let mut br = JReader::new(band, bpath.clone(), "rules.darkness.band", dr.diag());
            let mut b = DarknessBand::default();
            if let Some(range) = br.object("range") {
                let mut rr = JReader::new(
                    range,
                    format!("{bpath}.range"),
                    "rules.darkness.range",
                    br.diag(),
                );
                b.lower = rr.f64("lower");
                b.upper = rr.f64("upper");
                for (k, v) in rr.finish() {
                    b.extra.insert(format!("range.{k}"), v);
                }
            }
            if let Some(value) = br.object("value") {
                for (k, v) in value {
                    match v.as_f64() {
                        Some(n) => {
                            b.values.insert(k.clone(), n);
                        }
                        None => br.diag().json_issue(
                            crate::diag::Severity::Error,
                            crate::diag::IssueCode::BadValue,
                            &format!("{bpath}.value.{k}"),
                            "expected a number",
                        ),
                    }
                }
            }
            for (k, v) in br.finish() {
                b.extra.insert(k, v);
            }
            rules.darkness_range_table.push(b);
        }
        let _ = dr.finish();
    }
    for (i, o) in r.objects("meals_table") {
        let mut m = JReader::new(o, r.index_path("meals_table", i), "rules.meal", r.diag());
        rules.meals_table.push(Meal {
            kind: m.string("type"),
            rations_per: m.f64("rations_per"),
            healing: m.f64("healing"),
            stress: m.f64("stress"),
            extra: m.finish(),
        });
    }
    rules.affliction_onset_modifiers = r
        .numbers("effectiveDifficultyAfflictionOnsetModifiers")
        .unwrap_or_default();
    rules.stun_recovery_buffs = r.strings("stun_recovery_buffs").unwrap_or_default();
    // Everything left: numbers and booleans become scalars/flags.
    let handled: Vec<&str> = vec![
        "player_crit_multiplier_table",
        "monster_crit_multiplier_table",
        "monster_crit",
        "player_crit",
        "darkness",
        "meals_table",
        "effectiveDifficultyAfflictionOnsetModifiers",
        "stun_recovery_buffs",
    ];
    let mut other = JsonMap::new();
    for (k, v) in &root {
        if handled.contains(&k.as_str()) {
            continue;
        }
        match v {
            serde_json::Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    rules.scalars.insert(k.clone(), f);
                }
            }
            serde_json::Value::Bool(b) => {
                rules.flags.insert(k.clone(), *b);
            }
            other_value => {
                other.insert(k.clone(), other_value.clone());
            }
        }
        if !KNOWN_RULE_KEYS.contains(&k.as_str()) {
            r.diag().unknown_fields.push(crate::diag::UnknownField {
                scope: SCOPE,
                name: k.clone(),
                pos: None,
                path: Some(format!("$.{k}")),
                file: None,
            });
        }
    }
    rules.other = other;
    // `finish` would report the keys read above as used; unknown top-level keys
    // were reported by hand, so drop its result.
    drop(r);
    Some(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "cutoffAlwaysHit": 0.95, "cutoffAlwaysMiss": 0.05,
      "combat_retreat_chance": 0.7, "combat_retreat_stress": 20,
      "stun_ends_turn": true,
      "stun_recovery_buffs": ["stun_recovery"],
      "player_crit_multiplier_table": [{"value": 1.5}, {"value": 2.0, "note": 1}],
      "monster_crit_multiplier_table": [{"value": 1.5}],
      "monster_crit": {"stress_chance": 1.0, "stress_damage": 10, "companion_stress_chance": 0.5, "companion_stress_damage": 5},
      "player_crit": {"relief_chance": 1.0, "stress_relief": 3, "companion_relief_chance": 0.25, "companion_stress_relief": 3},
      "darkness": {"lowest_excluded": true, "range_table": [
        {"range": {"lower": 75, "upper": 100, "lowest_excluded": true}, "value": {"monster_attack_increase": 0.1, "player_crit_increase": 0.05}},
        {"range": {"lower": 0, "upper": 25}, "value": {"monster_attack_increase": "x"}}
      ]},
      "meals_table": [{"type": "feast", "rations_per": 3, "healing": 0.25, "stress": 15}],
      "effectiveDifficultyAfflictionOnsetModifiers": [0, -0.05, -0.1],
      "future_scalar": 7,
      "future_list": ["a"]
    }"#;

    #[test]
    fn parses_rules() {
        let mut d = Diagnostics::new();
        let r = parse_rules(SAMPLE, &mut d).unwrap();
        assert_eq!(r.scalar("cutoffAlwaysHit"), Some(0.95));
        assert_eq!(r.scalar("combat_retreat_stress"), Some(20.0));
        assert_eq!(r.flag("stun_ends_turn"), Some(true));
        assert_eq!(r.scalar("missing"), None);
        assert_eq!(r.stun_recovery_buffs, ["stun_recovery"]);
        assert_eq!(r.player_crit_multiplier_table.len(), 2);
        assert_eq!(r.player_crit_multiplier_table[1].value, Some(2.0));
        assert_eq!(r.player_crit_multiplier_table[1].extra.len(), 1);
        let mc = r.monster_crit.as_ref().unwrap();
        assert_eq!(
            (mc.chance, mc.amount, mc.companion_amount),
            (Some(1.0), Some(10.0), Some(5.0))
        );
        let pc = r.player_crit.as_ref().unwrap();
        assert_eq!(pc.companion_chance, Some(0.25));
        assert_eq!(r.darkness_range_table.len(), 2);
        assert_eq!(r.darkness_lowest_excluded, Some(true));
        let b = &r.darkness_range_table[0];
        assert_eq!((b.lower, b.upper), (Some(75.0), Some(100.0)));
        assert_eq!(b.values["monster_attack_increase"], 0.1);
        assert!(b.extra.contains_key("range.lowest_excluded"));
        assert!(r.darkness_range_table[1].values.is_empty());
        assert_eq!(r.meals_table[0].kind.as_deref(), Some("feast"));
        assert_eq!(r.affliction_onset_modifiers, [0.0, -0.05, -0.1]);
        assert_eq!(r.scalar("future_scalar"), Some(7.0));
        assert!(r.other.contains_key("future_list"));
        let unknown: Vec<_> = d
            .unknown_fields
            .iter()
            .filter(|u| u.scope == "rules")
            .map(|u| u.name.as_str())
            .collect();
        assert_eq!(unknown, ["future_list", "future_scalar"]);
        assert_eq!(d.error_count(), 1, "{:?}", d.issues);
    }

    #[test]
    fn bad_input_does_not_panic() {
        for text in [
            "",
            "[]",
            "{\"darkness\":3,\"meals_table\":{}}",
            "{\"player_crit\":[]}",
        ] {
            let mut d = Diagnostics::new();
            let _ = parse_rules(text, &mut d);
            assert!(d.error_count() >= 1, "{text}");
        }
    }
}
