//! [`BattleSnapshot`]: an owned, self-contained picture of the battle as the
//! game last wrote it, built for the HUD and for Brain input.
//!
//! It joins `persist.raid` (enemies, initiative, round, turn, party order) with
//! `persist.roster` (hero hit points and stress) and copies everything out of the
//! documents, so it can be sent to another thread and compared with `==`
//! (consecutive writes that changed nothing compare equal).
//!
//! # What it is not (read before relying on it)
//!
//! * **Write timing is unverified.** Nobody has yet measured when the game
//!   rewrites `persist.raid.json` and `persist.roster.json` during a battle
//!   (experiments E3/E4 in `docs/phase0-recon.md`). The snapshot is whatever the
//!   files held when read, which may lag the screen by an action or a round, and
//!   the two files may come from different write instants. Orak waits a fixed
//!   0.7 s after an action before reading, and calls turn order unreliable
//!   (`docs/research/orak-dd1-state.md`). Use [`BattleSnapshot::status`],
//!   [`BattleSnapshot::before_turn_save`] and the watcher's change times, and do
//!   not present the result as "live" without checking them.
//! * **No current actor.** `currentturn` is returned as stored
//!   ([`BattleSnapshot::current_turn`]); which unit it designates is unverified,
//!   so no unit is marked as acting.
//! * **Positions are list positions.** Hero `rank` is the 1-based place in
//!   `party.heroes`, enemy `rank` the 1-based place in `battle.enemies`, front
//!   first. That order is taken from Orak and the community editors and has
//!   not been checked against the screen; after a death or a summon the game may
//!   leave gaps or reorder (unverified). Ranks above 4 are `None`.
//! * **No maximum hit points** (the save does not store them; they follow from
//!   class, level, armour and quirks, which is the data crate's job) and no
//!   player text: hero and monster display names are not copied.
//! * Initiative values are floats read from integer bits (see
//!   [`InitiativeEntry`]); whether the game orders turns by descending value is
//!   unverified, so [`BattleSnapshot::initiative_by_value`] is a convenience
//!   sort, not the game's order.
//!
//! Anything unreadable is `None` or listed in [`BattleSnapshot::issues`]; nothing
//! is defaulted.

use super::raid::BuffView;
use super::{BattleView, RaidView, RosterView, SkillCooldown};

/// How far the snapshot can be trusted to describe a running battle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotStatus {
    /// `inbattle` is true and a `battle` block exists.
    Live,
    /// `inbattle` is true but there is no `battle` block (inconsistent file,
    /// perhaps caught mid-write): treat as unreadable.
    InBattleWithoutBlock,
    /// `inbattle` is false and a `battle` block remains from an earlier fight.
    /// The units listed are **stale**; do not advise on them.
    StaleBlock,
    /// `inbattle` is false and there is no `battle` block.
    NotInBattle,
    /// `inbattle` could not be read.
    Unknown,
}

/// A unit in an initiative list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitKey {
    /// A hero by roster guid.
    Hero(i32),
    /// A monster by battle guid.
    Enemy(i32),
}

/// Why part of the snapshot is missing or doubtful.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotIssue {
    /// No roster was supplied: hero hp and stress are unknown.
    RosterMissing,
    /// A party guid has no roster entry.
    HeroNotInRoster(i32),
    /// `party.heroes` could not be read.
    PartyUnreadable,
    /// An enemy has no readable `battle_guid`, so it cannot be matched to the
    /// initiative list.
    EnemyWithoutGuid {
        /// Index of the enemy in `snapshot.enemies`.
        index: usize,
    },
    /// An initiative entry names a unit the party or the enemies do not contain.
    InitiativeUnitUnknown(UnitKey),
    /// A hero or monster appears in the initiative list more than once.
    InitiativeDuplicate(UnitKey),
}

/// A buff or debuff, copied out of an actor's `buff_group`.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotBuff {
    /// `id` (often empty for skill-applied buffs).
    pub id: Option<String>,
    /// `stat_type` as stored.
    pub stat_type: Option<i32>,
    /// `stat_sub_type`.
    pub stat_sub_type: Option<String>,
    /// `amount`.
    pub amount: Option<f32>,
    /// `duration` (-1 for none).
    pub duration: Option<i32>,
    /// `duration_type`.
    pub duration_type: Option<String>,
    /// `source_guid`.
    pub source_guid: Option<i32>,
    /// `rule` (0 = always applies).
    pub rule: Option<i32>,
}

