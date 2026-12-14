//! Live inputs of the `dungeon` module (live-ops): pure conversion from what
//! the live reader obtained from the raid and map files into a
//! [`DungeonInput`], plus a report of everything unread so the HUD can say
//! why a dungeon decision is "n/a".
//!
//! Same rules as [`crate::plan_live`] (CLAUDE.md 3): `None` in, `None` out;
//! a value that was read but cannot be used (a negative count, a fractional
//! HP, a duplicate id, a stored area kind other than 0/1) is `None`,
//! reported as [`Cause::Unusable`], never clamped or rounded. Nothing is
//! carried over from an earlier read. This file reads no file, no save, no
//! screen and does not depend on `dd-save` (planner.md 2): the reader fills
//! the plain [`DungeonRead`] from the existing views.
//!
//! Where each field comes from today (every "unverified" stays `None` until
//! it is verified):
//!
//! | Field | Source |
//! |---|---|
//! | `in_battle`, `quest_type` | `RaidView::in_battle()`, `quest_type()` |
//! | `areas[]` (`id`, `name`, `kind`, `knowledge`, `tiles`, `neighbors`) | `WalkSnapshot::areas` (`kind` 0 room / 1 hallway; `knowledge` is raw, its meaning is a config, M3) |
//! | `areas[].tile_traps` | one stored `trap` hash per tile (0 = none, from the one fixture) |
//! | `entrance`, `final_room`, `here_*` | `WalkSnapshot::entrance`, `final_room`, `here` |
//! | `here_curio`, `here_trap`, `here_obstacle` | tile `curio_prop` / `trap` hashes, resolved to ids through the install tables; the **obstacle** code is **not decoded** (undocumented tile `content`), so it stays `None` |
//! | `party[]` | `RaidView::party_roster_guids()` joined to the roster: `current_hp()`; **max HP is not in the save** (class data, level and gear; the reader fills it only from a verified computation) |
//! | `inventory[]` | `RaidView::inventory()` (slot = grid position is unverified) |
//! | `curios`, `traps` | install tables (`curios/`, traps files) through the typed loaders; the numbers are not in the loaders yet, so the caller supplies rows |
//! | `retreat_allowed` | quest and mode knowledge of the caller |

use std::collections::{BTreeMap, BTreeSet};

use crate::dungeon::{
    AreaKind, CurioRule, DungeonHero, DungeonInput, DungeonMap, FinalRoom, HereProps, MapArea,
    Position, Prop, Stack, TrapRule,
};
use crate::plan_live::Cause;

/// One hash read from a tile, with the id the install tables resolve it to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PropRead {
    /// The stored name hash; `0` means "none here" (one real fixture).
    pub hash: Option<i32>,
    /// The id the hash resolves to; `None` = it resolves to no known id.
    pub id: Option<String>,
}

/// One area as the walk snapshot has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AreaRead {
    /// Area id.
    pub id: i32,
    /// File key (`rooB`).
    pub name: String,
    /// Stored `kind` number (0 room, 1 hallway).
    pub kind: Option<i32>,
    /// Raw `knowledge`.
    pub knowledge: Option<i32>,
    /// Number of tiles; `None` = the tile list was not read.
    pub tiles: Option<usize>,
    /// Neighbouring area ids.
    pub neighbors: Vec<i32>,
    /// One stored `trap` hash per tile (`None` = that tile's was not read).
    pub tile_traps: Vec<Option<i32>>,
}

/// One hero of the raid party as the live reader obtained it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeroLive {
    /// Hero id (save guid as text).
    pub id: String,
    /// `current_hp()` as the save stores it.
    pub hp: Option<f32>,
    /// Max HP from a verified computation (not in the save).
    pub max_hp: Option<f32>,
    /// `stress()` as the save stores it.
    pub stress: Option<f32>,
}

/// One pack stack as `RaidView::inventory` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackRead {
    /// The stack key (`"0"`, `"1"`, ...).
    pub slot: u64,
    /// Item id.
    pub id: Option<String>,
    /// Stack size.
    pub amount: Option<i32>,
}

