//! Effect templates: `effects/*.effects.darkest` (base game and DLC).
//!
//! Format: `effect: .name "..." .target "target|performer" .chance 100% ...`.
//! A skill's `.effect "name"` refers to `.name`. Effects carry many optional
//! keys (damage over time, stun, push/pull, riposte, summons, ...). The few
//! keys every effect shares are typed; all others stay in [`Effect::params`]
//! with typed lookups (`params.int("dotBleed")`). Keys outside the known list
//! below are reported as unknown fields so a run on a real install shows what
//! the list is missing.

use crate::darkest::{GenericRecord, Params, RawRecord, Reader, keep_generic, lex};
use crate::diag::{Diagnostics, IssueCode};
use crate::hero::missing;
use crate::values::Percent;

/// Who an effect applies to (`.target`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectTarget {
    /// `"target"`
    Target,
    /// `"performer"`
    Performer,
    /// `"global"`
    Global,
    /// Any other text, kept as written.
    Other(String),
}

impl EffectTarget {
    fn from_text(s: &str) -> Self {
        match s {
            "target" => EffectTarget::Target,
            "performer" => EffectTarget::Performer,
            "global" => EffectTarget::Global,
            other => EffectTarget::Other(other.to_owned()),
        }
    }
}

/// One `effect:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Effect {
    /// `.name`: the key skills refer to.
    pub name: String,
    /// `.target`
    pub target: Option<EffectTarget>,
    /// `.chance`
    pub chance: Option<Percent>,
    /// `.on_hit`
    pub on_hit: Option<bool>,
    /// `.on_miss`
    pub on_miss: Option<bool>,
    /// `.duration`
    pub duration: Option<i32>,
    /// `.buff_ids`: references into the buff table
    pub buff_ids: Vec<String>,
    /// Every other field, in file order.
    pub params: Params,
}

/// Keys seen in third-party documentation of the format and in the real
/// install. Fields in this list
/// are kept in [`Effect::params`] without being reported as unknown.
pub const KNOWN_EFFECT_KEYS: &[&str] = &[
    "dotBleed",
    "dotPoison",
    "dotBurn",
    "dotStress",
    "dotHpHeal",
    "dot_irresistible",
    "stun",
    "unstun",
    "push",
    "pull",
    "kill",
    "heal",
    "heal_min",
    "heal_max",
    "heal_percent",
    "stress",
    "healstress",
    "cure",
    "cure_bleed",
    "cure_poison",
    "cure_burn",
    "clearDotStress",
    "combat_stat_buff",
    "damage_low_multiply",
    "damage_high_multiply",
    "damage_low_add",
    "damage_high_add",
    "attack_rating_add",
    "crit_chance_add",
    "protection_rating_add",
    "defense_rating_add",
    "speed_rating_add",
    "speed_add",
    "max_hp_percent",
    "buff_type",
    "buff_amount",
    "buff_duration_type",
    "keyStatus",
    "removeStatus",
    "tag",
    "untag",
    "monsterType",
    "apply_once",
    "queue",
    "can_apply_on_death",
    "guard",
    "clearguarding",
    "clearguarded",
    "swap_source_and_target",
    "riposte",
    "riposte_on_hit_chance_add",
    "riposte_on_miss_chance_add",
    "riposte_effect",
    "clear_riposte",
    "stealth",
    "unstealth",
    "shuffletarget",
    "shuffleparty",
    "summon_count",
    "summon_monsters",
    "summon_erase_data_on_roll",
    "summon_ranks",
    "summon_limits",
    "summon_chances",
    "set_mode",
    "kill_enemy_types",
    "torch_increase",
    "torch_decrease",
    "steal_buff_stat_type",
    "health_damage_blocks",
    "controlled_burn_amount",
    "controlled_burn_duration",
    "bonus_action_next_turn",
    "requires_kill_target",
    "item",
    // Seen in the real install's effect files (base game and DLC, checked
    // 2026-12-10 with `dd-data-check --probe` on a copy); names only, the
    // meaning of most is not modelled.
    "actor_dot",
    "antihealaoe",
    "apply_with_result",
    "bark",
    "buff_is_clear_debuff_valid",
    "buff_source_type",
    "can_crit_heal",
    "capture",
    "capture_remove_from_party",
    "clear_debuff",
    "clear_rank_target",
    "clearguard",
    "control",
    "crit_doesnt_apply_to_roll",
    "critical_rating",
    "curio",
    "curio_result_type",
    "damage_source_data",
    "damage_source_type",
    "damage_type",
    "debuffenemy",
    "disease",
    "dotShuffle",
    "dotSource",
    "has_description",
    "health_damage",
    "immobilize",
    "initiative_change",
    "instant_shuffle",
    "lifedrain",
    "performer_rank_target",
    "refreshes_skill_uses",
    "remove_vampire",
    "riposte_validate",
    "set_monster_class_chances",
    "set_monster_class_clear_initative",
    "set_monster_class_clear_monster_brain_cooldowns",
    "set_monster_class_id",
    "set_monster_class_ids",
    "set_monster_class_reset_buffs",
    "set_monster_class_reset_hp",
    "set_monster_class_reset_scale",
    "skill_instant",
    "skips_endless_wave_curio",
    "source_heal_type",
    "spawn_target_actor_base_class_id",
    "speed_rating",
    "steal_buff_source_type",
    "summon_can_spawn_loot",
    "summon_does_roll_initiatives",
    "summon_rank_is_previous_monster_class",
    "unimmobilize",
    "use_item_id",
    "use_item_type",
    "virtue_blockable_chance",
    "viscount_feed_corpse",
    "xform_vampire",
];