impl SnapshotBuff {
    fn from_view(b: &BuffView<'_>) -> Self {
        SnapshotBuff {
            id: b.id().map(str::to_owned),
            stat_type: b.stat_type(),
            stat_sub_type: b.stat_sub_type().map(str::to_owned),
            amount: b.amount(),
            duration: b.duration(),
            duration_type: b.duration_type().map(str::to_owned),
            source_guid: b.source_guid(),
            rule: b.rule(),
        }
    }
}

/// How long a saved buff entry still lasts, read from `duration` and
/// `duration_type` (see [`SnapshotBuff::span`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuffSpan {
    /// This many more owner turns (the stored remaining duration).
    Rounds(u8),
    /// At least until the end of this battle (`combat_end`, `quest_end`, or
    /// a stored duration of -1).
    WholeBattle,
}

/// The two damage-over-time kinds a saved buff entry can stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotKind {
    /// Bleed (`dotBleed`).
    Bleed,
    /// Blight / poison (`dotPoison`).
    Blight,
}

/// `stat_type` of a resistance buff (`resistance`; sub-types `stun`,
/// `bleed`, `poison` seen in the upstream saves; the others by library
/// name).
pub const STAT_TYPE_RESISTANCE: i32 = 11;
/// `stat_type` of the damage-over-time entries that read as **bleed**
/// (`duration_type` `before_turn`, empty `id`, `amount` = damage per tick).
/// **Inferred, not confirmed**, see [`DOT_STAT_TYPES_CONFIRMED`].
pub const STAT_TYPE_DOT_BLEED: i32 = 5;
/// `stat_type` of the damage-over-time entries that read as **blight**
/// (same shape as [`STAT_TYPE_DOT_BLEED`]). **Inferred, not confirmed.**
pub const STAT_TYPE_DOT_BLIGHT: i32 = 4;
/// Whether [`STAT_TYPE_DOT_BLEED`] / [`STAT_TYPE_DOT_BLIGHT`] are confirmed
/// to mean bleed / blight. They are **not**: nobody has applied one known
/// DoT in a spare slot and read the entry back (experiment E-DOT in
/// `docs/phase0-recon.md`). The evidence is only the upstream fixtures
/// (`docs/research/save-inspection.md` section 10): both numbers come with
/// `before_turn`, an empty id, the damage per tick as `amount` and the
/// applying unit as source; number 5 appears on flagellants that are their
/// own source (self-inflicted damage is a bleed), beside a monster's bleed
/// resistance debuff and in a mod buff named for a bleed; number 4 is then
/// read as blight. While this is `false`, [`SnapshotBuff::dot_kind`] still
/// classifies (for tests and the experiment), but the live state builder
/// does not treat the hero's bleed/blight as known (CLAUDE.md rules 3 and
/// 4). Flip it only with a recorded and reviewed measurement.
pub const DOT_STAT_TYPES_CONFIRMED: bool = false;