/// Everything the live reader obtained for the dungeon module.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DungeonRead {
    /// Raid `in_battle`.
    pub in_battle: Option<bool>,
    /// Raid `quest_type`.
    pub quest_type: Option<String>,
    /// The map's areas.
    pub areas: Option<Vec<AreaRead>>,
    /// `map.entrance_id` when it names an area.
    pub entrance: Option<i32>,
    /// `map.final_room_id`: outer `None` = not read; `Some(None)` = read and
    /// it names no area (what an explore quest stores); `Some(Some(id))` = the
    /// boss room's area id.
    pub final_room: Option<Option<i32>>,
    /// `in_area`.
    pub here_area: Option<i32>,
    /// `areatile`.
    pub here_tile: Option<i32>,
    /// Curio on the party's tile.
    pub here_curio: Option<PropRead>,
    /// Trap on the party's tile.
    pub here_trap: Option<PropRead>,
    /// Obstacle on the party's tile (decoding is not known: normally
    /// `None`).
    pub here_obstacle: Option<PropRead>,
    /// The living party.
    pub party: Option<Vec<HeroLive>>,
    /// The pack.
    pub inventory: Option<Vec<StackRead>>,
}

/// Tables and knowledge that do not come from the live game.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DungeonPlanData {
    /// Curio rows by id.
    pub curios: Option<BTreeMap<String, CurioRule>>,
    /// Trap rows by id.
    pub traps: Option<BTreeMap<String, TrapRule>>,
    /// Whether leaving is allowed in this expedition.
    pub retreat_allowed: Option<bool>,
}

/// Every dungeon input that can be unread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DungeonField {
    /// Raid `in_battle`.
    InBattle,
    /// Quest type.
    QuestType,
    /// The map's areas.
    Map,
    /// An area's kind.
    AreaKind,
    /// An area's knowledge number.
    AreaKnowledge,
    /// An area's tile count.
    AreaTiles,
    /// An area's trap flag.
    AreaTrap,
    /// The entrance room.
    Entrance,
    /// The boss/final room.
    FinalRoom,
    /// The party's position.
    Position,
    /// Curio on the party's tile.
    HereCurio,
    /// Trap on the party's tile.
    HereTrap,
    /// Obstacle on the party's tile.
    HereObstacle,
    /// The party.
    Party,
    /// A hero's HP.
    HeroHp,
    /// A hero's max HP.
    HeroMaxHp,
    /// A hero's stress.
    HeroStress,
    /// The pack.
    Inventory,
    /// Curio table.
    CurioTable,
    /// Trap table.
    TrapTable,
    /// Whether retreat is allowed.
    RetreatAllowed,
}

