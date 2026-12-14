//! Compiled content tables (design doc sections 2 and 8).
//!
//! Built once from [`dd_data::GameData`]: skills, effects, hero classes and
//! monsters become flat `Vec`s indexed by `u16`. The step loop reads only
//! numbers from here. Anything the simulator cannot model is recorded as an
//! `unsupported` reason on the skill/class it belongs to, so scenarios that
//! touch it can be excluded instead of guessed (CLAUDE.md rule 3).

use std::collections::BTreeMap;

use dd_data::brains::DesireKind;
use dd_data::effects::EffectTarget;
use dd_data::hero::{CombatSkill, HeroClass, RiposteSkill, SkillKind};
use dd_data::monster::{Monster, MonsterDmg, MonsterSkill};
use dd_data::{GameData, RankSet, TargetSpec};

use crate::items::{ItemDef, ItemTarget, MAX_ITEM_KINDS, TORCH_ID};
use crate::rules::SimRules;

/// Most effects one skill can carry.
pub const MAX_SKILL_EFFECTS: usize = 6;
/// Most operations one effect can carry.
pub const MAX_EFFECT_OPS: usize = 8;
/// Most skills one monster can carry.
pub const MAX_MONSTER_SKILLS: usize = 8;
/// "No index" marker.
pub const NONE16: u16 = u16::MAX;
/// Most entries of a weighted summon table.
pub const MAX_SUMMON_TABLE: usize = 8;

/// Which side a skill targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The opposing side.
    Enemy,
    /// The performer's own side (`@`).
    Ally,
    /// No ranked target: the performer itself.
    SelfOnly,
}

/// A combat stat a buff changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatKind {
    /// Accuracy (fraction).
    Acc,
    /// Dodge (fraction).
    Dodge,
    /// Protection (fraction).
    Prot,
    /// Speed (integer points).
    Spd,
    /// Crit chance (fraction).
    Crit,
    /// Low end of the damage range, multiplier delta.
    DmgLow,
    /// High end of the damage range, multiplier delta.
    DmgHigh,
    /// Stress received, multiplier delta.
    StressMult,
    /// Crit chance of attacks against this unit (fraction, effect key
    /// `buff_type crit_received_chance`).
    CritReceived,
    /// Healing received, multiplier delta (`hp_heal_received_percent`).
    HealReceived,
    /// Stun resistance (fraction).
    ResStun,
    /// Blight resistance (`resistance/poison`).
    ResBlight,
    /// Bleed resistance.
    ResBleed,
    /// Debuff resistance.
    ResDebuff,
    /// Move resistance.
    ResMove,
    /// Deathblow resistance.
    ResDeathblow,
    /// Disease resistance.
    ResDisease,
    /// Virtue chance of a resolve check, added (`resolve_check_percent`;
    /// additive reading [unverified]).
    VirtueChance,
    /// Max HP multiplier delta (diseases only; applied once on infection).
    MaxHp,
}

impl StatKind {
    /// This stat as one bit of a `u32` mask (see
    /// [`crate::items::StateKnowledge::library_buff_stats`]).
    pub const fn bit(self) -> u32 {
        1u32 << (self as u32)
    }
}

/// A stat change from a buff, before duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuffDelta {
    /// Stat.
    pub stat: StatKind,
    /// Change (fraction for rates, points for speed).
    pub amount: f32,
    /// Active only while the unit's stress is above this value
    /// (`rule_type stress_above`); `None` = always.
    pub stress_above: Option<i16>,
}

/// A compiled disease (quirk with `is_disease`).
#[derive(Debug, Clone, PartialEq)]
pub struct DiseaseDef {
    /// Quirk id.
    pub id: String,
    /// Weight in a random draw (`random_chance`).
    pub weight: f32,
    /// Lasting stat changes (whole battle).
    pub deltas: Vec<BuffDelta>,
    /// Reasons this disease cannot be simulated.
    pub unsupported: Vec<String>,
}

/// Resistances of a unit, as fractions.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Resist {
    /// Stun.
    pub stun: f32,
    /// Blight (`poison`).
    pub blight: f32,
    /// Bleed.
    pub bleed: f32,
    /// Debuff.
    pub debuff: f32,
    /// Move.
    pub mov: f32,
    /// Disease (heroes; 0 for monsters, which never catch one).
    pub disease: f32,
}

/// One operation of an effect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// Empty array slot.
    Nop,
    /// Stun for one turn.
    Stun,
    /// Bleed per turn for some rounds.
    Bleed { amount: i16, rounds: u8 },
    /// Blight per turn for some rounds.
    Blight { amount: i16, rounds: u8 },
    /// Push the target back this many lineup steps.
    Push(u8),
    /// Pull the target forward this many lineup steps.
    Pull(u8),
    /// Mark for some rounds.
    Mark { rounds: u8 },
    /// Performer guards the target for some rounds.
    Guard { rounds: u8 },
    /// Riposte for some rounds.
    Riposte { rounds: u8 },
    /// Heal HP.
    Heal(i16),
    /// Stress damage.
    Stress(i16),
    /// Stress heal.
    StressHeal(i16),
    /// Stat buff or debuff.
    Buff { delta: BuffDelta, rounds: u8 },
    /// Summon a monster (content index) at the back if there is room.
    Summon(u16),
    /// Remove bleed and blight.
    Cure,
    /// Stress per turn for some rounds (`dotStress`, "horror").
    Horror { amount: i16, rounds: u8 },
    /// Change the torch level by this many points (`torch_increase` /
    /// `torch_decrease`; global effects).
    Torch(i16),
    /// Kill the unit (`kill`).
    Kill,
    /// Remove the mark (`untag`).
    Untag,
    /// Remove the guards the unit gives (`clearguarding`).
    ClearGuarding,
    /// Remove the guard the unit receives (`clearguarded`).
    ClearGuarded,
    /// Summon one monster drawn from a weighted table
    /// (`Content::summon_tables` index; `summon_chances`).
    SummonTable(u16),
    /// Give a hero a disease (`Content::diseases` index), or a random one
    /// weighted by `random_chance` for [`NONE16`] (`.disease any`).
    Disease(u16),
    /// Remove every bleed stack (`cure_bleed`; compiled for supply item
    /// effects only, see `items`).
    CureBleed,
    /// Remove every blight stack (`cure_poison`; supply items only).
    CureBlight,
    /// Remove the timed stat changes that hurt the unit (`clear_debuff`;
    /// supply items only, `SimRules::clear_debuff_timed` [unverified]).
    ClearDebuff,
}

/// Condition of a conditional attack bonus, checked against the attacked
/// unit when the attack resolves (`keyStatus`, `monsterType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    /// `keyStatus "tagged"`: target is marked.
    Marked,
    /// `keyStatus "poisoned"`: target has blight.
    Blighted,
    /// `keyStatus "bleeding"`: target bleeds.
    Bleeding,
    /// `keyStatus "stunned"`: target is stunned.
    Stunned,
    /// `monsterType`: target is a monster of this type
    /// (`Content::enemy_types` index).
    MonsterType(u8),
}

/// Which resistance an effect is rolled against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResistKind {
    /// No resistance roll.
    None,
    /// Stun.
    Stun,
    /// Bleed.
    Bleed,
    /// Blight.
    Blight,
    /// Move.
    Move,
    /// Debuff (only when applied to an opponent).
    Debuff,
}

/// A compiled effect.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectDef {
    /// `.name`
    pub name: String,
    /// Applies to the performer instead of the target.
    pub on_performer: bool,
    /// Base chance (may exceed 1).
    pub chance: f32,
    /// Applies on hit.
    pub on_hit: bool,
    /// Applies on miss.
    pub on_miss: bool,
    /// Operations.
    pub ops: [Op; MAX_EFFECT_OPS],
    /// Used entries of `ops`.
    pub n_ops: u8,
    /// Resistance rolled against.
    pub resist: ResistKind,
    /// A global effect (`.target "global"`: torch changes), applied once
    /// per skill use like a performer effect.
    pub global: bool,
    /// `.queue true`: applied after the skill's other effects (S18). A
    /// skill's effect list is stored in data order with the queued effects
    /// moved to the end (stable).
    pub queue: bool,
    /// A conditional attack bonus (`keyStatus`/`monsterType` on a performer
    /// `combat_stat_buff`): its `Op::Buff` deltas add to the stats of the
    /// attack itself when the attacked unit meets the condition; it is never
    /// applied as a lasting buff (design 5, [unverified] timing).
    pub bonus: Option<Cond>,
    /// `.apply_once true` on a target effect: fine on a single-target
    /// skill, a strict reason on a skill that can hit several units
    /// (review m-C; checked where the skill is built).
    pub target_apply_once: bool,
    /// Reasons this effect cannot be simulated.
    pub unsupported: Vec<String>,
    /// Documented fallbacks used by this effect (reported, never silent).
    pub approximated: Vec<String>,
}

/// A compiled skill (hero combat skill at one level, monster skill, riposte).
#[derive(Debug, Clone, PartialEq)]
pub struct SkillDef {
    /// Skill id.
    pub id: String,
    /// Level (heroes) or 0.
    pub level: u8,
    /// Melee (can be riposted by default).
    pub melee: bool,
    /// Launch ranks as a bit mask (bit 0 = rank 1).
    pub launch: u8,
    /// Target ranks as a bit mask.
    pub target: u8,
    /// Target side.
    pub side: Side,
    /// Hits every listed rank.
    pub area: bool,
    /// Has a hit roll (opponent-side skill that is not a heal).
    pub attack: bool,
    /// Skill accuracy (fraction).
    pub atk: f32,
    /// Hero damage modifier on the weapon range (fraction).
    pub dmg_mod: f32,
    /// Monster damage range; `None` for heroes.
    pub dmg: Option<(i16, i16)>,
    /// Crit chance (fraction).
    pub crit: f32,
    /// Can crit.
    pub crit_valid: bool,
    /// Heal range.
    pub heal: Option<(i16, i16)>,
    /// Performer moves back this many steps.
    pub self_back: u8,
    /// Performer moves forward this many steps.
    pub self_fwd: u8,
    /// Effect indices.
    pub effects: [u16; MAX_SKILL_EFFECTS],
    /// Used entries of `effects`.
    pub n_effects: u8,
    /// Uses per battle, 0 = unlimited.
    pub per_battle_limit: u8,
    /// `.is_stall_invalidating` (hero skills): counts towards resetting the
    /// stall counter (`stall` module, off by default).
    pub stall_invalidating: bool,
    /// Ignores guard.
    pub ignore_guard: bool,
    /// Ignores protection.
    pub ignore_prot: bool,
    /// An ally-side single-target skill may target the performer.
    pub self_target_valid: bool,
    /// Can trigger riposte.
    pub can_be_riposted: bool,
    /// Extra random targets (`extra_targets_count`) added with chance
    /// `extra_targets_chance` on a single-target use.
    pub extra_targets: u8,
    /// Chance of the extra targets.
    pub extra_targets_chance: f32,
    /// Reasons this skill cannot be simulated.
    pub unsupported: Vec<String>,
    /// Absent values read as a neutral number (reported, never silent).
    pub approximated: Vec<String>,
}

/// One weapon level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponLvl {
    /// Accuracy modifier.
    pub acc: f32,
    /// Damage range.
    pub dmg: (i16, i16),
    /// Crit chance.
    pub crit: f32,
    /// Speed.
    pub spd: i16,
}

/// One armour level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmourLvl {
    /// Dodge.
    pub dodge: f32,
    /// Protection.
    pub prot: f32,
    /// Max HP.
    pub hp: i16,
    /// Speed.
    pub spd: i16,
}

