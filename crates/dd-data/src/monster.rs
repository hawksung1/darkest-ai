//! Monster files: `monsters/<family>/<variant>/<variant>.info.darkest`.
//!
//! Record kinds covered: `display`, `enemy_type`, `stats`, `skill` /
//! `combat_skill`, `riposte_skill`, `monster_brain`, `loot`, `initiative`,
//! `death_class`, `life_link`, `battle_modifier`, `wave_spawning`. Anything
//! else is kept in [`Monster::other_records`].

use crate::darkest::{GenericRecord, Params, RawRecord, Reader, keep_generic, lex};
use crate::diag::{Diagnostics, IssueCode};
use crate::hero::{
    CritRecord, LootGrant, RiposteSkill, SkillKind, missing, once, read_crit, read_riposte,
};
use crate::values::{IntRange, MoveSpec, Percent, RankSet, TargetSpec};

/// A monster skill's `.dmg`: either a damage range (`2 4`) or a modifier
/// (`-25%`) or written with no value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MonsterDmg {
    /// `.dmg lo hi`
    Range(IntRange),
    /// `.dmg 25%`
    Modifier(Percent),
    /// `.dmg` with no value.
    Empty,
}

/// One `skill:` (or `combat_skill:`) record of a monster.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MonsterSkill {
    /// `.id`
    pub id: String,
    /// `.level` (normally absent)
    pub level: Option<u8>,
    /// `.type`
    pub kind: Option<SkillKind>,
    /// `.atk`
    pub atk: Option<Percent>,
    /// `.dmg`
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
    /// `.move`
    pub move_: Option<MoveSpec>,
    /// `.heal lo hi`
    pub heal: Option<IntRange>,
    /// `.can_be_riposted`
    pub can_be_riposted: Option<bool>,
    /// `.self_target_valid`
    pub self_target_valid: Option<bool>,
    /// `.is_continue_turn`
    pub is_continue_turn: Option<bool>,
    /// `.ignore_guard`
    pub ignore_guard: Option<bool>,
    /// `.ignore_protection`
    pub ignore_protection: Option<bool>,
    /// `.ignore_stealth`
    pub ignore_stealth: Option<bool>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `stats:` record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MonsterStats {
    /// `.hp`
    pub hp: Option<i32>,
    /// `.def` (dodge)
    pub def: Option<Percent>,
    /// `.prot`
    pub prot: Option<f64>,
    /// `.spd`
    pub spd: Option<i32>,
    /// `.stun_resist`
    pub stun_resist: Option<Percent>,
    /// `.poison_resist`
    pub poison_resist: Option<Percent>,
    /// `.bleed_resist`
    pub bleed_resist: Option<Percent>,
    /// `.debuff_resist`
    pub debuff_resist: Option<Percent>,
    /// `.move_resist`
    pub move_resist: Option<Percent>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `battle_modifier:` flags.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BattleModifier {
    /// `.can_surprise`
    pub can_surprise: Option<bool>,
    /// `.can_be_surprised`
    pub can_be_surprised: Option<bool>,
    /// `.always_surprise`
    pub always_surprise: Option<bool>,
    /// `.always_be_surprised`
    pub always_be_surprised: Option<bool>,
    /// `.can_be_random_target`
    pub can_be_random_target: Option<bool>,
    /// `.can_be_missed`
    pub can_be_missed: Option<bool>,
    /// `.can_be_guarded`
    pub can_be_guarded: Option<bool>,
    /// `.can_be_damaged_directly`
    pub can_be_damaged_directly: Option<bool>,
    /// `.accelerate_stall_penalty`
    pub accelerate_stall_penalty: Option<bool>,
    /// `.disable_stall_penalty`
    pub disable_stall_penalty: Option<bool>,
    /// Unmodelled fields.
    pub extra: Params,
}

/// `death_class:` record (what is left behind when the monster dies).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeathClass {
    /// `.monster_class_id`
    pub monster_class_id: Option<String>,
    /// Unmodelled fields (for example `.is_valid_on_blight_dot`).
    pub extra: Params,
}

