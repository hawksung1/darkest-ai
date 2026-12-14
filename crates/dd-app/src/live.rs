//! Advice from the game's own save files ("advice mode", read-only).
//!
//! Pipeline: `persist.raid.json` + `persist.roster.json` (read-only, a spare
//! slot only, never `profile_0`) -> [`BattleSnapshot`] -> whose turn is next
//! ([`next_actor`]) -> a simulator [`BattleState`] at that hero's decision
//! ([`battle_state`]) -> [`dd_core::Observation`] (logged) -> the Brain's
//! ranking through `ranked_actions` (`enforce_legal`, CLAUDE.md rule 2) and
//! the fight win probability ([`crate::advice::combat_model`]) -> a
//! [`HudModel`] plus one [`AdviceRecord`] per decision (JSON line).
//!
//! What the save does not say is not guessed (rule 3): a hero without hit
//! points, class, equipment ranks or skill levels, an unknown monster, or an
//! initiative order that does not resolve to one acting hero gives no advice
//! ([`AdviceStatus`] says why). What the simulator state leaves out on
//! purpose is listed in [`LiveState::omitted`] and shown as a HUD note:
//! monster buffs and debuffs, monster skill cooldowns, monster bleed/blight,
//! marks and guards are **not** copied from the save in this version, so the
//! numbers are for a simplified fight. The heroes' own buffs are copied when
//! the save entry maps to a modelled stat with a readable duration
//! ([`read_hero_effects`]); their bleed/blight stay unread until the entry
//! numbers are confirmed (`dd_save::views::DOT_STAT_TYPES_CONFIRMED`).
//!
//! Turn order (`docs/research/save-timing-experiment.md` 2 and 4): the game
//! writes the raid once after every actor's action; `currentturn` is the
//! index, in the initiative list sorted by descending value, of the actor
//! that has just acted (`before_turn_save = false`), or 0 with nobody acted
//! yet at a round start (`before_turn_save = true`). So the next actor is
//! index `currentturn + 1`, or `0` at a round start [inferred from three
//! samples; unverified with stuns, summons, bonus turns].

use std::path::Path;
use std::time::Instant;

use dd_brain::{Brain, ranked_actions};
use dd_core::{Observation, ParamValue, Phase, Unit};
use dd_save::views::{
    BattleSnapshot, GameView, RaidView, RosterView, SnapshotIssue, SnapshotStatus, UnitKey,
};
use dd_save::{Document, ProfileSelector, SaveFolder, SaveKind};
use dd_sim::content::{HeroRuleFacts, TraitDef};
use dd_sim::content::{StatKind, stat_kind_of};
use dd_sim::items::StateKnowledge;
use dd_sim::sim::push_buff;
use dd_sim::state::{BuffInst, Dot, MAX_DOTS, PERMANENT};
use dd_sim::state::{MAX_QUEUE, NO_SLOT, SIDE, TORCH_MAX, flag};
use dd_sim::{BattleState, Content, HeroSpec, Outcome, Scenario, compile};
use dd_ui::{HudModel, Message};

use crate::advice::{AdviceOptions, combat_model_ordered};
use crate::clickflow::{self, ClickStep};
use crate::screen::{self, ScreenRead};
use dd_ui::clickables::{self, ScreenContext};

/// Who acts next, according to the save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextActor {
    /// A hero at this 0-based place in `party.heroes`.
    Hero { party_index: usize, guid: i32 },
    /// A monster (no advice; wait for the next write).
    Monster { guid: i32 },
    /// The stored turn index is past the end of the list (round end): wait.
    RoundEnd,
}

/// Why no advice was produced for a save state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdviceStatus {
    /// Advice for a hero's turn.
    Advised,
    /// Not in a battle (or a stale battle block).
    NotInBattle,
    /// A monster acts next, or the round is ending: wait for the next write.
    Waiting,
    /// The next hero is stunned: the game skips its decision.
    HeroStunned,
    /// The save could not be turned into a decision state; the text says
    /// what was missing (never filled in by a guess).
    Unreadable(String),
}

impl AdviceStatus {
    /// Whether the overlay should show a panel for this status: only in a
    /// battle (advice, waiting, stunned, unreadable). Outside battles the
    /// panel would cover the game's own loot/result windows (play-test).
    pub fn shows_panel(&self) -> bool {
        !matches!(self, AdviceStatus::NotInBattle)
    }

    /// Short machine-readable name for logs.
    pub fn name(&self) -> &'static str {
        match self {
            AdviceStatus::Advised => "advised",
            AdviceStatus::NotInBattle => "not_in_battle",
            AdviceStatus::Waiting => "waiting",
            AdviceStatus::HeroStunned => "hero_stunned",
            AdviceStatus::Unreadable(_) => "unreadable",
        }
    }
}

/// Reads the battle snapshot of a save folder (read-only). The folder is
/// opened through [`SaveFolder::open`] with the default selector, so any
/// path leading into `profile_0` is refused.
pub fn read_snapshot(dir: &Path) -> Result<BattleSnapshot, String> {
    let folder = SaveFolder::open(dir, &ProfileSelector::new()).map_err(|e| format!("{e:?}"))?;
    let raid_doc = folder
        .load(&SaveKind::Raid)
        .map_err(|e| format!("raid: {e:?}"))?;
    let roster_doc = folder
        .load(&SaveKind::Roster)
        .map_err(|e| format!("roster: {e:?}"))?;
    // The profile's campaign mode scales monster max HP; a missing or
    // unreadable `persist.game` leaves it unknown (reported in `omitted`).
    let mode = folder.load(&SaveKind::Game).ok();
    let mode = mode
        .as_ref()
        .and_then(|d| GameView::new(d).ok())
        .and_then(|g| g.game_mode().map(str::to_owned));
    Ok(snapshot_from_docs(&raid_doc, &roster_doc)?.with_game_mode(mode.as_deref()))
}

/// [`BattleSnapshot`] from decoded raid and roster documents.
pub fn snapshot_from_docs(raid: &Document, roster: &Document) -> Result<BattleSnapshot, String> {
    let rv = RaidView::new(raid).map_err(|e| format!("raid view: {e:?}"))?;
    let ro = RosterView::new(roster).map_err(|e| format!("roster view: {e:?}"))?;
    Ok(BattleSnapshot::new(&rv, Some(&ro)).with_builds(raid.build(), roster.build()))
}

/// The actor after the stored turn (module docs). `Err` when the order
/// cannot be resolved (missing values, unknown units).
pub fn next_actor(snap: &BattleSnapshot) -> Result<NextActor, String> {
    let order = snap.initiative_by_value();
    if order.is_empty() {
        return Err("empty initiative list".into());
    }
    if order.iter().any(|s| s.value.is_none()) {
        return Err("initiative value unreadable".into());
    }
    let turn = snap.current_turn.ok_or("currentturn unreadable")?;
    let before = snap.before_turn_save.ok_or("before_turn_save unreadable")?;
    if turn < 0 {
        return Err(format!("negative currentturn {turn}"));
    }
    let next = if before { turn } else { turn + 1 } as usize;
    let Some(slot) = order.get(next) else {
        return Ok(NextActor::RoundEnd);
    };
    match slot.unit {
        UnitKey::Hero(guid) => {
            let party_index = snap
                .heroes
                .iter()
                .position(|h| h.guid == guid)
                .ok_or_else(|| format!("hero guid {guid} not in party"))?;
            Ok(NextActor::Hero { party_index, guid })
        }
        UnitKey::Enemy(guid) => Ok(NextActor::Monster { guid }),
    }
}

/// A simulator state built from a snapshot, at the acting hero's decision.
#[derive(Debug, Clone)]
pub struct LiveState {
    pub state: BattleState,
    /// Save facts deliberately not copied into the state (shown as a note).
    pub omitted: Vec<&'static str>,
    /// Simulator fidelity notes from compiling the fight (non-strict).
    pub unsupported: Vec<String>,
    pub approximated: Vec<String>,
    /// Inventory entries excluded from the action space, one line each (full
    /// detail for the log; the HUD only gets the labels in `omitted`).
    pub omitted_items: Vec<String>,
    /// What the save showed of the heroes' effects when the items were
    /// installed: the legality of a cure, a debuff clear or a buff item
    /// was decided with exactly this (see [`read_hero_effects`]).
    pub item_state: StateKnowledge,
    /// Save entries of the heroes that were not copied into the state, one
    /// line per kind with its count (stat type and library id, never
    /// player text); logged as `omitted_effects`.
    pub effects_not_read: Vec<String>,
}

/// A hero's maximum HP from the class/armour `base`: the max HP
/// multipliers of its quirks and diseases (rule `always`, and rules the
/// save can decide: `no_trinkets`), of its affliction or virtue (trait
/// library), of the save's own `max_hp` buffs (see
/// [`dd_save::views::SnapshotHero::effective_max_hp`]) and of its equipped
/// trinkets. A trinket the data does not resolve (unknown id, class
/// restriction, unmodelled buff) adds nothing and is reported in
/// `LiveState::omitted`.
pub fn effective_max_hp(c: &Content, h: &dd_save::views::SnapshotHero, base: f32) -> i16 {
    let quirks = h.quirks.iter().map(String::as_str);
    let facts = HeroRuleFacts {
        has_trinkets: !h.trinkets.is_empty(),
    };
    let (ruled, _) = c.quirks_ruled_max_hp(quirks.clone(), facts);
    let traits: f32 = hero_traits(c, h).map(|t| t.max_hp).sum();
    let trinkets = hero_trinkets(c, h).max_hp;
    let mult = c.quirks_max_hp_multiplier(quirks) + ruled + traits + trinkets;
    h.effective_max_hp(base, mult).min(f32::from(i16::MAX)) as i16
}