impl SnapshotBuff {
    /// The buff library's `stat_type` name for the numeric `stat_type` of
    /// the entry, for the three numbers the upstream fixtures settle
    /// (`2` = `combat_stat_add`, `3` = `combat_stat_multiply`, `11` =
    /// `resistance`: entries copied from the library carry the same
    /// sub-type and amount, for example `attack_rating` 0.04 or
    /// `holy_water_bleed_resist`). Every other number is `None`: its meaning
    /// is not settled, so the entry is not read as a stat change.
    pub fn library_stat_type(&self) -> Option<&'static str> {
        match self.stat_type? {
            STAT_TYPE_ADD => Some("combat_stat_add"),
            STAT_TYPE_MULTIPLY => Some("combat_stat_multiply"),
            STAT_TYPE_RESISTANCE => Some("resistance"),
            _ => None,
        }
    }

    /// Whether the entry applies unconditionally (`rule` 0). A conditional
    /// entry (`rule` other than 0) or one whose rule is unreadable is not.
    pub fn is_unconditional(&self) -> bool {
        self.rule == Some(0)
    }

    /// How long the entry still lasts; `None` when the stored `duration` /
    /// `duration_type` pair is not one this crate reads (unknown type, a
    /// stored 0 or below -1, a missing field, and for the timed types a
    /// duration above 254; `combat_end` / `quest_end` need 1 or more, or -1).
    /// `before_turn` /
    /// `after_turn` differ in when the game ticks the counter; the sim
    /// reads both as "owner turns left" [unverified].
    pub fn span(&self) -> Option<BuffSpan> {
        match self.duration_type.as_deref()? {
            "combat_end" | "quest_end" => match self.duration? {
                -1 | 1.. => Some(BuffSpan::WholeBattle),
                _ => None,
            },
            "after_turn" | "before_turn" | "round" => match self.duration? {
                -1 => Some(BuffSpan::WholeBattle),
                d @ 1..=254 => Some(BuffSpan::Rounds(d as u8)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The damage-over-time kind this entry stands for, by the inferred
    /// numbers [`STAT_TYPE_DOT_BLEED`] / [`STAT_TYPE_DOT_BLIGHT`] (see
    /// [`DOT_STAT_TYPES_CONFIRMED`]). Only an unconditional entry with a
    /// `before_turn` duration and no library id counts; its `amount` is the
    /// damage per tick and `duration` the ticks left.
    pub fn dot_kind(&self) -> Option<DotKind> {
        if !self.is_unconditional()
            || self.duration_type.as_deref() != Some("before_turn")
            || self.id.as_deref().is_some_and(|i| !i.is_empty())
        {
            return None;
        }
        match self.stat_type? {
            STAT_TYPE_DOT_BLEED => Some(DotKind::Bleed),
            STAT_TYPE_DOT_BLIGHT => Some(DotKind::Blight),
            _ => None,
        }
    }
}

/// `stat_type` of buffs that multiply a stat (`combat_stat_multiply`): seen
/// with `damage_low`, `damage_high` and `max_hp` sub-types only in real and
/// upstream test saves.
pub const STAT_TYPE_MULTIPLY: i32 = 3;
/// `stat_type` of buffs that add to a stat (`combat_stat_add`): seen with
/// `attack_rating`, `crit_chance`, `defense_rating`, `speed_rating` and
/// similar.
pub const STAT_TYPE_ADD: i32 = 2;

impl SnapshotHero {
    /// Maximum HP modifiers stored in the hero's own `buff_group`: the sums
    /// of unconditional (`rule` 0) `max_hp` multipliers and adds, as
    /// `(multiplier, add)`. Upstream test saves hold district buffs there
    /// (`districts_training_ring_2`, +10 %); quirks, diseases and trinkets
    /// are **not** stored there (heroes with the `tough` quirk or with
    /// trinkets carry no matching buff), so their share comes from the game
    /// data (see `dd-app` `live`).
    pub fn max_hp_modifiers(&self) -> (f32, f32) {
        let (mut mult, mut add) = (0.0f32, 0.0f32);
        for b in &self.buffs {
            if b.stat_sub_type.as_deref() != Some("max_hp") || b.rule.is_some_and(|r| r != 0) {
                continue;
            }
            let Some(a) = b.amount.filter(|a| a.is_finite()) else {
                continue;
            };
            match b.stat_type {
                Some(STAT_TYPE_MULTIPLY) => mult += a,
                Some(STAT_TYPE_ADD) => add += a,
                _ => {}
            }
        }
        (mult, add)
    }

    /// Maximum HP from the class/armour-level `base`, the `max_hp` buffs of
    /// the save and `extra_mult` (the summed multipliers of the hero's
    /// quirks, from the game data): `(base + adds) x (1 + multipliers)`,
    /// multipliers summed, rounded to the nearest whole HP, at least 1.
    /// Summing (rather than chaining) the multipliers and the order of adds
    /// and multipliers are [unverified]; no `max_hp` add exists in the data
    /// or the saves seen so far.
    pub fn effective_max_hp(&self, base: f32, extra_mult: f32) -> f32 {
        let (mult, add) = self.max_hp_modifiers();
        let m = (base + add) * (1.0 + mult + extra_mult);
        if m.is_finite() {
            m.round().max(1.0)
        } else {
            base.max(1.0)
        }
    }
}

/// One hero of the party.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotHero {
    /// 0-based place in `party.heroes`.
    pub index: usize,
    /// 1-based rank (1 = front) for the first four places, else `None`. See the
    /// module docs on positions.
    pub rank: Option<u8>,
    /// Roster guid.
    pub guid: i32,
    /// Class id (`crusader`, ...) from the roster; `None` if the roster has no
    /// such hero.
    pub class_id: Option<String>,
    /// Absolute current hit points from the roster.
    pub hp: Option<f32>,
    /// Stress from the roster.
    pub stress: Option<f32>,
    /// `actor.stunned` as stored.
    pub stunned: Option<i32>,
    /// `actor.performing_turn` as stored (meaning unverified).
    pub performing_turn: Option<i32>,
    /// Active buffs and debuffs from the roster actor.
    pub buffs: Vec<SnapshotBuff>,
    /// Whether the roster actor's `buff_group` block was present. When it
    /// is `false` (no roster, no such hero, no actor, no block) an empty
    /// `buffs` means "unreadable", not "no buffs".
    pub buffs_read: bool,
    /// Initiative value from `battle.initiative.heroes`, if listed.
    pub initiative: Option<f32>,
    /// `is_bonus` of the initiative entry, if listed.
    pub initiative_is_bonus: Option<bool>,
    /// Whether the roster had an entry for this guid.
    pub in_roster: bool,
    /// `weapon_rank` from the roster (equipment upgrade level).
    pub weapon_rank: Option<i32>,
    /// `armour_rank` from the roster (equipment upgrade level).
    pub armour_rank: Option<i32>,
    /// Quirk ids (diseases included) from the roster.
    pub quirks: Vec<String>,
    /// Ids of the equipped trinkets from the roster.
    pub trinkets: Vec<String>,
    /// `resolveXp` from the roster (the level follows from the game's
    /// table; see `dd_sim::rules::resolve_level_from_xp`).
    pub resolve_xp: Option<i32>,
    /// `affliction_type_id` from the roster when not empty (`fearful`, ...).
    pub affliction: Option<String>,
    /// `virtue_type_id` from the roster when not empty (`stalwart`, ...).
    pub virtue: Option<String>,
    /// `skills.selected_combat_skills`: equipped skill ids with their stored
    /// upgrade level, in stored order (empty without a roster entry).
    pub combat_skills: Vec<(String, Option<i32>)>,
}

/// One monster of `battle.enemies`.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotEnemy {
    /// 0-based place in `battle.enemies` (file order).
    pub index: usize,
    /// 1-based rank (1 = front) for the first four places, else `None`. See the
    /// module docs on positions.
    pub rank: Option<u8>,
    /// The key of the entry in `enemies`.
    pub slot: u64,
    /// `battle_guid`: matches the initiative list.
    pub battle_guid: Option<i32>,
    /// Monster id (`cultist_acolyte_D`, ...).
    pub monster_class: Option<String>,
    /// Absolute current hit points.
    pub hp: Option<f32>,
    /// `actor.stunned` as stored.
    pub stunned: Option<i32>,
    /// `actor.performing_turn` as stored (meaning unverified).
    pub performing_turn: Option<i32>,
    /// Active buffs and debuffs.
    pub buffs: Vec<SnapshotBuff>,
    /// Skills on cooldown (`None` if the arrays are missing or disagree).
    pub cooldowns: Option<Vec<SkillCooldown>>,
    /// Initiative value from `battle.initiative.monsters`, if listed.
    pub initiative: Option<f32>,
    /// `is_bonus` of the initiative entry, if listed.
    pub initiative_is_bonus: Option<bool>,
}

/// One entry of the initiative lists, with the unit it refers to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitiativeSlot {
    /// Who.
    pub unit: UnitKey,
    /// The value, read from integer bits as a float.
    pub value: Option<f32>,
    /// `is_bonus`.
    pub is_bonus: Option<bool>,
}

