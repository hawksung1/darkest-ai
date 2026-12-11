//! Hero class files: `heroes/<class>/<class>.info.darkest`.
//!
//! Record kinds covered: `resistances`, `weapon`, `armour`, `combat_skill`,
//! `combat_move_skill`, `riposte_skill`, `tag`, `deaths_door`, `controlled`,
//! `id_index`, `skill_selection`, `generation`, `mode`,
//! `incompatible_party_member`, `extra_battle_loot`, `extra_curio_loot`,
//! `extra_stack_limit`. Anything else is kept in
//! [`HeroClass::other_records`] and counted as an unknown record.
//!
//! Every field is `Option` (or an empty list): absent or unreadable values are
//! never replaced by defaults (CLAUDE.md rule 3). Fields a record type does not
//! model are kept in `extra`.

use crate::darkest::{GenericRecord, Params, RawRecord, Reader, keep_generic, lex};
use crate::diag::{Diagnostics, IssueCode};
use crate::monster::MonsterDmg;
use crate::values::{IntRange, MoveSpec, Percent, RankSet, TargetSpec};

/// Melee / ranged / move marker of a skill (`.type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillKind {
    /// `"melee"`
    Melee,
    /// `"ranged"`
    Ranged,
    /// `"move"`
    Move,
    /// Any other text, kept as written.
    Other(String),
}

impl SkillKind {
    pub(crate) fn from_text(s: &str) -> Self {
        match s {
            "melee" => SkillKind::Melee,
            "ranged" => SkillKind::Ranged,
            "move" => SkillKind::Move,
            other => SkillKind::Other(other.to_owned()),
        }
    }
}

/// `resistances:` record (percentages).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resistances {
    /// `.stun`
    pub stun: Option<Percent>,
    /// `.poison` (blight)
    pub poison: Option<Percent>,
    /// `.bleed`
    pub bleed: Option<Percent>,
    /// `.disease`
    pub disease: Option<Percent>,
    /// `.move`
    pub move_: Option<Percent>,
    /// `.debuff`
    pub debuff: Option<Percent>,
    /// `.death_blow`
    pub death_blow: Option<Percent>,
    /// `.trap`
    pub trap: Option<Percent>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// One `weapon:` row (one upgrade level).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Weapon {
    /// `.name`
    pub name: String,
    /// `.atk`
    pub atk: Option<Percent>,
    /// `.dmg lo hi`
    pub dmg: Option<IntRange>,
    /// `.crit`
    pub crit: Option<Percent>,
    /// `.spd`
    pub spd: Option<i32>,
    /// `.upgradeRequirementCode`
    pub upgrade_requirement_code: Option<i32>,
    /// Unmodelled fields (for example `.icon`).
    pub extra: Params,
}

