//! Monster AI: `raid/ai/*.monster_brains.json` (base game and DLC).
//!
//! Shape: `{"monster_brains": [{"id": ..., "skill_cooldowns": [...],
//! "skill_selection_desires": [{"type": ..., "data": {...}}],
//! "target_selection_desires": [...], "bonus_initiative_desires": [...]}]}`.
//!
//! All desire kinds share one [`DesireData`] bag of optional fields: which
//! fields a kind uses is documented by the game data, not enforced here.
//! Numbers are `f64` because JSON does not tell integers from decimals.

use crate::diag::Diagnostics;
use crate::json::{JReader, JsonMap, entries, missing_key, parse_root};

/// The `type` of a desire. Unknown kinds are kept as [`DesireKind::Other`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesireKind {
    /// `specific_skill`
    SpecificSkill,
    /// `random_skill`
    RandomSkill,
    /// `preferred_skill`
    PreferredSkill,
    /// `performing_turn_skill`
    PerformingTurnSkill,
    /// `stun_skill`
    StunSkill,
    /// `ally_alive_skill`
    AllyAliveSkill,
    /// `ally_dead_skill`
    AllyDeadSkill,
    /// `heal_skill`
    HealSkill,
    /// `effect_key_status_skill`
    EffectKeyStatusSkill,
    /// `random_target`
    RandomTarget,
    /// `marked_target`
    MarkedTarget,
    /// `health_target`
    HealthTarget,
    /// `stunned_target`
    StunnedTarget,
    /// `stress_target`
    StressTarget,
    /// `resistance_target`
    ResistanceTarget,
    /// `rank_target`
    RankTarget,
    /// `ally_class_target`
    AllyClassTarget,
    /// `guaranteed` (bonus initiative)
    Guaranteed,
    /// `ally_actor_class_count` (bonus initiative)
    AllyActorClassCount,
    /// `hp_ratio_threshold` (bonus initiative)
    HpRatioThreshold,
    /// `last_skill` (bonus initiative)
    LastSkill,
    /// Any other `type`, kept as written.
    Other(String),
}

impl DesireKind {
    /// Maps the JSON `type` text to a kind.
    pub fn from_text(s: &str) -> Self {
        match s {
            "specific_skill" => Self::SpecificSkill,
            "random_skill" => Self::RandomSkill,
            "preferred_skill" => Self::PreferredSkill,
            "performing_turn_skill" => Self::PerformingTurnSkill,
            "stun_skill" => Self::StunSkill,
            "ally_alive_skill" => Self::AllyAliveSkill,
            "ally_dead_skill" => Self::AllyDeadSkill,
            "heal_skill" => Self::HealSkill,
            "effect_key_status_skill" => Self::EffectKeyStatusSkill,
            "random_target" => Self::RandomTarget,
            "marked_target" => Self::MarkedTarget,
            "health_target" => Self::HealthTarget,
            "stunned_target" => Self::StunnedTarget,
            "stress_target" => Self::StressTarget,
            "resistance_target" => Self::ResistanceTarget,
            "rank_target" => Self::RankTarget,
            "ally_class_target" => Self::AllyClassTarget,
            "guaranteed" => Self::Guaranteed,
            "ally_actor_class_count" => Self::AllyActorClassCount,
            "hp_ratio_threshold" => Self::HpRatioThreshold,
            "last_skill" => Self::LastSkill,
            other => Self::Other(other.to_owned()),
        }
    }

    /// True for [`DesireKind::Other`].
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Other(_))
    }
}