/// One stack of the party inventory (`party.inventory.items`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotItem {
    /// The stack's key in the save (0-based; equal to its grid position is
    /// **unverified**).
    pub slot: u64,
    /// Item id (`torch`, ...), `None` when the stack has none (gold).
    pub id: Option<String>,
    /// Item type (`supply`, `gold`, `heirloom`, `trinket`, `provision`).
    pub kind: Option<String>,
    /// Stack size.
    pub amount: Option<i32>,
}

/// The battle as last written (see the module docs for every caveat).
#[derive(Clone, Debug, PartialEq)]
pub struct BattleSnapshot {
    /// Whether this describes a running battle.
    pub status: SnapshotStatus,
    /// `battle.round`.
    pub round: Option<i32>,
    /// `battle.currentturn` as stored (meaning unverified).
    pub current_turn: Option<i32>,
    /// `battle.before_turn_save`.
    pub before_turn_save: Option<bool>,
    /// `battle.party_surprised`.
    pub party_surprised: Option<bool>,
    /// `battle.monsters_surprised`.
    pub monsters_surprised: Option<bool>,
    /// `battle.retreatattempts`.
    pub retreat_attempts: Option<i32>,
    /// `battle.round_stall_count`.
    pub round_stall_count: Option<i32>,
    /// `torchlight`.
    pub torchlight: Option<f32>,
    /// `party.inventory.items` as stored: every stack with its key, id,
    /// type and amount. Gold, heirlooms and trinkets are included; callers
    /// pick what they model. `None` when the save has no inventory block
    /// (unreadable); `Some(empty)` when it lists no stack.
    pub inventory: Option<Vec<SnapshotItem>>,
    /// The party, in `party.heroes` order.
    pub heroes: Vec<SnapshotHero>,
    /// The monsters, in `battle.enemies` order.
    pub enemies: Vec<SnapshotEnemy>,
    /// Initiative entries as stored: the heroes' list, then the monsters' list.
    pub initiative: Vec<InitiativeSlot>,
    /// Game build that wrote `persist.raid.json`.
    pub raid_build: Option<u16>,
    /// Game build that wrote `persist.roster.json` (`None` without a roster).
    pub roster_build: Option<u16>,
    /// What could not be joined or looked inconsistent.
    pub issues: Vec<SnapshotIssue>,
    /// `persist.game` `game_mode` of the profile (`darkest`, `radiant`,
    /// `bloodmoon`, ...), when the caller read that file
    /// ([`BattleSnapshot::with_game_mode`]); it scales monster max HP.
    pub game_mode: Option<String>,
}