/// What the hero's equipped trinkets do (unknown ids and class
/// restrictions are in `unresolved`).
fn hero_trinkets(c: &Content, h: &dd_save::views::SnapshotHero) -> dd_sim::content::TrinketEffects {
    c.trinket_effects(
        h.class_id.as_deref().unwrap_or(""),
        h.trinkets.iter().map(String::as_str),
    )
}

/// The hero's affliction and virtue as compiled traits (unknown ids are
/// skipped; see `LiveState::omitted`).
fn hero_traits<'c>(
    c: &'c Content,
    h: &dd_save::views::SnapshotHero,
) -> impl Iterator<Item = &'c TraitDef> + use<'c> {
    let ids: Vec<String> = h
        .affliction
        .iter()
        .chain(h.virtue.iter())
        .cloned()
        .collect();
    ids.into_iter().filter_map(move |id| c.traits.get(&id))
}

/// A monster's max HP from its data value and the campaign mode's
/// modifier (`None`: unknown mode, data value kept). Rounded to the
/// nearest whole HP [unverified].
pub fn enemy_max_hp(base: i16, mode_modifier: Option<f32>) -> i16 {
    let m = mode_modifier.unwrap_or(0.0);
    let v = (f32::from(base) * (1.0 + m)).round();
    if v.is_finite() {
        v.clamp(1.0, f32::from(i16::MAX)) as i16
    } else {
        base
    }
}

/// Hit points from the save are floats; the simulator uses integers. A
/// fractional value is rounded up (a unit at 2.4 HP survives 2 damage).
fn hp_i16(hp: f32) -> i16 {
    hp.max(0.0).ceil().min(f32::from(i16::MAX)) as i16
}

fn is_corpse_class(id: &str) -> bool {
    id.starts_with("corpse")
}

/// The party inventory read for combat items.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InventoryRead {
    /// Stacks that could be combat items.
    pub entries: Vec<dd_sim::items::InventoryEntry>,
    /// Stacks that could not be read (no id, no or negative amount, slot
    /// out of range), described for the log. They are never dropped
    /// silently (rule 3).
    pub unreadable: Vec<String>,
}

/// The party inventory stacks that could be combat items: everything but
/// gold, heirlooms, trinkets and provisions (food; none of them is an item
/// to use in combat). `None` when the save has no inventory block: the
/// inventory is unreadable, which is not the same as empty. An unreadable
/// stack is listed in [`InventoryRead::unreadable`].
pub fn inventory_entries(snap: &BattleSnapshot) -> Option<InventoryRead> {
    let stacks = snap.inventory.as_ref()?;
    let mut read = InventoryRead::default();
    for i in stacks {
        if matches!(
            i.kind.as_deref(),
            Some("gold" | "heirloom" | "trinket" | "provision")
        ) {
            continue;
        }
        let slot = u32::try_from(i.slot).ok();
        let id = i.id.clone().filter(|id| !id.is_empty());
        let count = i.amount.and_then(|a| u32::try_from(a).ok());
        match (slot, id, count) {
            (Some(slot), Some(id), Some(count)) => {
                read.entries
                    .push(dd_sim::items::InventoryEntry { slot, id, count });
            }
            (slot, id, count) => {
                let why = if id.is_none() {
                    "no item id"
                } else if count.is_none() {
                    "amount missing or negative"
                } else if slot.is_none() {
                    "slot key out of range"
                } else {
                    "unreadable"
                };
                read.unreadable
                    .push(format!("inventory stack (key {}): {why}, excluded", i.slot));
            }
        }
    }
    Some(read)
}

/// Stats a hero's buff entry in the save can show with a settled stat type
/// (`2` add, `3` multiply, `11` resistance; see
/// `dd_save::views::SnapshotBuff::library_stat_type`): the stats an item's
/// library buff can be checked against. Max HP is applied through the max
/// HP path, the stats with unsettled numbers (stress received, heal
/// received, crit received, virtue chance) are not here, and neither are the
/// resistances whose sub-type text no fixture shows (`debuff`, `move`,
/// `death_blow`, `disease`; only `stun`, `bleed`, `poison` are seen): they
/// can still enter the state by library name but never count as known.
const SAVE_OBSERVABLE_STATS: [StatKind; 10] = [
    StatKind::Acc,
    StatKind::Dodge,
    StatKind::Prot,
    StatKind::Spd,
    StatKind::Crit,
    StatKind::DmgLow,
    StatKind::DmgHigh,
    StatKind::ResStun,
    StatKind::ResBlight,
    StatKind::ResBleed,
];

/// What the save shows of the party's own effects (bleed/blight and buffs),
/// per hero in `party.heroes` order, and what of it may be called known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeroEffects {
    /// Bleed stacks per hero (at most [`MAX_DOTS`]).
    pub bleed: Vec<Vec<Dot>>,
    /// Blight stacks per hero.
    pub blight: Vec<Vec<Dot>>,
    /// Buffs per hero that map to a modelled stat with a readable
    /// duration.
    pub buffs: Vec<Vec<BuffInst>>,
    /// Every hero's bleed and blight are read: all buff groups present, the
    /// entry numbers confirmed, no entry of the damage-over-time numbers
    /// left unread, no more stacks than the state holds.
    pub dots_known: bool,
    /// Bit set ([`StatKind::bit`]) of the stats whose buffs are known on
    /// every hero: all buff groups present and every entry of that stat
    /// readable. Empty when any group is missing or an entry is unreadable
    /// beyond one stat.
    pub library_stats: u32,
    /// Entries not copied into the state, one short line each (stat type
    /// and id, never player text) for the advice log.
    pub not_read: Vec<String>,
    /// How many entries were copied (buffs and damage-over-time stacks).
    pub read: usize,
}

/// Reads the heroes' bleed/blight and buffs from the snapshot (roster
/// actors' `buff_group`). Only mappings settled by the repo's fixtures are
/// used: numeric stat types 2, 3 and 11 become the library's names and then
/// the simulator's stats, a duration is read by
/// `dd_save::views::SnapshotBuff::span`, a conditional entry is not
/// evaluated. Damage-over-time entries (numbers 4 and 5) are read only when
/// `dot_mapping_confirmed` (`dd_save::views::DOT_STAT_TYPES_CONFIRMED`).
/// Nothing unreadable is defaulted: it is listed in
/// [`HeroEffects::not_read`] and withdraws the knowledge it would have
/// given.
pub fn read_hero_effects(snap: &BattleSnapshot, dot_mapping_confirmed: bool) -> HeroEffects {
    let n = snap.heroes.len();
    let mut out = HeroEffects {
        bleed: vec![Vec::new(); n],
        blight: vec![Vec::new(); n],
        buffs: vec![Vec::new(); n],
        ..HeroEffects::default()
    };
    let mut skipped: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let all_groups = snap.heroes.iter().all(|h| h.buffs_read);
    let mut dots_ok = all_groups && dot_mapping_confirmed;
    let mut stats_known: u32 = if all_groups {
        SAVE_OBSERVABLE_STATS.iter().fold(0, |m, k| m | k.bit())
    } else {
        0
    };
    for (i, h) in snap.heroes.iter().enumerate() {
        if !h.buffs_read {
            *skipped
                .entry("buff group missing from the save".to_owned())
                .or_default() += 1;
        }
        for b in &h.buffs {
            let label = format!(
                "buff type {} id {}",
                b.stat_type
                    .map_or_else(|| "?".to_owned(), |t| t.to_string()),
                b.id.as_deref().filter(|x| !x.is_empty()).unwrap_or("-")
            );
            // Damage over time.
            if let Some(kind) = b.dot_kind() {
                if !dot_mapping_confirmed {
                    *skipped
                        .entry(format!("{label}: damage over time, kind not confirmed"))
                        .or_default() += 1;
                    continue;
                }
                let stacks = match kind {
                    dd_save::views::DotKind::Bleed => &mut out.bleed[i],
                    dd_save::views::DotKind::Blight => &mut out.blight[i],
                };
                let amount = b
                    .amount
                    .filter(|a| a.is_finite() && *a >= 1.0 && *a <= f32::from(i16::MAX))
                    .map(|a| a.round() as i16);
                let rounds = match b.span() {
                    Some(dd_save::views::BuffSpan::Rounds(r)) => Some(r),
                    _ => None,
                };
                match (amount, rounds) {
                    (Some(amount), Some(rounds)) if stacks.len() < MAX_DOTS => {
                        stacks.push(Dot { amount, rounds });
                        out.read += 1;
                    }
                    _ => {
                        dots_ok = false;
                        *skipped
                            .entry(format!("{label}: damage over time unreadable or too many"))
                            .or_default() += 1;
                    }
                }
                continue;
            }
            // Entries with a damage-over-time number that are not in the
            // confirmed shape (a mod's buff, a library id) cannot be
            // classified: the heroes' dots are then unknown.
            if matches!(
                b.stat_type,
                Some(dd_save::views::STAT_TYPE_DOT_BLEED | dd_save::views::STAT_TYPE_DOT_BLIGHT)
            ) {
                dots_ok = false;
                *skipped
                    .entry(format!(
                        "{label}: damage-over-time number outside the known shape"
                    ))
                    .or_default() += 1;
                continue;
            }
            // Stat changes.
            let Some(lib_type) = b.library_stat_type() else {
                if b.stat_type.is_none() {
                    // An entry that cannot even be classified: no buff
                    // knowledge at all.
                    stats_known = 0;
                }
                *skipped
                    .entry(format!("{label}: stat type not settled"))
                    .or_default() += 1;
                continue;
            };
            let Some(sub) = b.stat_sub_type.as_deref() else {
                stats_known = 0;
                *skipped
                    .entry(format!("{label}: sub-type unreadable"))
                    .or_default() += 1;
                continue;
            };
            let Some(stat) = stat_kind_of(lib_type, sub) else {
                *skipped
                    .entry(format!("{label}: stat {sub} not modelled"))
                    .or_default() += 1;
                continue;
            };
            if stat == StatKind::MaxHp {
                // Applied through the max HP path.
                continue;
            }
            if !b.is_unconditional() {
                // A conditional entry (or one whose rule is unreadable) is
                // not evaluated, so whether this stat's buff is active now
                // cannot be told: the stat is no longer known (rule 3).
                stats_known &= !stat.bit();
                let why = if b.rule.is_none() {
                    "rule unreadable"
                } else {
                    "conditional (rule not evaluated)"
                };
                *skipped
                    .entry(format!("{label}: {why}, stat {sub} unknown"))
                    .or_default() += 1;
                continue;
            }
            let amount = b.amount.filter(|a| a.is_finite());
            let rounds = match b.span() {
                Some(dd_save::views::BuffSpan::Rounds(r)) => Some(r),
                Some(dd_save::views::BuffSpan::WholeBattle) => Some(PERMANENT),
                None => None,
            };
            match (amount, rounds) {
                (Some(amount), Some(rounds)) => {
                    out.buffs[i].push(BuffInst {
                        stat,
                        amount,
                        rounds,
                        stress_above: i16::MIN,
                    });
                    out.read += 1;
                }
                _ => {
                    stats_known &= !stat.bit();
                    *skipped
                        .entry(format!("{label}: amount or duration unreadable"))
                        .or_default() += 1;
                }
            }
        }
    }
    out.dots_known = dots_ok;
    out.library_stats = stats_known;
    out.not_read = skipped
        .into_iter()
        .map(|(line, n)| if n > 1 { format!("{line} x{n}") } else { line })
        .collect();
    out
}