macro_rules! desire_data {
    (num: [$($n:ident),* $(,)?], flag: [$($b:ident),* $(,)?], text: [$($s:ident),* $(,)?]) => {
        /// The `data` object of a desire; every key is optional.
        #[derive(Debug, Clone, PartialEq, Default)]
        pub struct DesireData {
            $(#[doc = concat!("`data.", stringify!($n), "` (number)")] pub $n: Option<f64>,)*
            $(#[doc = concat!("`data.", stringify!($b), "` (boolean)")] pub $b: Option<bool>,)*
            $(#[doc = concat!("`data.", stringify!($s), "` (text)")] pub $s: Option<String>,)*
            /// Unmodelled keys.
            pub extra: JsonMap,
        }

        fn read_data(r: &mut JReader<'_, '_>) -> DesireData {
            DesireData {
                $($n: r.f64(stringify!($n)),)*
                $($b: r.bool(stringify!($b)),)*
                $($s: r.string(stringify!($s)),)*
                extra: JsonMap::new(),
            }
        }
    };
}

desire_data! {
    num: [
        base_chance, performing_turn, performing_turn_min, non_stunned_heroes_min,
        marked_heroes_min, marked_heroes_max, hp_ratio_threshold, monsters_size_min,
        monsters_size_max, guarded_monsters_min, guarded_monsters_max, monsters_min,
        monsters_max, virtued_heroes_max, heroes_min, heroes_max, non_deaths_door_heroes_min,
        non_marked_heroes_min, ally_count_min, ally_count_max, monsters_size_limit,
        health_ratio_threshold,
    ],
    flag: [
        first_initiative_only, is_valid_when_corpse_enabled, is_greater_comparison,
        is_friendly_target_desire, is_enemy_target_desire, is_exclusive_desire,
        can_target_stunned, can_target_deaths_door, can_target_last_hero, can_target_afflicted,
        can_target_virtued, can_target_not_overstressed, is_guarded, is_guarding,
        is_round_start, is_pre_turn, is_round_finish, is_post_turn, is_under_threshold,
    ],
    text: [
        combat_skill_id, specific_combat_skill_id, ally_base_class_id, resistance_type_id,
        effect_key_status, combat_skill_id_override, last_combat_skill_id,
    ]
}

/// One entry of a desire list.
#[derive(Debug, Clone, PartialEq)]
pub struct Desire {
    /// `type`
    pub kind: DesireKind,
    /// `data`
    pub data: DesireData,
    /// Unmodelled keys next to `type` and `data`.
    pub extra: JsonMap,
}

/// A `skill_cooldowns` row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SkillCooldown {
    /// `combat_skill_id`
    pub combat_skill_id: String,
    /// `amount` (rounds)
    pub amount: Option<f64>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

/// One brain.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Brain {
    /// `id`
    pub id: String,
    /// `skill_cooldowns`
    pub skill_cooldowns: Vec<SkillCooldown>,
    /// `skill_selection_desires`
    pub skill_selection_desires: Vec<Desire>,
    /// `target_selection_desires`
    pub target_selection_desires: Vec<Desire>,
    /// `bonus_initiative_desires`
    pub bonus_initiative_desires: Vec<Desire>,
    /// Unmodelled keys.
    pub extra: JsonMap,
}

pub(crate) const SCOPE: &str = "brain";

fn read_desires(r: &mut JReader<'_, '_>, key: &str) -> Vec<Desire> {
    let mut out = Vec::new();
    for (j, o) in r.objects(key) {
        let path = r.index_path(key, j);
        let mut d = JReader::new(o, path.clone(), "brain.desire", r.diag());
        let kind = d.string("type");
        let data = match d.object("data") {
            Some(dobj) => {
                let mut dr =
                    JReader::new(dobj, format!("{path}.data"), "brain.desire.data", d.diag());
                let mut data = read_data(&mut dr);
                data.extra = dr.finish();
                data
            }
            None => DesireData::default(),
        };
        let extra = d.finish();
        match kind {
            Some(k) => {
                let kind = DesireKind::from_text(&k);
                out.push(Desire { kind, data, extra });
            }
            None => missing_key(r.diag(), &path, "type"),
        }
    }
    out
}

/// Parses a monster brains file.
pub fn parse_brains(text: &str, diag: &mut Diagnostics) -> Vec<Brain> {
    let Some(root) = parse_root(text, diag) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, obj) in entries(&root, "monster_brains", "brains.file", &[], diag) {
        let mut r = JReader::new(obj, format!("monster_brains[{i}]"), SCOPE, diag);
        let id = r.string("id");
        let mut cooldowns = Vec::new();
        for (j, o) in r.objects("skill_cooldowns") {
            let path = r.index_path("skill_cooldowns", j);
            let mut c = JReader::new(o, path.clone(), "brain.skill_cooldown", r.diag());
            let sid = c.string("combat_skill_id");
            let cd = SkillCooldown {
                combat_skill_id: sid.clone().unwrap_or_default(),
                amount: c.f64("amount"),
                extra: c.finish(),
            };
            match sid {
                Some(_) => cooldowns.push(cd),
                None => missing_key(r.diag(), &path, "combat_skill_id"),
            }
        }
        let brain = Brain {
            id: id.clone().unwrap_or_default(),
            skill_cooldowns: cooldowns,
            skill_selection_desires: read_desires(&mut r, "skill_selection_desires"),
            target_selection_desires: read_desires(&mut r, "target_selection_desires"),
            bonus_initiative_desires: read_desires(&mut r, "bonus_initiative_desires"),
            extra: r.finish(),
        };
        match id {
            Some(_) => out.push(brain),
            None => missing_key(diag, &format!("monster_brains[{i}]"), "id"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"monster_brains":[
      {"id":"test_brain",
       "skill_cooldowns":[{"combat_skill_id":"slam","amount":2}],
       "skill_selection_desires":[
         {"type":"specific_skill","data":{"combat_skill_id":"club","base_chance":3}},
         {"type":"random_skill","data":{"base_chance":1,"is_valid_when_corpse_enabled":false}},
         {"type":"brand_new","data":{"base_chance":1}}],
       "target_selection_desires":[
         {"type":"marked_target","data":{"base_chance":2,"is_enemy_target_desire":true,"can_target_stunned":false}},
         {"type":"resistance_target","data":{"base_chance":1,"resistance_type_id":"stun","is_greater_comparison":false}}],
       "bonus_initiative_desires":[{"type":"guaranteed","data":{"is_round_start":true,"ally_count_min":2}}],
       "tuning":5},
      {"id":"empty"}
    ]}"#;

    #[test]
    fn parses_brains() {
        let mut d = Diagnostics::new();
        let b = parse_brains(SAMPLE, &mut d);
        assert!(d.issues.is_empty(), "{:?}", d.issues);
        assert_eq!(b.len(), 2);
        let t = &b[0];
        assert_eq!(t.skill_cooldowns[0].amount, Some(2.0));
        assert_eq!(t.skill_selection_desires.len(), 3);
        assert_eq!(t.skill_selection_desires[0].kind, DesireKind::SpecificSkill);
        assert_eq!(
            t.skill_selection_desires[0].data.combat_skill_id.as_deref(),
            Some("club")
        );
        assert_eq!(t.skill_selection_desires[0].data.base_chance, Some(3.0));
        assert_eq!(
            t.skill_selection_desires[1]
                .data
                .is_valid_when_corpse_enabled,
            Some(false)
        );
        assert!(t.skill_selection_desires[2].kind.is_unknown());
        let m = &t.target_selection_desires[0];
        assert_eq!(m.kind, DesireKind::MarkedTarget);
        assert_eq!(m.data.can_target_stunned, Some(false));
        assert_eq!(m.data.can_target_afflicted, None, "absent stays None");
        assert_eq!(
            t.target_selection_desires[1]
                .data
                .resistance_type_id
                .as_deref(),
            Some("stun")
        );
        assert_eq!(t.bonus_initiative_desires[0].data.ally_count_min, Some(2.0));
        assert_eq!(t.extra.len(), 1);
        assert!(b[1].skill_selection_desires.is_empty());
        assert_eq!(d.unknown_fields.len(), 1);
    }

    #[test]
    fn unknown_data_key_and_bad_types() {
        let mut d = Diagnostics::new();
        let b = parse_brains(
            r#"{"monster_brains":[{"id":"x","skill_selection_desires":[
              {"type":"specific_skill","data":{"base_chance":"high","novel":1}},
              {"data":{}},
              7
            ]}]}"#,
            &mut d,
        );
        let desire = &b[0].skill_selection_desires[0];
        assert_eq!(desire.data.base_chance, None);
        assert_eq!(desire.data.extra.len(), 1);
        assert_eq!(b[0].skill_selection_desires.len(), 1);
        assert_eq!(d.error_count(), 3);
        assert!(
            d.unknown_fields
                .iter()
                .any(|u| u.scope == "brain.desire.data" && u.name == "novel")
        );
    }
}