impl BattleSnapshot {
    /// Build a snapshot from a raid and, for hero hp/stress, a roster. Pass the
    /// builds ([`Document::build`](crate::Document::build)) of the two documents
    /// through [`BattleSnapshot::with_builds`] if you want them recorded.
    pub fn new(raid: &RaidView<'_>, roster: Option<&RosterView<'_>>) -> BattleSnapshot {
        let battle = raid.battle();
        let status = match (raid.in_battle(), battle.is_some()) {
            (Some(true), true) => SnapshotStatus::Live,
            (Some(true), false) => SnapshotStatus::InBattleWithoutBlock,
            (Some(false), true) => SnapshotStatus::StaleBlock,
            (Some(false), false) => SnapshotStatus::NotInBattle,
            (None, _) => SnapshotStatus::Unknown,
        };
        let mut issues = Vec::new();
        if roster.is_none() {
            issues.push(SnapshotIssue::RosterMissing);
        }
        let initiative_heroes = battle
            .as_ref()
            .map(BattleView::initiative_heroes)
            .unwrap_or_default();
        let initiative_monsters = battle
            .as_ref()
            .map(BattleView::initiative_monsters)
            .unwrap_or_default();

        let mut heroes = Vec::new();
        match raid.party_roster_guids() {
            None => issues.push(SnapshotIssue::PartyUnreadable),
            Some(guids) => {
                for (index, &guid) in guids.iter().enumerate() {
                    let hero = roster.and_then(|r| r.hero(guid));
                    if roster.is_some() && hero.is_none() {
                        issues.push(SnapshotIssue::HeroNotInRoster(guid));
                    }
                    let init = initiative_heroes.iter().find(|e| e.guid == Some(guid));
                    heroes.push(SnapshotHero {
                        index,
                        rank: rank_of(index),
                        guid,
                        class_id: hero.and_then(|h| h.class_id()).map(str::to_owned),
                        hp: hero.and_then(|h| h.current_hp()),
                        stress: hero.and_then(|h| h.stress()),
                        stunned: hero.and_then(|h| h.stunned()),
                        performing_turn: hero.and_then(|h| h.performing_turn()),
                        buffs: hero
                            .map(|h| h.buffs().iter().map(SnapshotBuff::from_view).collect())
                            .unwrap_or_default(),
                        buffs_read: hero.is_some_and(|h| h.has_buff_group()),
                        initiative: init.and_then(|e| e.initiative),
                        initiative_is_bonus: init.and_then(|e| e.is_bonus),
                        in_roster: hero.is_some(),
                        weapon_rank: hero.and_then(|h| h.weapon_rank()),
                        armour_rank: hero.and_then(|h| h.armour_rank()),
                        quirks: hero
                            .map(|h| h.quirks().iter().map(|q| q.id().to_owned()).collect())
                            .unwrap_or_default(),
                        trinkets: hero
                            .map(|h| h.trinket_ids().into_iter().map(str::to_owned).collect())
                            .unwrap_or_default(),
                        resolve_xp: hero.and_then(|h| h.resolve_xp()),
                        affliction: hero
                            .and_then(|h| h.affliction_type_id())
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned),
                        virtue: hero
                            .and_then(|h| h.virtue_type_id())
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned),
                        combat_skills: hero
                            .map(|h| {
                                h.combat_skills()
                                    .into_iter()
                                    .map(|(id, lvl)| (id.to_owned(), lvl))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    });
                }
            }
        }

        let mut enemies = Vec::new();
        if let Some(battle) = &battle {
            for (index, e) in battle.enemies().iter().enumerate() {
                let guid = e.battle_guid();
                if guid.is_none() {
                    issues.push(SnapshotIssue::EnemyWithoutGuid { index });
                }
                let init =
                    guid.and_then(|g| initiative_monsters.iter().find(|i| i.guid == Some(g)));
                enemies.push(SnapshotEnemy {
                    index,
                    rank: rank_of(index),
                    slot: e.slot(),
                    battle_guid: guid,
                    monster_class: e.monster_class().map(str::to_owned),
                    hp: e.current_hp(),
                    stunned: e.stunned(),
                    performing_turn: e.performing_turn(),
                    buffs: e.buffs().iter().map(SnapshotBuff::from_view).collect(),
                    cooldowns: e.skill_cooldowns(),
                    initiative: init.and_then(|i| i.initiative),
                    initiative_is_bonus: init.and_then(|i| i.is_bonus),
                });
            }
        }

        let mut initiative = Vec::new();
        for (entries, hero_side) in [(&initiative_heroes, true), (&initiative_monsters, false)] {
            for entry in entries {
                let Some(guid) = entry.guid else { continue };
                let unit = if hero_side {
                    UnitKey::Hero(guid)
                } else {
                    UnitKey::Enemy(guid)
                };
                let known = if hero_side {
                    heroes.iter().any(|h| h.guid == guid)
                } else {
                    enemies.iter().any(|e| e.battle_guid == Some(guid))
                };
                if !known {
                    issues.push(SnapshotIssue::InitiativeUnitUnknown(unit));
                }
                if initiative.iter().any(|s: &InitiativeSlot| s.unit == unit) {
                    issues.push(SnapshotIssue::InitiativeDuplicate(unit));
                }
                initiative.push(InitiativeSlot {
                    unit,
                    value: entry.initiative,
                    is_bonus: entry.is_bonus,
                });
            }
        }

        BattleSnapshot {
            status,
            round: battle.as_ref().and_then(BattleView::round),
            current_turn: battle.as_ref().and_then(BattleView::current_turn),
            before_turn_save: battle.as_ref().and_then(BattleView::before_turn_save),
            party_surprised: battle.as_ref().and_then(BattleView::party_surprised),
            monsters_surprised: battle.as_ref().and_then(BattleView::monsters_surprised),
            retreat_attempts: battle.as_ref().and_then(BattleView::retreat_attempts),
            round_stall_count: battle.as_ref().and_then(BattleView::round_stall_count),
            torchlight: raid.torchlight(),
            inventory: raid.inventory().map(|v| {
                v.into_iter()
                    .map(|i| SnapshotItem {
                        slot: i.slot,
                        id: i.id.map(str::to_owned),
                        kind: i.kind.map(str::to_owned),
                        amount: i.amount,
                    })
                    .collect()
            }),
            heroes,
            enemies,
            initiative,
            raid_build: None,
            roster_build: None,
            issues,
            game_mode: None,
        }
    }

