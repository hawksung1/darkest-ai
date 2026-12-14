//! Click targets: the inventory of every button the Actuator may ever
//! click, and the verified-registry lookup that turns a target into a point
//! in the normalized 1280x720 layout space.
//!
//! Two sources, one rule:
//! - [`TargetId::Ui`]: an entry of the `dd-ui` clickable registry
//!   (`dd_ui::clickables`). Its `verified` flag there is the only truth;
//!   this crate never copies a coordinate or a flag.
//! - [`TargetId::Own`]: a button of this crate's own inventory ([`Own`]).
//!   Every one is **unmeasured**: [`Own::placement`] returns `None` for all
//!   of them today, so [`Dd1Layout::resolve`] refuses them (fail closed).
//!   A coordinate is added only together with a recorded measurement
//!   (`docs/phase0-recon.md`, "User PC experiments for dd-act").
//!
//! A [`ClickTarget`] cannot be built outside this module, so holding one
//! proves a layout resolved it as verified.

use dd_core::Screen;
use dd_ui::AnchorId;
use dd_ui::clickables::{self, ScreenContext};

use crate::error::Refusal;

/// What a click does to the game, for the safety invariants of
/// [`crate::plan::ClickPlan::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Pure UI: select, open, close, navigate. Nothing changes in the game.
    Ui,
    /// Normal play inside the risk the ConfirmGate already accepts for the
    /// auto-eligible kinds (a combat attack, a pass, a step down a hallway).
    Play,
    /// Spends or consumes something (an item stack click and the camp
    /// button included, conservatively), removes a hero, leaves the
    /// dungeon or makes a permanent choice. A plan with such a click is
    /// only of a kind the gate never runs without the user's confirm, so a
    /// hardware confirm precedes every one of its clicks. (A Commit click
    /// is not necessarily the last of its plan: an item click may come
    /// before its hero target.)
    Commit,
}

impl Effect {
    /// The "irreversible" column of the inventory table.
    pub fn irreversible(self) -> bool {
        self == Effect::Commit
    }
}

/// Which sub-screen a click needs, where the coarse [`Screen`] is not
/// enough (the embark button and the proceed button can share a pixel in
/// two stages, a building screen is still `Screen::Town`). No reader
/// produces these yet; a target that needs one is refused until it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum SubScreen {
    Hamlet,
    Abbey,
    Tavern,
    Sanitarium,
    Blacksmith,
    Guild,
    NomadWagon,
    StageCoach,
    Survivalist,
    Graveyard,
    Roster,
    HeroDetail,
    PrepQuest,
    PrepParty,
    PrepProvision,
    CampMeal,
    CampSkills,
    Hallway,
    Room,
    MapPanel,
    InventoryPanel,
    PopupConfirm,
    PopupChoice,
    PopupLoot,
    PopupInfo,
    /// The tutorial/tip popup kind whose close X was measured (D-073).
    PopupTutorial,
    /// A results/return popup with the bottom-centre next/return button.
    PopupResult,
}

/// A button of this crate's own inventory (everything not already in the
/// `dd-ui` registry). Indexed buttons take an index 1..=`max` in
/// [`TargetId::Own`]. The spelling of [`Own::name`] is the stable id used
/// by the HUD badge handshake and the docs table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Own {
    PopupOk,
    PopupConfirmYes,
    PopupConfirmNo,
    PopupChoice,
    HallwayAhead,
    HallwayBack,
    Door,
    BossDoor,
    Curio,
    Trap,
    Obstacle,
    DungeonHero,
    PanelMap,
    PanelInventory,
    DungeonCamp,
    DungeonRetreat,
    LootItem,
    CampMeal,
    CampHero,
    CampSkill,
    CampTarget,
    CampEnd,
    TownAbbey,
    TownTavern,
    TownSanitarium,
    TownBlacksmith,
    TownGuild,
    TownNomadWagon,
    TownStageCoach,
    TownSurvivalist,
    TownGraveyard,
    TownBuildingClose,
    TownRosterOpen,
    TownRosterHero,
    TownHeroDismiss,
    TownTreatSlot,
    TownTreatHero,
    TownTreatActivity,
    TownTreatConfirm,
    TownUpgradeNode,
    TownUpgradeConfirm,
    TownRecruitCard,
    TownRecruitConfirm,
    TownSmithWeapon,
    TownSmithArmour,
    TownBuildingHero,
    TownGuildSkill,
    TownStashItem,
    TownSellConfirm,
    PrepQuest,
    PrepProceed,
    PrepRosterCard,
    PrepPartySlot,
    PrepTrinketStash,
    PrepTrinketSlot,
    PrepProvisionBuy,
    PrepProvisionSell,
    PrepEmbark,
}

/// Static description of one [`Own`] button: one row of the inventory table
/// in `docs/design/dd-act.md` (a test keeps the two in step).
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    /// Stable id, e.g. `town.stage_coach`.
    pub name: &'static str,
    pub screen: Screen,
    pub effect: Effect,
    /// Largest index (0 = the button is not indexed).
    pub max_index: u8,
    /// Measurement procedure id in `docs/phase0-recon.md`.
    pub measure: &'static str,
    /// Sub-screens where the click is valid (never empty for `Own`).
    pub subs: &'static [SubScreen],
}

use Effect::{Commit, Play, Ui};
use SubScreen as S;

const fn sp(
    name: &'static str,
    screen: Screen,
    effect: Effect,
    max_index: u8,
    measure: &'static str,
    subs: &'static [SubScreen],
) -> Spec {
    Spec {
        name,
        screen,
        effect,
        max_index,
        measure,
        subs,
    }
}

const TOWN_BUILDING_SUBS: &[SubScreen] = &[S::Hamlet];
const TREAT_SUBS: &[SubScreen] = &[S::Abbey, S::Tavern, S::Sanitarium];