/// Builds the decision state for the hero at `party_index` (who must be the
/// next actor). Every required value must be readable; nothing is defaulted.
pub fn battle_state(
    c: &Content,
    snap: &BattleSnapshot,
    party_index: usize,
) -> Result<LiveState, String> {
    battle_state_with(c, snap, party_index, false)
}

/// [`battle_state`]; with `allow_screen_actor` the acting hero may differ
/// from the save's next actor (it was read from the screen, and the save
/// has not caught up yet).
pub fn battle_state_with(
    c: &Content,
    snap: &BattleSnapshot,
    party_index: usize,
    allow_screen_actor: bool,
) -> Result<LiveState, String> {
    battle_state_with_dot_mapping(
        c,
        snap,
        party_index,
        allow_screen_actor,
        dd_save::views::DOT_STAT_TYPES_CONFIRMED,
    )
}

/// [`battle_state_with`] with the switch for the damage-over-time entry
/// numbers spelled out: only when `dot_mapping_confirmed` is true are the
/// heroes' bleed and blight read from the save (and cures made legal by
/// them). The live paths always pass
/// `dd_save::views::DOT_STAT_TYPES_CONFIRMED`; this exists so the confirmed
/// path is tested and the one-line flip (after the measurement E-DOT in
/// `docs/phase0-recon.md`) changes nothing else.
#[doc(hidden)]
pub fn battle_state_with_dot_mapping(
    c: &Content,
    snap: &BattleSnapshot,
    party_index: usize,
    allow_screen_actor: bool,
    dot_mapping_confirmed: bool,
) -> Result<LiveState, String> {
    if snap.heroes.is_empty() || snap.heroes.len() > SIDE {
        return Err(format!("{} heroes in the party", snap.heroes.len()));
    }
    let mut heroes = Vec::new();
    let mut heroes_have_level = false;
    for h in &snap.heroes {
        let class = h
            .class_id
            .clone()
            .ok_or_else(|| format!("hero {} class unreadable", h.index))?;
        let hp =
            h.hp.ok_or_else(|| format!("hero {} hp unreadable", h.index))?;
        let stress = h
            .stress
            .ok_or_else(|| format!("hero {} stress unreadable", h.index))?;
        let rank = |v: Option<i32>, what: &str| -> Result<u8, String> {
            let v = v.ok_or_else(|| format!("hero {} {what} unreadable", h.index))?;
            u8::try_from(v).map_err(|_| format!("hero {} {what} {v} out of range", h.index))
        };
        let weapon_level = rank(h.weapon_rank, "weapon_rank")?;
        let armour_level = rank(h.armour_rank, "armour_rank")?;
        if h.combat_skills.is_empty() {
            return Err(format!("hero {} has no readable combat skills", h.index));
        }
        if h.combat_skills.len() > 4 {
            // The abomination stores its beast-form skills in the same list;
            // forms are not modelled, so no advice rather than a guess.
            return Err(format!(
                "hero {} has {} selected skills (forms not modelled)",
                h.index,
                h.combat_skills.len()
            ));
        }
        let mut skills = Vec::new();
        for (id, lvl) in &h.combat_skills {
            let lvl = lvl.ok_or_else(|| format!("hero {} skill {id} level unreadable", h.index))?;
            let lvl = u8::try_from(lvl).map_err(|_| format!("skill {id} level {lvl}"))?;
            skills.push((id.clone(), lvl));
        }
        let level = dd_sim::rules::resolve_level_from_xp(h.resolve_xp, snap.game_mode.as_deref());
        heroes_have_level |= level.is_some();
        heroes.push(HeroSpec {
            class,
            weapon_level,
            armour_level,
            skills,
            hp: Some(hp_i16(hp)),
            stress: stress.round().clamp(0.0, f32::from(i16::MAX)) as i16,
            trinkets: h.trinkets.clone(),
            level,
        });
    }
    // Enemies still in the fight (positive hp), list order = rank order.
    let mut enemies = Vec::new();
    for e in &snap.enemies {
        let hp =
            e.hp.ok_or_else(|| format!("enemy {} hp unreadable", e.index))?;
        if hp <= 0.0 {
            continue;
        }
        let class = e
            .monster_class
            .clone()
            .ok_or_else(|| format!("enemy {} class unreadable", e.index))?;
        enemies.push((e, class, hp));
    }
    if enemies.is_empty() {
        return Err("no enemy with positive hp".into());
    }
    if enemies.len() > SIDE {
        return Err(format!("{} enemies", enemies.len()));
    }
    let torch = snap
        .torchlight
        .filter(|t| t.is_finite())
        .map(|t| t.round().clamp(0.0, f32::from(TORCH_MAX)) as u8);
    let sc = Scenario {
        heroes,
        monsters: enemies.iter().map(|(_, id, _)| id.clone()).collect(),
        max_rounds: None,
        allow_retreat: false,
        torch,
    };
    let compiled = compile(c, &sc, false).map_err(|e| format!("simulator: {e}"))?;
    let mut s = compiled.template;
    for (h, spec_slot) in snap.heroes.iter().zip(0usize..) {
        if h.stunned.is_some_and(|v| v > 0) {
            s.flags[spec_slot] |= flag::STUNNED;
        }
        // Maximum HP: the class/armour base with the max HP multipliers of
        // the hero's quirks and diseases (game data) and of the save's own
        // max_hp buffs (district buffs). The armour value alone was wrong
        // for modified heroes (live run 2026-12-13: crusader 33 instead of
        // the game's 40). The save's current HP is then applied against
        // the real maximum. The diseases the hero already has are marked
        // as present only, so the simulator does not catch and apply them a
        // second time; their non-HP effects (damage, resistances, ...) are
        // not applied in the simulation.
        // The compiled maximum already includes the trinkets' share, so the
        // base is the armour value (`effective_max_hp` adds it again).
        let base = h
            .class_id
            .as_deref()
            .zip(h.armour_rank)
            .and_then(|(cl, a)| c.hero_armour_hp(cl, u8::try_from(a).ok()?))
            .map(f32::from)
            .ok_or_else(|| format!("hero {} armour hit points unreadable", h.index))?;
        let max = effective_max_hp(c, h, base);
        s.max_hp[spec_slot] = max;
        if let Some(hp) = h.hp {
            s.hp[spec_slot] = hp_i16(hp).clamp(0, max);
        }
        for q in &h.quirks {
            if let Some(i) = c.diseases.iter().position(|d| d.id == *q)
                && i < 64
            {
                s.diseases[spec_slot] |= 1u64 << i;
            }
        }
        // An affliction or virtue the hero already has: its flag (no new
        // resolve check; a virtue breaks instead of a heart attack) and its
        // modelled buffs for the whole battle (max HP above). Act-outs and
        // unmodelled buffs are reported in `omitted`.
        if h.affliction.is_some() {
            s.flags[spec_slot] |= flag::AFFLICTED;
        }
        if h.virtue.is_some() {
            s.flags[spec_slot] |= flag::VIRTUOUS;
        }
        for t in hero_traits(c, h) {
            for d in &t.deltas {
                push_buff(
                    &mut s,
                    spec_slot,
                    BuffInst {
                        stat: d.stat,
                        amount: d.amount,
                        rounds: PERMANENT,
                        stress_above: d.stress_above.unwrap_or(i16::MIN),
                    },
                );
            }
        }
    }
    // The heroes' own bleed/blight and buffs from the save (roster actors):
    // what maps to a modelled stat with a readable duration enters the
    // state; what could not be mapped stays out and limits what the item
    // legality may assume known.
    let effects = read_hero_effects(snap, dot_mapping_confirmed);
    let mut buffs_overflow = false;
    for spec_slot in 0..snap.heroes.len() {
        let i = spec_slot;
        for (n, d) in effects.bleed[i].iter().enumerate() {
            s.bleed[spec_slot][n] = *d;
        }
        for (n, d) in effects.blight[i].iter().enumerate() {
            s.blight[spec_slot][n] = *d;
        }
        let free = s.buffs[spec_slot].iter().filter(|b| b.is_none()).count();
        if effects.buffs[i].len() > free {
            // The state's buff list is full (the hero's traits take slots):
            // an entry replaces another or is dropped.
            buffs_overflow = true;
        }
        for b in &effects.buffs[i] {
            push_buff(&mut s, spec_slot, *b);
        }
    }
    // A hero whose buff list overflowed lost entries: nothing about buffs
    // may then be called known.
    let item_state = StateKnowledge {
        dots: effects.dots_known,
        buffs: false,
        library_buff_stats: if buffs_overflow || s.buffs_dropped > 0 {
            0
        } else {
            effects.library_stats
        },
    };
    // Combat items (D-071): the party inventory from the save; only items
    // whose effect is verified enter the action space, the rest is
    // excluded and reported in `omitted` (never approximated). A missing
    // inventory block is "unreadable", not "empty".
    let inventory = inventory_entries(snap);
    let item_report = match &inventory {
        Some(r) => dd_sim::items::install_with(
            c, &mut s, &r.entries,
            // Only what the save showed: a supply that is legal only given
            // state that stayed unknown is excluded with a reason.
            item_state,
        ),
        None => dd_sim::items::ItemReport::default(),
    };
    let mode_hp = c.monster_max_hp_modifier(snap.game_mode.as_deref());
    for (i, (e, class, hp)) in enemies.iter().enumerate() {
        let slot = SIDE + i;
        // Campaign mode (bloodmoon / new_game_plus): data max HP x (1 +
        // modifier) (live run 2026-12-13, bloodmoon: 15 in the data, 18 in
        // the game).
        let max = enemy_max_hp(s.max_hp[slot], mode_hp);
        s.max_hp[slot] = max;
        s.hp[slot] = hp_i16(*hp).min(max.max(1)).max(1);
        if is_corpse_class(class) {
            s.flags[slot] |= flag::CORPSE;
        }
        if e.stunned.is_some_and(|v| v > 0) {
            s.flags[slot] |= flag::STUNNED;
        }
    }
    // Round and the rest of this round's queue after the acting hero.
    let round = snap.round.ok_or("round unreadable")?;
    s.round = u16::try_from(round.max(1)).map_err(|_| format!("round {round}"))?;
    let order = snap.initiative_by_value();
    let turn = snap.current_turn.ok_or("currentturn unreadable")?;
    let before = snap.before_turn_save.ok_or("before_turn_save unreadable")?;
    let next = if before { turn } else { turn + 1 } as usize;
    let actor_guid = snap.heroes[party_index].guid;
    let actor_key = UnitKey::Hero(actor_guid);
    // Where the rest of the round starts: after the actor. With the actor
    // from the save that is `next`; with an actor from the screen (the save
    // lags by one action) it is the actor's place in the sorted order, or
    // the save's `next` when the actor is not found there.
    let after = if order.get(next).map(|o| o.unit) == Some(actor_key) {
        next + 1
    } else if !allow_screen_actor {
        return Err("the given hero is not the next actor".into());
    } else {
        order
            .iter()
            .position(|o| o.unit == actor_key)
            .map_or(next, |j| j + 1)
    };
    let mut queue = Vec::new();
    for o in order.iter().skip(after).filter(|o| o.unit != actor_key) {
        let slot = match o.unit {
            UnitKey::Hero(g) => snap.heroes.iter().position(|h| h.guid == g),
            UnitKey::Enemy(g) => enemies
                .iter()
                .position(|(e, _, _)| e.battle_guid == Some(g))
                .map(|i| SIDE + i),
        };
        // Units no longer in the fight (dead enemies) simply drop out.
        if let Some(slot) = slot {
            queue.push(slot as u8);
        }
    }
    if queue.len() > MAX_QUEUE {
        return Err("initiative queue too long".into());
    }
    s.queue = [NO_SLOT; MAX_QUEUE];
    s.queue[..queue.len()].copy_from_slice(&queue);
    s.queue_len = queue.len() as u8;
    s.queue_pos = 0;
    s.actor = party_index as u8;
    s.outcome = Outcome::Ongoing;
    // Monsters' buffs and damage over time are never read; the heroes'
    // damage over time only when their entry numbers are confirmed (hero
    // entries not copied are "hero effects (some not read)").
    let mut omitted = vec![
        "monster buffs",
        "monster cooldowns",
        if effects.dots_known {
            "monster bleed/blight"
        } else {
            "bleed/blight"
        },
        "marks/guards",
    ];
    if !effects.not_read.is_empty() {
        omitted.push("hero effects (some not read)");
    }
    if snap.heroes.iter().any(|h| !h.buffs.is_empty())
        || snap.enemies.iter().any(|e| !e.buffs.is_empty())
    {
        omitted.insert(0, "active buffs present");
    }
    if snap
        .heroes
        .iter()
        .any(|h| !hero_trinkets(c, h).unresolved.is_empty())
    {
        // A trinket the data does not resolve (not loaded, unknown id,
        // class restriction, buff the simulator cannot model).
        omitted.push("trinkets");
    }
    let facts = |h: &dd_save::views::SnapshotHero| HeroRuleFacts {
        has_trinkets: !h.trinkets.is_empty(),
    };
    if snap.heroes.iter().any(|h| {
        c.quirks_ruled_max_hp(h.quirks.iter().map(String::as_str), facts(h))
            .1
    }) {
        // A max HP buff of a quirk under a rule the save cannot decide
        // (light, stress, ...) is not counted.
        omitted.push("quirk max HP conditions");
    }
    let unknown_trait = snap.heroes.iter().any(|h| {
        h.affliction
            .iter()
            .chain(h.virtue.iter())
            .any(|id| !c.traits.contains_key(id))
    });
    if unknown_trait
        || snap
            .heroes
            .iter()
            .any(|h| hero_traits(c, h).any(|t| !t.unmodelled.is_empty()))
    {
        // Affliction/virtue stats the simulator does not model.
        omitted.push("affliction/virtue effects (partial)");
    }
    match mode_hp {
        None => {
            // Unknown or unread campaign mode: monster max HP from the data
            // alone.
            omitted.push("monster HP mode scaling");
        }
        Some(m) if m != 0.0 => {
            // Monsters summoned during the simulated fight keep the data
            // max HP.
            omitted.push("summoned monster HP mode scaling");
        }
        Some(_) => {}
    }
    if snap.heroes.iter().any(|h| h.affliction.is_some()) {
        // Affliction act-outs (refusing orders, stress to others, ...).
        omitted.push("affliction act-outs");
    }
    if s.buffs_dropped > 0 || buffs_overflow {
        // A full buff list dropped or replaced some buffs.
        omitted.push("buffs dropped (full buff slots)");
    }
    let mut approximated = compiled.report.approximated;
    if effects.read > 0 {
        approximated.push(format!(
            "{} hero buff/dot entries read from the save: a saved duration counts owner turns left, tick timing and the acting hero's pending tick are [unverified]",
            effects.read
        ));
    }
    approximated.extend(item_report.approximated);
    let mut omitted_items = item_report.omitted;
    match &inventory {
        None => {
            omitted.push("inventory unreadable");
            omitted_items.push("inventory block missing from the save: no item advice".into());
        }
        Some(r) => {
            if !r.unreadable.is_empty() {
                omitted.push("combat items (inventory stack unreadable)");
                omitted_items.extend(r.unreadable.iter().cloned());
            }
        }
    }
    // The HUD label only when an excluded entry could have been a combat
    // item; the shovel, key and firewood are not worth a note (they stay
    // in `omitted_items` for the log).
    if item_report.combat_item_excluded {
        omitted.push("combat items (rules not verified)");
    }
    if item_report.state_unread_excluded {
        omitted.push("combat items (hero effects unread)");
    }
    if heroes_have_level {
        approximated.push(
            "hero level from the wiki XP table (Bloodmoon read as Stygian) [unverified]".into(),
        );
    }
    Ok(LiveState {
        state: s,
        omitted,
        unsupported: compiled.report.unsupported,
        approximated,
        omitted_items,
        item_state,
        effects_not_read: effects.not_read,
    })
}