impl DungeonField {
    /// Every field, for exhaustive tests.
    pub const ALL: &'static [DungeonField] = &[
        DungeonField::InBattle,
        DungeonField::QuestType,
        DungeonField::Map,
        DungeonField::AreaKind,
        DungeonField::AreaKnowledge,
        DungeonField::AreaTiles,
        DungeonField::AreaTrap,
        DungeonField::Entrance,
        DungeonField::FinalRoom,
        DungeonField::Position,
        DungeonField::HereCurio,
        DungeonField::HereTrap,
        DungeonField::HereObstacle,
        DungeonField::Party,
        DungeonField::HeroHp,
        DungeonField::HeroMaxHp,
        DungeonField::HeroStress,
        DungeonField::Inventory,
        DungeonField::CurioTable,
        DungeonField::TrapTable,
        DungeonField::RetreatAllowed,
    ];

    /// Stable name, message key (`plan-na-dungeon-*`, catalog entries belong
    /// to dd-ui) and English default reason.
    #[rustfmt::skip]
    pub fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            DungeonField::InBattle => ("in_battle", "plan-na-dungeon-in-battle", "whether a battle is running not read"),
            DungeonField::QuestType => ("quest_type", "plan-na-dungeon-quest-type", "quest type not read"),
            DungeonField::Map => ("map", "plan-na-dungeon-map", "dungeon map not read"),
            DungeonField::AreaKind => ("area_kind", "plan-na-dungeon-area-kind", "an area's kind not read"),
            DungeonField::AreaKnowledge => ("area_knowledge", "plan-na-dungeon-area-knowledge", "an area's knowledge number not read"),
            DungeonField::AreaTiles => ("area_tiles", "plan-na-dungeon-area-tiles", "an area's tile count not read"),
            DungeonField::AreaTrap => ("area_trap", "plan-na-dungeon-area-trap", "an area's trap flag not read"),
            DungeonField::Entrance => ("entrance", "plan-na-dungeon-entrance", "entrance room not read"),
            DungeonField::FinalRoom => ("final_room", "plan-na-dungeon-final-room", "boss room not read"),
            DungeonField::Position => ("position", "plan-na-dungeon-position", "party position not read"),
            DungeonField::HereCurio => ("here_curio", "plan-na-dungeon-here-curio", "curio on the party's tile not read"),
            DungeonField::HereTrap => ("here_trap", "plan-na-dungeon-here-trap", "trap on the party's tile not read"),
            DungeonField::HereObstacle => ("here_obstacle", "plan-na-dungeon-here-obstacle", "obstacle on the party's tile not decoded"),
            DungeonField::Party => ("party", "plan-na-dungeon-party", "party not read"),
            DungeonField::HeroHp => ("hero_hp", "plan-na-dungeon-hero-hp", "a hero's HP not read"),
            DungeonField::HeroMaxHp => ("hero_max_hp", "plan-na-dungeon-hero-max-hp", "a hero's max HP not known"),
            DungeonField::HeroStress => ("hero_stress", "plan-na-dungeon-hero-stress", "a hero's stress not read"),
            DungeonField::Inventory => ("inventory", "plan-na-dungeon-inventory", "raid pack not read"),
            DungeonField::CurioTable => ("curio_table", "plan-na-dungeon-curio-table", "curio table not loaded"),
            DungeonField::TrapTable => ("trap_table", "plan-na-dungeon-trap-table", "trap table not loaded"),
            DungeonField::RetreatAllowed => ("retreat_allowed", "plan-na-dungeon-retreat-allowed", "whether retreat is allowed not known"),
        }
    }
}

/// One unread dungeon input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DungeonUnread {
    /// Which input.
    pub field: DungeonField,
    /// Area, hero or item it belongs to, when per item.
    pub subject: Option<String>,
    /// Not read, or read but unusable.
    pub cause: Cause,
}

/// Everything unread after a conversion (first-occurrence order, no
/// duplicates).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DungeonReport {
    entries: Vec<DungeonUnread>,
}

impl DungeonReport {
    /// All entries.
    pub fn entries(&self) -> &[DungeonUnread] {
        &self.entries
    }

    /// Nothing is unread.
    pub fn is_complete(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `field` is reported (for any subject).
    pub fn has(&self, field: DungeonField) -> bool {
        self.entries.iter().any(|u| u.field == field)
    }

    fn add(&mut self, field: DungeonField, subject: Option<&str>, cause: Cause) {
        let u = DungeonUnread {
            field,
            subject: subject.map(str::to_owned),
            cause,
        };
        if !self.entries.contains(&u) {
            self.entries.push(u);
        }
    }
}

/// The converted input and what is missing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DungeonLive {
    /// Input of the `dungeon` module.
    pub input: DungeonInput,
    /// Every unread input.
    pub report: DungeonReport,
}

fn some_or_report<T: Clone>(v: &Option<T>, f: DungeonField, r: &mut DungeonReport) -> Option<T> {
    if v.is_none() {
        r.add(f, None, Cause::NotRead);
    }
    v.clone()
}