impl Own {
    /// Every button, for exhaustive tests and the docs parity check.
    pub const ALL: &'static [Own] = &[
        Own::PopupOk,
        Own::PopupConfirmYes,
        Own::PopupConfirmNo,
        Own::PopupChoice,
        Own::HallwayAhead,
        Own::HallwayBack,
        Own::Door,
        Own::BossDoor,
        Own::Curio,
        Own::Trap,
        Own::Obstacle,
        Own::DungeonHero,
        Own::PanelMap,
        Own::PanelInventory,
        Own::DungeonCamp,
        Own::DungeonRetreat,
        Own::LootItem,
        Own::CampMeal,
        Own::CampHero,
        Own::CampSkill,
        Own::CampTarget,
        Own::CampEnd,
        Own::TownAbbey,
        Own::TownTavern,
        Own::TownSanitarium,
        Own::TownBlacksmith,
        Own::TownGuild,
        Own::TownNomadWagon,
        Own::TownStageCoach,
        Own::TownSurvivalist,
        Own::TownGraveyard,
        Own::TownBuildingClose,
        Own::TownRosterOpen,
        Own::TownRosterHero,
        Own::TownHeroDismiss,
        Own::TownTreatSlot,
        Own::TownTreatHero,
        Own::TownTreatActivity,
        Own::TownTreatConfirm,
        Own::TownUpgradeNode,
        Own::TownUpgradeConfirm,
        Own::TownRecruitCard,
        Own::TownRecruitConfirm,
        Own::TownSmithWeapon,
        Own::TownSmithArmour,
        Own::TownBuildingHero,
        Own::TownGuildSkill,
        Own::TownStashItem,
        Own::TownSellConfirm,
        Own::PrepQuest,
        Own::PrepProceed,
        Own::PrepRosterCard,
        Own::PrepPartySlot,
        Own::PrepTrinketStash,
        Own::PrepTrinketSlot,
        Own::PrepProvisionBuy,
        Own::PrepProvisionSell,
        Own::PrepEmbark,
    ];

    /// The row of the inventory table.
    pub fn spec(self) -> Spec {
        use Screen::{Camp, DungeonExplore as D, Popup, Prep, Town};
        match self {
            Own::PopupOk => sp("popup.ok", Popup, Ui, 0, "M-ACT-2", &[S::PopupInfo]),
            Own::PopupConfirmYes => sp(
                "popup.confirm_yes",
                Popup,
                Commit,
                0,
                "M-ACT-2",
                &[S::PopupConfirm],
            ),
            Own::PopupConfirmNo => sp(
                "popup.confirm_no",
                Popup,
                Ui,
                0,
                "M-ACT-2",
                &[S::PopupConfirm],
            ),
            Own::PopupChoice => sp(
                "popup.choice",
                Popup,
                Commit,
                4,
                "M-ACT-2",
                &[S::PopupChoice],
            ),
            Own::HallwayAhead => sp(
                "dungeon.hallway_ahead",
                D,
                Play,
                0,
                "M-ACT-3",
                &[S::Hallway],
            ),
            Own::HallwayBack => sp("dungeon.hallway_back", D, Play, 0, "M-ACT-3", &[S::Hallway]),
            Own::Door => sp(
                "dungeon.door",
                D,
                Play,
                0,
                "M-ACT-3",
                &[S::Hallway, S::Room],
            ),
            Own::BossDoor => sp(
                "dungeon.boss_door",
                D,
                Commit,
                0,
                "M-ACT-3",
                &[S::Hallway, S::Room],
            ),
            Own::Curio => sp(
                "dungeon.curio",
                D,
                Commit,
                0,
                "M-ACT-4",
                &[S::Hallway, S::Room],
            ),
            Own::Trap => sp("dungeon.trap", D, Commit, 0, "M-ACT-4", &[S::Hallway]),
            Own::Obstacle => sp("dungeon.obstacle", D, Commit, 0, "M-ACT-4", &[S::Hallway]),
            Own::DungeonHero => sp(
                "dungeon.hero",
                D,
                Ui,
                4,
                "M-ACT-5",
                &[S::Hallway, S::Room, S::InventoryPanel],
            ),
            Own::PanelMap => sp(
                "dungeon.panel_map",
                D,
                Ui,
                0,
                "M-ACT-3",
                &[S::InventoryPanel],
            ),
            Own::PanelInventory => sp(
                "dungeon.panel_inventory",
                D,
                Ui,
                0,
                "M-ACT-5",
                &[S::MapPanel],
            ),
            Own::DungeonCamp => sp(
                "dungeon.camp",
                D,
                Commit,
                0,
                "M-ACT-7",
                &[S::Hallway, S::Room],
            ),
            Own::DungeonRetreat => sp(
                "dungeon.retreat",
                D,
                Commit,
                0,
                "M-ACT-6",
                &[S::Hallway, S::Room, S::MapPanel],
            ),
            Own::LootItem => sp("loot.item", Popup, Play, 8, "M-ACT-4", &[S::PopupLoot]),
            Own::CampMeal => sp("camp.meal", Camp, Commit, 4, "M-ACT-7", &[S::CampMeal]),
            Own::CampHero => sp("camp.hero", Camp, Ui, 4, "M-ACT-7", &[S::CampSkills]),
            Own::CampSkill => sp("camp.skill", Camp, Commit, 7, "M-ACT-7", &[S::CampSkills]),
            Own::CampTarget => sp("camp.target", Camp, Ui, 4, "M-ACT-7", &[S::CampSkills]),
            Own::CampEnd => sp(
                "camp.end",
                Camp,
                Commit,
                0,
                "M-ACT-7",
                &[S::CampMeal, S::CampSkills],
            ),
            Own::TownAbbey => sp("town.abbey", Town, Ui, 0, "M-ACT-8", TOWN_BUILDING_SUBS),
            Own::TownTavern => sp("town.tavern", Town, Ui, 0, "M-ACT-8", TOWN_BUILDING_SUBS),
            Own::TownSanitarium => sp(
                "town.sanitarium",
                Town,
                Ui,
                0,
                "M-ACT-8",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownBlacksmith => sp(
                "town.blacksmith",
                Town,
                Ui,
                0,
                "M-ACT-8",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownGuild => sp("town.guild", Town, Ui, 0, "M-ACT-8", TOWN_BUILDING_SUBS),
            Own::TownNomadWagon => sp(
                "town.nomad_wagon",
                Town,
                Ui,
                0,
                "M-ACT-8",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownStageCoach => sp(
                "town.stage_coach",
                Town,
                Ui,
                0,
                "M-ACT-8",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownSurvivalist => sp(
                "town.survivalist",
                Town,
                Ui,
                0,
                "M-ACT-8",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownGraveyard => sp("town.graveyard", Town, Ui, 0, "M-ACT-8", TOWN_BUILDING_SUBS),
            Own::TownBuildingClose => sp(
                "town.building_close",
                Town,
                Ui,
                0,
                "M-ACT-8",
                &[
                    S::Abbey,
                    S::Tavern,
                    S::Sanitarium,
                    S::Blacksmith,
                    S::Guild,
                    S::NomadWagon,
                    S::StageCoach,
                    S::Survivalist,
                    S::Graveyard,
                    S::Roster,
                    S::HeroDetail,
                ],
            ),
            Own::TownRosterOpen => sp(
                "town.roster_open",
                Town,
                Ui,
                0,
                "M-ACT-11",
                TOWN_BUILDING_SUBS,
            ),
            Own::TownRosterHero => sp("town.roster_hero", Town, Ui, 24, "M-ACT-11", &[S::Roster]),
            Own::TownHeroDismiss => sp(
                "town.hero_dismiss",
                Town,
                Commit,
                0,
                "M-ACT-11",
                &[S::HeroDetail],
            ),
            Own::TownTreatSlot => sp("town.treat_slot", Town, Ui, 3, "M-ACT-9", TREAT_SUBS),
            Own::TownTreatHero => sp("town.treat_hero", Town, Ui, 24, "M-ACT-9", TREAT_SUBS),
            Own::TownTreatActivity => sp("town.treat_activity", Town, Ui, 4, "M-ACT-9", TREAT_SUBS),
            Own::TownTreatConfirm => {
                sp("town.treat_confirm", Town, Commit, 0, "M-ACT-9", TREAT_SUBS)
            }
            Own::TownUpgradeNode => sp(
                "town.upgrade_node",
                Town,
                Ui,
                40,
                "M-ACT-10",
                &[S::Abbey, S::Tavern, S::Sanitarium, S::Blacksmith, S::Guild],
            ),
            Own::TownUpgradeConfirm => sp(
                "town.upgrade_confirm",
                Town,
                Commit,
                0,
                "M-ACT-10",
                &[S::Abbey, S::Tavern, S::Sanitarium, S::Blacksmith, S::Guild],
            ),
            Own::TownRecruitCard => sp(
                "town.recruit_card",
                Town,
                Ui,
                9,
                "M-ACT-8",
                &[S::StageCoach],
            ),
            Own::TownRecruitConfirm => sp(
                "town.recruit_confirm",
                Town,
                Commit,
                0,
                "M-ACT-8",
                &[S::StageCoach],
            ),
            Own::TownSmithWeapon => sp(
                "town.smith_weapon",
                Town,
                Commit,
                0,
                "M-ACT-10",
                &[S::Blacksmith],
            ),
            Own::TownSmithArmour => sp(
                "town.smith_armour",
                Town,
                Commit,
                0,
                "M-ACT-10",
                &[S::Blacksmith],
            ),
            Own::TownBuildingHero => sp(
                "town.building_hero",
                Town,
                Ui,
                24,
                "M-ACT-10",
                &[S::Blacksmith, S::Guild],
            ),
            Own::TownGuildSkill => sp("town.guild_skill", Town, Commit, 7, "M-ACT-10", &[S::Guild]),
            Own::TownStashItem => sp(
                "town.stash_item",
                Town,
                Ui,
                16,
                "M-ACT-10",
                &[S::NomadWagon],
            ),
            Own::TownSellConfirm => sp(
                "town.sell_confirm",
                Town,
                Commit,
                0,
                "M-ACT-10",
                &[S::NomadWagon],
            ),
            Own::PrepQuest => sp("prep.quest", Prep, Ui, 9, "M-ACT-12", &[S::PrepQuest]),
            Own::PrepProceed => sp(
                "prep.proceed",
                Prep,
                Ui,
                0,
                "M-ACT-12",
                &[S::PrepQuest, S::PrepParty],
            ),
            Own::PrepRosterCard => sp(
                "prep.roster_card",
                Prep,
                Ui,
                24,
                "M-ACT-12",
                &[S::PrepParty],
            ),
            Own::PrepPartySlot => sp("prep.party_slot", Prep, Ui, 4, "M-ACT-12", &[S::PrepParty]),
            Own::PrepTrinketStash => sp(
                "prep.trinket_stash",
                Prep,
                Ui,
                16,
                "M-ACT-12",
                &[S::PrepParty],
            ),
            Own::PrepTrinketSlot => sp(
                "prep.trinket_slot",
                Prep,
                Ui,
                8,
                "M-ACT-12",
                &[S::PrepParty],
            ),
            Own::PrepProvisionBuy => sp(
                "prep.provision_buy",
                Prep,
                Commit,
                12,
                "M-ACT-12",
                &[S::PrepProvision],
            ),
            Own::PrepProvisionSell => sp(
                "prep.provision_sell",
                Prep,
                Commit,
                12,
                "M-ACT-12",
                &[S::PrepProvision],
            ),
            Own::PrepEmbark => sp(
                "prep.embark",
                Prep,
                Commit,
                0,
                "M-ACT-12",
                &[S::PrepProvision],
            ),
        }
    }

    /// The stable id (`Spec::name`).
    pub fn name(self) -> &'static str {
        self.spec().name
    }

    /// The measured position of the button (center and size on the
    /// 1280x720 client), `None` while unmeasured. **Every button is
    /// unmeasured today**; this is the one place a measurement is recorded.
    pub fn placement(self, _index: u8) -> Option<Placement> {
        None
    }
}

/// A measured rectangle on the 1280x720 layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
}

/// What to click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetId {
    /// An entry of the `dd-ui` registry for a screen context.
    Ui(ScreenContext, AnchorId),
    /// A button of this crate's inventory; `index` is 1-based for indexed
    /// buttons and 0 otherwise.
    Own(Own, u8),
}

impl TargetId {
    /// The unindexed own button.
    pub fn own(b: Own) -> TargetId {
        TargetId::Own(b, 0)
    }

    /// The `index`-th (1-based) button of an indexed group.
    pub fn nth(b: Own, index: u8) -> TargetId {
        TargetId::Own(b, index)
    }

    /// Stable id shown on the badge and logged (the registry's short name
    /// for `Ui`, `<name>` or `<name>#<index>` for `Own`).
    pub fn badge_key(&self) -> String {
        match *self {
            TargetId::Ui(ctx, id) => clickables::registry(ctx)
                .into_iter()
                .find(|k| k.id == id)
                .map_or_else(|| format!("ui.{id:?}"), |k| format!("ui.{}", k.name)),
            TargetId::Own(b, 0) => b.name().to_string(),
            TargetId::Own(b, i) => format!("{}#{i}", b.name()),
        }
    }

    /// The coarse screen the click needs (`None` for an unknown context).
    pub fn screen(&self) -> Option<Screen> {
        match *self {
            TargetId::Ui(ctx, _) => ctx_screen(ctx),
            TargetId::Own(b, _) => Some(b.spec().screen),
        }
    }

    /// The sub-screens the click is valid on (empty: the combat bar).
    pub fn subs(&self) -> &'static [SubScreen] {
        match *self {
            TargetId::Ui(ctx, a) => ui_subs(ctx, a),
            TargetId::Own(b, _) => b.spec().subs,
        }
    }

    /// The effect of clicking.
    pub fn effect(&self) -> Effect {
        match *self {
            TargetId::Own(b, _) => b.spec().effect,
            TargetId::Ui(_, AnchorId::RetreatButton | AnchorId::InventorySlot(_)) => Effect::Commit,
            TargetId::Ui(_, AnchorId::SkillSlot(_))
            | TargetId::Ui(_, AnchorId::MoveButton)
            | TargetId::Ui(_, AnchorId::PassButton)
            | TargetId::Ui(_, AnchorId::EnemyRank(_))
            | TargetId::Ui(_, AnchorId::WalkMapTarget(_)) => Effect::Play,
            TargetId::Ui(..) => Effect::Ui,
        }
    }
}