    /// Record the profile's `game_mode` (from `persist.game`).
    #[must_use]
    pub fn with_game_mode(mut self, game_mode: Option<&str>) -> Self {
        self.game_mode = game_mode.map(str::to_owned);
        self
    }

    /// Record the builds of the documents the views were made from.
    #[must_use]
    pub fn with_builds(mut self, raid_build: Option<u16>, roster_build: Option<u16>) -> Self {
        self.raid_build = raid_build;
        self.roster_build = roster_build;
        self
    }

    /// Whether the files say a battle is running ([`SnapshotStatus::Live`]).
    /// This is a statement about the file contents, **not** a guarantee that the
    /// numbers match the screen (see the module docs on write timing).
    pub fn is_live(&self) -> bool {
        self.status == SnapshotStatus::Live
    }

    /// The initiative entries sorted by value, highest first; entries without a
    /// readable value go last, equal values keep their stored order. A
    /// convenience view only: that the game acts in this order is unverified.
    pub fn initiative_by_value(&self) -> Vec<InitiativeSlot> {
        let mut slots = self.initiative.clone();
        slots.sort_by(|a, b| match (a.value, b.value) {
            (Some(x), Some(y)) => y.total_cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        slots
    }

    /// Enemies still listed with positive hit points, in list order. Dead
    /// monsters may linger in the file until the game removes them (unverified),
    /// so this filters on hp only; an enemy with unreadable hp is **not**
    /// included.
    pub fn enemies_with_positive_hp(&self) -> impl Iterator<Item = &SnapshotEnemy> {
        self.enemies
            .iter()
            .filter(|e| e.hp.is_some_and(|hp| hp > 0.0))
    }
}

fn rank_of(index: usize) -> Option<u8> {
    (index < 4).then(|| index as u8 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buff(stat_type: i32, sub: &str, amount: f32, rule: i32) -> SnapshotBuff {
        SnapshotBuff {
            id: Some(String::new()),
            stat_type: Some(stat_type),
            stat_sub_type: Some(sub.into()),
            amount: Some(amount),
            duration: Some(-1),
            duration_type: Some("after_turn".into()),
            source_guid: Some(0),
            rule: Some(rule),
        }
    }

    fn hero(buffs: Vec<SnapshotBuff>) -> SnapshotHero {
        SnapshotHero {
            index: 0,
            rank: Some(1),
            guid: 1,
            class_id: Some("syn".into()),
            hp: Some(10.0),
            stress: Some(0.0),
            stunned: Some(0),
            performing_turn: Some(0),
            buffs,
            buffs_read: true,
            initiative: None,
            initiative_is_bonus: None,
            in_roster: true,
            weapon_rank: Some(0),
            armour_rank: Some(0),
            quirks: Vec::new(),
            trinkets: Vec::new(),
            resolve_xp: None,
            affliction: None,
            virtue: None,
            combat_skills: Vec::new(),
        }
    }

    /// Synthetic buffs (not from a real save): a district +10 % max HP buff
    /// in the save plus a +10 % quirk multiplier from the data gives the
    /// live run's crusader 33 -> 40.
    #[test]
    fn save_max_hp_buffs_and_quirk_multipliers_sum() {
        let h = hero(vec![buff(STAT_TYPE_MULTIPLY, "max_hp", 0.1, 0)]);
        assert_eq!(h.max_hp_modifiers(), (0.1, 0.0));
        assert_eq!(h.effective_max_hp(33.0, 0.1), 40.0);
        assert_eq!(h.effective_max_hp(33.0, 0.0), 36.0);
    }

    #[test]
    fn conditional_other_stat_and_unknown_type_buffs_are_ignored() {
        let h = hero(vec![
            buff(STAT_TYPE_MULTIPLY, "max_hp", 0.5, 14),
            buff(STAT_TYPE_MULTIPLY, "damage_low", 0.15, 0),
            buff(5, "max_hp", 2.0, 0),
        ]);
        assert_eq!(h.max_hp_modifiers(), (0.0, 0.0));
        assert_eq!(h.effective_max_hp(24.0, 0.0), 24.0);
    }

    #[test]
    fn adds_apply_before_multipliers_and_the_result_stays_positive() {
        let h = hero(vec![buff(STAT_TYPE_ADD, "max_hp", 2.0, 0)]);
        assert_eq!(h.effective_max_hp(20.0, 0.1), 24.0);
        assert_eq!(hero(Vec::new()).effective_max_hp(5.0, -2.0), 1.0);
        assert_eq!(hero(Vec::new()).effective_max_hp(5.0, f32::NAN), 5.0);
    }

    fn entry(stat_type: i32, dt: &str, dur: i32, id: &str, rule: i32) -> SnapshotBuff {
        SnapshotBuff {
            id: Some(id.into()),
            stat_type: Some(stat_type),
            stat_sub_type: Some(String::new()),
            amount: Some(2.0),
            duration: Some(dur),
            duration_type: Some(dt.into()),
            source_guid: Some(7),
            rule: Some(rule),
        }
    }

    #[test]
    fn span_reads_only_the_pairs_it_knows() {
        let span = |dt: &str, d: i32| entry(2, dt, d, "", 0).span();
        assert_eq!(span("after_turn", 3), Some(BuffSpan::Rounds(3)));
        assert_eq!(span("before_turn", 1), Some(BuffSpan::Rounds(1)));
        assert_eq!(span("round", 254), Some(BuffSpan::Rounds(254)));
        assert_eq!(span("after_turn", -1), Some(BuffSpan::WholeBattle));
        assert_eq!(span("combat_end", 1), Some(BuffSpan::WholeBattle));
        assert_eq!(span("quest_end", -1), Some(BuffSpan::WholeBattle));
        // A stored 0, an out-of-range count and an unknown type are not read.
        assert_eq!(span("combat_end", 0), None);
        assert_eq!(span("quest_end", -2), None);
        assert_eq!(span("combat_end", 300), Some(BuffSpan::WholeBattle));
        assert_eq!(span("after_turn", 0), None);
        assert_eq!(span("after_turn", 255), None);
        assert_eq!(span("after_turn", -2), None);
        assert_eq!(span("someday", 3), None);
        let mut b = entry(2, "after_turn", 3, "", 0);
        b.duration = None;
        assert_eq!(b.span(), None);
        b.duration = Some(3);
        b.duration_type = None;
        assert_eq!(b.span(), None);
    }

    #[test]
    fn library_stat_type_names_only_the_settled_numbers() {
        assert_eq!(
            entry(2, "after_turn", 1, "", 0).library_stat_type(),
            Some("combat_stat_add")
        );
        assert_eq!(
            entry(3, "after_turn", 1, "", 0).library_stat_type(),
            Some("combat_stat_multiply")
        );
        assert_eq!(
            entry(11, "after_turn", 1, "", 0).library_stat_type(),
            Some("resistance")
        );
        for n in [0, 1, 4, 5, 7, 8, 12, 16, 18, 27, 30, 33, 34, 43] {
            assert_eq!(
                entry(n, "after_turn", 1, "", 0).library_stat_type(),
                None,
                "{n}"
            );
        }
    }

    #[test]
    fn dot_kind_needs_the_dot_shape() {
        let k = |n, dt: &str, id: &str, rule| entry(n, dt, 2, id, rule).dot_kind();
        assert_eq!(k(5, "before_turn", "", 0), Some(DotKind::Bleed));
        assert_eq!(k(4, "before_turn", "", 0), Some(DotKind::Blight));
        // Not a DoT: another number, another timing, a library id, a rule.
        assert_eq!(k(2, "before_turn", "", 0), None);
        assert_eq!(k(5, "after_turn", "", 0), None);
        assert_eq!(k(5, "before_turn", "SPD-3", 0), None);
        assert_eq!(k(5, "before_turn", "", 14), None);
        // An entry without an id field reads like an empty id; one whose
        // rule is unreadable is not claimed.
        let mut b = entry(5, "before_turn", 2, "", 0);
        b.id = None;
        assert_eq!(b.dot_kind(), Some(DotKind::Bleed));
        b.rule = None;
        assert_eq!(b.dot_kind(), None);
    }
}