/// A whole, non-negative save float as points.
fn whole(v: Option<f32>, f: DungeonField, who: &str, r: &mut DungeonReport) -> Option<u32> {
    match v {
        None => {
            r.add(f, Some(who), Cause::NotRead);
            None
        }
        Some(x) if x.is_finite() && x.fract() == 0.0 && (0.0..=1.0e6).contains(&x) => {
            Some(x as u32)
        }
        Some(_) => {
            r.add(f, Some(who), Cause::Unusable);
            None
        }
    }
}

/// Converts what the reader obtained and reports what is unread.
pub fn build(read: &DungeonRead, data: &DungeonPlanData) -> DungeonLive {
    let mut r = DungeonReport::default();
    let map = map(read, &mut r);
    let here = match read.here_area {
        None => {
            r.add(DungeonField::Position, None, Cause::NotRead);
            None
        }
        Some(area) => Some(Position {
            area,
            tile: read.here_tile,
        }),
    };
    let input = DungeonInput {
        in_battle: some_or_report(&read.in_battle, DungeonField::InBattle, &mut r),
        quest_type: some_or_report(&read.quest_type, DungeonField::QuestType, &mut r),
        map,
        here,
        props: props(read, &mut r),
        party: party(read, &mut r),
        inventory: inventory(read, &mut r),
        curios: some_or_report(&data.curios, DungeonField::CurioTable, &mut r),
        traps: some_or_report(&data.traps, DungeonField::TrapTable, &mut r),
        retreat_allowed: some_or_report(
            &data.retreat_allowed,
            DungeonField::RetreatAllowed,
            &mut r,
        ),
    };
    DungeonLive { input, report: r }
}

fn map(read: &DungeonRead, r: &mut DungeonReport) -> Option<DungeonMap> {
    let Some(areas) = &read.areas else {
        r.add(DungeonField::Map, None, Cause::NotRead);
        return None;
    };
    let mut seen = BTreeSet::new();
    if areas.is_empty() || !areas.iter().all(|a| seen.insert(a.id)) {
        r.add(DungeonField::Map, None, Cause::Unusable);
        return None;
    }
    let out: Vec<MapArea> = areas.iter().map(|a| area(a, r)).collect();
    if read.entrance.is_none() {
        r.add(DungeonField::Entrance, None, Cause::NotRead);
    }
    // Unread stays apart from "no boss room": only the latter is a fact.
    let final_room = match read.final_room {
        None => {
            r.add(DungeonField::FinalRoom, None, Cause::NotRead);
            FinalRoom::Unread
        }
        Some(None) => FinalRoom::NoBossRoom,
        Some(Some(id)) if out.iter().any(|a| a.id == id) => FinalRoom::Room(id),
        Some(Some(_)) => {
            r.add(DungeonField::FinalRoom, None, Cause::Unusable);
            FinalRoom::Unread
        }
    };
    Some(DungeonMap {
        areas: out,
        entrance: read.entrance,
        final_room,
    })
}

fn area(a: &AreaRead, r: &mut DungeonReport) -> MapArea {
    let who = a.name.as_str();
    let kind = match a.kind {
        None => {
            r.add(DungeonField::AreaKind, Some(who), Cause::NotRead);
            None
        }
        Some(0) => Some(AreaKind::Room),
        Some(1) => Some(AreaKind::Hallway),
        Some(_) => {
            r.add(DungeonField::AreaKind, Some(who), Cause::Unusable);
            None
        }
    };
    if a.knowledge.is_none() {
        r.add(DungeonField::AreaKnowledge, Some(who), Cause::NotRead);
    }
    let tiles = match a.tiles.map(u32::try_from) {
        None => {
            r.add(DungeonField::AreaTiles, Some(who), Cause::NotRead);
            None
        }
        Some(Ok(0)) => {
            r.add(DungeonField::AreaTiles, Some(who), Cause::Unusable);
            None
        }
        Some(Ok(n)) => Some(n),
        Some(Err(_)) => {
            r.add(DungeonField::AreaTiles, Some(who), Cause::Unusable);
            None
        }
    };
    // A trap flag needs every tile's hash: one unread tile leaves it unread
    // (absence of a read is not proof of no trap).
    let trap_present = if a.tile_traps.is_empty() || a.tile_traps.iter().any(Option::is_none) {
        r.add(DungeonField::AreaTrap, Some(who), Cause::NotRead);
        None
    } else {
        Some(a.tile_traps.iter().any(|h| *h != Some(0)))
    };
    MapArea {
        id: a.id,
        name: a.name.clone(),
        kind,
        knowledge: a.knowledge,
        tiles,
        neighbors: a.neighbors.clone(),
        trap_present,
    }
}