/// A resolved, verified click point in the 1280x720 layout space.
#[derive(Debug, Clone, PartialEq)]
pub struct ClickTarget {
    id: TargetId,
    screen: Screen,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    subs: &'static [SubScreen],
}

impl ClickTarget {
    pub fn id(&self) -> TargetId {
        self.id
    }

    /// The coarse screen the click needs.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The point to click (center of the rect), layout space.
    pub fn point(&self) -> (f32, f32) {
        (self.cx, self.cy)
    }

    /// The rect (center and size), layout space.
    pub fn size(&self) -> (f32, f32) {
        (self.w, self.h)
    }

    /// Sub-screens where the click is valid (empty = the coarse screen is
    /// enough: the combat bar only).
    pub fn subs(&self) -> &'static [SubScreen] {
        self.subs
    }
}

/// The source of verified targets.
pub trait Layout: Send + Sync {
    /// The verified target, or why it is refused. Never a guess.
    fn resolve(&self, id: TargetId) -> Result<ClickTarget, Refusal>;
}

/// Whether the map-to-screen transform of the dungeon map has been measured
/// (`docs/research/dungeon-walk-measurements.md` M2). Until then the
/// `WalkMapTarget` entries, whose rect is the whole map panel, are refused
/// even if a registry flag were flipped. Same switch as dd-app's
/// `MAP_TRANSFORM_CALIBRATED`; flipping it needs a recorded measurement.
pub const WALK_MAP_TRANSFORM_CALIBRATED: bool = false;