pub(crate) const SCOPE: &str = "effect";

/// Parses an effects file into its effects plus any non-`effect` records.
pub fn parse_effects(text: &str, diag: &mut Diagnostics) -> (Vec<Effect>, Vec<GenericRecord>) {
    let mut out = Vec::new();
    let mut other = Vec::new();
    for rec in lex(text, diag) {
        if rec.name == "effect" {
            if let Some(e) = read_effect(&rec, diag) {
                out.push(e);
            }
        } else {
            other.push(keep_generic(&rec, SCOPE, diag));
        }
    }
    (out, other)
}

fn read_effect(rec: &RawRecord, diag: &mut Diagnostics) -> Option<Effect> {
    let mut r = Reader::new(rec, SCOPE, diag);
    let name = r.string("name");
    let e = Effect {
        name: name.clone().unwrap_or_default(),
        target: r
            .first_string("target")
            .map(|s| EffectTarget::from_text(&s)),
        chance: r.percent("chance"),
        on_hit: r.flag("on_hit"),
        on_miss: r.flag("on_miss"),
        duration: r.int("duration"),
        buff_ids: r.strings("buff_ids").unwrap_or_default(),
        params: r.finish(KNOWN_EFFECT_KEYS),
    };
    match name {
        Some(n) if !n.is_empty() => Some(e),
        _ => {
            if !rec.fields.iter().any(|f| f.name == "name") {
                missing(diag, rec, "name");
            } else if e.name.is_empty() {
                diag.error(
                    IssueCode::MissingField,
                    Some(rec.pos),
                    "effect has an empty `.name`",
                );
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(t: &str) -> (Vec<Effect>, Diagnostics) {
        let mut d = Diagnostics::new();
        let (e, _) = parse_effects(t, &mut d);
        (e, d)
    }

    #[test]
    fn typed_core_and_params() {
        let (e, d) = parse(
            "effect: .name \"Stun 1\" .target \"target\" .chance 100% .stun 1 .on_hit true .on_miss false\n\
             effect: .name \"Bleed 2\" .target \"target\" .chance 70% .dotBleed 3 .duration 3 .on_hit true\n\
             effect: .name \"Buffy\" .target \"performer\" .chance 100% .buff_ids \"a\" \"b\" .combat_stat_buff 1 .damage_low_multiply 15%\n\
             effect: .name \"Mix\" .target \"target\" .buff_ids x y z .shuffletarget  .chance 100%\n",
        );
        assert!(d.issues.is_empty(), "{:?}", d.issues);
        assert!(d.unknown_fields.is_empty(), "{:?}", d.unknown_fields);
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].target, Some(EffectTarget::Target));
        assert_eq!(e[0].params.int("stun"), Some(1));
        assert_eq!(e[0].on_miss, Some(false));
        assert_eq!(e[1].params.int("dotBleed"), Some(3));
        assert_eq!(e[1].duration, Some(3));
        assert_eq!(e[1].chance.unwrap().points(), 70.0);
        assert_eq!(e[2].buff_ids, ["a", "b"]);
        assert_eq!(e[2].params.percent("damage_low_multiply"), Some(0.15));
        assert_eq!(e[3].buff_ids, ["x", "y", "z"]);
        assert_eq!(e[3].params.flag("shuffletarget"), Some(true));
        assert_eq!(e[3].chance.unwrap().fraction(), 1.0);
    }

    #[test]
    fn glued_target_key_and_unknown_keys() {
        let (e, d) = parse("effect: .name \"Arb Mark Target\".target \"target\" .mystery_key 5");
        assert_eq!(e[0].name, "Arb Mark Target");
        assert_eq!(e[0].target, Some(EffectTarget::Target));
        assert_eq!(d.unknown_fields.len(), 1);
        assert_eq!(d.unknown_fields[0].name, "mystery_key");
        assert_eq!(e[0].params.int("mystery_key"), Some(5));
    }

    #[test]
    fn target_variants_and_errors() {
        let (e, d) = parse(
            "effect: .name a .target global\neffect: .name b .target weird\neffect: .target \"target\"\neffect: .name c .chance 100 .duration x\nother: .a 1",
        );
        assert_eq!(e[0].target, Some(EffectTarget::Global));
        assert_eq!(e[1].target, Some(EffectTarget::Other("weird".into())));
        assert_eq!(e.len(), 3, "the nameless effect is dropped");
        assert_eq!(e[2].chance, None);
        assert_eq!(e[2].duration, None);
        assert_eq!(d.error_count(), 3);
        assert_eq!(d.unknown_records.len(), 1);
    }
}