/// Overwrites hit points with the screen's HP bar fills (ratio x maximum
/// hp from the data). Returns notes on units the screen and the state do
/// not agree on (a bar missing where the save has a unit, or the reverse);
/// those units keep the save's value.
pub fn apply_screen_hp(s: &mut BattleState, screen: &ScreenRead) -> Vec<String> {
    let mut notes = Vec::new();
    for side in 0..2 {
        // A side whose bar count differs from the state is not copied (a
        // missed or extra bar would shift every rank after it).
        let bars_seen = if side == 0 {
            &screen.hero_hp
        } else {
            &screen.enemy_hp
        }
        .iter()
        .filter(|v| v.is_some())
        .count();
        let units = s.line[side][..s.line_len[side] as usize]
            .iter()
            .filter(|&&x| s.occupied(x as usize))
            .count()
            .min(4);
        if bars_seen != units {
            notes.push(format!(
                "{}: {bars_seen} bars on screen, {units} units in the save; save hp kept",
                if side == 0 { "heroes" } else { "enemies" }
            ));
            continue;
        }
        let bars = if side == 0 {
            &screen.hero_hp
        } else {
            &screen.enemy_hp
        };
        let line: Vec<usize> = s.line[side][..s.line_len[side] as usize]
            .iter()
            .map(|&x| x as usize)
            .collect();
        for (r, bar) in bars.iter().enumerate() {
            // Rank r+1 is the unit at list position r (size-1 units).
            let slot = line.get(r).copied().filter(|&sl| s.occupied(sl));
            match (slot, bar) {
                (Some(sl), Some(ratio)) => {
                    let max = f32::from(s.max_hp[sl]);
                    let hp = (ratio * max).round().clamp(0.0, max) as i16;
                    if side == 0 {
                        s.hp[sl] = hp;
                        if hp == 0 {
                            s.flags[sl] |= flag::DEATHS_DOOR;
                        }
                    } else {
                        // A visible bar is a living unit: at least 1 hp.
                        s.hp[sl] = hp.max(1);
                    }
                }
                (Some(_), None) => notes.push(format!(
                    "{} rank {}: no bar on screen, save value kept",
                    if side == 0 { "hero" } else { "enemy" },
                    r + 1
                )),
                (None, Some(_)) => notes.push(format!(
                    "{} rank {}: bar on screen, no unit in the save",
                    if side == 0 { "hero" } else { "enemy" },
                    r + 1
                )),
                (None, None) => {}
            }
        }
    }
    notes
}