/// Registry entries that are a point to press. `MapPanel` is a region (the
/// middle of it is not a button), so it is never a target.
fn ui_clickable(id: AnchorId) -> bool {
    !matches!(id, AnchorId::MapPanel)
}

/// Whether a probe that tells the bottom-centre button's meaning apart has
/// been measured (`M-ACT-3`): the pixel (640,672) is the Embark button on
/// the preparation screen, the proceed button of a town stage, the "next"
/// or "return" button of a results popup and the position of a tutorial
/// popup's continue button. Until a recorded probe separates those, **no
/// click on that pixel is ever sent** ([`AnchorId::BottomCenterButton`] and
/// [`AnchorId::PopupDismissContinue`] are refused whatever their registry
/// flag says). Flipping it needs the measurement and a review.
pub const BOTTOM_CENTER_PROBE_MEASURED: bool = false;

/// Whether a probe has been recorded that tells the preparation screen's
/// proceed button ([`Own::PrepProceed`]) from its Embark button
/// ([`Own::PrepEmbark`]): `M-ACT-12` asks whether they share a pixel at the
/// last stage. Until it is recorded **no click on `prep.proceed` is sent**,
/// whatever its placement says (round-2 review N1: a `navigate` toward the
/// party or provision stage must never be able to press Embark). Flipping it
/// needs the measurement and a review.
pub const PREP_PROCEED_PROBE_MEASURED: bool = false;

