//! The operation catalogue (live-ops): every dungeon, camp, prep and town
//! operation the planner is meant to decide, which [`ActionKind`] and module
//! owns it, and how far it is decidable from what the live reader can supply
//! **today**. The HUD and the actuator work list read it; the tests pin it
//! to the router's ownership table and to the real modules.
//!
//! [`Readiness`] is honest about what is missing (rule 3): a module that
//! exists but cannot be fed from the reader yet is [`Readiness::NeedsReader`]
//! or [`Readiness::NeedsData`], with the named reason; an operation with no
//! decision logic is [`Readiness::Refused`]. Nothing is listed as live that a
//! test does not decide from a [`crate::plan_live`] / [`crate::dungeon_live`]
//! shaped input.

use dd_core::{ActionKind, Screen};

use crate::ModuleId;

/// One operation the planner decides (or refuses to).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operation {
    // ---- dungeon map
    /// Walk to the next room or hallway.
    WalkToNextRoom,
    /// Enter the boss room.
    EnterBoss,
    /// Open a curio or chest (hazard-aware, with or without an item).
    OpenCurio,
    /// Disarm a trap.
    DisarmTrap,
    /// Clear an obstacle.
    ClearObstacle,
    /// Use the torch (an item use does not end the hero turn).
    UseTorch,
    /// Make camp (the camp button).
    MakeCamp,
    /// Leave the dungeon (retreat decision).
    Retreat,
    /// Pick up loot in the loot window.
    PickUpLoot,
    /// Discard an item to make room.
    DiscardLoot,
    /// Switch the dungeon panel (map or inventory).
    DungeonPanel,
    // ---- camp screen
    /// Choose the meal tier.
    CampMeal,
    /// Use a camping skill.
    CampSkill,
    /// End the camp.
    EndCamp,
    // ---- prep
    /// Choose the quest.
    ChooseQuest,
    /// Choose the party and its order.
    SelectParty,
    /// Equip trinkets.
    EquipTrinket,
    /// Buy provisions.
    BuyProvisions,
    /// Start the expedition.
    Embark,
    /// Move between the prep stages (quest, party, provisions).
    PrepStage,
    // ---- town
    /// Choose a hamlet upgrade.
    UpgradeBuilding,
    /// Recruit a hero.
    Recruit,
    /// Dismiss a hero.
    Dismiss,
    /// Start a treatment (stress, quirk, disease).
    Treat,
    /// Open a building or hand over to the embark screen.
    OpenBuilding,
    /// Buy gear or skills at the Blacksmith or Guild.
    SpendGear,
    /// Sell a stash item.
    SellItem,
}

use ActionKind as K;
use ModuleId::{Camp as MC, Dungeon as MD, Prep as MP, Town as MT};
use Operation as O;
use Readiness::{Live, NeedsData, NeedsReader, Partial, Refused};
use Screen as S;

impl Operation {
    /// Every operation, for exhaustive tests (`index` is an exhaustive
    /// match, so a new variant does not compile until it is placed here).
    pub const ALL: &'static [Operation] = &[
        O::WalkToNextRoom,
        O::EnterBoss,
        O::OpenCurio,
        O::DisarmTrap,
        O::ClearObstacle,
        O::UseTorch,
        O::MakeCamp,
        O::Retreat,
        O::PickUpLoot,
        O::DiscardLoot,
        O::DungeonPanel,
        O::CampMeal,
        O::CampSkill,
        O::EndCamp,
        O::ChooseQuest,
        O::SelectParty,
        O::EquipTrinket,
        O::BuyProvisions,
        O::Embark,
        O::PrepStage,
        O::UpgradeBuilding,
        O::Recruit,
        O::Dismiss,
        O::Treat,
        O::OpenBuilding,
        O::SpendGear,
        O::SellItem,
    ];

    /// Position in [`Operation::ALL`] (an exhaustive match).
    pub fn index(self) -> usize {
        match self {
            O::WalkToNextRoom => 0,
            O::EnterBoss => 1,
            O::OpenCurio => 2,
            O::DisarmTrap => 3,
            O::ClearObstacle => 4,
            O::UseTorch => 5,
            O::MakeCamp => 6,
            O::Retreat => 7,
            O::PickUpLoot => 8,
            O::DiscardLoot => 9,
            O::DungeonPanel => 10,
            O::CampMeal => 11,
            O::CampSkill => 12,
            O::EndCamp => 13,
            O::ChooseQuest => 14,
            O::SelectParty => 15,
            O::EquipTrinket => 16,
            O::BuyProvisions => 17,
            O::Embark => 18,
            O::PrepStage => 19,
            O::UpgradeBuilding => 20,
            O::Recruit => 21,
            O::Dismiss => 22,
            O::Treat => 23,
            O::OpenBuilding => 24,
            O::SpendGear => 25,
            O::SellItem => 26,
        }
    }
}