/// The `dd-core` observation of a decision state (unit ids are internal
/// class ids; maximum hp comes from the game data through the simulator).
pub fn observation(c: &Content, s: &BattleState) -> Observation {
    let mut obs = Observation::empty(Phase::Combat);
    for side in 0..2 {
        for &slot in &s.line[side][..s.line_len[side] as usize] {
            let slot = slot as usize;
            if !s.occupied(slot) {
                continue;
            }
            let hero = side == 0;
            let id = if hero {
                c.heroes[s.class[slot] as usize].id.clone()
            } else {
                c.monsters[s.class[slot] as usize].id.clone()
            };
            let u = Unit {
                id,
                rank: s.rank_of(slot),
                hp: i32::from(s.hp[slot]),
                max_hp: i32::from(s.max_hp[slot]),
                stress: i32::from(s.stress[slot]),
                is_hero: hero,
            };
            if hero {
                obs.heroes.push(u);
            } else {
                obs.enemies.push(u);
            }
        }
    }
    obs.torch = (s.torch <= TORCH_MAX).then_some(i32::from(s.torch));
    obs
}

/// FNV-1a 64 over the decision-relevant facts of a snapshot (round, turn,
/// units with hp/stress/stun, initiative). Same state -> same hash, so a
/// rewrite that changed nothing is not a new decision.
pub fn state_hash(snap: &BattleSnapshot) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let opt_i = |v: Option<i32>| v.unwrap_or(i32::MIN).to_le_bytes();
    let opt_f = |v: Option<f32>| v.map_or(u32::MAX, f32::to_bits).to_le_bytes();
    eat(&opt_i(snap.round));
    eat(&opt_i(snap.current_turn));
    eat(&[snap.before_turn_save.map_or(2, u8::from)]);
    for hero in &snap.heroes {
        eat(&hero.guid.to_le_bytes());
        eat(&opt_f(hero.hp));
        eat(&opt_f(hero.stress));
        eat(&opt_i(hero.stunned));
        eat(&opt_i(hero.performing_turn));
        // Bleed, blight and buffs change which items are legal (a cure
        // appears with the bleed that is not in hp yet).
        eat(&[u8::from(hero.buffs_read)]);
        for b in &hero.buffs {
            eat(&opt_i(b.stat_type));
            eat(b.stat_sub_type.as_deref().unwrap_or("").as_bytes());
            eat(&opt_f(b.amount));
            eat(&opt_i(b.duration));
            eat(&opt_i(b.rule));
            eat(b.duration_type.as_deref().unwrap_or("").as_bytes());
            eat(b.id.as_deref().unwrap_or("").as_bytes());
        }
    }
    for e in &snap.enemies {
        eat(&opt_i(e.battle_guid));
        eat(e.monster_class.as_deref().unwrap_or("").as_bytes());
        eat(&opt_f(e.hp));
        eat(&opt_i(e.stunned));
        eat(&opt_i(e.performing_turn));
    }
    for i in &snap.initiative {
        let (side, g) = match i.unit {
            UnitKey::Hero(g) => (0u8, g),
            UnitKey::Enemy(g) => (1u8, g),
        };
        eat(&[side]);
        eat(&g.to_le_bytes());
        eat(&opt_f(i.value));
    }
    // Items change the legal actions (D-071). The hash of a real save
    // changes with this build (the inventory is always part of it now); an
    // empty or missing inventory adds nothing. Hashes are only compared
    // within one run (change detection, log correlation), never across
    // builds.
    for it in snap.inventory.iter().flatten() {
        eat(&it.slot.to_le_bytes());
        eat(it.id.as_deref().unwrap_or("").as_bytes());
        eat(&opt_i(it.amount));
    }
    h
}

/// One ranked action as logged.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedAction {
    pub rank: usize,
    /// `skill`, `move`, `pass`, `retreat`.
    pub kind: String,
    /// Skill id for skills.
    pub skill: Option<String>,
    /// Target rank (1-4) or move rank, when the action has one (the HUD
    /// inventory slot of an item use).
    pub target: Option<i64>,
    /// Item uses only: the hero rank (1-4) the item is used on, when it
    /// needs a target step.
    pub item_target: Option<i64>,
    /// `enemy` / `ally` for targeted skills.
    pub side: Option<String>,
    /// The `dd_core` action this row stands for (the Brain's own output,
    /// already through `enforce_legal`): what an actuator would carry out.
    pub action: dd_core::Action,
    /// Skill-bar slot 1-4 of a skill row (the first click of the row), from
    /// the same table that places the badge; `None` for other rows.
    pub slot: Option<u8>,
    /// The Brain's score (rule score for the rule Brain).
    pub score: f32,
    /// P(win | this action now) from rollouts, when computed (diagnostic
    /// only: the HUD no longer shows it).
    pub win_p: Option<f32>,
    /// Probability that this is the best press now (D-068), 0..=1.
    pub best_p: Option<f32>,
    /// The whole percent shown for it (all legal actions sum to 100 with
    /// `other_pct`).
    pub pct: Option<u8>,
    /// Mean combat-level utility of this action's rollouts.
    pub utility: Option<f32>,
    /// Some rollout of this action stalled or failed: it is excluded from
    /// the percents (`estimate_invalid` for this action).
    pub estimate_invalid: bool,
    /// Mean share of party max hp lost / hero deaths per fight in those
    /// rollouts (the secondary signal when win rates saturate).
    pub hp_lost: Option<f32>,
    pub deaths: Option<f32>,
    /// Per hero (roster guid): mean hp lost per fight and death rate in
    /// this row's rollouts (the simulator slot is the hero's identity; slot
    /// `i` is the `i`-th hero of the save's party).
    pub by_hero: Vec<(i32, f32, f32)>,
}

impl LoggedAction {
    /// Compact text form, e.g. `skill:smite@enemy1`, `move:2`, `pass`.
    pub fn short(&self) -> String {
        match (self.kind.as_str(), &self.skill, self.target) {
            ("skill", Some(id), Some(t)) if t > 0 => {
                format!("skill:{id}@{}{t}", self.side.as_deref().unwrap_or(""))
            }
            ("skill", Some(id), _) => format!("skill:{id}"),
            // `target` is the HUD inventory slot (1-based) of an item use.
            ("use_item", Some(id), Some(t)) => match self.item_target {
                Some(h) => format!("item:{id}@slot{t}>hero{h}"),
                None => format!("item:{id}@slot{t}"),
            },
            (k, _, Some(t)) => format!("{k}:{t}"),
            (k, _, None) => k.to_owned(),
        }
    }
}

/// One line of the advice log.
#[derive(Debug, Clone, PartialEq)]
pub struct AdviceRecord {
    /// Running number within one run of the advisor (starts at 1).
    pub decision_id: u64,
    /// Wall clock, ms since the Unix epoch.
    pub unix_ms: u128,
    /// Modification time of `persist.raid.json`, ms since the epoch.
    pub raid_mtime_ms: Option<u128>,
    pub state_hash: u64,
    pub status: AdviceStatus,
    pub round: Option<i32>,
    pub current_turn: Option<i32>,
    pub before_turn_save: Option<bool>,
    /// Acting hero (party index, class id).
    pub actor: Option<(usize, String)>,
    pub ranked: Vec<LoggedAction>,
    /// Diagnostic fight win probability (of the first row's rollouts) with
    /// its 95 % interval and rollout counts. Not shown on the HUD.
    pub win_p: Option<f32>,
    pub win_ci95: Option<(f32, f32)>,
    pub rollouts: u32,
    pub rollouts_valid: u32,
    /// Brain ranking time.
    pub brain_ms: Option<f32>,
    /// Snapshot -> advice total time.
    pub advise_ms: f32,
    pub omitted: Vec<&'static str>,
    /// Inventory entries excluded from the action space, full detail
    /// (`LiveState::omitted_items`).
    pub omitted_items: Vec<String>,
    /// Hero save entries not copied into the state, one line per kind
    /// (`LiveState::effects_not_read`).
    pub omitted_effects: Vec<String>,
    pub unsupported: usize,
    pub approximated: usize,
    pub observation: Option<Observation>,
    /// Every legal action of that observation (the list `enforce_legal`
    /// filters against); empty when there is no observation.
    pub legal: Vec<dd_core::Action>,
    /// `save` (save files only) or `screen+save` (acting hero and HP bars
    /// from the screen, the rest from the last save).
    pub source: &'static str,
    /// The screen reading used, if any.
    pub screen: Option<ScreenRead>,
    /// Click step of the badges (`choose_command` / `choose_target:N`).
    pub step: String,
    /// Badges shown: (clickable, rank, value, whole percent drawn).
    pub badges: Vec<(String, u8, Option<f32>, Option<u8>)>,
    /// Screen context and its full clickable registry: (name, scored by the
    /// advice, position verified).
    pub context: &'static str,
    pub registry: Vec<(&'static str, bool, bool)>,
    /// Screen notes where the screen and the save state disagree.
    pub screen_notes: Vec<String>,
    /// All legal actions are within the indifference margin of the best.
    pub near_tie: bool,
    /// Whole percent of the legal actions that have no row (the "other"
    /// line).
    pub other_pct: Option<u8>,
    /// Some rollout stalled or failed: no percents were computed.
    pub estimate_invalid: bool,
    /// The advice came from the precomputed cache (computed during the
    /// previous animation).
    pub precomputed: bool,
    /// How the acting hero was decided (`portrait+bracket`, `portrait`,
    /// `bracket`, `unsure_conflict`, `unsure_stale`, `none`, `save`).
    pub actor_source: &'static str,
    /// Portraits learned so far in this run.
    pub portraits_learned: usize,
    /// Named latencies in ms, filled by the caller (capture, read, advise,
    /// present).
    pub latency: Vec<(&'static str, f32)>,
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "null".to_owned(), |x| x.to_string())
}

fn json_f32(v: Option<f32>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.4}"),
        _ => "null".into(),
    }
}