/// Everything read from one monster `.info.darkest` file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Monster {
    /// Variant id: the file name without `.info.darkest` (for example
    /// `skeleton_common_A`).
    pub id: String,
    /// Name of the family folder the file was found in (`monsters/<family>/...`);
    /// set by the loader, `None` for text parsed directly.
    pub family: Option<String>,
    /// `display: .size`
    pub size: Option<u8>,
    /// `display:` fields besides `.size`.
    pub display_extra: Params,
    /// `enemy_type: .id` values.
    pub enemy_types: Vec<String>,
    /// `tag: .id` values (for example a boss marker) [confirmed-install].
    pub tags: Vec<String>,
    /// `stats:`
    pub stats: Option<MonsterStats>,
    /// Skills in file order.
    pub skills: Vec<MonsterSkill>,
    /// `riposte_skill:` rows.
    pub riposte_skills: Vec<RiposteSkill>,
    /// `crit:` rows, merged.
    pub crit: Option<CritRecord>,
    /// `monster_brain: .id`
    pub monster_brain: Option<String>,
    /// `loot:` rows.
    pub loot: Vec<LootGrant>,
    /// `initiative: .number_of_turns_per_round`
    pub number_of_turns_per_round: Option<u32>,
    /// `death_class:`
    pub death_class: Option<DeathClass>,
    /// `life_link: .base_class`
    pub life_link_base_class: Option<String>,
    /// `battle_modifier:`
    pub battle_modifier: Option<BattleModifier>,
    /// `wave_spawning: .prefers_front`
    pub wave_prefers_front: Option<bool>,
    /// `wave_spawning:` fields besides `.prefers_front`.
    pub wave_extra: Params,
    /// Records this parser does not model, kept verbatim.
    pub other_records: Vec<GenericRecord>,
}

impl Monster {
    /// The skill called `id`, if present (first wins).
    pub fn skill(&self, id: &str) -> Option<&MonsterSkill> {
        self.skills.iter().find(|s| s.id == id)
    }
}

pub(crate) const SCOPE: &str = "monster";