/// A hero skill id with its compiled levels.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroSkill {
    /// Skill id.
    pub id: String,
    /// Skill index per level (0-4), `None` if that level is absent.
    pub levels: Vec<Option<u16>>,
}

/// A compiled hero class.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroDef {
    /// Class id.
    pub id: String,
    /// Weapon levels (`None` entries could not be read).
    pub weapons: Vec<Option<WeaponLvl>>,
    /// Armour levels.
    pub armours: Vec<Option<ArmourLvl>>,
    /// Combat skills.
    pub skills: Vec<HeroSkill>,
    /// Move skill `(back, forward)`.
    pub move_range: Option<(u8, u8)>,
    /// Riposte skill index.
    pub riposte: u16,
    /// Resistances (`None` if the record is missing).
    pub resist: Option<Resist>,
    /// Deathblow resistance.
    pub deathblow: Option<f32>,
    /// Death's Door buffs, `None` if the class has no data.
    pub dd_buffs: Option<Vec<BuffDelta>>,
    /// Death's Door recovery buffs.
    pub dd_recovery: Vec<BuffDelta>,
    /// Heart-attack recovery buffs.
    pub ha_recovery: Vec<BuffDelta>,
    /// Class-level reasons this class cannot be simulated.
    pub unsupported: Vec<String>,
    /// Class-level simplifications.
    pub approximated: Vec<String>,
}

/// A compiled monster brain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrainDef {
    /// Weight per monster skill (aligned with `MonsterDef::skills`).
    pub skill_weight: [f32; MAX_MONSTER_SKILLS],
    /// Weight shared evenly by all usable skills (`random_skill`).
    pub random_skill_weight: f32,
    /// Cooldown in rounds per monster skill.
    pub cooldown: [u8; MAX_MONSTER_SKILLS],
    /// Weight added to every valid target.
    pub random_target: f32,
    /// Weight added to marked targets.
    pub marked_target: f32,
}

impl BrainDef {
    /// Uniform skills and targets (used when a monster has no brain data).
    pub fn uniform() -> Self {
        BrainDef {
            skill_weight: [0.0; MAX_MONSTER_SKILLS],
            random_skill_weight: 1.0,
            cooldown: [0; MAX_MONSTER_SKILLS],
            random_target: 1.0,
            marked_target: 0.0,
        }
    }
}

/// A compiled monster.
#[derive(Debug, Clone, PartialEq)]
pub struct MonsterDef {
    /// Variant id.
    pub id: String,
    /// Ranks occupied (1 or 2).
    pub size: u8,
    /// Max HP.
    pub hp: Option<i16>,
    /// Dodge.
    pub dodge: f32,
    /// Protection.
    pub prot: f32,
    /// Speed.
    pub spd: i16,
    /// Resistances.
    pub resist: Resist,
    /// Skill indices.
    pub skills: [u16; MAX_MONSTER_SKILLS],
    /// Used entries of `skills`.
    pub n_skills: u8,
    /// Brain.
    pub brain: BrainDef,
    /// Turns per round.
    pub turns_per_round: u8,
    /// Corpse class index.
    pub corpse: u16,
    /// Riposte skill index.
    pub riposte: u16,
    /// Enemy types (`enemy_type`) as a bit mask over `Content::enemy_types`.
    pub types: u32,
    /// Family (base class: the `monsters/<family>/` folder) as an index into
    /// `Content::families`, or [`NONE16`].
    pub family: u16,
    /// `life_link .base_class` as an index into `Content::families`, or
    /// [`NONE16`]: this unit is removed when the last unit of that family
    /// in the fight dies.
    pub life_link: u16,
    /// Attacks on this unit never miss (`battle_modifier .can_be_missed
    /// False`; corpses).
    pub never_missed: bool,
    /// Counts towards the stall penalty
    /// (`battle_modifier .does_count_towards_stall_penalty True`; absent =
    /// false [unverified]); only read when the stall model is on.
    pub stall_counts: bool,
    /// A hero crit on this unit gives crit stress relief
    /// (`.can_relieve_stress_from_crit`, default true).
    pub crit_relief: bool,
    /// Killing this unit gives killing-blow relief
    /// (`.can_relieve_stress_from_killing_blow`, default true).
    pub kill_relief: bool,
    /// Can be picked as a random extra target (`.can_be_random_target`).
    pub random_target: bool,
    /// Ally skills of its own side may target it (`.is_valid_friendly_target`).
    pub friendly_target: bool,
    /// Can be guarded (`.can_be_guarded`).
    pub guardable: bool,
    /// Summons may take this unit's rank (`.can_be_summon_rank`); only
    /// reported (a strict reason in fights with summons).
    pub summon_rank: bool,
    /// `wave_spawning .prefers_front`; only reported for summoned units.
    pub prefers_front: bool,
    /// Rounds this unit stays after it appears (`life_time
    /// .alive_round_limit`), 0 = no limit.
    pub life_rounds: u8,
    /// A kill by a crit leaves the corpse (`death_class .is_valid_on_crit`;
    /// absent = true [unverified, reported]).
    pub corpse_on_crit: bool,
    /// A kill by bleed or blight leaves the corpse (`.is_valid_on_bleed_dot`
    /// / `.is_valid_on_blight_dot`; absent = false [unverified, reported]).
    pub corpse_on_dot: bool,
    /// Stat changes every other living monster of its side gets while this
    /// unit lives (`battle_modifier .living_other_enemy_buffs`, reading
    /// [unverified]).
    pub aura: Vec<BuffDelta>,
    /// Reasons this monster cannot be simulated.
    pub unsupported: Vec<String>,
    /// Simplifications applied to this monster.
    pub approximated: Vec<String>,
    /// Reasons that also hold when the unit is only a corpse (records,
    /// battle modifiers; not skills, turns or brain).
    pub corpse_unsupported: Vec<String>,
    /// Simplifications that also hold when the unit is only a corpse.
    pub corpse_approximated: Vec<String>,
}

/// Notes from compiling content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContentReport {
    /// `rules.json` keys that were absent; the rule they feed is disabled.
    /// Strict scenarios reject these unless allow-listed.
    pub missing_rules: Vec<&'static str>,
    /// `rules.json` keys that were absent and replaced by a documented
    /// fallback number (`SimRules::fallback`); reported as approximated.
    pub fallback_rules: Vec<&'static str>,
    /// Free-form notes.
    pub notes: Vec<String>,
    /// Supply items (`effect:` records flagged `.item`) that are not in
    /// [`Content::items`], with the reason (item id -> reason). An inventory
    /// entry with such an id is excluded and reported with this text.
    pub item_exclusions: BTreeMap<String, String>,
}

/// All compiled tables.
#[derive(Debug, Clone)]
pub struct Content {
    /// Rule numbers.
    pub rules: SimRules,
    /// Skills.
    pub skills: Vec<SkillDef>,
    /// Effects.
    pub effects: Vec<EffectDef>,
    /// Hero classes.
    pub heroes: Vec<HeroDef>,
    /// Monsters.
    pub monsters: Vec<MonsterDef>,
    /// Hero class id -> index.
    pub hero_index: BTreeMap<String, u16>,
    /// Monster id -> index.
    pub monster_index: BTreeMap<String, u16>,
    /// Compile notes.
    pub report: ContentReport,
    /// Keys of `report.missing_rules` the user accepts as "rule off" in
    /// strict scenarios (explicit allow-list; empty by default).
    pub allowed_missing_rules: Vec<String>,
    /// Monster enemy-type names (`enemy_type .id`), indexed by bit.
    pub enemy_types: Vec<String>,
    /// Monster family names (folder names), indexed by `MonsterDef::family`.
    pub families: Vec<String>,
    /// Weighted summon tables (`summon_monsters` + `summon_chances`).
    pub summon_tables: Vec<Vec<(u16, f32)>>,
    /// Diseases (quirks with `is_disease`), id order.
    pub diseases: Vec<DiseaseDef>,
    /// Some monster has an aura (`MonsterDef::aura`); skips the aura scan
    /// in the stat functions otherwise.
    pub has_auras: bool,
    /// Max HP multiplier of each quirk (diseases included) that changes it:
    /// the sum of its `combat_stat_multiply`/`max_hp` buffs with rule
    /// `always` (data: `tough` +0.1, `fragile` -0.1, `soft` -0.05, diseases
    /// -0.1/-0.2). Used to resolve a hero's maximum HP from the save's quirk
    /// list; the save does not store these buffs.
    pub quirk_max_hp: BTreeMap<String, f32>,
    /// Quirk max HP buffs under a rule other than `always`, per quirk
    /// (data: `natural` +0.2 under `no_trinkets`). Not counted in
    /// [`Content::quirk_max_hp`]; the caller evaluates the rules it can
    /// (see [`Content::quirks_ruled_max_hp`]).
    pub quirk_max_hp_rules: BTreeMap<String, Vec<RuledMaxHp>>,
    /// Overstress traits (afflictions and virtues) by id.
    pub traits: BTreeMap<String, TraitDef>,
    /// Monster max HP modifier of campaign modes with an override layer,
    /// keyed by the save's `game_mode` (`new_game_plus_monster_max_hp_modifier`
    /// of `bloodmoon` / `new_game_plus`, 0.2 in the install). Empty after
    /// [`Content::from_game_data`] (the loader skips `modes/`); the caller
    /// fills it from `dd_data::mode_monster_max_hp_modifiers`.
    pub mode_monster_max_hp: BTreeMap<String, f32>,
    /// Trinkets by id (empty when the install has no readable `trinkets/`).
    pub trinkets: BTreeMap<String, TrinketDef>,
    /// Combat items the action space can use, in action order (kind `k` is
    /// action `ITEM_BASE + k`): the torch first, then the supplies of the
    /// data in id order whose effect record is fully understood, at most
    /// `items::MAX_ITEM_KINDS` in all. The kinds follow the data, so a
    /// model trained on one install's action meaning is tied to it.
    pub items: Vec<ItemDef>,
}

/// A max HP multiplier that applies only under a buff rule.
#[derive(Debug, Clone, PartialEq)]
pub struct RuledMaxHp {
    /// `rule_type` (`no_trinkets`, ...).
    pub rule: String,
    /// `is_false_rule`: the buff applies when the rule does NOT hold.
    pub negated: bool,
    /// Multiplier delta.
    pub amount: f32,
}

/// What a hero knows about its max HP rules.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeroRuleFacts {
    /// Whether the hero has trinkets equipped (`no_trinkets` holds when
    /// false).
    pub has_trinkets: bool,
}

/// A compiled trinket (`trinkets/*.json` + the buff library).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrinketDef {
    /// Trinket id.
    pub id: String,
    /// Classes that may equip it (empty = any).
    pub classes: Vec<String>,
    /// `rarity` as written in the data.
    pub rarity: Option<String>,
    /// Summed max HP multiplier of its always-active buffs.
    pub max_hp: f32,
    /// Its other buffs the simulator models (whole battle).
    pub deltas: Vec<BuffDelta>,
    /// Its buffs the simulator does not model or cannot find (ids).
    pub unmodelled: Vec<String>,
}

/// What a hero's equipped trinkets do in the simulator.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrinketEffects {
    /// Summed max HP multiplier.
    pub max_hp: f32,
    /// Stat changes for the whole battle.
    pub deltas: Vec<BuffDelta>,
    /// Reasons the trinkets are not fully resolved (unknown id, class
    /// restriction, unmodelled buff); empty = fully resolved.
    pub unresolved: Vec<String>,
}