impl AdviceRecord {
    /// The record as one JSON object (no trailing newline). Hand-written so
    /// the app needs no serialization dependency; strings are escaped.
    pub fn to_json(&self) -> String {
        let ranked: Vec<String> = self
            .ranked
            .iter()
            .map(|a| {
                format!(
                    "{{\"rank\":{},\"action\":{},\"kind\":{},\"skill\":{},\"target\":{},\"side\":{},\"score\":{},\"best_p\":{},\"pct\":{},\"utility\":{},\"estimate_invalid\":{},\"win_p\":{},\"hp_lost\":{},\"deaths\":{},\"by_hero\":[{}]}}",
                    a.rank,
                    json_str(&a.short()),
                    json_str(&a.kind),
                    a.skill.as_deref().map_or("null".into(), json_str),
                    json_opt(a.target),
                    a.side.as_deref().map_or("null".into(), json_str),
                    json_f32(Some(a.score)),
                    json_f32(a.best_p),
                    json_opt(a.pct),
                    json_f32(a.utility),
                    a.estimate_invalid,
                    json_f32(a.win_p),
                    json_f32(a.hp_lost),
                    json_f32(a.deaths),
                    a.by_hero
                        .iter()
                        .map(|(g, hp, d)| format!(
                            "{{\"guid\":{g},\"hp_lost\":{},\"death_rate\":{}}}",
                            json_f32(Some(*hp)),
                            json_f32(Some(*d))
                        ))
                        .collect::<Vec<_>>()
                        .join(","),
                )
            })
            .collect();
        let actor = match &self.actor {
            Some((i, class)) => format!("{{\"party_index\":{i},\"class\":{}}}", json_str(class)),
            None => "null".into(),
        };
        let reason = match &self.status {
            AdviceStatus::Unreadable(r) => json_str(r),
            _ => "null".into(),
        };
        let ci = match self.win_ci95 {
            Some((lo, hi)) => format!("[{},{}]", json_f32(Some(lo)), json_f32(Some(hi))),
            None => "null".into(),
        };
        let omitted: Vec<String> = self.omitted.iter().map(|o| json_str(o)).collect();
        let omitted_items: Vec<String> = self.omitted_items.iter().map(|o| json_str(o)).collect();
        let omitted_effects: Vec<String> =
            self.omitted_effects.iter().map(|o| json_str(o)).collect();
        let units = |v: &[Unit]| -> String {
            let items: Vec<String> = v
                .iter()
                .map(|u| {
                    format!(
                        "{{\"id\":{},\"rank\":{},\"hp\":{},\"max_hp\":{},\"stress\":{}}}",
                        json_str(&u.id),
                        u.rank,
                        u.hp,
                        u.max_hp,
                        u.stress
                    )
                })
                .collect();
            format!("[{}]", items.join(","))
        };
        let obs = match &self.observation {
            Some(o) => format!(
                "{{\"heroes\":{},\"enemies\":{},\"torch\":{}}}",
                units(&o.heroes),
                units(&o.enemies),
                json_opt(o.torch)
            ),
            None => "null".into(),
        };
        let screen = match &self.screen {
            Some(r) => {
                let bars = |v: &[Option<f32>; 4]| {
                    let items: Vec<String> = v.iter().map(|x| json_f32(*x)).collect();
                    format!("[{}]", items.join(","))
                };
                format!(
                    "{{\"context\":{},\"hero_hp\":{},\"enemy_hp\":{},\"acting_hero_rank\":{},\"selected_slot\":{}}}",
                    json_str(r.context.name()),
                    bars(&r.hero_hp),
                    bars(&r.enemy_hp),
                    json_opt(r.acting_hero_rank),
                    if r.selection_unknown {
                        json_str("unknown")
                    } else {
                        json_opt(r.selected_slot)
                    }
                )
            }
            None => "null".into(),
        };
        let badges: Vec<String> = self
            .badges
            .iter()
            .map(|(a, r, v, pct)| {
                format!(
                    "{{\"clickable\":{},\"rank\":{r},\"value\":{},\"pct\":{}}}",
                    json_str(a),
                    json_f32(*v),
                    json_opt(*pct)
                )
            })
            .collect();
        let registry: Vec<String> = self
            .registry
            .iter()
            .map(|(n, scored, verified)| {
                format!(
                    "{{\"name\":{},\"scored\":{scored},\"verified\":{verified}}}",
                    json_str(n)
                )
            })
            .collect();
        let snotes: Vec<String> = self.screen_notes.iter().map(|n| json_str(n)).collect();
        let lat: Vec<String> = self
            .latency
            .iter()
            .map(|(k, v)| format!("{}:{}", json_str(k), json_f32(Some(*v))))
            .collect();
        let extra = format!(
            ",\"kind\":\"advice\",\"source\":{},\"screen\":{},\"step\":{},\"badges\":[{}],\"context\":{},\"registry\":[{}],\"screen_notes\":[{}],\"near_tie\":{},\"other_pct\":{},\"estimate_invalid\":{},\"precomputed\":{},\"actor_source\":{},\"portraits_learned\":{},\"latency_ms\":{{{}}}",
            json_str(self.source),
            screen,
            json_str(&self.step),
            badges.join(","),
            json_str(self.context),
            registry.join(","),
            snotes.join(","),
            self.near_tie,
            json_opt(self.other_pct),
            self.estimate_invalid,
            self.precomputed,
            json_str(self.actor_source),
            self.portraits_learned,
            lat.join(",")
        );
        let base = format!(
            "{{\"decision_id\":{},\"unix_ms\":{},\"raid_mtime_ms\":{},\"state_hash\":\"{:016x}\",\"status\":{},\"reason\":{},\"round\":{},\"current_turn\":{},\"before_turn_save\":{},\"actor\":{},\"ranked\":[{}],\"win_p\":{},\"win_ci95\":{},\"rollouts\":{},\"rollouts_valid\":{},\"brain_ms\":{},\"advise_ms\":{},\"omitted\":[{}],\"omitted_items\":[{}],\"omitted_effects\":[{}],\"sim_unsupported\":{},\"sim_approximated\":{},\"observation\":{}}}",
            self.decision_id,
            self.unix_ms,
            json_opt(self.raid_mtime_ms),
            self.state_hash,
            json_str(self.status.name()),
            reason,
            json_opt(self.round),
            json_opt(self.current_turn),
            json_opt(self.before_turn_save),
            actor,
            ranked.join(","),
            json_f32(self.win_p),
            ci,
            self.rollouts,
            self.rollouts_valid,
            json_f32(self.brain_ms),
            json_f32(Some(self.advise_ms)),
            omitted.join(","),
            omitted_items.join(","),
            omitted_effects.join(","),
            self.unsupported,
            self.approximated,
            obs,
        );
        format!("{}{}}}", &base[..base.len() - 1], extra)
    }
}

/// Advice for one snapshot: the HUD model (with a status line when there is
/// no advice) and the log record (decision id and times filled by the
/// caller).
pub fn advise<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    snap: &BattleSnapshot,
    opts: AdviceOptions,
) -> (HudModel, AdviceRecord) {
    advise_live(brain, c, snap, None, opts)
}

fn anchor_name(a: dd_ui::AnchorId) -> String {
    clickables::all()
        .iter()
        .find(|k| k.id == a)
        .map_or_else(|| format!("{a:?}"), |k| k.name.to_owned())
}