/// Parses a monster info file. `id` is the variant id (file stem).
pub fn parse_monster(id: &str, text: &str, diag: &mut Diagnostics) -> Monster {
    let mut m = Monster {
        id: id.to_owned(),
        ..Monster::default()
    };
    let mut display_seen = false;
    let mut wave_seen = false;
    for rec in lex(text, diag) {
        match rec.name.as_str() {
            "display" => {
                let mut r = Reader::new(&rec, "monster.display", diag);
                let size = r.int::<u8>("size");
                let extra = r.finish(&[]);
                if display_seen {
                    dup(diag, &rec);
                } else {
                    display_seen = true;
                    m.size = size;
                    m.display_extra = extra;
                }
            }
            "enemy_type" => {
                let mut r = Reader::new(&rec, "monster.enemy_type", diag);
                let v = r.string("id");
                r.finish(&[]);
                match v {
                    Some(v) => m.enemy_types.push(v),
                    None => missing(diag, &rec, "id"),
                }
            }
            "stats" => {
                let mut r = Reader::new(&rec, "monster.stats", diag);
                let s = MonsterStats {
                    hp: r.int("hp"),
                    def: r.percent("def"),
                    prot: r.float("prot"),
                    spd: r.int("spd"),
                    stun_resist: r.percent("stun_resist"),
                    poison_resist: r.percent("poison_resist"),
                    bleed_resist: r.percent("bleed_resist"),
                    debuff_resist: r.percent("debuff_resist"),
                    move_resist: r.percent("move_resist"),
                    extra: r.finish(&[]),
                };
                once(&mut m.stats, Some(s), &rec, diag);
            }
            "skill" | "combat_skill" => {
                if let Some(s) = read_skill(&rec, diag) {
                    m.skills.push(s);
                }
            }
            "riposte_skill" => {
                if let Some(s) = read_riposte(&rec, "monster.riposte_skill", diag) {
                    m.riposte_skills.push(s);
                }
            }
            "crit" => read_crit(&mut m.crit, &rec, "monster.crit", diag),
            "tag" => {
                let mut r = Reader::new(&rec, "monster.tag", diag);
                let v = r.string("id");
                r.finish(&[]);
                match v {
                    Some(v) => m.tags.push(v),
                    None => missing(diag, &rec, "id"),
                }
            }
            "monster_brain" => {
                let mut r = Reader::new(&rec, "monster.monster_brain", diag);
                let v = r.string("id");
                r.finish(&[]);
                once(&mut m.monster_brain, v, &rec, diag);
            }
            "loot" if !rec.fields.iter().any(|f| f.name == "code") && !rec.fields.is_empty() => {
                // A loot row without `.code` (the real install has rows with
                // only `.raid_finish_quirk_class_id`): kept as an unmodelled
                // record rather than dropped with an error.
                m.other_records.push(keep_generic(&rec, SCOPE, diag));
            }
            "loot" => {
                let mut r = Reader::new(&rec, "monster.loot", diag);
                let code = r.string("code");
                let l = LootGrant {
                    code: code.clone().unwrap_or_default(),
                    // `.count` written with no value occurs in the real
                    // install (`loot: .code "" .count`): absent, not 0.
                    count: r.int_or_empty("count"),
                    extra: r.finish(&[]),
                };
                if code.is_some() {
                    m.loot.push(l);
                } else {
                    missing(diag, &rec, "code");
                }
            }
            "initiative" => {
                let mut r = Reader::new(&rec, "monster.initiative", diag);
                let v = r.int::<u32>("number_of_turns_per_round");
                r.finish(&[]);
                once(&mut m.number_of_turns_per_round, v, &rec, diag);
            }
            "death_class" => {
                let mut r = Reader::new(&rec, "monster.death_class", diag);
                let d = DeathClass {
                    monster_class_id: r.string("monster_class_id"),
                    extra: r.finish(&[]),
                };
                once(&mut m.death_class, Some(d), &rec, diag);
            }
            "life_link" => {
                let mut r = Reader::new(&rec, "monster.life_link", diag);
                let v = r.string("base_class");
                r.finish(&[]);
                once(&mut m.life_link_base_class, v, &rec, diag);
            }
            "battle_modifier" => {
                let mut r = Reader::new(&rec, "monster.battle_modifier", diag);
                let b = BattleModifier {
                    can_surprise: r.flag("can_surprise"),
                    can_be_surprised: r.flag("can_be_surprised"),
                    always_surprise: r.flag("always_surprise"),
                    always_be_surprised: r.flag("always_be_surprised"),
                    can_be_random_target: r.flag("can_be_random_target"),
                    can_be_missed: r.flag("can_be_missed"),
                    can_be_guarded: r.flag("can_be_guarded"),
                    can_be_damaged_directly: r.flag("can_be_damaged_directly"),
                    accelerate_stall_penalty: r.flag("accelerate_stall_penalty"),
                    disable_stall_penalty: r.flag("disable_stall_penalty"),
                    extra: r.finish(&[]),
                };
                once(&mut m.battle_modifier, Some(b), &rec, diag);
            }
            "wave_spawning" => {
                let mut r = Reader::new(&rec, "monster.wave_spawning", diag);
                let p = r.flag("prefers_front");
                let extra = r.finish(&[]);
                if wave_seen {
                    dup(diag, &rec);
                } else {
                    wave_seen = true;
                    m.wave_prefers_front = p;
                    m.wave_extra = extra;
                }
            }
            _ => m.other_records.push(keep_generic(&rec, SCOPE, diag)),
        }
    }
    m
}