/// A compiled overstress trait (`shared/trait/trait_library.json`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TraitDef {
    /// Trait id (`fearful`, `stalwart`, ...).
    pub id: String,
    /// `overstress_type` is `virtue` (else an affliction).
    pub virtue: bool,
    /// Summed max HP multiplier of its buffs.
    pub max_hp: f32,
    /// Its other buffs the simulator models (whole battle).
    pub deltas: Vec<BuffDelta>,
    /// Its buffs the simulator does not model (ids), reported.
    pub unmodelled: Vec<String>,
    /// Act-out table and onset flag (module `affliction`, A7a).
    pub behaviour: crate::affliction::TraitBehaviour,
}

impl Content {
    /// Summed max HP multiplier of the given quirks (unknown ids and quirks
    /// without a max HP buff add nothing).
    pub fn quirks_max_hp_multiplier<'q>(&self, quirks: impl IntoIterator<Item = &'q str>) -> f32 {
        quirks
            .into_iter()
            .filter_map(|q| self.quirk_max_hp.get(q))
            .sum()
    }

    /// Monster max HP modifier for a profile's `game_mode`: 0 for `darkest`
    /// and `radiant` (no override layer; [unverified] that the base
    /// `rules.json` value does not apply there), the mode's value for
    /// `bloodmoon` / `new_game_plus`, `None` when the mode is unknown or
    /// missing (the caller reports it).
    pub fn monster_max_hp_modifier(&self, game_mode: Option<&str>) -> Option<f32> {
        match game_mode? {
            "darkest" | "radiant" => Some(0.0),
            m => self.mode_monster_max_hp.get(m).copied(),
        }
    }

    /// Max HP multiplier of the given quirks' rule-bound buffs whose rule
    /// can be evaluated from `facts` (`no_trinkets`), and whether any such
    /// buff had a rule that cannot be evaluated (then it is not counted).
    pub fn quirks_ruled_max_hp<'q>(
        &self,
        quirks: impl IntoIterator<Item = &'q str>,
        facts: HeroRuleFacts,
    ) -> (f32, bool) {
        let (mut m, mut unknown) = (0.0f32, false);
        for r in quirks
            .into_iter()
            .filter_map(|q| self.quirk_max_hp_rules.get(q))
            .flatten()
        {
            let holds = match r.rule.as_str() {
                "no_trinkets" => !facts.has_trinkets,
                _ => {
                    unknown = true;
                    continue;
                }
            };
            if holds != r.negated {
                m += r.amount;
            }
        }
        (m, unknown)
    }
}

fn mask(r: RankSet) -> u8 {
    r.iter().fold(0u8, |m, rank| m | 1 << (rank - 1))
}

fn frac(p: Option<dd_data::Percent>) -> f32 {
    p.map_or(0.0, |p| p.fraction() as f32)
}

struct Builder<'a> {
    data: &'a GameData,
    rules: SimRules,
    effects: Vec<EffectDef>,
    effect_index: BTreeMap<String, u16>,
    skills: Vec<SkillDef>,
    monster_ids: BTreeMap<String, u16>,
    enemy_types: Vec<String>,
    families: Vec<String>,
    summon_tables: Vec<Vec<(u16, f32)>>,
    diseases: Vec<DiseaseDef>,
    /// Compiling a supply item effect: the operation keys of
    /// `items` (`cure_bleed`, `cure_poison`, `clear_debuff`) are read.
    /// Skills never use them (their effects stay unsupported as before).
    item_mode: bool,
}

impl Content {
    /// Compiles every hero class and monster of `data`.
    pub fn from_game_data(data: &GameData, base: SimRules) -> Content {
        let mut report = ContentReport::default();
        let rules = match &data.rules {
            Some(r) => base.with_data(r, &mut report.missing_rules, &mut report.fallback_rules),
            None => {
                report
                    .notes
                    .push("shared/rules.json missing: every data rule disabled".into());
                base.without_data(&mut report.missing_rules, &mut report.fallback_rules)
            }
        };
        let monster_ids: BTreeMap<String, u16> = data
            .monsters
            .keys()
            .enumerate()
            .map(|(i, k)| (k.clone(), i as u16))
            .collect();
        // Families first, so life links can name any family of the data.
        let mut families: Vec<String> = data
            .monsters
            .values()
            .filter_map(|m| m.family.clone())
            .collect();
        families.sort();
        families.dedup();
        let mut b = Builder {
            data,
            rules,
            effects: Vec::new(),
            effect_index: BTreeMap::new(),
            skills: Vec::new(),
            monster_ids,
            enemy_types: Vec::new(),
            families,
            summon_tables: Vec::new(),
            diseases: Vec::new(),
            item_mode: false,
        };
        b.diseases = b.compile_diseases();
        let (quirk_max_hp, quirk_max_hp_rules) = b.compile_quirk_max_hp();
        let traits = b.compile_traits();
        let trinkets = b.compile_trinkets();
        let heroes: Vec<HeroDef> = data.heroes.values().map(|h| b.hero(h)).collect();
        let monsters: Vec<MonsterDef> = data.monsters.values().map(|m| b.monster(m)).collect();
        // After heroes and monsters, so the effect indices of skills do not
        // move.
        let items = b.compile_items(&mut report.item_exclusions);
        let has_auras = monsters.iter().any(|m| !m.aura.is_empty());
        let hero_index = heroes
            .iter()
            .enumerate()
            .map(|(i, h)| (h.id.clone(), i as u16))
            .collect();
        Content {
            rules: b.rules,
            skills: b.skills,
            effects: b.effects,
            heroes,
            monsters,
            hero_index,
            monster_index: b.monster_ids,
            report,
            allowed_missing_rules: Vec::new(),
            enemy_types: b.enemy_types,
            families: b.families,
            summon_tables: b.summon_tables,
            diseases: b.diseases,
            has_auras,
            quirk_max_hp,
            quirk_max_hp_rules,
            traits,
            mode_monster_max_hp: BTreeMap::new(),
            trinkets,
            items,
        }
    }

    /// Ids of [`Content::items`] in kind (action) order: what a checkpoint
    /// trained on this data must record, since kind `k >= 1` means the
    /// supply at index `k` of the install it was trained on.
    pub fn item_ids(&self) -> Vec<&str> {
        self.items.iter().map(|d| d.id.as_str()).collect()
    }