/// Whether the registry anchor is on the shared bottom-centre pixel.
fn bottom_center(a: AnchorId) -> bool {
    matches!(
        a,
        AnchorId::BottomCenterButton | AnchorId::PopupDismissContinue
    )
}

/// The sub-screens a registry target is valid on. Empty only for the
/// combat bar, where the coarse screen is the whole context. A twin
/// pixel never gets an empty list.
pub fn ui_subs(ctx: ScreenContext, a: AnchorId) -> &'static [SubScreen] {
    use ScreenContext::*;
    match (ctx, a) {
        (Town, AnchorId::BottomCenterButton) => &[S::Hamlet],
        (Popup, AnchorId::BottomCenterButton) => &[S::PopupResult],
        (Popup, AnchorId::PopupDismissContinue | AnchorId::PopupDismissClose)
        | (Popup, AnchorId::PopupClose) => &[S::PopupTutorial],
        (Popup, AnchorId::LootTakeAll) => &[S::PopupLoot],
        (DungeonExplore, AnchorId::InventorySlot(_)) => &[S::InventoryPanel],
        (DungeonExplore, AnchorId::WalkMapTarget(_)) => &[S::MapPanel],
        (DungeonExplore, AnchorId::TrinketSlot(_)) => &[S::InventoryPanel],
        (Combat, AnchorId::InventorySlot(_)) => &[S::InventoryPanel],
        (Combat, _) => &[],
        // anything else a registry gains later is refused until it is
        // given its sub-screens here
        _ => &[],
    }
}

fn ctx_screen(ctx: ScreenContext) -> Option<Screen> {
    match ctx {
        ScreenContext::Combat => Some(Screen::Combat),
        ScreenContext::DungeonExplore => Some(Screen::DungeonExplore),
        ScreenContext::Popup => Some(Screen::Popup),
        ScreenContext::Town => Some(Screen::Town),
        ScreenContext::Unknown => None,
    }
}

/// The production layout: the `dd-ui` registry plus [`Own`] (all unmeasured).
#[derive(Debug, Clone, Copy, Default)]
pub struct Dd1Layout;

impl Layout for Dd1Layout {
    fn resolve(&self, id: TargetId) -> Result<ClickTarget, Refusal> {
        resolve_with(id, &|b, i| b.placement(i))
    }
}

/// The production lookup with the own placements supplied by `placement`
/// (the real one is [`Own::placement`]; a test passes a recorded one to
/// prove the refusals that must outlive a measurement).
fn resolve_with(
    id: TargetId,
    placement: &dyn Fn(Own, u8) -> Option<Placement>,
) -> Result<ClickTarget, Refusal> {
    {
        match id {
            TargetId::Ui(ctx, a) => {
                let screen = ctx_screen(ctx).ok_or(Refusal::UnknownTarget)?;
                if !ui_clickable(a) {
                    return Err(Refusal::UnknownTarget);
                }
                if matches!(a, AnchorId::WalkMapTarget(_)) && !WALK_MAP_TRANSFORM_CALIBRATED {
                    return Err(Refusal::TargetUnverified(id.badge_key()));
                }
                if bottom_center(a) && !BOTTOM_CENTER_PROBE_MEASURED {
                    return Err(Refusal::TargetUnverified(id.badge_key()));
                }
                let subs = ui_subs(ctx, a);
                if subs.is_empty() && ctx != ScreenContext::Combat {
                    return Err(Refusal::UnknownTarget);
                }
                let k = clickables::registry(ctx)
                    .into_iter()
                    .find(|k| k.id == a)
                    .ok_or(Refusal::UnknownTarget)?;
                if !k.verified {
                    return Err(Refusal::TargetUnverified(id.badge_key()));
                }
                Ok(ClickTarget {
                    id,
                    screen,
                    cx: k.cx,
                    cy: k.cy,
                    w: k.w,
                    h: k.h,
                    subs,
                })
            }
            TargetId::Own(b, index) => {
                let spec = b.spec();
                let ok_index = if spec.max_index == 0 {
                    index == 0
                } else {
                    (1..=spec.max_index).contains(&index)
                };
                if !ok_index {
                    return Err(Refusal::UnknownTarget);
                }
                if b == Own::PrepProceed && !PREP_PROCEED_PROBE_MEASURED {
                    return Err(Refusal::TargetUnverified(id.badge_key()));
                }
                let p =
                    placement(b, index).ok_or_else(|| Refusal::TargetUnverified(id.badge_key()))?;
                Ok(ClickTarget {
                    id,
                    screen: spec.screen,
                    cx: p.cx,
                    cy: p.cy,
                    w: p.w,
                    h: p.h,
                    subs: spec.subs,
                })
            }
        }
    }
}

/// A layout built from explicit entries, for tests only: proves the click
/// path works end to end once a measurement exists.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct TestLayout {
    entries: Vec<(TargetId, Placement)>,
}

#[cfg(test)]
impl TestLayout {
    /// Every target of `ids` verified at the same point.
    pub(crate) fn with(ids: &[TargetId]) -> Self {
        TestLayout {
            entries: ids
                .iter()
                .map(|&i| {
                    (
                        i,
                        Placement {
                            cx: 640.0,
                            cy: 360.0,
                            w: 40.0,
                            h: 40.0,
                        },
                    )
                })
                .collect(),
        }
    }
}