/// How far an operation is decidable from live state today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// Decided from fields the live reader supplies today (plus config).
    Live(&'static str),
    /// Decided, with part of its inputs not readable yet (named).
    Partial(&'static str),
    /// Decided once the caller supplies tables the loaders do not give yet.
    NeedsData(&'static str),
    /// The module exists but a live field cannot be read yet (named).
    NeedsReader(&'static str),
    /// No decision logic: always refused, with the reason.
    Refused(&'static str),
}

impl Readiness {
    /// The named reason or note.
    pub fn note(self) -> &'static str {
        match self {
            Readiness::Live(n)
            | Readiness::Partial(n)
            | Readiness::NeedsData(n)
            | Readiness::NeedsReader(n)
            | Readiness::Refused(n) => n,
        }
    }

    /// Whether any decision logic exists for the operation.
    pub fn has_logic(self) -> bool {
        !matches!(self, Readiness::Refused(_))
    }
}

/// One catalogue row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpSpec {
    /// The operation.
    pub op: Operation,
    /// Stable short name (logs).
    pub name: &'static str,
    /// The action kind it emits.
    pub kind: ActionKind,
    /// The owning module (equals `router::owner_of(kind)`).
    pub module: ModuleId,
    /// The screen its clicks are on.
    pub screen: Screen,
    /// How far it is decidable today.
    pub readiness: Readiness,
}

const fn row(
    op: Operation,
    name: &'static str,
    kind: ActionKind,
    module: ModuleId,
    screen: Screen,
    readiness: Readiness,
) -> OpSpec {
    OpSpec {
        op,
        name,
        kind,
        module,
        screen,
        readiness,
    }
}

/// Every operation, in a stable order.
pub const CATALOGUE: &[OpSpec] = &[
    row(
        O::WalkToNextRoom,
        "walk_to_next_room",
        K::Walk,
        MD,
        S::DungeonExplore,
        Live(
            "map, position, quest type from the walk snapshot; the meaning of `knowledge` is a caller opt-in (M3, unverified); the auto-tier marker also needs party HP, the props here and the boss-room fact",
        ),
    ),
    row(
        O::EnterBoss,
        "enter_boss",
        K::EnterBoss,
        MD,
        S::DungeonExplore,
        NeedsReader(
            "party max HP is not in the save (class data and gear); without it the readiness check refuses",
        ),
    ),
    row(
        O::OpenCurio,
        "open_curio",
        K::Interact,
        MD,
        S::DungeonExplore,
        NeedsData(
            "curio rows (by-hand risk, matching item, loot hint): the loaders give no numbers yet; the curio on the tile needs its name hash resolved",
        ),
    ),
    row(
        O::DisarmTrap,
        "disarm_trap",
        K::Interact,
        MD,
        S::DungeonExplore,
        NeedsData("trap rows (disarm chance) are not in the loaders"),
    ),
    row(
        O::ClearObstacle,
        "clear_obstacle",
        K::Interact,
        MD,
        S::DungeonExplore,
        NeedsReader(
            "the obstacle on the tile is not decoded (tile content code undocumented); hand risk is unmeasured (E-OBST)",
        ),
    ),
    row(
        O::UseTorch,
        "use_torch",
        K::UseItem,
        MD,
        S::DungeonExplore,
        Live(
            "torchlight and the raid pack; the inventory slot equals the grid position is unverified",
        ),
    ),
    row(
        O::MakeCamp,
        "make_camp",
        K::Camp,
        MD,
        S::DungeonExplore,
        NeedsReader("party max HP is not in the save; the firewood item id is unverified"),
    ),
    row(
        O::Retreat,
        "retreat",
        K::Abandon,
        MD,
        S::DungeonExplore,
        Partial(
            "light and food triggers are live; the HP and stress triggers need max HP; whether retreat is allowed is caller knowledge",
        ),
    ),
    row(
        O::PickUpLoot,
        "pick_up_loot",
        K::DialogChoice,
        MD,
        S::Popup,
        NeedsReader(
            "no reader supplies the loot window items or the free pack slots yet; item values need the loot table",
        ),
    ),
    row(
        O::DiscardLoot,
        "discard_loot",
        K::DiscardItem,
        MD,
        S::DungeonExplore,
        Refused("no model of what to drop for room, and the actuator maps no discard_item"),
    ),
    row(
        O::DungeonPanel,
        "dungeon_panel",
        K::Navigate,
        MT,
        S::DungeonExplore,
        Refused(
            "the map/inventory panel switch is not planned; item and curio-with-item clicks need the inventory panel showing",
        ),
    ),
    row(
        O::CampMeal,
        "camp_meal",
        K::Meal,
        MC,
        S::Camp,
        NeedsReader(
            "no live CampInput builder: meal_done is a screen flag, bleed/blight stay gated off until E-DOT, meal and skill tables are not loaded",
        ),
    ),
    row(
        O::CampSkill,
        "camp_skill",
        K::CampSkill,
        MC,
        S::Camp,
        NeedsReader("same as camp_meal; skill uses per camp are unread until E-CAMP"),
    ),
    row(
        O::EndCamp,
        "end_camp",
        K::EndCamp,
        MC,
        S::Camp,
        NeedsReader("same as camp_meal; end_camp is withheld while a hero's skills are unread"),
    ),
    row(
        O::ChooseQuest,
        "choose_quest",
        K::ChooseQuest,
        MP,
        S::Prep,
        NeedsReader(
            "hero level (resolve mapping unverified) and the quest list with length, bracket and trinket requirement are not readable yet",
        ),
    ),
    row(
        O::SelectParty,
        "select_party",
        K::SetParty,
        MP,
        S::Prep,
        NeedsReader("hero level, status code and launch masks are not readable yet"),
    ),
    row(
        O::EquipTrinket,
        "equip_trinket",
        K::Equip,
        MP,
        S::Prep,
        Partial(
            "stash and equipped trinkets are readable; trinket ratings are placeholders; the action names no slot, so a second trinket of one hero is placed by the actuator's default slot (unverified)",
        ),
    ),
    row(
        O::BuyProvisions,
        "buy_provisions",
        K::Provision,
        MP,
        S::Prep,
        NeedsReader(
            "the shop list and the expedition profiles are screen/caller data, not read yet",
        ),
    ),
    row(
        O::Embark,
        "embark",
        K::Embark,
        MP,
        S::Prep,
        NeedsReader("follows the prep stages above; always hardware-confirm"),
    ),
    row(
        O::PrepStage,
        "prep_stage",
        K::Navigate,
        MT,
        S::Prep,
        Refused(
            "moving between the prep stages is not produced (navigate is the town module's); the actuator refuses the proceed button until M-ACT-12",
        ),
    ),
    row(
        O::UpgradeBuilding,
        "upgrade_building",
        K::Upgrade,
        MT,
        S::Town,
        NeedsReader(
            "purchased-upgrade ids are hashed (name list needed); hero status and price bracket, building and offer lists are not readable yet",
        ),
    ),
    row(
        O::Recruit,
        "recruit",
        K::Recruit,
        MT,
        S::Town,
        NeedsReader("recruit offers come from the stage coach screen; roster cap is data"),
    ),
    row(
        O::Dismiss,
        "dismiss",
        K::DismissHero,
        MT,
        S::Town,
        NeedsReader("hero worth and quirk lock state; always hardware-confirm"),
    ),
    row(
        O::Treat,
        "treat",
        K::Treat,
        MT,
        S::Town,
        NeedsReader(
            "hero status code mapping, treatment buildings and slot counts are not readable yet; side effects of treatments are not modelled",
        ),
    ),
    row(
        O::OpenBuilding,
        "open_building",
        K::Navigate,
        MT,
        S::Town,
        Partial(
            "only the hand-over to the embark screen is produced; building screens are opened by the treat/upgrade plans",
        ),
    ),
    row(
        O::SpendGear,
        "spend_gear",
        K::Spend,
        MT,
        S::Town,
        Refused(
            "no gear or skill purchase model (blacksmith, guild); price tables are second-hand",
        ),
    ),
    row(
        O::SellItem,
        "sell_item",
        K::SellItem,
        MT,
        S::Town,
        Refused("no sell model (trinket sell value against keeping it)"),
    ),
];

/// The row of `op`.
pub fn spec(op: Operation) -> &'static OpSpec {
    CATALOGUE
        .iter()
        .find(|r| r.op == op)
        // The catalogue test proves every variant has a row.
        .unwrap_or(&CATALOGUE[0])
}

/// The operations with no decision logic (always refused).
pub fn refused() -> impl Iterator<Item = &'static OpSpec> {
    CATALOGUE.iter().filter(|r| !r.readiness.has_logic())
}

#[cfg(test)]
mod tests;