    /// What the given equipped trinkets do for a hero of `class`. Nothing is
    /// guessed: an unknown id, a class restriction the hero violates (the
    /// trinket is then not applied) and a buff the simulator cannot model
    /// are listed in [`TrinketEffects::unresolved`].
    pub fn trinket_effects<'t>(
        &self,
        class: &str,
        ids: impl IntoIterator<Item = &'t str>,
    ) -> TrinketEffects {
        let mut out = TrinketEffects::default();
        for id in ids {
            let Some(t) = self.trinkets.get(id) else {
                out.unresolved.push(format!("{id}: unknown trinket"));
                continue;
            };
            if !t.classes.is_empty() && !t.classes.iter().any(|c| c == class) {
                out.unresolved
                    .push(format!("{id}: class restriction excludes {class}"));
                continue;
            }
            if !t.max_hp.is_finite() {
                out.unresolved
                    .push(format!("{id}: max HP multiplier not finite"));
                continue;
            }
            out.max_hp += t.max_hp;
            out.deltas.extend(t.deltas.iter().copied());
            for b in &t.unmodelled {
                out.unresolved.push(format!("{id}: buff {b} not modelled"));
            }
        }
        out
    }

    /// Armour hit points of a class at an armour level (the base of a
    /// hero's maximum HP).
    pub fn hero_armour_hp(&self, class: &str, armour_level: u8) -> Option<i16> {
        let def = self.heroes.get(*self.hero_index.get(class)? as usize)?;
        def.armours
            .get(armour_level as usize)
            .copied()
            .flatten()
            .map(|a| a.hp)
    }

    /// Looks up a hero class.
    pub fn hero(&self, id: &str) -> Option<u16> {
        self.hero_index.get(id).copied()
    }

    /// Looks up a monster.
    pub fn monster(&self, id: &str) -> Option<u16> {
        self.monster_index.get(id).copied()
    }

    /// Reasons a skill (including its effects) cannot be simulated.
    pub fn skill_unsupported(&self, skill: u16) -> Vec<String> {
        let s = &self.skills[skill as usize];
        let mut out = s.unsupported.clone();
        for &e in &s.effects[..s.n_effects as usize] {
            for r in &self.effects[e as usize].unsupported {
                out.push(format!("effect {}: {r}", self.effects[e as usize].name));
            }
        }
        out
    }

    /// Simplifications of a skill (absent values read as neutral numbers,
    /// documented fallbacks of its effects).
    pub fn skill_approximated(&self, skill: u16) -> Vec<String> {
        let s = &self.skills[skill as usize];
        let mut out = s.approximated.clone();
        for &e in &s.effects[..s.n_effects as usize] {
            for r in &self.effects[e as usize].approximated {
                out.push(format!("effect {}: {r}", self.effects[e as usize].name));
            }
        }
        out
    }

    /// Monsters an effect list can bring into a fight (`Op::Summon`,
    /// every entry of an `Op::SummonTable`).
    pub fn summons_of(&self, effects: &[u16]) -> Vec<u16> {
        let mut out = Vec::new();
        for &e in effects {
            let ed = &self.effects[e as usize];
            for op in &ed.ops[..ed.n_ops as usize] {
                match *op {
                    Op::Summon(m) => out.push(m),
                    Op::SummonTable(t) => {
                        out.extend(self.summon_tables[t as usize].iter().map(|x| x.0));
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

/// Ops whose effect lasts for `.duration` rounds.
fn needs_duration(op: &Op) -> bool {
    matches!(
        op,
        Op::Bleed { .. }
            | Op::Blight { .. }
            | Op::Mark { .. }
            | Op::Guard { .. }
            | Op::Riposte { .. }
            | Op::Buff { .. }
            | Op::Horror { .. }
    )
}

/// Maps an effect stat key (`combat_stat_buff` keys) to a stat; `true` for
/// keys written as a percentage, `false` for integer points (speed).
fn effect_stat_key(k: &str) -> Option<(StatKind, bool)> {
    Some(match k {
        "attack_rating_add" => (StatKind::Acc, true),
        "defense_rating_add" => (StatKind::Dodge, true),
        "protection_rating_add" => (StatKind::Prot, true),
        "crit_chance_add" => (StatKind::Crit, true),
        "speed_rating_add" => (StatKind::Spd, false),
        "damage_low_multiply" => (StatKind::DmgLow, true),
        "damage_high_multiply" => (StatKind::DmgHigh, true),
        _ => return None,
    })
}

/// Maps an effect `buff_type` to a stat (`buff_amount` is a percentage).
fn effect_buff_type(k: &str) -> Option<StatKind> {
    Some(match k {
        "crit_received_chance" => StatKind::CritReceived,
        "hp_heal_received_percent" => StatKind::HealReceived,
        _ => return None,
    })
}

/// The item id of a `district_<item>_override` effect name.
fn override_of(name: &str) -> Option<&str> {
    name.strip_prefix("district_")
        .and_then(|n| n.strip_suffix("_override"))
}

impl Builder<'_> {
    fn buff_deltas(&self, ids: &[String], why: &mut Vec<String>) -> Vec<BuffDelta> {
        let mut out = Vec::new();
        for id in ids {
            match self.data.buffs.get(id) {
                None => why.push(format!("unknown buff {id}")),
                Some(b) => match buff_delta(b) {
                    Some(d) if d.stat == StatKind::MaxHp => {
                        why.push(format!("buff {id}: max HP change outside a disease"));
                    }
                    Some(d) => out.push(d),
                    None => why.push(format!(
                        "buff {id}: stat {:?}/{:?} not modelled",
                        b.stat_type, b.stat_sub_type
                    )),
                },
            }
        }
        out
    }

    /// Max HP multiplier per quirk (rule `always` only), and the quirks'
    /// max HP buffs under any other rule.
    #[allow(clippy::type_complexity)]
    fn compile_quirk_max_hp(&self) -> (BTreeMap<String, f32>, BTreeMap<String, Vec<RuledMaxHp>>) {
        let mut out = BTreeMap::new();
        let mut ruled: BTreeMap<String, Vec<RuledMaxHp>> = BTreeMap::new();
        for q in self.data.quirks.values() {
            for b in q.buffs.iter().filter_map(|id| self.data.buffs.get(id)) {
                if b.stat_sub_type.as_deref() != Some("max_hp")
                    || buff_delta(b)
                        .is_some_and(|d| d.stat == StatKind::MaxHp && d.stress_above.is_none())
                {
                    continue;
                }
                // Rule-bound (or an unknown max HP stat type: kept with the
                // rule `?` so the caller reports it).
                let multiply = b.stat_type.as_deref() == Some("combat_stat_multiply");
                ruled.entry(q.id.clone()).or_default().push(RuledMaxHp {
                    rule: if multiply {
                        b.rule_type.clone().unwrap_or_else(|| "?".into())
                    } else {
                        "?".into()
                    },
                    negated: b.is_false_rule == Some(true),
                    amount: b.amount.unwrap_or(0.0) as f32,
                });
            }
            let m: f32 = q
                .buffs
                .iter()
                .filter_map(|id| self.data.buffs.get(id))
                .filter_map(buff_delta)
                .filter(|d| d.stat == StatKind::MaxHp && d.stress_above.is_none())
                .map(|d| d.amount)
                .sum();
            if m != 0.0 && m.is_finite() {
                out.insert(q.id.clone(), m);
            }
        }
        (out, ruled)
    }

    /// Trinkets: always-active buffs become stat changes; a max HP buff
    /// under any other rule, a stat the simulator does not model, a rule it
    /// cannot evaluate (hp thresholds, light, ...) or a buff id missing from
    /// the buff library goes to `unmodelled`.
    fn compile_trinkets(&self) -> BTreeMap<String, TrinketDef> {
        let mut out = BTreeMap::new();
        for t in self.data.trinkets.values() {
            let mut d = TrinketDef {
                id: t.id.clone(),
                classes: t.hero_class_requirements.clone(),
                rarity: t.rarity.clone(),
                ..TrinketDef::default()
            };
            // A list the loader could not read is unknown, not empty.
            for k in &t.unreadable {
                d.unmodelled.push(format!("<unreadable {k}>"));
            }
            for id in &t.buffs {
                let Some(b) = self.data.buffs.get(id) else {
                    d.unmodelled.push(id.clone());
                    continue;
                };
                match buff_delta(b) {
                    Some(x) if x.stat == StatKind::MaxHp && x.stress_above.is_none() => {
                        d.max_hp += x.amount;
                    }
                    Some(x) if x.stat != StatKind::MaxHp => d.deltas.push(x),
                    _ => d.unmodelled.push(id.clone()),
                }
            }
            out.insert(t.id.clone(), d);
        }
        out
    }

    /// Overstress traits. A buff under the trait's own rule (`virtued` for
    /// a virtue, `afflicted` for an affliction) counts as always active;
    /// trap resistance has no meaning inside a fight and is dropped; any
    /// other buff the simulator cannot model is listed in `unmodelled`.
    fn compile_traits(&self) -> BTreeMap<String, TraitDef> {
        let mut out = BTreeMap::new();
        for t in self.data.traits.values() {
            let virtue = t.overstress_type.as_deref() == Some("virtue");
            let own = if virtue { "virtued" } else { "afflicted" };
            let mut d = TraitDef {
                id: t.id.clone(),
                virtue,
                behaviour: crate::affliction::compile_behaviour(t),
                ..TraitDef::default()
            };
            for id in &t.buff_ids {
                let Some(b) = self.data.buffs.get(id) else {
                    d.unmodelled.push(id.clone());
                    continue;
                };
                if b.stat_type.as_deref() == Some("resistance")
                    && b.stat_sub_type.as_deref() == Some("trap")
                {
                    continue;
                }
                let mut b = b.clone();
                if b.rule_type.as_deref() == Some(own) && b.is_false_rule != Some(true) {
                    b.rule_type = Some("always".into());
                }
                match buff_delta(&b) {
                    Some(x) if x.stat == StatKind::MaxHp && x.stress_above.is_none() => {
                        d.max_hp += x.amount;
                    }
                    Some(x) if x.stat != StatKind::MaxHp => d.deltas.push(x),
                    _ => d.unmodelled.push(id.clone()),
                }
            }
            out.insert(t.id.clone(), d);
        }
        out
    }

    /// Diseases from the quirk table. Buffs that only act outside combat
    /// (camp healing, food) are dropped [design: no meaning inside one
    /// fight]; any other unmodelled buff makes the disease unsupported.
    fn compile_diseases(&self) -> Vec<DiseaseDef> {
        let mut out = Vec::new();
        for q in self.data.quirks.values() {
            if q.is_disease != Some(true) {
                continue;
            }
            let mut why = Vec::new();
            let weight = q.extra.get("random_chance").and_then(|v| v.as_f64());
            if weight.is_none() {
                why.push("no random_chance".into());
            }
            let mut deltas = Vec::new();
            for id in &q.buffs {
                let Some(b) = self.data.buffs.get(id) else {
                    why.push(format!("unknown buff {id}"));
                    continue;
                };
                let out_of_combat = b.rule_type.as_deref() == Some("in_camp")
                    || b.stat_type.as_deref() == Some("food_consumption_percent");
                match buff_delta(b) {
                    Some(d) => deltas.push(d),
                    None if out_of_combat => {}
                    None => why.push(format!(
                        "buff {id}: stat {:?}/{:?} rule {:?} not modelled",
                        b.stat_type, b.stat_sub_type, b.rule_type
                    )),
                }
            }
            // `BattleState::diseases` is a 64-bit set.
            if out.len() >= 64 {
                why.push("more than 64 diseases".into());
            }
            out.push(DiseaseDef {
                id: q.id.clone(),
                weight: weight.unwrap_or(0.0).max(0.0) as f32,
                deltas,
                unsupported: why,
            });
        }
        out
    }

    fn effect(&mut self, name: &str) -> Option<u16> {
        if let Some(&i) = self.effect_index.get(name) {
            return Some(i);
        }
        let e = self.data.effects.get(name)?;
        let mut why = Vec::new();
        let mut approx = Vec::new();
        let (on_performer, global) = match &e.target {
            Some(EffectTarget::Target) | None => (false, false),
            Some(EffectTarget::Performer) => (true, false),
            Some(EffectTarget::Global) => (false, true),
            Some(other) => {
                why.push(format!("target {other:?}"));
                (false, false)
            }
        };
        let p = &e.params;
        // Conditional attack bonus: a `combat_stat_buff` on the performer
        // gated by the attacked unit's status or type (data: Smite "Unholy
        // Killer", Pistol Shot "HW Pistol Dmg Marked", monster "Damage Marked
        // Target"; the wiki lists them as damage bonuses against Unholy or
        // Marked targets, S14, S15).
        let mut cond = None;
        if let Some(w) = p.words("keyStatus") {
            cond = match w.first().map(String::as_str) {
                Some("tagged") => Some(Cond::Marked),
                Some("poisoned") => Some(Cond::Blighted),
                Some("bleeding") => Some(Cond::Bleeding),
                Some("stunned") => Some(Cond::Stunned),
                other => {
                    why.push(format!("keyStatus {other:?}"));
                    None
                }
            };
        }
        if let Some(w) = p.words("monsterType") {
            match w.first() {
                Some(t) if cond.is_none() => {
                    let i = match self.enemy_types.iter().position(|x| x == t) {
                        Some(i) => i,
                        None => {
                            self.enemy_types.push(t.clone());
                            self.enemy_types.len() - 1
                        }
                    };
                    if i < 32 {
                        cond = Some(Cond::MonsterType(i as u8));
                    } else {
                        why.push("more than 32 enemy types".into());
                    }
                }
                _ => why.push("monsterType with keyStatus or no value".into()),
            }
        }
        // Durations: a missing or out-of-range `.duration` is reported where
        // an op needs one (never replaced silently). `-1` lasts the whole
        // battle (S16: it stays until the next camp) when the switch allows it.
        let mut permanent = false;
        let rounds = match e.duration {
            Some(d) if (0..=254).contains(&d) => d as u8,
            Some(-1) if self.rules.negative_duration_is_battle => {
                permanent = true;
                crate::state::PERMANENT
            }
            Some(d) => {
                why.push(format!("duration {d}"));
                0
            }
            None => 0,
        };
        // Amounts: a valueless or non-integer amount is reported, not 0.
        let int = |k: &str, why: &mut Vec<String>| match p.int(k) {
            Some(v) => v.clamp(-30_000, 30_000) as i16,
            None => {
                why.push(format!("effect key {k} without an integer value"));
                0
            }
        };
        let mut ops: Vec<Op> = Vec::new();
        const BENIGN: &[&str] = &[
            // Read below (`EffectDef::queue`).
            "queue",
            "combat_stat_buff",
            "summon_erase_data_on_roll",
            // On about 1,270 of the real install's effects: a positive /
            // negative label for curio outcomes [guess from the name and the
            // values]; no combat meaning is known, so it is not a reason to
            // reject an effect.
            "curio_result_type",
            // Loot of summoned units: no combat meaning.
            "summon_can_spawn_loot",
            // UI flag (whether the tooltip lists the effect).
            "has_description",
            // The sim never adds a crit bonus to effect rolls (ledger), so
            // "this effect ignores that bonus" is what it already does.
            "crit_doesnt_apply_to_roll",
            // Read as the condition above.
            "keyStatus",
            "monsterType",
        ];
        let lineup_steps = |v: i16, k: &str, why: &mut Vec<String>| {
            if !(0..=3).contains(&v) {
                why.push(format!("{k} {v}"));
            }
            v.clamp(0, 3) as u8
        };
        let mut stat_ops = 0usize;
        let mut summon_ids: Vec<String> = Vec::new();
        for param in p.0.iter() {
            let k = param.name.as_str();
            if let Some((stat, pct)) = effect_stat_key(k) {
                let amount = if pct {
                    p.percent(k).map(|v| v as f32)
                } else {
                    p.int(k).map(|v| v as f32)
                };
                match amount {
                    Some(amount) => {
                        stat_ops += 1;
                        ops.push(Op::Buff {
                            delta: BuffDelta {
                                stat,
                                amount,
                                stress_above: None,
                            },
                            rounds,
                        });
                    }
                    None => why.push(format!("effect key {k} without a usable value")),
                }
                continue;
            }
            match k {
                "stun" => ops.push(Op::Stun),
                "dotBleed" => ops.push(Op::Bleed {
                    amount: int(k, &mut why),
                    rounds,
                }),
                "dotPoison" => ops.push(Op::Blight {
                    amount: int(k, &mut why),
                    rounds,
                }),
                "dotStress" => ops.push(Op::Horror {
                    amount: int(k, &mut why),
                    rounds,
                }),
                "push" => {
                    let v = int(k, &mut why);
                    ops.push(Op::Push(lineup_steps(v, k, &mut why)));
                }
                "pull" => {
                    let v = int(k, &mut why);
                    ops.push(Op::Pull(lineup_steps(v, k, &mut why)));
                }
                "tag" => ops.push(Op::Mark { rounds }),
                "untag" => ops.push(Op::Untag),
                "guard" => ops.push(Op::Guard { rounds }),
                "clearguarding" | "clearguarded" => {
                    if p.int(k) == Some(1) {
                        ops.push(if k == "clearguarding" {
                            Op::ClearGuarding
                        } else {
                            Op::ClearGuarded
                        });
                    } else {
                        why.push(format!("{k} {:?}", p.get(k)));
                    }
                }
                "riposte" => ops.push(Op::Riposte { rounds }),
                "heal" => ops.push(Op::Heal(int(k, &mut why))),
                "stress" => ops.push(Op::Stress(int(k, &mut why))),
                "healstress" => ops.push(Op::StressHeal(int(k, &mut why))),
                "cure" => ops.push(Op::Cure),
                "cure_bleed" | "cure_poison" | "clear_debuff" if self.item_mode => {
                    match p.flag(k) {
                        Some(true) => ops.push(match k {
                            "cure_bleed" => Op::CureBleed,
                            "cure_poison" => Op::CureBlight,
                            _ => Op::ClearDebuff,
                        }),
                        Some(false) => {}
                        None => why.push(format!("{k} {:?}", p.get(k))),
                    }
                }
                "kill" => ops.push(Op::Kill),
                "disease" => {
                    let w = p.words(k).unwrap_or_default();
                    let which = match w.first().map(String::as_str) {
                        Some("any") => {
                            if self.diseases.iter().all(|d| d.weight <= 0.0) {
                                why.push("disease any: no disease with a weight".into());
                            }
                            for d in &self.diseases {
                                for r in &d.unsupported {
                                    why.push(format!("disease {}: {r}", d.id));
                                }
                            }
                            Some(NONE16)
                        }
                        Some(id) => match self.diseases.iter().position(|d| d.id == id) {
                            Some(i) => {
                                for r in &self.diseases[i].unsupported {
                                    why.push(format!("disease {id}: {r}"));
                                }
                                Some(i as u16)
                            }
                            None => {
                                why.push(format!("unknown disease {id}"));
                                None
                            }
                        },
                        None => {
                            why.push("disease without a value".into());
                            None
                        }
                    };
                    if let Some(d) = which {
                        ops.push(Op::Disease(d));
                    }
                }
                "torch_increase" => ops.push(Op::Torch(int(k, &mut why))),
                "torch_decrease" => ops.push(Op::Torch(-int(k, &mut why))),
                "buff_type" => {
                    let w = p.words(k).unwrap_or_default();
                    match (
                        w.first().and_then(|t| effect_buff_type(t)),
                        p.percent("buff_amount"),
                    ) {
                        (Some(stat), Some(a)) => {
                            stat_ops += 1;
                            ops.push(Op::Buff {
                                delta: BuffDelta {
                                    stat,
                                    amount: a as f32,
                                    stress_above: None,
                                },
                                rounds,
                            });
                        }
                        (None, _) => why.push(format!("buff_type {w:?}")),
                        (_, None) => why.push("buff_type without a percent buff_amount".into()),
                    }
                }
                "buff_amount" => {
                    if !p.contains("buff_type") {
                        why.push("buff_amount without buff_type".into());
                    }
                }
                "summon_monsters" => summon_ids = p.words(k).unwrap_or_default(),
                // v0 spawns exactly one unit at the back, always: anything
                // else is unsupported (review B-1).
                "summon_count" => {
                    if p.int(k) != Some(1) {
                        why.push(format!("summon_count {:?}", p.get(k)));
                    }
                }
                "summon_chances" => {}
                "summon_ranks" | "summon_limits" => {
                    why.push(format!("effect key {k}"));
                }
                // `apply_once`: a performer or global effect is applied once
                // per skill use anyway (section 3 rule 5), and so is a
                // target effect of a single-target skill. On a skill that can
                // hit several units (area, extra targets) the sim would apply
                // it per target, so the skill checks `target_apply_once`
                // (review m-C).
                "apply_once" => {
                    if p.flag(k).is_none() {
                        why.push(format!("apply_once {:?}", p.get(k)));
                    }
                }
                // `can_apply_on_death true` (299 effects: bleeds, blights,
                // pushes, pulls, shuffles) reads as "still applied when the
                // hit kills, i.e. to the corpse left behind" [guess from the
                // key name and the effect kinds]. The sim applies no on-hit
                // effect to a unit the hit killed (review M-A), so it is
                // reported per effect. `false` is what the sim does.
                "can_apply_on_death" => match p.flag(k) {
                    Some(false) => {}
                    Some(true) => approx.push(
                        "can_apply_on_death: in the game it likely still applies when the hit kills (to the corpse); the sim drops it on a killing blow [unverified]"
                            .into(),
                    ),
                    None => why.push(format!("can_apply_on_death {:?}", p.get(k))),
                },
                "buff_duration_type" => {
                    let w = p.words(k).unwrap_or_default();
                    if !(w.len() == 1 && w[0].eq_ignore_ascii_case("round")) {
                        why.push(format!("buff_duration_type {w:?}"));
                    }
                }
                // The item marker of a supply effect (read by `compile_items`).
                "item" if self.item_mode && p.flag(k) == Some(true) => {}
                _ if BENIGN.contains(&k) => {}
                other => why.push(format!("effect key {other}")),
            }
        }
        if !summon_ids.is_empty() || p.contains("summon_monsters") {
            self.summon_op(p, &summon_ids, &mut ops, &mut why);
        }
        // Buff-library `duration` / `duration_type` (review m-A): the sim
        // reads only stat, amount and rule from the library; the effect's
        // `.duration` sets how long the buff lasts. A library buff that
        // says `combat_end` is read as battle-long when the effect gives no
        // `.duration` (below); any other library duration is reported.
        let mut lib_battle_long = !e.buff_ids.is_empty();
        let mut lib_notes: Vec<String> = Vec::new();
        for id in &e.buff_ids {
            let Some(b) = self.data.buffs.get(id) else {
                lib_battle_long = false;
                continue;
            };
            if b.duration_type.as_deref() != Some("combat_end") {
                lib_battle_long = false;
            }
            if b.duration.is_some() || b.duration_type.is_some() {
                lib_notes.push(format!(
                    "buff {id}: library duration {:?} {:?}",
                    b.duration, b.duration_type
                ));
            }
            // Only used with `in_mode` rules, which are unsupported anyway.
            if b.remove_if_not_active == Some(true) {
                lib_notes.push(format!("buff {id}: library remove_if_not_active"));
            }
        }
        if !e.buff_ids.is_empty() {
            let deltas = self.buff_deltas(&e.buff_ids, &mut why);
            stat_ops += deltas.len();
            ops.extend(deltas.into_iter().map(|delta| Op::Buff { delta, rounds }));
        }
        if let Some(c) = cond {
            // Only the shape seen in the data is modelled: performer
            // stat changes and nothing else, chance 100%.
            if !on_performer || stat_ops == 0 || stat_ops != ops.len() {
                why.push("conditional effect that is not a performer stat bonus".into());
            }
            if e.chance.is_some_and(|c| c.fraction() < 1.0) {
                why.push("conditional bonus with chance below 100%".into());
            }
            let _ = c;
        }
        if global && !ops.iter().all(|o| matches!(o, Op::Torch(_))) {
            why.push("global effect other than a torch change".into());
        }
        // A stat buff without `.duration` lasts the documented default
        // (wiki S13: three rounds when nothing else is given), if enabled.
        // Bleed, blight, horror, mark, guard and riposte still need one.
        if e.duration.is_none() && cond.is_none() && ops.iter().any(needs_duration) {
            let only_buffs = ops
                .iter()
                .filter(|o| needs_duration(o))
                .all(|o| matches!(o, Op::Buff { .. }));
            match self.rules.default_buff_duration {
                _ if only_buffs && lib_battle_long && self.rules.negative_duration_is_battle => {
                    for o in ops.iter_mut() {
                        if let Op::Buff { rounds, .. } = o {
                            *rounds = crate::state::PERMANENT;
                        }
                    }
                    lib_notes.clear();
                    approx.push(
                        "no .duration: buff library says combat_end, buff lasts the battle [data; reading unverified]"
                            .into(),
                    );
                }
                Some(d) if only_buffs => {
                    for o in ops.iter_mut() {
                        if let Op::Buff { rounds, .. } = o {
                            *rounds = d;
                        }
                    }
                    approx.push(format!("no .duration: buff lasts {d} rounds [wiki]"));
                }
                _ => why.push("no .duration".into()),
            }
        }
        for n in lib_notes {
            approx.push(format!(
                "{n} not read; the effect's .duration (or the default) applies [unverified]"
            ));
        }
        if permanent
            && ops
                .iter()
                .any(|o| needs_duration(o) && !matches!(o, Op::Buff { .. }))
        {
            why.push("duration -1 on a non-buff operation".into());
        }
        let mut chance = frac(e.chance).max(0.0);
        if e.chance.is_none() {
            match self.rules.absent_effect_chance {
                Some(p) => {
                    chance = p;
                    approx.push(format!("no .chance: {:.0}% [data convention]", p * 100.0));
                }
                None => why.push("no .chance".into()),
            }
        }
        if ops.len() > MAX_EFFECT_OPS {
            why.push(format!("{} operations (max {MAX_EFFECT_OPS})", ops.len()));
            ops.truncate(MAX_EFFECT_OPS);
        }
        let resist = ops
            .iter()
            .map(|op| match op {
                Op::Stun => ResistKind::Stun,
                Op::Bleed { .. } => ResistKind::Bleed,
                Op::Blight { .. } => ResistKind::Blight,
                Op::Push(_) | Op::Pull(_) => ResistKind::Move,
                Op::Buff { .. } => ResistKind::Debuff,
                _ => ResistKind::None,
            })
            .find(|r| *r != ResistKind::None)
            .unwrap_or(ResistKind::None);
        let mut arr = [Op::Nop; MAX_EFFECT_OPS];
        arr[..ops.len()].copy_from_slice(&ops);
        let def = EffectDef {
            name: name.to_owned(),
            on_performer,
            chance,
            on_hit: e.on_hit.unwrap_or(true),
            on_miss: e.on_miss.unwrap_or(false),
            queue: p.flag("queue") == Some(true),
            ops: arr,
            n_ops: ops.len() as u8,
            resist,
            global,
            bonus: cond,
            target_apply_once: !on_performer && !global && p.flag("apply_once") == Some(true),
            unsupported: why,
            approximated: approx,
        };
        let i = self.effects.len() as u16;
        self.effects.push(def);
        self.effect_index.insert(name.to_owned(), i);
        Some(i)
    }

    /// Compiles the combat item catalog: the torch (kind 0, no effect
    /// record exists for it) and every `effect:` record flagged `.item`
    /// whose fields the compiler fully understands (see `items`). The
    /// others go to `excluded` (id -> reason), never approximated. Effects
    /// are read in id order, so the kinds are stable for one install.
    fn compile_items(&mut self, excluded: &mut BTreeMap<String, String>) -> Vec<ItemDef> {
        let mut items = vec![ItemDef::torch()];
        let data = self.data;
        let is_item = |e: &dd_data::effects::Effect| e.params.flag("item") == Some(true);
        for (name, e) in data.effects.iter() {
            if !is_item(e) || override_of(name).is_some() {
                continue;
            }
            if name == TORCH_ID {
                continue;
            }
            // Compile afresh in item mode (a skill may have cached the same
            // name without the item operation keys).
            self.effect_index.remove(name.as_str());
            let was = self.item_mode;
            self.item_mode = true;
            let idx = self.effect(name);
            self.item_mode = was;
            let Some(idx) = idx else { continue };
            let ed = &self.effects[idx as usize];
            let mut why: Vec<String> = ed.unsupported.clone();
            if ed.global {
                why.push("global effect".into());
            }
            if ed.bonus.is_some() {
                why.push("conditional effect".into());
            }
            if e.chance.is_some_and(|c| c.fraction() < 1.0) {
                why.push("chance below 100%".into());
            }
            // An item record without `.target` would be read as "a chosen
            // hero" by default: not assumed.
            if e.target.is_none() {
                why.push("no .target".into());
            }
            if ed.n_ops == 0 {
                why.push("no operation the simulator models".into());
            }
            for op in &ed.ops[..ed.n_ops as usize] {
                match op {
                    Op::Buff { delta, rounds } => {
                        if *rounds == 0 {
                            why.push("buff without a duration".into());
                        }
                        let _ = delta;
                    }
                    Op::CureBleed | Op::CureBlight | Op::Cure => {}
                    Op::ClearDebuff => {
                        if !self.rules.clear_debuff_timed {
                            why.push("clear_debuff (SimRules::clear_debuff_timed is off)".into());
                        }
                    }
                    other => why.push(format!("operation {other:?} is not a supply operation")),
                }
            }
            if !why.is_empty() {
                excluded.insert(name.clone(), why.join("; "));
                continue;
            }
            if items.len() >= MAX_ITEM_KINDS {
                excluded.insert(
                    name.clone(),
                    format!("no free action slot (at most {MAX_ITEM_KINDS} item kinds)"),
                );
                continue;
            }
            let mut approximated = ed.approximated.clone();
            if e.chance.is_none() {
                approximated
                    .push("no .chance: the item always applies [unverified for items]".into());
            }
            if ed.ops[..ed.n_ops as usize].contains(&Op::ClearDebuff) {
                approximated.push(
                    "clear_debuff removes the timed stat changes that hurt the unit, not the battle-long ones [unverified]"
                        .into(),
                );
            }
            if data
                .effects
                .keys()
                .any(|k| override_of(k) == Some(name.as_str()))
            {
                approximated.push(format!(
                    "district_{name}_override exists in the data (Crimson Court); not modelled, the base effect is used [unverified]"
                ));
            }
            // Every buff operation came from a library `buff_ids` entry
            // (none from an effect stat key): the buff is stored in a save
            // under the library's own stat type, sub-type and amount.
            let buff_ops = ed.ops[..ed.n_ops as usize]
                .iter()
                .filter(|o| matches!(o, Op::Buff { .. }))
                .count();
            let buffs_from_library = buff_ops > 0 && buff_ops == e.buff_ids.len();
            items.push(ItemDef {
                id: name.clone(),
                effect: idx,
                target: if ed.on_performer {
                    ItemTarget::User
                } else {
                    ItemTarget::Hero
                },
                buffs_from_library,
                approximated: approximated
                    .into_iter()
                    .map(|a| format!("item {name}: {a}"))
                    .collect(),
            });
        }
        items
    }

    /// Compiles `summon_monsters` (+ `summon_chances`): one type without
    /// chances is `Op::Summon`; otherwise a weighted table, one entry per
    /// listed monster, weights from `summon_chances` in the same order.
    fn summon_op(
        &mut self,
        p: &dd_data::Params,
        ids: &[String],
        ops: &mut Vec<Op>,
        why: &mut Vec<String>,
    ) {
        if !p.contains("summon_count") {
            why.push("summon without .summon_count".into());
        }
        let mut table = Vec::new();
        for id in ids {
            match self.monster_ids.get(id) {
                Some(&m) => table.push((m, 1.0f32)),
                None => why.push(format!("summon of unknown monster {id}")),
            }
        }
        if ids.is_empty() {
            why.push("summon of no monster".into());
            return;
        }
        match p.get("summon_chances") {
            None if table.len() == 1 => {
                ops.push(Op::Summon(table[0].0));
                return;
            }
            None => {
                why.push(format!(
                    "summon of {} monster types without chances",
                    ids.len()
                ));
                return;
            }
            Some(vals) => {
                let w: Vec<f32> = vals
                    .iter()
                    .filter_map(|v| match v {
                        dd_data::darkest::Value::Int(i) => Some(*i as f32),
                        dd_data::darkest::Value::Float(f) => Some(*f as f32),
                        _ => None,
                    })
                    .collect();
                if w.len() != vals.len()
                    || w.len() != table.len()
                    || w.iter().any(|x| !x.is_finite() || *x < 0.0)
                {
                    why.push(format!("summon_chances {vals:?} do not match the monsters"));
                    return;
                }
                if w.iter().sum::<f32>() <= 0.0 {
                    why.push("summon_chances sum to 0".into());
                    return;
                }
                // One monster: only `1.0` is read (the data's only single
                // value); another number might be a chance to summon at all.
                if w.len() == 1 && (w[0] - 1.0).abs() > 1e-6 {
                    why.push(format!("summon_chances {} for a single monster", w[0]));
                    return;
                }
                for (t, x) in table.iter_mut().zip(w) {
                    t.1 = x;
                }
            }
        }
        if table.len() == 1 {
            ops.push(Op::Summon(table[0].0));
        } else if table.len() > MAX_SUMMON_TABLE {
            why.push(format!(
                "summon table of {} monsters (max {MAX_SUMMON_TABLE})",
                table.len()
            ));
        } else {
            ops.push(Op::SummonTable(self.summon_tables.len() as u16));
            self.summon_tables.push(table);
        }
    }

    fn effects(
        &mut self,
        names: &[String],
        why: &mut Vec<String>,
    ) -> ([u16; MAX_SKILL_EFFECTS], u8) {
        let mut arr = [NONE16; MAX_SKILL_EFFECTS];
        let mut n = 0usize;
        for name in names {
            match self.effect(name) {
                None => why.push(format!("unknown effect {name}")),
                Some(_) if n == MAX_SKILL_EFFECTS => {
                    why.push(format!("more than {MAX_SKILL_EFFECTS} effects"));
                }
                Some(i) => {
                    arr[n] = i;
                    n += 1;
                }
            }
        }
        // Data order, `.queue true` effects moved to the end (stable): the
        // order skill resolution applies them in (design 5, B-1 of the
        // 2026-12-11 review: guard skills clear old guards first).
        let mut ordered = [NONE16; MAX_SKILL_EFFECTS];
        let mut k = 0;
        for pass_queue in [false, true] {
            for &i in &arr[..n] {
                if self.effects[i as usize].queue == pass_queue {
                    ordered[k] = i;
                    k += 1;
                }
            }
        }
        (ordered, n as u8)
    }

    /// A skill that can hit several units with an `apply_once` target
    /// effect: the game applies it once [reading of the key], the sim per
    /// target, so it is a strict reason (review m-C).
    fn apply_once_reasons(&self, effects: &[u16], why: &mut Vec<String>) {
        for &e in effects {
            let ed = &self.effects[e as usize];
            if ed.target_apply_once {
                why.push(format!(
                    "effect {}: apply_once target effect on a multi-target skill (the sim applies it per target)",
                    ed.name
                ));
            }
        }
    }

    fn push_skill(&mut self, s: SkillDef) -> u16 {
        self.skills.push(s);
        (self.skills.len() - 1) as u16
    }

    #[allow(clippy::too_many_arguments)]
    fn base_skill(
        &mut self,
        id: &str,
        level: u8,
        kind: Option<&SkillKind>,
        launch: Option<RankSet>,
        target: Option<TargetSpec>,
        effects: &[String],
        heal: Option<dd_data::IntRange>,
        why: &mut Vec<String>,
    ) -> SkillDef {
        let target = target.unwrap_or_default();
        if target.question_prefix {
            why.push("random-target (?) skill".into());
        }
        let side = if target.ranks.is_empty() {
            Side::SelfOnly
        } else if target.at_prefix {
            Side::Ally
        } else {
            Side::Enemy
        };
        let heal = heal.map(|r| (r.min as i16, r.max as i16));
        let (effects, n_effects) = self.effects(effects, why);
        if target.tilde_prefix {
            self.apply_once_reasons(&effects[..n_effects as usize], why);
        }
        if launch.is_none() {
            why.push("no launch ranks".into());
        }
        SkillDef {
            id: id.to_owned(),
            level,
            melee: matches!(kind, Some(SkillKind::Melee)),
            launch: launch.map_or(0, mask),
            target: mask(target.ranks),
            side,
            area: target.tilde_prefix,
            attack: side == Side::Enemy && heal.is_none(),
            atk: 0.0,
            dmg_mod: 0.0,
            dmg: None,
            crit: 0.0,
            crit_valid: true,
            heal,
            self_back: 0,
            self_fwd: 0,
            effects,
            n_effects,
            per_battle_limit: 0,
            stall_invalidating: false,
            ignore_guard: false,
            ignore_prot: false,
            self_target_valid: true,
            can_be_riposted: true,
            extra_targets: 0,
            extra_targets_chance: 0.0,
            unsupported: Vec::new(),
            approximated: Vec::new(),
        }
    }

    fn hero_skill(&mut self, s: &CombatSkill) -> u16 {
        let mut why = Vec::new();
        let mut d = self.base_skill(
            &s.id,
            s.level,
            s.kind.as_ref(),
            s.launch,
            s.target,
            &s.effects,
            s.heal,
            &mut why,
        );
        if d.attack && s.atk.is_none() {
            why.push("attack without .atk".into());
        }
        d.atk = frac(s.atk);
        d.dmg_mod = frac(s.dmg);
        d.crit = frac(s.crit);
        d.crit_valid = s.is_crit_valid.unwrap_or(true);
        if let Some(m) = s.move_ {
            d.self_back = m.backward;
            d.self_fwd = m.forward;
        }
        d.per_battle_limit = s.per_battle_limit.map_or(0, |v| v.min(255) as u8);
        d.stall_invalidating = s.is_stall_invalidating == Some(true);
        d.ignore_guard = s.ignore_guard.unwrap_or(false);
        d.ignore_prot = s.ignore_protection.unwrap_or(false);
        d.self_target_valid = s.self_target_valid.unwrap_or(true);
        if !s.valid_modes.is_empty() {
            why.push("hero modes".into());
        }
        if s.is_continue_turn == Some(true) {
            why.push("continue-turn skill".into());
        }
        if s.per_turn_limit.is_some() {
            why.push("per-turn limit".into());
        }
        for f in s.extra.0.iter() {
            why.push(format!("skill field {}", f.name));
        }
        d.unsupported = why;
        self.push_skill(d)
    }

    fn riposte_skill(&mut self, s: &RiposteSkill) -> u16 {
        let mut why = Vec::new();
        let mut d = self.base_skill(
            &s.id,
            s.level.unwrap_or(0),
            s.kind.as_ref(),
            Some(RankSet::from_ranks(&[1, 2, 3, 4])),
            Some(TargetSpec {
                ranks: RankSet::from_ranks(&[1, 2, 3, 4]),
                ..TargetSpec::default()
            }),
            &s.effects,
            None,
            &mut why,
        );
        if s.atk.is_none() {
            why.push("riposte without .atk".into());
        }
        // dd-data now reads a riposte `.dmg` as a modifier (hero files) or a
        // range (monster files); v0 models only the modifier form.
        let dmg_mod = match s.dmg {
            Some(MonsterDmg::Modifier(p)) => Some(p),
            Some(MonsterDmg::Range(_)) => {
                why.push("riposte with a damage range (monster riposte)".into());
                None
            }
            Some(MonsterDmg::Empty) | None => {
                d.approximated
                    .push(format!("riposte {}: no .dmg, 0% modifier", s.id));
                None
            }
        };
        if s.crit.is_none() {
            d.approximated
                .push(format!("riposte {}: no .crit, 0%", s.id));
        }
        d.atk = frac(s.atk);
        d.dmg_mod = frac(dmg_mod);
        d.crit = frac(s.crit);
        d.can_be_riposted = false;
        d.unsupported = why;
        self.push_skill(d)
    }

    fn monster_skill(&mut self, s: &MonsterSkill) -> u16 {
        let mut why = Vec::new();
        let mut d = self.base_skill(
            &s.id,
            s.level.unwrap_or(0),
            s.kind.as_ref(),
            s.launch,
            s.target,
            &s.effects,
            s.heal,
            &mut why,
        );
        if d.attack && s.atk.is_none() {
            why.push("attack without .atk".into());
        }
        d.atk = frac(s.atk);
        d.crit = frac(s.crit);
        d.crit_valid = s.is_crit_valid.unwrap_or(true);
        if d.attack && d.crit_valid && s.crit.is_none() {
            d.approximated.push(format!("{}: no .crit, 0%", s.id));
        }
        d.dmg = match s.dmg {
            Some(MonsterDmg::Range(r)) => Some((r.min as i16, r.max as i16)),
            Some(MonsterDmg::Modifier(_)) => {
                why.push("monster damage modifier".into());
                None
            }
            Some(MonsterDmg::Empty) | None => None,
        };
        if let Some(m) = s.move_ {
            d.self_back = m.backward;
            d.self_fwd = m.forward;
        }
        d.ignore_guard = s.ignore_guard.unwrap_or(false);
        d.ignore_prot = s.ignore_protection.unwrap_or(false);
        d.self_target_valid = s.self_target_valid.unwrap_or(true);
        d.can_be_riposted = s.can_be_riposted.unwrap_or(true);
        if s.is_continue_turn == Some(true) {
            why.push("continue-turn skill".into());
        }
        let count = s.extra.int("extra_targets_count");
        let chance = s.extra.float("extra_targets_chance");
        for f in s.extra.0.iter() {
            match f.name.as_str() {
                "extra_targets_count" | "extra_targets_chance" => {}
                other => why.push(format!("skill field {other}")),
            }
        }
        match (count, chance) {
            (None, None) => {}
            (Some(n), Some(p)) if (1..=3).contains(&n) && (0.0..=1.0).contains(&p) => {
                if d.area || d.side == Side::SelfOnly {
                    why.push("extra targets on an area or self skill".into());
                }
                self.apply_once_reasons(&d.effects[..d.n_effects as usize], &mut why);
                d.extra_targets = n as u8;
                d.extra_targets_chance = p as f32;
            }
            other => why.push(format!("extra targets {other:?}")),
        }
        d.unsupported = why;
        self.push_skill(d)
    }

    fn hero(&mut self, h: &HeroClass) -> HeroDef {
        let mut why = Vec::new();
        let weapons = h
            .weapons
            .iter()
            .map(|w| {
                // A level with any absent number is unusable (MissingData).
                Some(WeaponLvl {
                    acc: w.atk?.fraction() as f32,
                    dmg: w.dmg.map(|r| (r.min as i16, r.max as i16))?,
                    crit: w.crit?.fraction() as f32,
                    spd: w.spd? as i16,
                })
            })
            .collect();
        let armours = h
            .armours
            .iter()
            .map(|a| {
                Some(ArmourLvl {
                    dodge: a.def?.fraction() as f32,
                    prot: a.prot? as f32,
                    hp: a.hp? as i16,
                    spd: a.spd? as i16,
                })
            })
            .collect();
        let mut skills: Vec<HeroSkill> = Vec::new();
        for s in &h.skills {
            let idx = self.hero_skill(s);
            let entry = match skills.iter_mut().position(|e| e.id == s.id) {
                Some(p) => &mut skills[p],
                None => {
                    skills.push(HeroSkill {
                        id: s.id.clone(),
                        levels: Vec::new(),
                    });
                    skills.last_mut().expect("just pushed")
                }
            };
            let lvl = s.level as usize;
            if entry.levels.len() <= lvl {
                entry.levels.resize(lvl + 1, None);
            }
            entry.levels[lvl] = Some(idx);
        }
        let move_range = h
            .move_skills
            .first()
            .and_then(|m| m.move_)
            .map(|m| (m.backward, m.forward));
        let mut approx = Vec::new();
        if h.riposte_skills.len() > 1 {
            approx.push(format!(
                "{} riposte skills: the first is used (hero level not modelled)",
                h.riposte_skills.len()
            ));
        }
        let riposte = match h.riposte_skills.first() {
            Some(r) => self.riposte_skill(r),
            None => NONE16,
        };
        if let Some(r) = h.resistances.as_ref() {
            for (k, v) in [
                ("stun", r.stun),
                ("poison", r.poison),
                ("bleed", r.bleed),
                ("debuff", r.debuff),
                ("move", r.move_),
                ("disease", r.disease),
            ] {
                if v.is_none() {
                    why.push(format!("resistance {k} missing"));
                }
            }
        }
        let resist = h.resistances.as_ref().map(|r| Resist {
            stun: frac(r.stun),
            blight: frac(r.poison),
            bleed: frac(r.bleed),
            debuff: frac(r.debuff),
            mov: frac(r.move_),
            disease: frac(r.disease),
        });
        let deathblow = h
            .resistances
            .as_ref()
            .and_then(|r| r.death_blow)
            .map(|p| p.fraction() as f32);
        let mut dd_why = Vec::new();
        let dd = h.deaths_door.as_ref();
        let dd_buffs = dd
            .and_then(|d| d.buffs.as_ref())
            .map(|ids| self.buff_deltas(ids, &mut dd_why));
        let dd_recovery = dd
            .and_then(|d| d.recovery_buffs.as_ref())
            .map(|ids| self.buff_deltas(ids, &mut dd_why))
            .unwrap_or_default();
        let ha_recovery = dd
            .and_then(|d| d.recovery_heart_attack_buffs.as_ref())
            .map(|ids| self.buff_deltas(ids, &mut dd_why))
            .unwrap_or_default();
        why.extend(dd_why.into_iter().map(|w| format!("death's door: {w}")));
        if !h.modes.is_empty() {
            why.push("hero modes".into());
        }
        for r in &h.other_records {
            why.push(format!("record {} not modelled", r.name));
        }
        // Crit-triggered hero buffs (`crit: .effects`): not applied, listed
        // in every fight with the hero (ledger X).
        if let Some(cr) = &h.crit
            && !cr.effects.is_empty()
        {
            approx.push(format!(
                "crit effects {:?} not applied (hero crit buffs not modelled)",
                cr.effects
            ));
        }
        HeroDef {
            id: h.id.clone(),
            weapons,
            armours,
            skills,
            move_range,
            riposte,
            resist,
            deathblow,
            dd_buffs,
            dd_recovery,
            ha_recovery,
            unsupported: why,
            approximated: approx,
        }
    }

    fn monster(&mut self, m: &Monster) -> MonsterDef {
        let mut why = Vec::new();
        let mut approx = Vec::new();
        let stats = m.stats.as_ref();
        match stats {
            None => why.push("no stats record".into()),
            Some(st) => {
                for (k, missing) in [
                    ("def", st.def.is_none()),
                    ("prot", st.prot.is_none()),
                    ("spd", st.spd.is_none()),
                    ("stun_resist", st.stun_resist.is_none()),
                    ("poison_resist", st.poison_resist.is_none()),
                    ("bleed_resist", st.bleed_resist.is_none()),
                    ("debuff_resist", st.debuff_resist.is_none()),
                    ("move_resist", st.move_resist.is_none()),
                ] {
                    if missing {
                        why.push(format!("stats .{k} missing"));
                    }
                }
            }
        }
        let resist = stats.map_or(Resist::default(), |s| Resist {
            stun: frac(s.stun_resist),
            blight: frac(s.poison_resist),
            bleed: frac(s.bleed_resist),
            debuff: frac(s.debuff_resist),
            mov: frac(s.move_resist),
            disease: 0.0,
        });
        let mut skills = [NONE16; MAX_MONSTER_SKILLS];
        let mut n = 0;
        for s in &m.skills {
            if n == MAX_MONSTER_SKILLS {
                why.push(format!("more than {MAX_MONSTER_SKILLS} skills"));
                break;
            }
            skills[n] = self.monster_skill(s);
            n += 1;
        }
        let mut brain = BrainDef::uniform();
        match m
            .monster_brain
            .as_ref()
            .and_then(|id| self.data.brains.get(id))
        {
            None => approx.push("no brain data: uniform skill and target choice".into()),
            Some(b) => {
                brain.random_skill_weight = 0.0;
                brain.random_target = 0.0;
                let pos = |id: &str| m.skills.iter().take(n).position(|s| s.id == id);
                for d in &b.skill_selection_desires {
                    if d.data.base_chance.is_none() {
                        why.push(format!("skill desire {:?} without base_chance", d.kind));
                    }
                    let w = d.data.base_chance.unwrap_or(0.0) as f32;
                    match d.kind {
                        DesireKind::SpecificSkill => {
                            match d.data.combat_skill_id.as_deref().and_then(pos) {
                                Some(i) => brain.skill_weight[i] += w,
                                None => approx.push("desire names an unknown skill".into()),
                            }
                        }
                        DesireKind::RandomSkill => brain.random_skill_weight += w,
                        ref k => approx.push(format!("skill desire {k:?} ignored")),
                    }
                }
                for d in &b.target_selection_desires {
                    if d.data.base_chance.is_none() {
                        why.push(format!("target desire {:?} without base_chance", d.kind));
                    }
                    let w = d.data.base_chance.unwrap_or(0.0) as f32;
                    match d.kind {
                        DesireKind::RandomTarget => brain.random_target += w,
                        DesireKind::MarkedTarget => brain.marked_target += w,
                        ref k => approx.push(format!("target desire {k:?} ignored")),
                    }
                }
                if brain.random_target <= 0.0 {
                    brain.random_target = 1.0;
                    approx.push("no random_target weight: uniform fallback".into());
                }
                for c in &b.skill_cooldowns {
                    let Some(i) = pos(&c.combat_skill_id) else {
                        approx.push(format!("cooldown of unknown skill {}", c.combat_skill_id));
                        continue;
                    };
                    match c.amount {
                        Some(a) if (0.0..=255.0).contains(&a) => brain.cooldown[i] = a as u8,
                        other => why.push(format!(
                            "cooldown of {}: amount {other:?}",
                            c.combat_skill_id
                        )),
                    }
                }
                if !b.bonus_initiative_desires.is_empty() {
                    approx.push("bonus initiative desires ignored".into());
                }
            }
        }
        let corpse_id = m
            .death_class
            .as_ref()
            .and_then(|d| d.monster_class_id.as_ref());
        let corpse = match corpse_id {
            None => NONE16,
            Some(id) => match self.monster_ids.get(id) {
                Some(&i) => i,
                None => {
                    why.push(format!("death_class {id} unknown"));
                    NONE16
                }
            },
        };
        // Monster riposte rows carry a `.dmg` percent modifier, but monsters
        // have no weapon range to apply it to (review B-1).
        let riposte = match m.riposte_skills.first() {
            Some(r) => {
                why.push(format!("riposte skill {} (monster riposte damage)", r.id));
                self.riposte_skill(r)
            }
            None => NONE16,
        };
        // Life link: modelled in the sim (linked units are removed when the
        // last unit of the base family dies); the scenario report says when
        // a link can trigger in a fight.
        let family = m
            .family
            .as_ref()
            .and_then(|f| self.families.iter().position(|x| x == f))
            .map_or(NONE16, |i| i as u16);
        let life_link = match &m.life_link_base_class {
            None => NONE16,
            Some(b) => match self.families.iter().position(|x| x == b) {
                Some(i) => i as u16,
                None => {
                    why.push(format!("life link to unknown family {b}"));
                    NONE16
                }
            },
        };
        let mut types = 0u32;
        for t in &m.enemy_types {
            let i = match self.enemy_types.iter().position(|x| x == t) {
                Some(i) => i,
                None => {
                    self.enemy_types.push(t.clone());
                    self.enemy_types.len() - 1
                }
            };
            if i < 32 {
                types |= 1 << i;
            } else {
                why.push("more than 32 enemy types".into());
            }
        }
        // Records, battle modifiers and death-class fields (review B-2/M-1):
        // each is modelled, benign (no meaning inside one simulated fight,
        // reason given), approximated (reported per fight) or a strict
        // reason; nothing is dropped unreported. They also hold when the
        // unit is only a corpse.
        let mut rec_why = Vec::new();
        let mut rec_approx = Vec::new();
        let mut life_rounds = 0u8;
        for r in &m.other_records {
            let p = &r.params;
            match r.name.as_str() {
                // Presentation only.
                "battle_backdrop" | "audio_modifier" => {}
                // Loot rows without `.code` and dungeon-generation tweaks:
                // nothing inside a fight.
                "loot" | "mash_modifier" => {}
                // `prefskill -1` (or no value) is no preference. Any other
                // value has no known meaning [unverified]; the brain's
                // desires still pick skills, so it is reported.
                "personality" => match p.get("prefskill") {
                    Some([]) | None => {}
                    Some(_) if p.int("prefskill") == Some(-1) => {}
                    Some(v) => rec_approx.push(format!(
                        "personality .prefskill {v:?}: meaning unknown, not modelled [unverified]"
                    )),
                },
                // Trinket targeting flags: the sim has no trinkets.
                "additional_effect"
                    if p.0.iter().all(|f| {
                        matches!(
                            f.name.as_str(),
                            "is_valid_trinket_target" | "is_valid_trinket_attacker"
                        )
                    }) => {}
                "life_time" => {
                    for f in p.0.iter() {
                        match f.name.as_str() {
                            "alive_round_limit" => match p.int("alive_round_limit") {
                                Some(n) if (1..=254).contains(&n) => life_rounds = n as u8,
                                _ => rec_why.push(format!(
                                    "life_time .alive_round_limit {:?}",
                                    p.get("alive_round_limit")
                                )),
                            },
                            // Loot check on expiry: nothing inside a fight.
                            "does_check_for_loot" => {}
                            other => rec_why.push(format!("life_time .{other}")),
                        }
                    }
                }
                other => rec_why.push(format!("record {other} not modelled")),
            }
        }
        if life_rounds > 0 {
            rec_approx.push(format!(
                "removed {life_rounds} round starts after it appears [unverified timing]"
            ));
        }
        let bm = m.battle_modifier.clone().unwrap_or_default();
        if bm.can_be_damaged_directly == Some(false) {
            rec_why.push("battle modifier (damage immunity)".into());
        }
        let flag = |k: &str| bm.extra.flag(k);
        let mut aura = Vec::new();
        for f in bm.extra.0.iter() {
            match f.name.as_str() {
                // Modelled below.
                "can_relieve_stress_from_crit"
                | "can_relieve_stress_from_killing_blow"
                | "is_valid_friendly_target"
                | "can_be_summon_rank" => {
                    if flag(&f.name).is_none() {
                        rec_why.push(format!("battle modifier .{} not a flag", f.name));
                    }
                }
                // The sim has no affliction act-outs and no stall penalty
                // (ledger X), so these change nothing in it.
                "disabled_act_out_combat_start_turn_types" | "does_count_towards_stall_penalty" => {
                }
                // Hints for brain desires the sim does not read.
                "does_count_as_monster_size_for_monster_brain"
                | "does_count_as_guardable_for_monster_brain" => rec_approx.push(format!(
                    "battle modifier .{}: brain hint not modelled",
                    f.name
                )),
                "living_other_enemy_buffs" => {
                    let ids = bm.extra.words(&f.name).unwrap_or_default();
                    let mut w = Vec::new();
                    aura = self.buff_deltas(&ids, &mut w);
                    rec_why.extend(w.into_iter().map(|x| format!("aura: {x}")));
                    rec_approx.push(
                        "living_other_enemy_buffs: buffs every other living monster of its side while it lives [unverified reading]"
                            .into(),
                    );
                }
                other => rec_why.push(format!("battle modifier .{other} not modelled")),
            }
        }
        let corpse_crit = m
            .death_class
            .as_ref()
            .and_then(|d| d.extra.flag("is_valid_on_crit"));
        let corpse_dot = m.death_class.as_ref().map(|d| {
            (
                d.extra.flag("is_valid_on_bleed_dot"),
                d.extra.flag("is_valid_on_blight_dot"),
            )
        });
        if let Some(d) = &m.death_class {
            for f in d.extra.0.iter() {
                match f.name.as_str() {
                    // Modelled.
                    "is_valid_on_crit" | "is_valid_on_bleed_dot" | "is_valid_on_blight_dot" => {
                        if d.extra.flag(&f.name).is_none() {
                            rec_why.push(format!("death_class .{} not a flag", f.name));
                        }
                    }
                    // No burn DoT exists in the sim (any burn key is a
                    // strict reason); labels and presentation.
                    "is_valid_on_burn_dot" | "type" | "on_change_sfx" | "reset_scale_anim" => {}
                    other => why.push(format!("death_class .{other} not modelled")),
                }
            }
        }
        let (dot_bleed, dot_blight) = corpse_dot.unwrap_or((None, None));
        if dot_bleed.is_some() != dot_blight.is_some() || dot_bleed != dot_blight {
            why.push("death_class: bleed and blight corpse flags differ".into());
        }
        if m.death_class.is_some() {
            if corpse_crit.is_none() {
                approx.push(
                    "death_class without .is_valid_on_crit: a crit kill leaves the corpse [unverified]"
                        .into(),
                );
            }
            if dot_bleed.is_none() {
                approx.push(
                    "death_class without .is_valid_on_*_dot: a bleed/blight kill leaves no corpse [unverified: data pattern, S21]"
                        .into(),
                );
            }
        }
        // A crit record changes only crit-triggered effects; the sim applies
        // none to monsters (`is_valid_effects_target false` is what it does).
        if let Some(cr) = &m.crit
            && (!cr.effects.is_empty() || !cr.extra.0.is_empty())
        {
            rec_why.push("crit record with effects".into());
        }
        if !m.display_extra.0.is_empty() {
            rec_approx.push("display fields besides .size ignored".into());
        }
        if let Some(st) = stats
            && !st.extra.0.is_empty()
        {
            why.push(format!(
                "stats fields {:?}",
                st.extra
                    .0
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
            ));
        }
        let size = m.size.unwrap_or(1);
        if !(1..=2).contains(&size) {
            why.push(format!("size {size}"));
        }
        if m.size.is_none() {
            approx.push("no .size: 1".into());
        }
        let turns = m.number_of_turns_per_round;
        match turns {
            Some(t) if (1..=4).contains(&t) => {}
            other => why.push(format!("turns per round {other:?}")),
        }
        why.extend(rec_why.iter().cloned());
        approx.extend(rec_approx.iter().cloned());
        MonsterDef {
            id: m.id.clone(),
            size: size.clamp(1, 2),
            hp: stats.and_then(|s| s.hp).map(|v| v as i16),
            // Absent values are already unsupported reasons above.
            dodge: frac(stats.and_then(|s| s.def)),
            prot: stats.and_then(|s| s.prot).unwrap_or(0.0) as f32,
            spd: stats.and_then(|s| s.spd).unwrap_or(0) as i16,
            resist,
            skills,
            n_skills: n as u8,
            brain,
            turns_per_round: turns.unwrap_or(1).clamp(1, 4) as u8,
            corpse,
            riposte,
            types,
            family,
            life_link,
            never_missed: bm.can_be_missed == Some(false),
            stall_counts: flag("does_count_towards_stall_penalty") == Some(true),
            crit_relief: flag("can_relieve_stress_from_crit") != Some(false),
            kill_relief: flag("can_relieve_stress_from_killing_blow") != Some(false),
            random_target: bm.can_be_random_target != Some(false),
            friendly_target: flag("is_valid_friendly_target") != Some(false),
            guardable: bm.can_be_guarded != Some(false),
            summon_rank: flag("can_be_summon_rank") == Some(true),
            prefers_front: m.wave_prefers_front == Some(true),
            life_rounds,
            corpse_on_crit: corpse_crit != Some(false),
            corpse_on_dot: dot_bleed == Some(true),
            aura,
            unsupported: why,
            approximated: approx,
            corpse_unsupported: rec_why,
            corpse_approximated: rec_approx,
        }
    }
}

/// Maps a buff library `stat_type` / `stat_sub_type` pair to the stat the
/// simulator models; `None` for pairs it does not model. Also used for the
/// hero buffs read from the save, whose numeric `stat_type` the caller
/// first turns into the library name (`dd_save` `SnapshotBuff::library_stat_type`).
pub fn stat_kind_of(stat_type: &str, sub_type: &str) -> Option<StatKind> {
    Some(match (stat_type, sub_type) {
        ("combat_stat_add", "attack_rating") => StatKind::Acc,
        ("combat_stat_add", "defense_rating") => StatKind::Dodge,
        ("combat_stat_add", "protection_rating") => StatKind::Prot,
        ("combat_stat_add", "speed_rating") => StatKind::Spd,
        ("combat_stat_add", "crit_chance") => StatKind::Crit,
        ("combat_stat_multiply", "damage_low") => StatKind::DmgLow,
        ("combat_stat_multiply", "damage_high") => StatKind::DmgHigh,
        ("stress_dmg_received_percent", _) => StatKind::StressMult,
        ("hp_heal_received_percent", _) => StatKind::HealReceived,
        ("resistance", "stun") => StatKind::ResStun,
        ("resistance", "poison") => StatKind::ResBlight,
        ("resistance", "bleed") => StatKind::ResBleed,
        ("resistance", "debuff") => StatKind::ResDebuff,
        ("resistance", "move") => StatKind::ResMove,
        ("resistance", "death_blow") => StatKind::ResDeathblow,
        ("resistance", "disease") => StatKind::ResDisease,
        ("resolve_check_percent", _) => StatKind::VirtueChance,
        ("combat_stat_multiply", "max_hp") => StatKind::MaxHp,
        _ => return None,
    })
}

/// Maps a buff entry to a stat change; `None` for stat types not modelled.
/// The stat type names come from third-party notes [unverified].
pub fn buff_delta(b: &dd_data::buffs::Buff) -> Option<BuffDelta> {
    let amount = b.amount? as f32;
    // `always`, or `stress_above` with a threshold in `rule_data.float`.
    let stress_above = match b.rule_type.as_deref() {
        None | Some("always") => None,
        Some("stress_above") if b.is_false_rule != Some(true) => {
            Some(b.rule_data.as_ref()?.float? as i16)
        }
        Some(_) => return None,
    };
    let stat = stat_kind_of(b.stat_type.as_deref()?, b.stat_sub_type.as_deref()?)?;
    Some(BuffDelta {
        stat,
        amount,
        stress_above,
    })
}