/// One `armour:` row (one upgrade level).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Armour {
    /// `.name`
    pub name: String,
    /// `.def` (dodge)
    pub def: Option<Percent>,
    /// `.prot`
    pub prot: Option<f64>,
    /// `.hp`
    pub hp: Option<i32>,
    /// `.spd`
    pub spd: Option<i32>,
    /// `.upgradeRequirementCode`
    pub upgrade_requirement_code: Option<i32>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// One level of a `combat_skill:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CombatSkill {
    /// `.id`
    pub id: String,
    /// `.level` (0..=4 in vanilla)
    pub level: u8,
    /// `.type`
    pub kind: Option<SkillKind>,
    /// `.atk`: accuracy modifier
    pub atk: Option<Percent>,
    /// `.dmg`: damage modifier relative to the weapon
    pub dmg: Option<Percent>,
    /// `.crit`
    pub crit: Option<Percent>,
    /// `.launch`: ranks the performer may stand in
    pub launch: Option<RankSet>,
    /// `.target`: target ranks and prefixes
    pub target: Option<TargetSpec>,
    /// `.is_crit_valid`
    pub is_crit_valid: Option<bool>,
    /// `.effect "a" "b"`: effect names defined in `effects.darkest`
    pub effects: Vec<String>,
    /// `.move`
    pub move_: Option<MoveSpec>,
    /// `.heal lo hi`
    pub heal: Option<IntRange>,
    /// `.per_battle_limit`
    pub per_battle_limit: Option<u32>,
    /// `.per_turn_limit`
    pub per_turn_limit: Option<u32>,
    /// `.is_stall_invalidating`
    pub is_stall_invalidating: Option<bool>,
    /// `.generation_guaranteed`
    pub generation_guaranteed: Option<bool>,
    /// `.self_target_valid`
    pub self_target_valid: Option<bool>,
    /// `.is_continue_turn`
    pub is_continue_turn: Option<bool>,
    /// `.ignore_stealth`
    pub ignore_stealth: Option<bool>,
    /// `.ignore_guard`
    pub ignore_guard: Option<bool>,
    /// `.ignore_protection`
    pub ignore_protection: Option<bool>,
    /// `.valid_modes` (stance heroes)
    pub valid_modes: Vec<String>,
    /// `.<mode>_effects` for every mode in `valid_modes`: `(mode, effect names)`
    pub mode_effects: Vec<(String, Vec<String>)>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// A `combat_move_skill:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MoveSkill {
    /// `.id` (normally `"move"`)
    pub id: String,
    /// `.level` (absent in some files)
    pub level: Option<u8>,
    /// `.type`
    pub kind: Option<SkillKind>,
    /// `.move`
    pub move_: Option<MoveSpec>,
    /// `.launch`
    pub launch: Option<RankSet>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// A `riposte_skill:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RiposteSkill {
    /// `.id`
    pub id: String,
    /// `.level`
    pub level: Option<u8>,
    /// `.type`
    pub kind: Option<SkillKind>,
    /// `.atk`
    pub atk: Option<Percent>,
    /// `.dmg`: a percentage modifier in hero files (`0%`), a damage range in
    /// monster files (`6 8`) [confirmed-install].
    pub dmg: Option<MonsterDmg>,
    /// `.crit`
    pub crit: Option<Percent>,
    /// `.launch`
    pub launch: Option<RankSet>,
    /// `.target`
    pub target: Option<TargetSpec>,
    /// `.is_crit_valid`
    pub is_crit_valid: Option<bool>,
    /// `.effect`
    pub effects: Vec<String>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `deaths_door:` record (buff ids).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeathsDoor {
    /// `.buffs`
    pub buffs: Option<Vec<String>>,
    /// `.recovery_buffs`
    pub recovery_buffs: Option<Vec<String>>,
    /// `.recovery_heart_attack_buffs`
    pub recovery_heart_attack_buffs: Option<Vec<String>>,
    /// `.enter_effects`
    pub enter_effects: Option<Vec<String>>,
    /// `.enter_effect_round_cooldown`
    pub enter_effect_round_cooldown: Option<u32>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `skill_selection:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SkillSelection {
    /// `.can_select_combat_skills`
    pub can_select_combat_skills: Option<bool>,
    /// `.number_of_selected_combat_skills_max`
    pub number_of_selected_combat_skills_max: Option<u32>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `generation:` record (recruit generation rules).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Generation {
    /// `.is_generation_enabled`
    pub is_generation_enabled: Option<bool>,
    /// `.number_of_positive_quirks_min`
    pub number_of_positive_quirks_min: Option<u32>,
    /// `.number_of_positive_quirks_max`
    pub number_of_positive_quirks_max: Option<u32>,
    /// `.number_of_negative_quirks_min`
    pub number_of_negative_quirks_min: Option<u32>,
    /// `.number_of_negative_quirks_max`
    pub number_of_negative_quirks_max: Option<u32>,
    /// `.number_of_class_specific_camping_skills`
    pub number_of_class_specific_camping_skills: Option<u32>,
    /// `.number_of_shared_camping_skills`
    pub number_of_shared_camping_skills: Option<u32>,
    /// `.number_of_random_combat_skills`
    pub number_of_random_combat_skills: Option<u32>,
    /// `.number_of_cards_in_deck`
    pub number_of_cards_in_deck: Option<u32>,
    /// `.card_chance` (written as a plain decimal such as `1.0`)
    pub card_chance: Option<f64>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `mode:` record (stance heroes such as the Abomination).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeroMode {
    /// `.id`
    pub id: String,
    /// `.is_raid_default`
    pub is_raid_default: Option<bool>,
    /// `.bark_override_id`
    pub bark_override_id: Option<String>,
    /// `.affliction_combat_skill_id`
    pub affliction_combat_skill_id: Option<String>,
    /// `.battle_complete_combat_skill_id`
    pub battle_complete_combat_skill_id: Option<String>,
    /// `.stress_damage_per_turn`
    pub stress_damage_per_turn: Option<u32>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `incompatible_party_member:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Incompatibility {
    /// `.id`
    pub id: String,
    /// `.hero_tag`
    pub hero_tag: Option<String>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `extra_battle_loot:` / `extra_curio_loot:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LootGrant {
    /// `.code`
    pub code: String,
    /// `.count`
    pub count: Option<u32>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `extra_stack_limit:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StackLimit {
    /// `.id` (an inventory item id)
    pub id: String,
    /// Unmodelled fields (for example a limit).
    pub extra: Params,
}

/// `crit:` rows merged (hero and monster files). The real install writes
/// `crit: .effects "<effect>"` and `crit: .is_valid_effects_target false`,
/// sometimes on separate lines; every row is folded into one value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CritRecord {
    /// `.effects`: effects applied on a critical hit [guess: to the performer
    /// or its target; which one is not settled by the files].
    pub effects: Vec<String>,
    /// `.is_valid_effects_target`
    pub is_valid_effects_target: Option<bool>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// Folds one `crit:` record into `slot`.
pub(crate) fn read_crit(
    slot: &mut Option<CritRecord>,
    rec: &RawRecord,
    scope: &'static str,
    diag: &mut Diagnostics,
) {
    let mut r = Reader::new(rec, scope, diag);
    let effects = r.strings("effects");
    let valid = r.flag("is_valid_effects_target");
    let extra = r.finish(&[]);
    let c = slot.get_or_insert_with(CritRecord::default);
    if let Some(e) = effects {
        c.effects.extend(e);
    }
    if valid.is_some() {
        c.is_valid_effects_target = valid;
    }
    c.extra.0.extend(extra.0);
}

/// Everything read from one hero `.info.darkest` file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeroClass {
    /// Class id: the file name without `.info.darkest`.
    pub id: String,
    /// `resistances:`
    pub resistances: Option<Resistances>,
    /// `weapon:` rows in file order (upgrade level 0 first).
    pub weapons: Vec<Weapon>,
    /// `armour:` rows in file order.
    pub armours: Vec<Armour>,
    /// Every `combat_skill:` row, all levels, in file order.
    pub skills: Vec<CombatSkill>,
    /// `combat_move_skill:` rows.
    pub move_skills: Vec<MoveSkill>,
    /// `riposte_skill:` rows.
    pub riposte_skills: Vec<RiposteSkill>,
    /// `crit:` rows, merged.
    pub crit: Option<CritRecord>,
    /// `tag: .id` values.
    pub tags: Vec<String>,
    /// `deaths_door:`
    pub deaths_door: Option<DeathsDoor>,
    /// `controlled: .target_rank`
    pub controlled_target_rank: Option<u8>,
    /// `id_index: .index`
    pub id_index: Option<u32>,
    /// `skill_selection:`
    pub skill_selection: Option<SkillSelection>,
    /// `generation:`
    pub generation: Option<Generation>,
    /// `mode:` rows.
    pub modes: Vec<HeroMode>,
    /// `incompatible_party_member:` rows.
    pub incompatible_party_members: Vec<Incompatibility>,
    /// `extra_battle_loot:` rows.
    pub extra_battle_loot: Vec<LootGrant>,
    /// `extra_curio_loot:` rows.
    pub extra_curio_loot: Vec<LootGrant>,
    /// `extra_stack_limit:` rows.
    pub extra_stack_limits: Vec<StackLimit>,
    /// Records this parser does not model, kept verbatim.
    pub other_records: Vec<GenericRecord>,
}

impl HeroClass {
    /// The row for skill `id` at `level`, if present (first one wins).
    pub fn skill(&self, id: &str, level: u8) -> Option<&CombatSkill> {
        self.skills.iter().find(|s| s.id == id && s.level == level)
    }

    /// Skill ids in first-appearance order.
    pub fn skill_ids(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for s in &self.skills {
            if !out.contains(&s.id.as_str()) {
                out.push(&s.id);
            }
        }
        out
    }

    /// All levels of one skill in file order.
    pub fn skill_levels<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a CombatSkill> {
        self.skills.iter().filter(move |s| s.id == id)
    }
}

pub(crate) const SCOPE: &str = "hero";

/// Parses a hero info file. `id` is the class id (file stem).
pub fn parse_hero(id: &str, text: &str, diag: &mut Diagnostics) -> HeroClass {
    let mut h = HeroClass {
        id: id.to_owned(),
        ..HeroClass::default()
    };
    for rec in lex(text, diag) {
        match rec.name.as_str() {
            "resistances" => {
                let v = read_resistances(&rec, diag);
                once(&mut h.resistances, v, &rec, diag);
            }
            "weapon" => {
                if let Some(w) = read_weapon(&rec, diag) {
                    h.weapons.push(w);
                }
            }
            "armour" => {
                if let Some(a) = read_armour(&rec, diag) {
                    h.armours.push(a);
                }
            }
            "combat_skill" => {
                if let Some(s) = read_combat_skill(&rec, diag) {
                    if h.skill(&s.id, s.level).is_some() {
                        diag.warn(
                            IssueCode::DuplicateRecord,
                            Some(rec.pos),
                            format!(
                                "skill `{}` level {} is defined again; lookups use the first",
                                s.id, s.level
                            ),
                        );
                    }
                    h.skills.push(s);
                }
            }
            "combat_move_skill" => {
                if let Some(s) = read_move_skill(&rec, diag) {
                    h.move_skills.push(s);
                }
            }
            "riposte_skill" => {
                if let Some(s) = read_riposte(&rec, "hero.riposte_skill", diag) {
                    h.riposte_skills.push(s);
                }
            }
            "crit" => read_crit(&mut h.crit, &rec, "hero.crit", diag),
            "tag" => {
                let mut r = Reader::new(&rec, "hero.tag", diag);
                let tag = r.string("id");
                r.finish(&[]);
                match tag {
                    Some(t) => h.tags.push(t),
                    None => missing(diag, &rec, "id"),
                }
            }
            "deaths_door" => {
                let v = read_deaths_door(&rec, diag);
                once(&mut h.deaths_door, v, &rec, diag);
            }
            "controlled" => {
                let mut r = Reader::new(&rec, "hero.controlled", diag);
                let v = r.int::<u8>("target_rank");
                r.finish(&[]);
                once(&mut h.controlled_target_rank, v, &rec, diag);
            }
            "id_index" => {
                let mut r = Reader::new(&rec, "hero.id_index", diag);
                let v = r.int::<u32>("index");
                r.finish(&[]);
                once(&mut h.id_index, v, &rec, diag);
            }
            "skill_selection" => {
                let mut r = Reader::new(&rec, "hero.skill_selection", diag);
                let v = SkillSelection {
                    can_select_combat_skills: r.flag("can_select_combat_skills"),
                    number_of_selected_combat_skills_max: r
                        .int("number_of_selected_combat_skills_max"),
                    extra: r.finish(&[]),
                };
                once(&mut h.skill_selection, Some(v), &rec, diag);
            }
            "generation" => {
                let v = read_generation(&rec, diag);
                once(&mut h.generation, Some(v), &rec, diag);
            }
            "mode" => {
                let mut r = Reader::new(&rec, "hero.mode", diag);
                let id = r.string("id");
                let m = HeroMode {
                    id: id.clone().unwrap_or_default(),
                    is_raid_default: r.flag("is_raid_default"),
                    bark_override_id: r.string("bark_override_id"),
                    affliction_combat_skill_id: r.string("affliction_combat_skill_id"),
                    battle_complete_combat_skill_id: r.string("battle_complete_combat_skill_id"),
                    stress_damage_per_turn: r.int("stress_damage_per_turn"),
                    extra: r.finish(&[]),
                };
                if id.is_some() {
                    h.modes.push(m);
                } else {
                    missing(diag, &rec, "id");
                }
            }
            "incompatible_party_member" => {
                let mut r = Reader::new(&rec, "hero.incompatible_party_member", diag);
                let id = r.string("id");
                let i = Incompatibility {
                    id: id.clone().unwrap_or_default(),
                    hero_tag: r.string("hero_tag"),
                    extra: r.finish(&[]),
                };
                if id.is_some() {
                    h.incompatible_party_members.push(i);
                } else {
                    missing(diag, &rec, "id");
                }
            }
            "extra_battle_loot" | "extra_curio_loot" => {
                let scope = if rec.name == "extra_battle_loot" {
                    "hero.extra_battle_loot"
                } else {
                    "hero.extra_curio_loot"
                };
                let mut r = Reader::new(&rec, scope, diag);
                let code = r.string("code");
                let l = LootGrant {
                    code: code.clone().unwrap_or_default(),
                    count: r.int("count"),
                    extra: r.finish(&[]),
                };
                if code.is_some() {
                    if rec.name == "extra_battle_loot" {
                        h.extra_battle_loot.push(l);
                    } else {
                        h.extra_curio_loot.push(l);
                    }
                } else {
                    missing(diag, &rec, "code");
                }
            }
            "extra_stack_limit" => {
                let mut r = Reader::new(&rec, "hero.extra_stack_limit", diag);
                let id = r.string("id");
                let s = StackLimit {
                    id: id.clone().unwrap_or_default(),
                    extra: r.finish(&[]),
                };
                if id.is_some() {
                    h.extra_stack_limits.push(s);
                } else {
                    missing(diag, &rec, "id");
                }
            }
            _ => h.other_records.push(keep_generic(&rec, SCOPE, diag)),
        }
    }
    h
}

/// Stores the first value of a record that should appear once.
pub(crate) fn once<T>(
    slot: &mut Option<T>,
    value: Option<T>,
    rec: &RawRecord,
    diag: &mut Diagnostics,
) {
    if value.is_none() {
        return;
    }
    if slot.is_some() {
        diag.warn(
            IssueCode::DuplicateRecord,
            Some(rec.pos),
            format!(
                "record `{}` appears more than once; the first is kept",
                rec.name
            ),
        );
    } else {
        *slot = value;
    }
}

pub(crate) fn missing(diag: &mut Diagnostics, rec: &RawRecord, field: &str) {
    diag.error(
        IssueCode::MissingField,
        Some(rec.pos),
        format!(
            "record `{}` has no `.{field}`; the record was skipped",
            rec.name
        ),
    );
}

fn read_resistances(rec: &RawRecord, diag: &mut Diagnostics) -> Option<Resistances> {
    let mut r = Reader::new(rec, "hero.resistances", diag);
    Some(Resistances {
        stun: r.percent("stun"),
        poison: r.percent("poison"),
        bleed: r.percent("bleed"),
        disease: r.percent("disease"),
        move_: r.percent("move"),
        debuff: r.percent("debuff"),
        death_blow: r.percent("death_blow"),
        trap: r.percent("trap"),
        extra: r.finish(&[]),
    })
}

fn read_weapon(rec: &RawRecord, diag: &mut Diagnostics) -> Option<Weapon> {
    let mut r = Reader::new(rec, "hero.weapon", diag);
    let name = r.string("name");
    let w = Weapon {
        name: name.clone().unwrap_or_default(),
        atk: r.percent("atk"),
        dmg: r.int_range("dmg"),
        crit: r.percent("crit"),
        spd: r.int("spd"),
        upgrade_requirement_code: r.int("upgradeRequirementCode"),
        extra: r.finish(&[]),
    };
    if name.is_none() {
        missing(diag, rec, "name");
        return None;
    }
    Some(w)
}

fn read_armour(rec: &RawRecord, diag: &mut Diagnostics) -> Option<Armour> {
    let mut r = Reader::new(rec, "hero.armour", diag);
    let name = r.string("name");
    let a = Armour {
        name: name.clone().unwrap_or_default(),
        def: r.percent("def"),
        prot: r.float("prot"),
        hp: r.int("hp"),
        spd: r.int("spd"),
        upgrade_requirement_code: r.int("upgradeRequirementCode"),
        extra: r.finish(&[]),
    };
    if name.is_none() {
        missing(diag, rec, "name");
        return None;
    }
    Some(a)
}

fn read_combat_skill(rec: &RawRecord, diag: &mut Diagnostics) -> Option<CombatSkill> {
    let mut r = Reader::new(rec, "hero.combat_skill", diag);
    let id = r.string("id");
    let level = r.int::<u8>("level");
    let kind = r.string("type").map(|s| SkillKind::from_text(&s));
    let atk = r.percent("atk");
    let dmg = r.percent("dmg");
    let crit = r.percent("crit");
    let launch = r.ranks("launch");
    let target = r.target("target");
    let is_crit_valid = r.flag("is_crit_valid");
    let effects = r.strings("effect").unwrap_or_default();
    let move_ = r.move_spec("move");
    let heal = r.int_range("heal");
    let per_battle_limit = r.int("per_battle_limit");
    let per_turn_limit = r.int("per_turn_limit");
    let is_stall_invalidating = r.flag("is_stall_invalidating");
    let generation_guaranteed = r.flag("generation_guaranteed");
    let self_target_valid = r.flag("self_target_valid");
    let is_continue_turn = r.flag("is_continue_turn");
    let ignore_stealth = r.flag("ignore_stealth");
    let ignore_guard = r.flag("ignore_guard");
    let ignore_protection = r.flag("ignore_protection");
    let valid_modes = r.strings("valid_modes").unwrap_or_default();
    let mut mode_effects = Vec::new();
    for m in &valid_modes {
        if let Some(list) = r.strings(&format!("{m}_effects")) {
            mode_effects.push((m.clone(), list));
        }
    }
    let extra = r.finish(&[]);
    let (Some(id), Some(level)) = (id, level) else {
        if !rec.fields.iter().any(|f| f.name == "id") {
            missing(diag, rec, "id");
        }
        if !rec.fields.iter().any(|f| f.name == "level") {
            missing(diag, rec, "level");
        }
        return None;
    };
    Some(CombatSkill {
        id,
        level,
        kind,
        atk,
        dmg,
        crit,
        launch,
        target,
        is_crit_valid,
        effects,
        move_,
        heal,
        per_battle_limit,
        per_turn_limit,
        is_stall_invalidating,
        generation_guaranteed,
        self_target_valid,
        is_continue_turn,
        ignore_stealth,
        ignore_guard,
        ignore_protection,
        valid_modes,
        mode_effects,
        extra,
    })
}

fn read_move_skill(rec: &RawRecord, diag: &mut Diagnostics) -> Option<MoveSkill> {
    let mut r = Reader::new(rec, "hero.combat_move_skill", diag);
    let id = r.string("id");
    let s = MoveSkill {
        id: id.clone().unwrap_or_default(),
        level: r.int("level"),
        kind: r.string("type").map(|s| SkillKind::from_text(&s)),
        move_: r.move_spec("move"),
        launch: r.ranks("launch"),
        extra: r.finish(&[]),
    };
    if id.is_none() {
        missing(diag, rec, "id");
        return None;
    }
    Some(s)
}

/// Reads a `riposte_skill:` record (hero and monster files share it).
pub(crate) fn read_riposte(
    rec: &RawRecord,
    scope: &'static str,
    diag: &mut Diagnostics,
) -> Option<RiposteSkill> {
    let mut r = Reader::new(rec, scope, diag);
    let id = r.string("id");
    let s = RiposteSkill {
        id: id.clone().unwrap_or_default(),
        level: r.int("level"),
        kind: r.string("type").map(|s| SkillKind::from_text(&s)),
        atk: r.percent("atk"),
        dmg: crate::monster::read_dmg(&mut r),
        crit: r.percent("crit"),
        launch: r.ranks("launch"),
        target: r.target("target"),
        is_crit_valid: r.flag("is_crit_valid"),
        effects: r.strings("effect").unwrap_or_default(),
        extra: r.finish(&[]),
    };
    if id.is_none() {
        missing(diag, rec, "id");
        return None;
    }
    Some(s)
}

fn read_deaths_door(rec: &RawRecord, diag: &mut Diagnostics) -> Option<DeathsDoor> {
    let mut r = Reader::new(rec, "hero.deaths_door", diag);
    Some(DeathsDoor {
        buffs: r.strings("buffs"),
        recovery_buffs: r.strings("recovery_buffs"),
        recovery_heart_attack_buffs: r.strings("recovery_heart_attack_buffs"),
        enter_effects: r.strings("enter_effects"),
        enter_effect_round_cooldown: r.int("enter_effect_round_cooldown"),
        extra: r.finish(&[]),
    })
}

fn read_generation(rec: &RawRecord, diag: &mut Diagnostics) -> Generation {
    let mut r = Reader::new(rec, "hero.generation", diag);
    Generation {
        is_generation_enabled: r.flag("is_generation_enabled"),
        number_of_positive_quirks_min: r.int("number_of_positive_quirks_min"),
        number_of_positive_quirks_max: r.int("number_of_positive_quirks_max"),
        number_of_negative_quirks_min: r.int("number_of_negative_quirks_min"),
        number_of_negative_quirks_max: r.int("number_of_negative_quirks_max"),
        number_of_class_specific_camping_skills: r.int("number_of_class_specific_camping_skills"),
        number_of_shared_camping_skills: r.int("number_of_shared_camping_skills"),
        number_of_random_combat_skills: r.int("number_of_random_combat_skills"),
        number_of_cards_in_deck: r.int("number_of_cards_in_deck"),
        card_chance: r.float("card_chance"),
        extra: r.finish(&[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic class `test_knight` (invented values, real record shapes).
    const SAMPLE: &str = "\
resistances: .stun 40% .poison 30% .bleed 30% .disease 20% .move 40% .debuff 20% .death_blow 67% .trap 10%\r
weapon: .name \"test_knight_weapon_0\" .atk 0% .dmg 6 12 .crit 3% .spd 1\r
weapon: .name \"test_knight_weapon_1\" .atk 0% .dmg 7 14 .crit 3.5% .spd 1 .upgradeRequirementCode 0\r
armour: .name \"test_knight_armour_0\" .def 5% .prot 0 .hp 33 .spd 0\r
combat_skill: .id \"smash\" .level 0 .type \"melee\" .atk 85% .dmg 0% .crit 6% .launch 43 .target 12 .is_crit_valid True .effect \"Stun 1\" \"Dazed 1\"\r
combat_skill: .id \"smash\" .level 1 .type \"melee\" .atk 90% .dmg 5% .crit 6% .launch 43 .target 12 .is_crit_valid True .effect \"Stun 2\" .per_battle_limit 2\r
combat_skill: .id \"mend\" .level 0 .heal 1 2 .launch 43 .target @1234\r
combat_skill: .id \"rally\" .level 0 .type \"ranged\" .atk 0% .dmg 0% .crit 0% .launch 4321 .target ~@1234 .is_crit_valid True .self_target_valid false.required_performer_hp_range 0 0.40\r
combat_skill: .id \"brace\" .level 0 .type \"ranged\" .launch 4321 .target  .is_crit_valid True .effect \"\"\r
combat_skill: .id \"blind\" .level 0 .type \"ranged\" .atk 90% .dmg -10% .crit 2% .launch 4 .target ?1234 .is_crit_valid True .move 1 0\r
combat_move_skill: .id \"move\" .type \"move\" .move 1 1 .launch 4321\r
riposte_skill: .id \"riposte1\" .atk 70% .crit 5%\r
tag: .id \"light\"\r
tag: .id \"non-religious\"\r
deaths_door: .buffs ddA ddB .recovery_buffs mortA mortB .recovery_heart_attack_buffs haA haB\r
controlled: .target_rank 2\r
id_index: .index 7\r
skill_selection: .can_select_combat_skills true .number_of_selected_combat_skills_max 4\r
generation: .is_generation_enabled true .number_of_positive_quirks_min 1 .number_of_positive_quirks_max 2 .number_of_negative_quirks_min 1 .number_of_negative_quirks_max 2 .number_of_class_specific_camping_skills 2 .number_of_shared_camping_skills 1 .number_of_random_combat_skills 4 .number_of_cards_in_deck 5 .card_chance 1.0\r
mode: .id human .is_raid_default true\r
mode: .id beast .bark_override_id str_beast_bark .stress_damage_per_turn 6\r
incompatible_party_member: .id knight_religion .hero_tag religious\r
extra_battle_loot: .code \"ANTIQ\" .count 1\r
extra_stack_limit: .id test_gold\r
brand_new_record: .foo 1 .bar \"x\"\r
";

    fn parse(text: &str) -> (HeroClass, Diagnostics) {
        let mut d = Diagnostics::new();
        let h = parse_hero("test_knight", text, &mut d);
        (h, d)
    }

    #[test]
    fn parses_every_record_kind() {
        let (h, d) = parse(SAMPLE);
        assert!(d.issues.is_empty(), "{:#?}", d.issues);
        let res = h.resistances.as_ref().unwrap();
        assert_eq!(res.stun.unwrap().fraction(), 0.4);
        assert_eq!(res.death_blow.unwrap().points(), 67.0);
        assert_eq!(h.weapons.len(), 2);
        assert_eq!(h.weapons[1].dmg, Some(IntRange { min: 7, max: 14 }));
        assert_eq!(h.weapons[1].crit.unwrap().points(), 3.5);
        assert_eq!(h.weapons[0].upgrade_requirement_code, None);
        assert_eq!(h.weapons[1].upgrade_requirement_code, Some(0));
        assert_eq!(h.armours[0].hp, Some(33));
        assert_eq!(h.armours[0].prot, Some(0.0));
        assert_eq!(h.skills.len(), 6);
        assert_eq!(h.skill_ids(), ["smash", "mend", "rally", "brace", "blind"]);
        assert_eq!(h.tags, ["light", "non-religious"]);
        assert_eq!(h.controlled_target_rank, Some(2));
        assert_eq!(h.id_index, Some(7));
        assert_eq!(h.modes.len(), 2);
        assert_eq!(h.modes[0].is_raid_default, Some(true));
        assert_eq!(h.modes[1].stress_damage_per_turn, Some(6));
        assert_eq!(
            h.incompatible_party_members[0].hero_tag.as_deref(),
            Some("religious")
        );
        assert_eq!(h.extra_battle_loot[0].code, "ANTIQ");
        assert_eq!(h.extra_stack_limits[0].id, "test_gold");
        assert_eq!(
            h.move_skills[0].move_,
            Some(MoveSpec {
                backward: 1,
                forward: 1
            })
        );
        assert_eq!(h.move_skills[0].level, None);
        assert_eq!(h.riposte_skills[0].atk.unwrap().points(), 70.0);
        let dd = h.deaths_door.as_ref().unwrap();
        assert_eq!(dd.recovery_buffs.as_deref().unwrap(), ["mortA", "mortB"]);
        let g = h.generation.as_ref().unwrap();
        assert_eq!(g.number_of_cards_in_deck, Some(5));
        assert_eq!(g.card_chance, Some(1.0));
        let s = h.skill_selection.as_ref().unwrap();
        assert_eq!(s.number_of_selected_combat_skills_max, Some(4));
        assert_eq!(h.other_records.len(), 1);
        assert_eq!(h.other_records[0].name, "brand_new_record");
        assert_eq!(h.other_records[0].params.int("foo"), Some(1));
        assert_eq!(d.unknown_records.len(), 1);
    }

    #[test]
    fn combat_skill_fields() {
        let (h, _) = parse(SAMPLE);
        let s = h.skill("smash", 1).unwrap();
        assert_eq!(s.kind, Some(SkillKind::Melee));
        assert_eq!(s.atk.unwrap().points(), 90.0);
        assert_eq!(s.dmg.unwrap().points(), 5.0);
        assert_eq!(s.launch.unwrap().to_string(), "34");
        assert_eq!(s.target.unwrap().ranks.to_string(), "12");
        assert!(!s.target.unwrap().is_area());
        assert_eq!(s.effects, ["Stun 2"]);
        assert_eq!(s.per_battle_limit, Some(2));
        assert_eq!(s.is_crit_valid, Some(true));
        assert_eq!(h.skill("smash", 0).unwrap().effects, ["Stun 1", "Dazed 1"]);
        assert!(h.skill("smash", 2).is_none());
        assert_eq!(h.skill_levels("smash").count(), 2);
    }

    #[test]
    fn target_forms() {
        let (h, _) = parse(SAMPLE);
        let heal = h.skill("mend", 0).unwrap();
        assert_eq!(heal.heal, Some(IntRange { min: 1, max: 2 }));
        assert!(heal.target.unwrap().is_ally_side());
        assert!(heal.atk.is_none(), "absent stays None, not a default");
        let rally = h.skill("rally", 0).unwrap();
        let t = rally.target.unwrap();
        assert!(t.is_area() && t.is_ally_side());
        let brace = h.skill("brace", 0).unwrap();
        assert!(brace.target.unwrap().ranks.is_empty());
        assert!(brace.effects.is_empty());
        let blind = h.skill("blind", 0).unwrap();
        assert!(blind.target.unwrap().question_prefix);
        assert_eq!(
            blind.move_,
            Some(MoveSpec {
                backward: 1,
                forward: 0
            })
        );
    }

    #[test]
    fn glued_key_is_tolerated_and_kept_in_extra() {
        let (h, _) = parse(SAMPLE);
        let rally = h.skill("rally", 0).unwrap();
        assert_eq!(rally.self_target_valid, Some(false));
        assert!(rally.extra.contains("required_performer_hp_range"));
        assert_eq!(rally.extra.len(), 1);
    }

    #[test]
    fn stance_effects_are_read_per_mode() {
        let (h, d) = parse(
            "combat_skill: .id \"transform\" .level 0 .valid_modes human beast .human_effects a b .beast_effects c .is_continue_turn true .per_turn_limit 1 .per_battle_limit 2 .launch 321 .target",
        );
        assert!(d.issues.is_empty());
        let s = &h.skills[0];
        assert_eq!(s.valid_modes, ["human", "beast"]);
        assert_eq!(
            s.mode_effects[0],
            ("human".to_owned(), vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(s.mode_effects[1].1, ["c"]);
        assert!(s.extra.is_empty());
    }

    #[test]
    fn unknown_skill_field_is_kept_and_reported() {
        let (h, d) = parse("combat_skill: .id \"x\" .level 0 .shiny_new 3 .another");
        assert_eq!(h.skills[0].extra.int("shiny_new"), Some(3));
        assert_eq!(h.skills[0].extra.flag("another"), Some(true));
        let names: Vec<_> = d
            .unknown_fields
            .iter()
            .map(|u| (u.scope, u.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("hero.combat_skill", "shiny_new"),
                ("hero.combat_skill", "another")
            ]
        );
    }

    #[test]
    fn bad_value_leaves_none_and_reports_position() {
        let (h, d) = parse("combat_skill: .id \"x\" .level 0 .atk 95 .launch 49 .crit 1%");
        let s = &h.skills[0];
        assert_eq!(s.atk, None);
        assert_eq!(s.launch, None);
        assert_eq!(s.crit.unwrap().fraction(), 0.01);
        assert_eq!(d.error_count(), 2);
        assert_eq!(d.issues[0].pos.unwrap().line, 1);
        assert_eq!(d.issues[0].pos.unwrap().column, 32);
    }

    #[test]
    fn missing_id_or_level_drops_the_record() {
        let (h, d) = parse(
            "combat_skill: .level 0 .atk 1%\ncombat_skill: .id \"x\"\nweapon: .atk 0%\ntag: .x 1",
        );
        assert!(h.skills.is_empty() && h.weapons.is_empty() && h.tags.is_empty());
        assert_eq!(
            d.issues
                .iter()
                .filter(|i| i.code == IssueCode::MissingField)
                .count(),
            4
        );
    }

    #[test]
    fn duplicates_warn() {
        let (h, d) = parse(
            "combat_skill: .id \"x\" .level 0 .atk 1%\ncombat_skill: .id \"x\" .level 0 .atk 2%\nresistances: .stun 1%\nresistances: .stun 2%",
        );
        assert_eq!(h.skill("x", 0).unwrap().atk.unwrap().points(), 1.0);
        assert_eq!(h.resistances.unwrap().stun.unwrap().points(), 1.0);
        let dups = d
            .issues
            .iter()
            .filter(|i| i.code == IssueCode::DuplicateRecord)
            .count();
        assert_eq!(dups, 2);
    }
}