/// Advice from the last save plus, when given, the current screen reading:
/// the acting hero and HP bars come from the screen (fast, ~0.1-0.3 s
/// after the game shows them), everything else from the save. Badges
/// follow the click step seen on screen ([`crate::clickflow`]).
pub fn advise_live<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    snap: &BattleSnapshot,
    screen: Option<&ScreenRead>,
    opts: AdviceOptions,
) -> (HudModel, AdviceRecord) {
    let t0 = Instant::now();
    // The screen reading is used only when it sees every hero the save has
    // (play-test 2026-12-12: a missed bar shifted the ranks and the HUD
    // advised the wrong hero); otherwise the save alone decides.
    let screen = screen.filter(|r| {
        r.context == screen::Context::Combat
            && r.hero_hp.iter().filter(|v| v.is_some()).count() == snap.heroes.len().min(4)
    });
    let mut rec = AdviceRecord {
        decision_id: 0,
        unix_ms: 0,
        raid_mtime_ms: None,
        state_hash: state_hash(snap),
        status: AdviceStatus::NotInBattle,
        round: snap.round,
        current_turn: snap.current_turn,
        before_turn_save: snap.before_turn_save,
        actor: None,
        ranked: Vec::new(),
        win_p: None,
        win_ci95: None,
        rollouts: 0,
        rollouts_valid: 0,
        brain_ms: None,
        advise_ms: 0.0,
        omitted: Vec::new(),
        omitted_items: Vec::new(),
        omitted_effects: Vec::new(),
        unsupported: 0,
        approximated: 0,
        observation: None,
        legal: Vec::new(),
        source: if screen.is_some() {
            "screen+save"
        } else {
            "save"
        },
        screen: screen.copied(),
        step: "none".into(),
        badges: Vec::new(),
        context: if screen.is_some() {
            "combat"
        } else {
            "unknown"
        },
        registry: Vec::new(),
        screen_notes: Vec::new(),
        near_tie: false,
        other_pct: None,
        estimate_invalid: false,
        precomputed: false,
        actor_source: "save",
        portraits_learned: 0,
        latency: Vec::new(),
    };
    let status_model = |key: &'static str| {
        let mut m = HudModel::empty();
        m.notes = vec![Message::new(key), Message::new("note-save-only")];
        m
    };
    let finish = |mut rec: AdviceRecord, m: HudModel| {
        rec.advise_ms = t0.elapsed().as_secs_f32() * 1000.0;
        (m, rec)
    };
    if snap.status != SnapshotStatus::Live {
        rec.status = AdviceStatus::NotInBattle;
        return finish(rec, status_model("live-not-in-battle"));
    }
    if snap.issues.iter().any(|i| {
        matches!(
            i,
            SnapshotIssue::RosterMissing | SnapshotIssue::PartyUnreadable
        )
    }) {
        rec.status = AdviceStatus::Unreadable("party or roster unreadable".into());
        return finish(rec, status_model("live-unreadable"));
    }
    // Battle-entry write: enemies listed, initiative not final yet
    // (save-timing experiment 2.4); the round-start write follows ~4 s
    // later. Waiting, not unreadable (play-test).
    if snap.round == Some(0) && screen.and_then(|r| r.acting_hero_rank).is_none() {
        rec.status = AdviceStatus::Waiting;
        return finish(rec, status_model("live-waiting"));
    }
    // The acting hero: from the screen when it shows one (the save lags by
    // an action), else from the save's turn order.
    let screen_actor = screen
        .and_then(|r| r.acting_hero_rank)
        .map(|r| usize::from(r) - 1)
        .filter(|&i| i < snap.heroes.len());
    let party_index = match (screen_actor, next_actor(snap)) {
        (Some(i), _) => i,
        (None, Err(e)) => {
            rec.status = AdviceStatus::Unreadable(e);
            return finish(rec, status_model("live-unreadable"));
        }
        (None, Ok(NextActor::Monster { .. } | NextActor::RoundEnd)) => {
            rec.status = AdviceStatus::Waiting;
            return finish(rec, status_model("live-waiting"));
        }
        (None, Ok(NextActor::Hero { party_index, .. })) => party_index,
    };
    let hero = &snap.heroes[party_index];
    rec.actor = Some((party_index, hero.class_id.clone().unwrap_or_default()));
    if hero.stunned.is_some_and(|v| v > 0) {
        rec.status = AdviceStatus::HeroStunned;
        return finish(rec, status_model("live-hero-stunned"));
    }
    let mut live = match battle_state_with(c, snap, party_index, screen_actor.is_some()) {
        Ok(l) => l,
        Err(e) => {
            rec.status = AdviceStatus::Unreadable(e);
            return finish(rec, status_model("live-unreadable"));
        }
    };
    if let Some(r) = screen {
        rec.screen_notes = apply_screen_hp(&mut live.state, r);
    }
    rec.observation = Some(observation(c, &live.state));
    rec.legal = dd_sim::legal_core_actions(c, &live.state);
    rec.omitted = live.omitted.clone();
    rec.omitted_items = live.omitted_items.clone();
    rec.omitted_effects = live.effects_not_read.clone();
    rec.unsupported = live.unsupported.len();
    rec.approximated = live.approximated.len();
    let (mut model, details) = combat_model_ordered(brain, c, &live.state, opts);
    let order = &details.order;
    // The same ranking the model shows (deterministic), in the model's row
    // order, for the log.
    let ranked = ranked_actions(brain, c, &live.state);
    rec.ranked = order
        .iter()
        .filter_map(|&j| ranked.get(j))
        .enumerate()
        .map(|(i, r)| {
            let p = &r.action.params;
            let s = |k: &str| match p.get(k) {
                Some(ParamValue::Str(v)) => Some(v.clone()),
                _ => None,
            };
            let n = |k: &str| match p.get(k) {
                Some(ParamValue::Int(v)) => Some(*v),
                _ => None,
            };
            let side = model
                .actions
                .get(i)
                .and_then(|row| match row.label.key.as_ref() {
                    "action-skill-enemy" => Some("enemy".to_owned()),
                    "action-skill-ally" => Some("ally".to_owned()),
                    _ => None,
                });
            LoggedAction {
                rank: i + 1,
                kind: r.action.kind.clone(),
                skill: s("id"),
                // An item use logs its inventory slot here and the hero it is
                // used on in `item_target`.
                target: if r.action.kind == "use_item" {
                    n("slot").map(|v| v + 1)
                } else {
                    n("target")
                        .or_else(|| n("rank"))
                        .or_else(|| n("slot").map(|v| v + 1))
                },
                item_target: if r.action.kind == "use_item" {
                    n("target")
                } else {
                    None
                },
                side,
                action: r.action.clone(),
                slot: details
                    .all_rows
                    .get(i)
                    .and_then(|row| match row.highlights.first() {
                        Some(dd_ui::AnchorId::SkillSlot(n)) if r.action.kind == "skill" => Some(*n),
                        _ => None,
                    }),
                score: r.score,
                best_p: details.best_p.get(i).copied().flatten(),
                pct: details.all_rows.get(i).and_then(|row| row.pct),
                utility: details.utility.get(i).copied().flatten(),
                estimate_invalid: details.invalid.get(i).copied().unwrap_or(false),
                win_p: details.stats.get(i).and_then(|st| st.win_rate()),
                hp_lost: details.stats.get(i).and_then(|st| st.hp_lost_share()),
                deaths: details.stats.get(i).and_then(|st| st.deaths_per_fight()),
                by_hero: details
                    .stats
                    .get(i)
                    .filter(|st| st.valid() > 0)
                    .map(|st| {
                        let n = st.valid() as f32;
                        snap.heroes
                            .iter()
                            .take(dd_sim::state::SIDE)
                            .enumerate()
                            .map(|(h, hero)| {
                                (
                                    hero.guid,
                                    st.hp_lost_by_hero[h] as f32 / n,
                                    st.deaths_by_hero[h] as f32 / n,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    rec.brain_ms = model.latency_ms;
    if let Some(fight) = &details.fight {
        rec.win_p = fight.p;
        rec.win_ci95 = fight.ci95;
        if let Some(dd_ui::model::EstimateSource::SimRollout { n, valid, .. }) = fight.source {
            rec.rollouts = n;
            rec.rollouts_valid = valid;
        }
    }
    rec.near_tie = details.near_tie;
    rec.other_pct = model.other_pct;
    rec.estimate_invalid = details.estimate_invalid;
    rec.status = AdviceStatus::Advised;
    // Click flow: badges for the step seen on screen (no screen: the first
    // click), at most three, the best always among them.
    // An unknown selection starts with the skill (never a target-only
    // click on a guess).
    let step = match screen
        .filter(|r| !r.selection_unknown)
        .and_then(|r| r.selected_slot)
    {
        Some(k @ 1..=4) => ClickStep::ChooseTarget { slot: k },
        _ => ClickStep::ChooseCommand,
    };
    rec.step = match step {
        ClickStep::ChooseCommand => "choose_command".into(),
        ClickStep::ChooseTarget { slot } => format!("choose_target:{slot}"),
    };
    // The click flow works on every legal action, not just the rows shown:
    // step A sums and step B renormalization need the whole distribution.
    // A selected skill the decision rules out (all probabilities 0) gets a
    // bootstrap restricted to its own actions so every target is numbered.
    let flow_rows = match step {
        ClickStep::ChooseTarget { slot } => details.rows_for_selected_skill(slot),
        ClickStep::ChooseCommand => details.all_rows.clone(),
    };
    let badges = clickflow::badges(&flow_rows, step, 3);
    rec.badges = badges
        .iter()
        .filter(|h| h.badge)
        .map(|h| (anchor_name(h.anchor), h.rank, h.prob, h.pct))
        .collect();
    let scored: Vec<dd_ui::AnchorId> = details
        .all_rows
        .iter()
        .flat_map(|a| a.highlights.iter().copied())
        .collect();
    rec.context = "combat";
    rec.registry = clickables::registry(ScreenContext::Combat)
        .iter()
        .map(|k| (k.name, scored.contains(&k.id), k.verified))
        .collect();
    // Step B also badges the other skill slots (switch options) with their
    // step-A sums; the box says so.
    let has_switch = match step {
        ClickStep::ChooseTarget { slot } => badges
            .iter()
            .any(|h| h.badge && matches!(h.anchor, dd_ui::AnchorId::SkillSlot(n) if n != slot)),
        ClickStep::ChooseCommand => false,
    };
    model.badges = Some(badges);
    let plan = clickflow::plan(&details.all_rows);
    // Two short notes keep the panel low enough not to cover the back
    // enemy ranks at 720p (play-test finding); the rest is in the log.
    model.notes = vec![
        Message::new("live-actor")
            .arg("class", hero.class_id.as_deref().unwrap_or("?"))
            .arg("rank", party_index + 1),
    ];
    // An invalid estimate is said, not hidden; a near tie is said so equal
    // percents are not read as "no opinion".
    if details.estimate_invalid {
        model.notes.insert(0, Message::new("live-estimate-invalid"));
    } else if details.near_tie {
        model.notes.insert(0, Message::new("live-near-tie"));
    }
    if has_switch {
        model.notes.push(Message::new("live-switch-sums"));
    }
    if live.omitted.contains(&"active buffs present") {
        model.notes.push(Message::new("live-simplified-short"));
    }
    if live.omitted.contains(&"combat items (rules not verified)") {
        // Items whose effect is not confirmed are not ranked (D-071).
        model.notes.push(Message::new("live-items-excluded"));
    }
    if live.omitted.contains(&"combat items (hero effects unread)") {
        // Cures, debuff clears and buffs are only legal given the hero's
        // bleed/blight/buffs, which the save reading does not provide.
        model.notes.push(Message::new("live-items-state-unread"));
    }
    if live.omitted.contains(&"inventory unreadable") {
        model.notes.push(Message::new("live-inventory-unreadable"));
    }
    if dd_sim::items::mask_bits(c, &live.state, 0) != 0 {
        // An item is a legal choice: its advice rests on the unverified
        // turn cost (`SimRules::item_ends_turn`), so it is never shown as
        // confident (review A1).
        model.notes.push(Message::new("live-item-turn-unverified"));
    }
    if let Some(b) = rec.badges.first()
        && clickables::all()
            .iter()
            .any(|k| k.name == b.0 && !k.verified)
    {
        model
            .notes
            .push(Message::new("live-badge-unconfirmed").arg("clickable", b.0.clone()));
    }
    // What the percents rest on (design 2, notes line); first to be dropped
    // when the panel runs out of room.
    if model.score_kind == dd_ui::ScoreKind::BestPress && !details.estimate_invalid {
        model
            .notes
            .push(Message::new("source-combat-value").arg("n", rec.rollouts));
    }
    if let Some(p) = plan {
        model.notes.insert(0, p);
    }
    finish(rec, model)
}

/// Polls a save folder (read-only, metadata only between writes) and hands
/// out a snapshot once a new write cluster has settled: the game writes
/// roster, raid and game within ~30 ms (save-timing experiment 2.1), so the
/// files are read only after their modification times have been unchanged
/// for `settle`. Decoding failures (a file caught mid-replace) are retried
/// at the next poll.
#[derive(Debug)]
pub struct SaveWatch {
    folder: SaveFolder,
    settle: std::time::Duration,
    seen: Option<(Option<std::time::SystemTime>, Option<std::time::SystemTime>)>,
    pending_since: Option<Instant>,
    delivered: bool,
}

/// A snapshot from [`SaveWatch::poll`] with the raid file's modification
/// time.
#[derive(Debug, Clone)]
pub struct WatchedSnapshot {
    pub snapshot: BattleSnapshot,
    pub raid_mtime_ms: Option<u128>,
}

fn ms_since_epoch(t: std::time::SystemTime) -> Option<u128> {
    t.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis())
}

impl SaveWatch {
    /// Opens `dir` (refused for `profile_0`, see [`SaveFolder::open`]).
    pub fn new(dir: &Path, settle: std::time::Duration) -> Result<SaveWatch, String> {
        let folder =
            SaveFolder::open(dir, &ProfileSelector::new()).map_err(|e| format!("{e:?}"))?;
        folder.verify().map_err(|e| format!("{e:?}"))?;
        Ok(SaveWatch {
            folder,
            settle,
            seen: None,
            pending_since: None,
            delivered: false,
        })
    }

    fn mtimes(
        &self,
    ) -> Result<(Option<std::time::SystemTime>, Option<std::time::SystemTime>), String> {
        let list = self.folder.list().map_err(|e| format!("{e:?}"))?;
        let get = |k: SaveKind| list.iter().find(|f| f.kind == k).and_then(|f| f.modified);
        Ok((get(SaveKind::Raid), get(SaveKind::Roster)))
    }

    /// One poll. `Some(Ok)` = a settled new state (the first poll delivers
    /// the current state); `None` = nothing new yet.
    pub fn poll(&mut self) -> Option<Result<WatchedSnapshot, String>> {
        let now = match self.mtimes() {
            Ok(m) => m,
            Err(e) => return Some(Err(e)),
        };
        if self.seen != Some(now) {
            self.seen = Some(now);
            self.pending_since = Some(Instant::now());
            self.delivered = false;
            return None;
        }
        if self.delivered {
            return None;
        }
        let since = self.pending_since?;
        if since.elapsed() < self.settle {
            return None;
        }
        match read_snapshot(self.folder.path()) {
            Ok(snapshot) => {
                self.delivered = true;
                Some(Ok(WatchedSnapshot {
                    snapshot,
                    raid_mtime_ms: now.0.and_then(ms_since_epoch),
                }))
            }
            // Caught mid-write: try again next poll (not delivered).
            Err(e) => {
                self.pending_since = Some(Instant::now());
                Some(Err(e))
            }
        }
    }
}

/// How a screen reading compares with the save written after it (the save
/// is the ground truth, ~2.6 s later).
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenCheck {
    /// Acting hero rank read on screen / next hero rank by the save.
    pub actor_screen: Option<u8>,
    pub actor_save: Option<u8>,
    /// (unit, screen fill, save fill) for every unit compared.
    pub hp: Vec<(String, f32, f32)>,
    /// Units whose fill differs by more than [`HP_TOLERANCE`].
    pub hp_mismatches: usize,
}

/// Bar fill tolerance: one bar pixel is 1.5 % of the width; the game
/// rounds hp for display.
pub const HP_TOLERANCE: f32 = 0.08;

/// The hero's maximum HP for the screen/save agreement check (which feeds
/// the click gate). `None` when anything that changes the maximum cannot be
/// resolved: an unresolved trinket, a quirk max HP buff under a rule the
/// save cannot decide, or an unknown affliction/virtue id. The check then
/// has no value for the hero and fails closed (party mismatch).
fn hero_max_hp(c: &Content, h: &dd_save::views::SnapshotHero) -> Option<f32> {
    if !hero_trinkets(c, h).unresolved.is_empty() {
        return None;
    }
    let facts = HeroRuleFacts {
        has_trinkets: !h.trinkets.is_empty(),
    };
    if c.quirks_ruled_max_hp(h.quirks.iter().map(String::as_str), facts)
        .1
    {
        return None;
    }
    if h.affliction
        .iter()
        .chain(h.virtue.iter())
        .any(|id| !c.traits.contains_key(id))
    {
        return None;
    }
    let class = c.hero(h.class_id.as_deref()?)?;
    let lvl = usize::try_from(h.armour_rank?).ok()?;
    let a = c.heroes[class as usize]
        .armours
        .get(lvl)
        .copied()
        .flatten()?;
    Some(f32::from(effective_max_hp(c, h, f32::from(a.hp))))
}

/// Compares a screen reading with a save snapshot.
pub fn screen_vs_save(c: &Content, snap: &BattleSnapshot, r: &ScreenRead) -> ScreenCheck {
    let mut out = ScreenCheck {
        actor_screen: r.acting_hero_rank,
        actor_save: match next_actor(snap) {
            Ok(NextActor::Hero { party_index, .. }) => u8::try_from(party_index + 1).ok(),
            _ => None,
        },
        hp: Vec::new(),
        hp_mismatches: 0,
    };
    for (i, h) in snap.heroes.iter().enumerate().take(4) {
        if let (Some(fill), Some(hp), Some(max)) = (r.hero_hp[i], h.hp, hero_max_hp(c, h)) {
            // No upper clamp: a save HP above the computed maximum is a
            // mismatch against any bar (fill is at most 1).
            let save = (hp / max).max(0.0);
            out.hp.push((format!("hero_{}", i + 1), fill, save));
        }
    }
    for (i, e) in snap.enemies_with_positive_hp().enumerate().take(4) {
        let max = e
            .monster_class
            .as_deref()
            .and_then(|m| c.monster(m))
            .and_then(|m| c.monsters[m as usize].hp)
            .map(|b| enemy_max_hp(b, c.monster_max_hp_modifier(snap.game_mode.as_deref())));
        if let (Some(fill), Some(hp), Some(max)) = (r.enemy_hp[i], e.hp, max) {
            let save = (hp / f32::from(max)).max(0.0);
            out.hp.push((format!("enemy_{}", i + 1), fill, save));
        }
    }
    out.hp_mismatches = out
        .hp
        .iter()
        .filter(|(_, a, b)| (a - b).abs() > HP_TOLERANCE)
        .count();
    out
}

impl ScreenCheck {
    /// One JSON line (`kind: screen_vs_save`).
    pub fn to_json(&self, unix_ms: u128, screen_age_ms: Option<u128>) -> String {
        let hp: Vec<String> = self
            .hp
            .iter()
            .map(|(u, a, b)| {
                format!(
                    "{{\"unit\":{},\"screen\":{},\"save\":{}}}",
                    json_str(u),
                    json_f32(Some(*a)),
                    json_f32(Some(*b))
                )
            })
            .collect();
        format!(
            "{{\"kind\":\"screen_vs_save\",\"unix_ms\":{unix_ms},\"screen_age_ms\":{},\"actor_screen\":{},\"actor_save\":{},\"hp\":[{}],\"hp_mismatches\":{}}}",
            json_opt(screen_age_ms),
            json_opt(self.actor_screen),
            json_opt(self.actor_save),
            hp.join(","),
            self.hp_mismatches
        )
    }
}