fn prop(p: &Option<PropRead>, f: DungeonField, r: &mut DungeonReport) -> Option<Prop> {
    match p {
        None => {
            r.add(f, None, Cause::NotRead);
            None
        }
        Some(PropRead { hash: None, .. }) => {
            r.add(f, None, Cause::NotRead);
            None
        }
        Some(PropRead { hash: Some(0), .. }) => Some(Prop::Absent),
        Some(PropRead { id: Some(id), .. }) if !id.is_empty() => Some(Prop::Present(id.clone())),
        Some(_) => Some(Prop::Unidentified),
    }
}

/// Props are `Some` as a block only when the three slots were attempted; a
/// slot that cannot be read is a `None` inside (the module names it).
fn props(read: &DungeonRead, r: &mut DungeonReport) -> Option<HereProps> {
    let curio = prop(&read.here_curio, DungeonField::HereCurio, r);
    let trap = prop(&read.here_trap, DungeonField::HereTrap, r);
    let obstacle = prop(&read.here_obstacle, DungeonField::HereObstacle, r);
    if curio.is_none() && trap.is_none() && obstacle.is_none() {
        // Nothing about the tile is known: the block itself is unread.
        return None;
    }
    Some(HereProps {
        curio,
        trap,
        obstacle,
    })
}

fn party(read: &DungeonRead, r: &mut DungeonReport) -> Option<Vec<DungeonHero>> {
    let Some(p) = &read.party else {
        r.add(DungeonField::Party, None, Cause::NotRead);
        return None;
    };
    let mut seen = BTreeSet::new();
    if p.is_empty()
        || !p
            .iter()
            .all(|h| !h.id.is_empty() && seen.insert(h.id.as_str()))
    {
        r.add(DungeonField::Party, None, Cause::Unusable);
        return None;
    }
    Some(
        p.iter()
            .map(|h| DungeonHero {
                id: h.id.clone(),
                hp: whole(h.hp, DungeonField::HeroHp, &h.id, r),
                max_hp: whole(h.max_hp, DungeonField::HeroMaxHp, &h.id, r),
                stress: whole(h.stress, DungeonField::HeroStress, &h.id, r)
                    .and_then(|s| u16::try_from(s).ok()),
            })
            .collect(),
    )
}

fn inventory(read: &DungeonRead, r: &mut DungeonReport) -> Option<Vec<Stack>> {
    let Some(inv) = &read.inventory else {
        r.add(DungeonField::Inventory, None, Cause::NotRead);
        return None;
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for s in inv {
        let Ok(slot) = u8::try_from(s.slot) else {
            r.add(DungeonField::Inventory, None, Cause::Unusable);
            return None;
        };
        if !seen.insert(slot) {
            r.add(DungeonField::Inventory, None, Cause::Unusable);
            return None;
        }
        // A negative stack size is unusable; the stack stays listed with the
        // size unread so a count of it never happens.
        let amount = match s.amount.map(u32::try_from) {
            Some(Ok(n)) => Some(n),
            Some(Err(_)) => {
                r.add(
                    DungeonField::Inventory,
                    Some(&slot.to_string()),
                    Cause::Unusable,
                );
                None
            }
            None => {
                r.add(
                    DungeonField::Inventory,
                    Some(&slot.to_string()),
                    Cause::NotRead,
                );
                None
            }
        };
        out.push(Stack {
            slot,
            id: s.id.clone(),
            amount,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests;