fn dup(diag: &mut Diagnostics, rec: &RawRecord) {
    diag.warn(
        IssueCode::DuplicateRecord,
        Some(rec.pos),
        format!(
            "record `{}` appears more than once; the first is kept",
            rec.name
        ),
    );
}

pub(crate) fn read_dmg(r: &mut Reader<'_, '_>) -> Option<MonsterDmg> {
    let f = r.find("dmg")?;
    let parsed = match f.tokens.as_slice() {
        [] => Some(MonsterDmg::Empty),
        [t] if !t.quoted => Percent::parse(&t.text).map(MonsterDmg::Modifier),
        [a, b] if !a.quoted && !b.quoted => a
            .text
            .parse::<i32>()
            .ok()
            .zip(b.text.parse::<i32>().ok())
            .map(|(min, max)| MonsterDmg::Range(IntRange { min, max })),
        _ => None,
    };
    if parsed.is_none() {
        r.diag().error(
            IssueCode::BadValue,
            Some(f.pos),
            "`.dmg`: expected two integers or one percentage".to_owned(),
        );
    }
    parsed
}

fn read_skill(rec: &RawRecord, diag: &mut Diagnostics) -> Option<MonsterSkill> {
    let mut r = Reader::new(rec, "monster.skill", diag);
    let id = r.string("id");
    let s = MonsterSkill {
        id: id.clone().unwrap_or_default(),
        level: r.int("level"),
        kind: r.string("type").map(|s| SkillKind::from_text(&s)),
        atk: r.percent("atk"),
        dmg: read_dmg(&mut r),
        crit: r.percent("crit"),
        launch: r.ranks("launch"),
        target: r.target("target"),
        is_crit_valid: r.flag("is_crit_valid"),
        effects: r.strings("effect").unwrap_or_default(),
        move_: r.move_spec("move"),
        heal: r.int_range("heal"),
        can_be_riposted: r.flag("can_be_riposted"),
        self_target_valid: r.flag("self_target_valid"),
        is_continue_turn: r.flag("is_continue_turn"),
        ignore_guard: r.flag("ignore_guard"),
        ignore_protection: r.flag("ignore_protection"),
        ignore_stealth: r.flag("ignore_stealth"),
        extra: r.finish(&[]),
    };
    if id.is_none() {
        if !rec.fields.iter().any(|f| f.name == "id") {
            missing(diag, rec, "id");
        }
        return None;
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic monster (invented values, real record shapes).
    const SAMPLE: &str = "\
display: .size 1\r
enemy_type: .id unholy\r
stats: .hp 18 .def 10% .prot 0 .spd 3 .stun_resist 30% .poison_resist 25% .bleed_resist 10% .debuff_resist 20% .move_resist 15%\r
skill: .id \"club\" .type \"melee\" .atk 72.5% .dmg 2 4 .crit 6% .launch 43 .target 12 .is_crit_valid True .effect \"Stun 1\"\r
skill: .id \"heal_self\" .type \"ranged\" .atk 100% .dmg 0 0 .crit 0% .launch 4321 .target @1234 .heal 6 12\r
skill: .id \"slink\" .type \"melee\" .atk 80% .dmg -25% .crit 2% .move 1 0 .launch 4321 .target 12\r
skill: .id \"gaze\" .type \"ranged\" .atk 0% .dmg .crit 0% .launch 4321 .target ~1234\r
monster_brain: .id test_brain\r
loot: .code \"A\" .count 1\r
initiative: .number_of_turns_per_round 1\r
death_class: .monster_class_id test_corpse_A .is_valid_on_blight_dot true\r
life_link: .base_class \"test_boss\"\r
battle_modifier: .can_surprise .can_be_surprised .always_surprise false .can_be_random_target False\r
wave_spawning: .prefers_front true\r
art_thing: .x 1\r
";

    fn parse(t: &str) -> (Monster, Diagnostics) {
        let mut d = Diagnostics::new();
        let m = parse_monster("test_bone_A", t, &mut d);
        (m, d)
    }

    #[test]
    fn all_records() {
        let (m, d) = parse(SAMPLE);
        assert!(d.issues.is_empty(), "{:#?}", d.issues);
        assert_eq!(m.size, Some(1));
        assert_eq!(m.enemy_types, ["unholy"]);
        let s = m.stats.as_ref().unwrap();
        assert_eq!(s.hp, Some(18));
        assert_eq!(s.def.unwrap().points(), 10.0);
        assert_eq!(s.stun_resist.unwrap().points(), 30.0);
        assert_eq!(m.skills.len(), 4);
        assert_eq!(m.monster_brain.as_deref(), Some("test_brain"));
        assert_eq!(m.loot[0].count, Some(1));
        assert_eq!(m.number_of_turns_per_round, Some(1));
        let dc = m.death_class.as_ref().unwrap();
        assert_eq!(dc.monster_class_id.as_deref(), Some("test_corpse_A"));
        assert_eq!(dc.extra.flag("is_valid_on_blight_dot"), Some(true));
        assert_eq!(m.life_link_base_class.as_deref(), Some("test_boss"));
        let b = m.battle_modifier.as_ref().unwrap();
        assert_eq!(b.can_surprise, Some(true));
        assert_eq!(b.always_surprise, Some(false));
        assert_eq!(b.can_be_random_target, Some(false));
        assert_eq!(b.can_be_missed, None);
        assert_eq!(m.wave_prefers_front, Some(true));
        assert_eq!(m.other_records.len(), 1);
    }

    #[test]
    fn skills() {
        let (m, _) = parse(SAMPLE);
        let club = m.skill("club").unwrap();
        assert_eq!(
            club.dmg,
            Some(MonsterDmg::Range(IntRange { min: 2, max: 4 }))
        );
        assert_eq!(club.atk.unwrap().fraction(), 0.725);
        assert_eq!(club.launch.unwrap().to_string(), "34");
        assert_eq!(club.effects, ["Stun 1"]);
        let heal = m.skill("heal_self").unwrap();
        assert_eq!(heal.heal, Some(IntRange { min: 6, max: 12 }));
        assert!(heal.target.unwrap().is_ally_side());
        assert_eq!(
            heal.dmg,
            Some(MonsterDmg::Range(IntRange { min: 0, max: 0 }))
        );
        let slink = m.skill("slink").unwrap();
        assert_eq!(
            slink.dmg,
            Some(MonsterDmg::Modifier(Percent::from_fraction(-0.25)))
        );
        assert_eq!(
            slink.move_,
            Some(MoveSpec {
                backward: 1,
                forward: 0
            })
        );
        assert_eq!(m.skill("gaze").unwrap().dmg, Some(MonsterDmg::Empty));
        assert!(m.skill("gaze").unwrap().target.unwrap().is_area());
        assert!(m.skill("nope").is_none());
    }

    #[test]
    fn errors_do_not_default() {
        let (m, d) = parse(
            "stats: .hp lots .def 5\nskill: .atk 1%\nskill: .id \"x\" .dmg 1 2 3\ndisplay: .size 300",
        );
        let s = m.stats.unwrap();
        assert_eq!(s.hp, None);
        assert_eq!(s.def, None);
        assert_eq!(m.skills.len(), 1);
        assert_eq!(m.skills[0].dmg, None);
        assert_eq!(m.size, None);
        assert_eq!(d.error_count(), 5);
    }

    #[test]
    fn accepts_combat_skill_header_and_duplicates() {
        let (m, d) = parse(
            "combat_skill: .id \"a\" .level 0\ndisplay: .size 1\ndisplay: .size 2\nstats: .hp 1\nstats: .hp 2",
        );
        assert_eq!(m.skills[0].level, Some(0));
        assert_eq!(m.size, Some(1));
        assert_eq!(m.stats.unwrap().hp, Some(1));
        assert_eq!(d.issues.len(), 2);
    }
}