#[cfg(test)]
impl TestLayout {
    /// `id` verified at `(cx, cy)` in addition to the existing entries.
    pub(crate) fn at(mut self, id: TargetId, cx: f32, cy: f32) -> Self {
        self.entries.retain(|(i, _)| *i != id);
        self.entries.push((
            id,
            Placement {
                cx,
                cy,
                w: 40.0,
                h: 40.0,
            },
        ));
        self
    }
}

#[cfg(test)]
impl Layout for TestLayout {
    fn resolve(&self, id: TargetId) -> Result<ClickTarget, Refusal> {
        let p = self
            .entries
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, p)| *p)
            .ok_or_else(|| Refusal::TargetUnverified(id.badge_key()))?;
        let (screen, subs): (Screen, &'static [SubScreen]) = match id {
            TargetId::Own(b, _) => (b.spec().screen, b.spec().subs),
            TargetId::Ui(ctx, a) => (
                ctx_screen(ctx).ok_or(Refusal::UnknownTarget)?,
                ui_subs(ctx, a),
            ),
        };
        Ok(ClickTarget {
            id,
            screen,
            cx: p.cx,
            cy: p.cy,
            w: p.w,
            h: p.h,
            subs,
        })
    }
}

/// The rectangle of a target wherever it is recorded, verified or not
/// (registry entry or own placement), for overlap checks.
#[cfg(test)]
pub(crate) fn placement_any(id: TargetId) -> Option<Placement> {
    match id {
        TargetId::Ui(ctx, a) => clickables::registry(ctx)
            .into_iter()
            .find(|k| k.id == a)
            .map(|k| Placement {
                cx: k.cx,
                cy: k.cy,
                w: k.w,
                h: k.h,
            }),
        TargetId::Own(b, i) => b.placement(i),
    }
}

/// Every COMMIT target there is (all indices of the own buttons, and the
/// registry's).
#[cfg(test)]
pub(crate) fn all_commit_targets() -> Vec<TargetId> {
    let mut v = Vec::new();
    for &b in Own::ALL {
        let s = b.spec();
        if s.effect != Effect::Commit {
            continue;
        }
        if s.max_index == 0 {
            v.push(TargetId::own(b));
        } else {
            v.extend((1..=s.max_index).map(|i| TargetId::nth(b, i)));
        }
    }
    for ctx in [
        ScreenContext::Combat,
        ScreenContext::DungeonExplore,
        ScreenContext::Popup,
        ScreenContext::Town,
    ] {
        for k in clickables::registry(ctx) {
            let t = TargetId::Ui(ctx, k.id);
            if ui_clickable(k.id) && t.effect() == Effect::Commit {
                v.push(t);
            }
        }
    }
    v
}

/// Whether two rectangles (center and size) overlap.
#[cfg(test)]
pub(crate) fn rects_overlap(a: Placement, b: Placement) -> bool {
    (a.cx - b.cx).abs() < (a.w + b.w) / 2.0 && (a.cy - b.cy).abs() < (a.h + b.h) / 2.0
}

/// Pairs `(auto target, COMMIT target)` whose recorded rectangles overlap:
/// a click meant for the first could land on the second if the sub-screen
/// read were wrong (round-2 review N1). With `any_screen` the second may be
/// on any coarse screen, not only the first's: a click that is right for
/// the screen the reader says could, on a wrong screen read, land on a
/// COMMIT button of the screen that is really in front (the wiring's
/// advisory about cross-screen overlap; the frames of two screens never
/// coexist, so only a misread makes this reachable, and a misread is what
/// the anomaly counter and the live screen check guard against).
/// `tier2` are the targets an auto kind can click; the ones that `reach`
/// cannot place are not reachable (refused) and are skipped.
#[cfg(test)]
pub(crate) fn tier2_commit_overlaps(
    tier2: &[TargetId],
    reach: &dyn Fn(TargetId) -> Option<Placement>,
    place_any: &dyn Fn(TargetId) -> Option<Placement>,
    any_screen: bool,
) -> Vec<(TargetId, TargetId)> {
    let commits = all_commit_targets();
    let mut out = Vec::new();
    for &t in tier2 {
        let (Some(pt), Some(st)) = (reach(t), t.screen()) else {
            continue;
        };
        for &c in &commits {
            if c == t || (!any_screen && c.screen() != Some(st)) {
                continue;
            }
            if place_any(c).is_some_and(|pc| rects_overlap(pt, pc)) {
                out.push((t, c));
            }
        }
    }
    out
}

