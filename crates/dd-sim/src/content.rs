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

use crate::rules::SimRules;

/// Most effects one skill can carry.
pub const MAX_SKILL_EFFECTS: usize = 6;
/// Most operations one effect can carry.
pub const MAX_EFFECT_OPS: usize = 4;
/// Most skills one monster can carry.
pub const MAX_MONSTER_SKILLS: usize = 8;
/// "No index" marker.
pub const NONE16: u16 = u16::MAX;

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
}

/// A stat change from a buff, before duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuffDelta {
    /// Stat.
    pub stat: StatKind,
    /// Change (fraction for rates, points for speed).
    pub amount: f32,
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
    /// Reasons this effect cannot be simulated.
    pub unsupported: Vec<String>,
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
    /// Ignores guard.
    pub ignore_guard: bool,
    /// Ignores protection.
    pub ignore_prot: bool,
    /// An ally-side single-target skill may target the performer.
    pub self_target_valid: bool,
    /// Can trigger riposte.
    pub can_be_riposted: bool,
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
    /// Reasons this monster cannot be simulated.
    pub unsupported: Vec<String>,
    /// Simplifications applied to this monster.
    pub approximated: Vec<String>,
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
        let mut b = Builder {
            data,
            rules,
            effects: Vec::new(),
            effect_index: BTreeMap::new(),
            skills: Vec::new(),
            monster_ids,
        };
        let heroes: Vec<HeroDef> = data.heroes.values().map(|h| b.hero(h)).collect();
        let monsters: Vec<MonsterDef> = data.monsters.values().map(|m| b.monster(m)).collect();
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
        }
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

    /// Simplifications of a skill (absent values read as neutral numbers).
    pub fn skill_approximated(&self, skill: u16) -> Vec<String> {
        self.skills[skill as usize].approximated.clone()
    }

    /// Monsters an effect list can bring into a fight (`Op::Summon`).
    pub fn summons_of(&self, effects: &[u16]) -> Vec<u16> {
        let mut out = Vec::new();
        for &e in effects {
            let ed = &self.effects[e as usize];
            for op in &ed.ops[..ed.n_ops as usize] {
                if let Op::Summon(m) = *op {
                    out.push(m);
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
    )
}

impl Builder<'_> {
    fn buff_deltas(&self, ids: &[String], why: &mut Vec<String>) -> Vec<BuffDelta> {
        let mut out = Vec::new();
        for id in ids {
            match self.data.buffs.get(id) {
                None => why.push(format!("unknown buff {id}")),
                Some(b) => match buff_delta(b) {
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

    fn effect(&mut self, name: &str) -> Option<u16> {
        if let Some(&i) = self.effect_index.get(name) {
            return Some(i);
        }
        let e = self.data.effects.get(name)?;
        let mut why = Vec::new();
        let on_performer = match &e.target {
            Some(EffectTarget::Target) | None => false,
            Some(EffectTarget::Performer) => true,
            Some(other) => {
                why.push(format!("target {other:?}"));
                false
            }
        };
        // Durations: a missing or out-of-range `.duration` is reported where
        // an op needs one (never replaced by a default round count).
        let rounds = match e.duration {
            Some(d) if (0..=254).contains(&d) => d as u8,
            Some(d) => {
                why.push(format!("duration {d}"));
                0
            }
            None => 0,
        };
        let p = &e.params;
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
            "queue",
            "apply_once",
            "can_apply_on_death",
            "keyStatus",
            "combat_stat_buff",
            "summon_erase_data_on_roll",
            // On about 1,270 of the real install's effects: a positive /
            // negative label for curio outcomes [guess from the name and the
            // values]; no combat meaning is known, so it is not a reason to
            // reject an effect.
            "curio_result_type",
        ];
        let lineup_steps = |v: i16, k: &str, why: &mut Vec<String>| {
            if !(0..=3).contains(&v) {
                why.push(format!("{k} {v}"));
            }
            v.clamp(0, 3) as u8
        };
        for param in p.0.iter() {
            let k = param.name.as_str();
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
                "push" => {
                    let v = int(k, &mut why);
                    ops.push(Op::Push(lineup_steps(v, k, &mut why)));
                }
                "pull" => {
                    let v = int(k, &mut why);
                    ops.push(Op::Pull(lineup_steps(v, k, &mut why)));
                }
                "tag" => ops.push(Op::Mark { rounds }),
                "guard" => ops.push(Op::Guard { rounds }),
                "riposte" => ops.push(Op::Riposte { rounds }),
                "heal" => ops.push(Op::Heal(int(k, &mut why))),
                "stress" => ops.push(Op::Stress(int(k, &mut why))),
                "healstress" => ops.push(Op::StressHeal(int(k, &mut why))),
                "cure" => ops.push(Op::Cure),
                "summon_monsters" => {
                    let ids = p.words(k).unwrap_or_default();
                    if ids.len() != 1 {
                        why.push(format!("summon of {} monster types", ids.len()));
                    }
                    match ids.first().and_then(|m| self.monster_ids.get(m).copied()) {
                        Some(m) => ops.push(Op::Summon(m)),
                        None => why.push("summon of an unknown monster".into()),
                    }
                }
                // v0 spawns exactly one unit at the back, always: anything
                // else is unsupported (review B-1).
                "summon_count" => {
                    if p.int(k) != Some(1) {
                        why.push(format!("summon_count {:?}", p.get(k)));
                    }
                }
                "summon_ranks" | "summon_limits" | "summon_chances" => {
                    why.push(format!("effect key {k}"));
                }
                "buff_duration_type" => {
                    let w = p.words(k).unwrap_or_default();
                    if !(w.len() == 1 && w[0].eq_ignore_ascii_case("round")) {
                        why.push(format!("buff_duration_type {w:?}"));
                    }
                }
                _ if BENIGN.contains(&k) => {}
                other => why.push(format!("effect key {other}")),
            }
        }
        if ops.iter().any(|o| matches!(o, Op::Summon(_))) && !p.contains("summon_count") {
            why.push("summon without .summon_count".into());
        }
        if !e.buff_ids.is_empty() {
            let deltas = self.buff_deltas(&e.buff_ids, &mut why);
            ops.extend(deltas.into_iter().map(|delta| Op::Buff { delta, rounds }));
        }
        if e.duration.is_none() && ops.iter().any(needs_duration) {
            why.push("no .duration".into());
        }
        if e.chance.is_none() {
            why.push("no .chance".into());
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
            chance: frac(e.chance).max(0.0),
            on_hit: e.on_hit.unwrap_or(true),
            on_miss: e.on_miss.unwrap_or(false),
            ops: arr,
            n_ops: ops.len() as u8,
            resist,
            unsupported: why,
        };
        let i = self.effects.len() as u16;
        self.effects.push(def);
        self.effect_index.insert(name.to_owned(), i);
        Some(i)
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
        (arr, n as u8)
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
            ignore_guard: false,
            ignore_prot: false,
            self_target_valid: true,
            can_be_riposted: true,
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
        for f in s.extra.0.iter() {
            why.push(format!("skill field {}", f.name));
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
        if m.life_link_base_class.is_some() {
            why.push("life link".into());
        }
        if let Some(bm) = &m.battle_modifier
            && (bm.can_be_damaged_directly == Some(false) || bm.can_be_missed == Some(false))
        {
            why.push("battle modifier (damage/miss immunity)".into());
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
        if !m.other_records.is_empty() {
            approx.push(format!("{} unmodelled records", m.other_records.len()));
        }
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
            unsupported: why,
            approximated: approx,
        }
    }
}

/// Maps a buff entry to a stat change; `None` for stat types not modelled.
/// The stat type names come from third-party notes [unverified].
pub fn buff_delta(b: &dd_data::buffs::Buff) -> Option<BuffDelta> {
    let amount = b.amount? as f32;
    let stat = match (b.stat_type.as_deref()?, b.stat_sub_type.as_deref()?) {
        ("combat_stat_add", "attack_rating") => StatKind::Acc,
        ("combat_stat_add", "defense_rating") => StatKind::Dodge,
        ("combat_stat_add", "protection_rating") => StatKind::Prot,
        ("combat_stat_add", "speed_rating") => StatKind::Spd,
        ("combat_stat_add", "crit_chance") => StatKind::Crit,
        ("combat_stat_multiply", "damage_low") => StatKind::DmgLow,
        ("combat_stat_multiply", "damage_high") => StatKind::DmgHigh,
        ("stress_dmg_received_percent", _) => StatKind::StressMult,
        _ => return None,
    };
    if b.rule_type.as_deref().is_some_and(|r| r != "always") {
        return None;
    }
    Some(BuffDelta { stat, amount })
}