/// One row of the inventory table of `docs/design/dd-act.md`.
pub fn inventory_row(b: Own) -> String {
    let s = b.spec();
    let idx = if s.max_index == 0 {
        "-".to_string()
    } else {
        format!("1-{}", s.max_index)
    };
    let subs: Vec<String> = s.subs.iter().map(|x| format!("{x:?}")).collect();
    format!(
        "| `{}` | {} | {} | {} | {} | {} |",
        s.name,
        s.screen.name(),
        match s.effect {
            Effect::Ui => "ui",
            Effect::Play => "play",
            Effect::Commit => "COMMIT",
        },
        idx,
        s.measure,
        subs.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p dd-act print_inventory -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_inventory() {
        for &b in Own::ALL {
            println!("{}", inventory_row(b));
        }
    }

    #[test]
    fn the_design_doc_and_the_recon_doc_list_every_button_and_procedure() {
        let design = include_str!("../../../docs/design/dd-act.md");
        let recon = include_str!("../../../docs/phase0-recon.md");
        for &b in Own::ALL {
            let row = inventory_row(b);
            assert!(design.contains(&row), "design doc lacks the row: {row}");
            let m = b.spec().measure;
            assert!(
                recon.contains(&format!("**{m}")),
                "phase0-recon.md lacks the procedure {m}"
            );
        }
        for m in ["M-ACT-0", "M-ACT-1"] {
            assert!(recon.contains(&format!("**{m}")), "{m}");
        }
    }

    #[test]
    fn every_own_button_is_unmeasured_and_refused() {
        for &b in Own::ALL {
            let spec = b.spec();
            assert!(!spec.subs.is_empty(), "{}", spec.name);
            for index in 0..=spec.max_index.max(1) {
                assert!(b.placement(index).is_none(), "{}", spec.name);
            }
            let id = if spec.max_index == 0 {
                TargetId::own(b)
            } else {
                TargetId::nth(b, 1)
            };
            assert!(
                matches!(Dd1Layout.resolve(id), Err(Refusal::TargetUnverified(_))),
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn names_are_unique_and_screens_match_their_prefix() {
        let mut seen = std::collections::BTreeSet::new();
        for &b in Own::ALL {
            let s = b.spec();
            assert!(seen.insert(s.name), "duplicate {}", s.name);
            let prefix = s.name.split('.').next().unwrap_or("");
            let ok = match s.screen {
                Screen::Town => prefix == "town",
                Screen::Prep => prefix == "prep",
                Screen::Camp => prefix == "camp",
                Screen::DungeonExplore => prefix == "dungeon",
                // popups, the loot window and the confirm dialogs that
                // belong to a building or the dungeon
                Screen::Popup => ["popup", "loot", "dungeon", "town"].contains(&prefix),
                _ => false,
            };
            assert!(ok, "{} on {:?}", s.name, s.screen);
        }
        assert_eq!(seen.len(), Own::ALL.len());
    }

    #[test]
    fn index_bounds_are_enforced() {
        let t = TestLayout::with(&[TargetId::nth(Own::DungeonHero, 1)]);
        assert!(t.resolve(TargetId::nth(Own::DungeonHero, 1)).is_ok());
        // the production layout refuses an out-of-range or missing index
        // as unknown, before it even looks at the measurement
        assert_eq!(
            Dd1Layout.resolve(TargetId::nth(Own::DungeonHero, 5)),
            Err(Refusal::UnknownTarget)
        );
        assert_eq!(
            Dd1Layout.resolve(TargetId::nth(Own::DungeonHero, 0)),
            Err(Refusal::UnknownTarget)
        );
        assert_eq!(
            Dd1Layout.resolve(TargetId::nth(Own::PopupOk, 1)),
            Err(Refusal::UnknownTarget)
        );
    }

    #[test]
    fn the_registry_flag_is_the_only_truth_for_ui_targets() {
        use ScreenContext::*;
        // measured in the registry
        for id in [
            TargetId::Ui(Combat, AnchorId::SkillSlot(1)),
            TargetId::Ui(Combat, AnchorId::PassButton),
            TargetId::Ui(Combat, AnchorId::EnemyRank(1)),
            TargetId::Ui(Popup, AnchorId::PopupDismissClose),
            TargetId::Ui(Popup, AnchorId::LootTakeAll),
        ] {
            assert!(Dd1Layout.resolve(id).is_ok(), "{id:?}");
        }
        // unverified in the registry
        for id in [
            TargetId::Ui(Combat, AnchorId::RetreatButton),
            TargetId::Ui(Combat, AnchorId::EnemyRank(4)),
            TargetId::Ui(Combat, AnchorId::InventorySlot(1)),
            TargetId::Ui(DungeonExplore, AnchorId::InventorySlot(9)),
            TargetId::Ui(Popup, AnchorId::PopupDismissContinue),
            TargetId::Ui(DungeonExplore, AnchorId::WalkMapTarget(1)),
        ] {
            assert!(
                matches!(Dd1Layout.resolve(id), Err(Refusal::TargetUnverified(_))),
                "{id:?}"
            );
        }
        // a region is not a button, a missing entry is unknown
        assert_eq!(
            Dd1Layout.resolve(TargetId::Ui(DungeonExplore, AnchorId::MapPanel)),
            Err(Refusal::UnknownTarget)
        );
        assert_eq!(
            Dd1Layout.resolve(TargetId::Ui(Popup, AnchorId::SkillSlot(1))),
            Err(Refusal::UnknownTarget)
        );
        assert_eq!(
            Dd1Layout.resolve(TargetId::Ui(Unknown, AnchorId::PassButton)),
            Err(Refusal::UnknownTarget)
        );
    }

    #[test]
    fn the_map_transform_switch_stays_off_until_a_measurement_is_recorded() {
        // Flipping it needs the M2 measurement of dungeon-walk-measurements.md
        // (and the registry flags); a review must see this test change.
        const { assert!(!WALK_MAP_TRANSFORM_CALIBRATED) };
    }

    #[test]
    fn badge_keys_are_stable_and_distinct() {
        assert_eq!(
            TargetId::Ui(ScreenContext::Combat, AnchorId::SkillSlot(2)).badge_key(),
            "ui.skill_2"
        );
        assert_eq!(TargetId::own(Own::Door).badge_key(), "dungeon.door");
        assert_eq!(TargetId::nth(Own::CampMeal, 3).badge_key(), "camp.meal#3");
    }

    #[test]
    fn consuming_clicks_are_commit_so_they_never_run_unconfirmed() {
        use ScreenContext::*;
        // an item stack click uses the item, the camp button spends the
        // camp's supplies, a camp skill spends the camp's time (review B5)
        for ctx in [Combat, DungeonExplore] {
            for n in 1..=16 {
                assert_eq!(
                    TargetId::Ui(ctx, AnchorId::InventorySlot(n)).effect(),
                    Effect::Commit
                );
            }
        }
        assert_eq!(TargetId::own(Own::DungeonCamp).effect(), Effect::Commit);
        assert_eq!(TargetId::nth(Own::CampSkill, 1).effect(), Effect::Commit);
        assert_eq!(TargetId::own(Own::DungeonRetreat).effect(), Effect::Commit);
        assert_eq!(
            TargetId::Ui(Combat, AnchorId::RetreatButton).effect(),
            Effect::Commit
        );
        // the clicks of the auto-eligible kinds stay play / ui
        for id in [
            AnchorId::SkillSlot(1),
            AnchorId::MoveButton,
            AnchorId::PassButton,
            AnchorId::EnemyRank(1),
        ] {
            assert_eq!(TargetId::Ui(Combat, id).effect(), Effect::Play);
        }
    }

    #[test]
    fn every_registry_target_outside_combat_names_its_sub_screens() {
        use ScreenContext::*;
        for ctx in [DungeonExplore, Popup, Town] {
            for k in clickables::registry(ctx) {
                if !ui_clickable(k.id) {
                    continue;
                }
                assert!(
                    !ui_subs(ctx, k.id).is_empty(),
                    "{} has no sub-screen list",
                    k.name
                );
            }
        }
        // the twins of the shared pixel are told apart by sub-screen
        let town = ui_subs(Town, AnchorId::BottomCenterButton);
        let popup = ui_subs(Popup, AnchorId::BottomCenterButton);
        let cont = ui_subs(Popup, AnchorId::PopupDismissContinue);
        for (a, b) in [(town, popup), (town, cont), (popup, cont)] {
            assert!(a.iter().all(|s| !b.contains(s)), "{a:?} / {b:?}");
        }
    }

    #[test]
    fn the_shared_pixel_stays_refused_until_a_probe_is_recorded() {
        // Flipping BOTTOM_CENTER_PROBE_MEASURED needs the M-ACT-3 probe and
        // a review; this test must change with it.
        const { assert!(!BOTTOM_CENTER_PROBE_MEASURED) };
        for (ctx, id) in [
            (ScreenContext::Town, AnchorId::BottomCenterButton),
            (ScreenContext::Popup, AnchorId::BottomCenterButton),
            (ScreenContext::Popup, AnchorId::PopupDismissContinue),
        ] {
            assert!(
                matches!(
                    Dd1Layout.resolve(TargetId::Ui(ctx, id)),
                    Err(Refusal::TargetUnverified(_))
                ),
                "{ctx:?} {id:?}"
            );
        }
        // the one measured popup button is available, with its sub-screen
        let t = Dd1Layout
            .resolve(TargetId::Ui(
                ScreenContext::Popup,
                AnchorId::PopupDismissClose,
            ))
            .expect("measured");
        assert_eq!(t.subs(), &[SubScreen::PopupTutorial]);
    }

    #[test]
    fn a_target_knows_its_own_id_and_the_layout_returns_what_was_asked() {
        let id = TargetId::Ui(ScreenContext::Combat, AnchorId::PassButton);
        assert_eq!(Dd1Layout.resolve(id).expect("pass").id(), id);
    }

    #[test]
    fn the_prep_proceed_button_stays_refused_until_its_probe_is_recorded() {
        // Flipping PREP_PROCEED_PROBE_MEASURED needs the M-ACT-12 record
        // (does prep.proceed share a pixel with prep.embark?) and a review.
        const { assert!(!PREP_PROCEED_PROBE_MEASURED) };
        assert!(matches!(
            Dd1Layout.resolve(TargetId::own(Own::PrepProceed)),
            Err(Refusal::TargetUnverified(_))
        ));
        // the refusal outlives a recorded placement: with a placement for
        // every button the production lookup still refuses prep.proceed
        // and nothing else of the preparation screen
        let all = |_: Own, _: u8| {
            Some(Placement {
                cx: 100.0,
                cy: 100.0,
                w: 10.0,
                h: 10.0,
            })
        };
        assert!(matches!(
            resolve_with(TargetId::own(Own::PrepProceed), &all),
            Err(Refusal::TargetUnverified(_))
        ));
        assert!(resolve_with(TargetId::own(Own::PrepEmbark), &all).is_ok());
        assert!(resolve_with(TargetId::own(Own::TownAbbey), &all).is_ok());
    }

    #[test]
    fn the_overlap_check_finds_a_tier2_target_on_a_commit_pixel() {
        let rect = |cx, cy| Placement {
            cx,
            cy,
            w: 100.0,
            h: 40.0,
        };
        let proceed = TargetId::own(Own::PrepProceed);
        let embark = TargetId::own(Own::PrepEmbark);
        let same = |id: TargetId| (id == proceed || id == embark).then(|| rect(640.0, 672.0));
        assert_eq!(
            tier2_commit_overlaps(&[proceed], &same, &same, false),
            vec![(proceed, embark)]
        );
        // a different screen or a clear gap is not an overlap
        let apart = |id: TargetId| {
            if id == proceed {
                Some(rect(100.0, 100.0))
            } else if id == embark {
                Some(rect(640.0, 672.0))
            } else {
                None
            }
        };
        assert!(tier2_commit_overlaps(&[proceed], &apart, &apart, false).is_empty());
        let other_screen = TargetId::own(Own::TownAbbey);
        let at = |_| Some(rect(640.0, 672.0));
        assert!(tier2_commit_overlaps(&[other_screen], &at, &same, false).is_empty());
        // ... unless the check runs across screens: a click for the hamlet
        // that sits on the preparation screen's embark pixel is found
        assert_eq!(
            tier2_commit_overlaps(&[other_screen], &at, &same, true),
            vec![(other_screen, embark)]
        );
        // unreachable (refused) targets are skipped
        assert!(tier2_commit_overlaps(&[proceed], &|_| None, &same, false).is_empty());
        // touching edges do not overlap
        let a = rect(0.0, 0.0);
        let b = rect(100.0, 0.0);
        assert!(!rects_overlap(a, b));
        assert!(rects_overlap(a, rect(99.0, 39.0)));
        // overlap needs both axes
        assert!(!rects_overlap(a, rect(0.0, 40.0)));
        assert!(!rects_overlap(a, rect(0.0, 100.0)));
    }
}
