//! `dungeon` module, rule phase (planner.md 5.3, live-ops): what to press
//! next on the dungeon map from the live state, and in the loot window.
//!
//! Operations decided here (each is one [`ActionKind`] with a target id, a
//! whole percent and a rule reason, see [`DungeonEntry`]):
//!
//! | Operation | Kind | Target id | Needs (else `Unresolved`) |
//! |---|---|---|---|
//! | walk to the next room or hallway | `walk` (`rank`, `room`) | area key (`rooB`) | map, position, knowledge mapping |
//! | enter the boss room | `enter_boss` | final-room key | quest type, party health |
//! | open a curio or chest | `interact` (`object=curio`, `with`) | curio id | curio table row, here-props |
//! | disarm a trap | `interact` (`object=trap`) | trap id | trap table row |
//! | clear an obstacle | `interact` (`object=obstacle`) | obstacle id | inventory (shovel) or hand risk |
//! | use the torch | `use_item` (`id`, `slot`) | item id | inventory, torchlight |
//! | make camp | `camp` | none | camp gate (not entrance, firewood) |
//! | leave the dungeon | `abandon` | none | party health, `retreat_allowed` |
//! | pick up loot (popup) | `dialog_choice take_all` / `interact object=loot` | item id | loot list, free slots |
//!
//! Rules kept here (CLAUDE.md 2, 3):
//! - Every output leaves through [`legalize`]; nothing is returned that is not
//!   in the caller's legal list (rule 2). The legal list must come from
//!   `StateSource::legal_actions` (the game's own legality), never from this
//!   module: a test-only helper lists what the live state supports to drive
//!   the tables, and `rank` filters again.
//! - A value that was not read stays `None` and the candidate it feeds is
//!   left out with a named [`Unresolved`] in [`DungeonOutput::skipped`]; if
//!   nothing is left the whole answer is that reason. No default is filled
//!   in: the entry-level numbers (curio risk, trap disarm chance, loot hint)
//!   come from a caller table row or the candidate does not exist.
//! - Hazard-aware: a curio whose by-hand risk is above
//!   [`DungeonRules::max_hand_risk`] and that has no matching item in the
//!   pack is not offered (reason in `skipped`); a walk is marked
//!   `room=regular` (the opt-in auto tier of D-083) only when the party
//!   health, the props here and the next area's trap flag are all read and
//!   clear, and the next area is not the boss room.
//! - **Item use does not end the hero turn** ([`ITEM_USE_ENDS_TURN`] is
//!   `false`, the dd-sim default `SimRules::item_ends_turn`, user-stated
//!   2026-12-13, not measured, E-ITEM): the same decision point stays open
//!   after a `use_item`; the next observation decides again.
//! - Percent = P(this is the best press now) from a paired bootstrap over
//!   **uncertain rule weights** ([`DungeonWeights`], placeholders
//!   [unverified]); entries are labelled [`SOURCE_LABEL`] and
//!   [`UNCALIBRATED_LABEL`]. It is a rule score, not a calibrated chance.
//! - `abandon`, `enter_boss`, `interact`, `dialog_choice` are irreversible
//!   ([`ActionKind::is_irreversible`]) and flagged
//!   [`DungeonEntry::needs_confirm`]; O1/O2 of the economy spec keep them
//!   hardware-confirm.
//!
//! No I/O and no click path: a [`ClickPlan`] names registry ids that are
//! proposals until M-ACT-3..7 are measured (the actuator refuses unmeasured
//! targets).

use std::collections::{BTreeMap, BTreeSet};

use dd_core::score::{DEFAULT_RESAMPLES, rank_by_paired_utilities};
use dd_core::{Action, ActionKind, ParamValue, Phase, RankedAction, Screen, enforce_legal};
use dd_data::outofcombat::OocDomain;
use dd_sim::rng::Pcg32;

use crate::camp::{CampInput, make_camp_task};
use crate::prep::Range;
use crate::town::Skipped;
use crate::{
    ClickPlan, ClickStep, ModuleId, PlanDecision, PlanModule, Resolved, Task, Unresolved,
    WorldView, legalize,
};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Dungeons, OocDomain::Curios, OocDomain::Traps];

/// Source label of every rule-phase entry.
pub const SOURCE_LABEL: &str = "source-plan-rule";
/// Badge label of every entry until calibrated.
pub const UNCALIBRATED_LABEL: &str = "uncalibrated";

/// A `use_item` does not end the hero's turn. Equals the dd-sim default
/// (`SimRules::item_ends_turn == false`, user-stated, not measured; E-ITEM).
pub const ITEM_USE_ENDS_TURN: bool = false;

const SCREEN_DUNGEON: Screen = Screen::DungeonExplore;
/// The `rank` parameter of a `walk` is the map-target badge 1..=3.
pub const MAX_WALK_RANK: usize = 3;
/// Top of the light meter.
const TORCH_MAX: u16 = 100;

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

/// Kind of a map area (from the static `kind` number of the save: 0 room,
/// 1 hallway). Any other stored number is left `None` by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaKind {
    /// A room.
    Room,
    /// A hallway.
    Hallway,
}

/// One room or hallway of the dungeon map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapArea {
    /// The save's area id (`in_area` uses it).
    pub id: i32,
    /// The key in the file (`rooB`, `coBC`): a game identifier, the target
    /// id of a walk.
    pub name: String,
    /// Room or hallway; `None` = not read.
    pub kind: Option<AreaKind>,
    /// Raw `knowledge` of the area; `None` = not read. Its meaning comes
    /// only from [`KnowledgeMap`] (M3 is unmeasured).
    pub knowledge: Option<i32>,
    /// Tiles to walk through (a hallway is 5 in the one real fixture);
    /// `None` = not read.
    pub tiles: Option<u32>,
    /// Ids of the areas joined by a door or hallway (symmetric).
    pub neighbors: Vec<i32>,
    /// Whether any tile holds a trap (name hash not 0); `None` = not read.
    pub trap_present: Option<bool>,
}

/// The dungeon map of the current expedition.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DungeonMap {
    /// Every area the save lists (also the undiscovered ones).
    pub areas: Vec<MapArea>,
    /// The entrance room's id; `None` = not read.
    pub entrance: Option<i32>,
    /// The boss/final room. Unread is kept apart from "the quest has none"
    /// (an explore quest stores a sentinel that names no area).
    pub final_room: FinalRoom,
}

/// What is known about the boss/final room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FinalRoom {
    /// Not read (the default). A hazard fact is missing, so the auto-tier
    /// `room = "regular"` marker is withheld.
    #[default]
    Unread,
    /// Read, and the map names no boss room (the explore sentinel).
    NoBossRoom,
    /// Read: the area id of the boss room.
    Room(i32),
}

impl FinalRoom {
    /// The boss room's area id, when read and present.
    pub fn id(self) -> Option<i32> {
        match self {
            FinalRoom::Room(id) => Some(id),
            _ => None,
        }
    }
}

/// Where the party stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// `in_area`.
    pub area: i32,
    /// `areatile`; `None` = not read.
    pub tile: Option<i32>,
}

/// What a prop slot (curio, trap, obstacle) holds, as the reader resolved
/// the stored name hash through the game data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prop {
    /// Read, and there is none.
    Absent,
    /// There is one; the game id (never displayed text).
    Present(String),
    /// There is one but the hash resolves to no known id.
    Unidentified,
}

/// What is on the party's tile. Each `None` = not read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HereProps {
    /// A curio or chest.
    pub curio: Option<Prop>,
    /// A trap.
    pub trap: Option<Prop>,
    /// An obstacle.
    pub obstacle: Option<Prop>,
}

/// A living hero of the raid party. Every field `None` = not read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DungeonHero {
    /// Hero id (save guid as text).
    pub id: String,
    /// Current HP, whole points.
    pub hp: Option<u32>,
    /// Max HP, whole points (needs class data and gear; may be unread).
    pub max_hp: Option<u32>,
    /// Stress, whole points.
    pub stress: Option<u16>,
}

/// One inventory stack of the raid pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    /// 0-based slot (the HUD slot is `slot + 1`); that it equals the grid
    /// position is unverified (`RaidView::inventory`).
    pub slot: u8,
    /// Item id; `None` = not read.
    pub id: Option<String>,
    /// Stack size; `None` = not read.
    pub amount: Option<u32>,
}

/// Caller table row for a curio (from the install's `curios/` data; every
/// number is `None` until the loader supplies it). Probabilities are in
/// 0..=1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CurioRule {
    /// Chance of a negative outcome when opened by hand.
    pub p_negative_by_hand: Option<f64>,
    /// The provision that improves the outcome (key, holy water, herbs).
    pub item: Option<String>,
    /// Chance of a negative outcome with that provision.
    pub p_negative_with_item: Option<f64>,
    /// Expected-loot hint in `0..=1` units (caller-normalised, >= 0).
    pub loot_hint: Option<f64>,
}

/// Caller table row for a trap.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrapRule {
    /// Chance the party disarms it by hand, 0..=1.
    pub p_disarm: Option<f64>,
}

/// Everything `dungeon` reads besides the [`WorldView`]. Every `Option` is
/// "not read" (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DungeonInput {
    /// Raid `in_battle`.
    pub in_battle: Option<bool>,
    /// Raid `quest_type` (`explore`, `kill_monster`, ...).
    pub quest_type: Option<String>,
    /// The dungeon map.
    pub map: Option<DungeonMap>,
    /// The party position.
    pub here: Option<Position>,
    /// What is on the party's tile.
    pub props: Option<HereProps>,
    /// The living heroes of the party.
    pub party: Option<Vec<DungeonHero>>,
    /// The raid pack.
    pub inventory: Option<Vec<Stack>>,
    /// Curio table by curio id.
    pub curios: Option<BTreeMap<String, CurioRule>>,
    /// Trap table by trap id.
    pub traps: Option<BTreeMap<String, TrapRule>>,
    /// Whether leaving this expedition is allowed (false in the final
    /// dungeon and where the mode locks retreat); the caller knows the
    /// quest and the mode. `None` = not known: no `abandon` is offered.
    pub retreat_allowed: Option<bool>,
}

/// Which stored `knowledge` numbers mean what. **[unverified, M3]**: the
/// only real fixture shows values 1 and 3 and no source says what they
/// mean, so the default config has no map and walking is refused until a
/// caller opts in ([`KnowledgeMap::observed_fixture`] is the explicit,
/// unverified opt-in the dd-app walk planner already uses).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeMap {
    /// Numbers that mean "explored".
    pub explored: BTreeSet<i32>,
    /// Numbers that mean "seen but not entered" (a visible target).
    pub seen: BTreeSet<i32>,
}

impl KnowledgeMap {
    /// 3 = explored, 1 = seen: what `docs/design/dungeon-walk.md` 3 reads
    /// from the one fixture **[unverified, M3]**.
    pub fn observed_fixture() -> Self {
        Self {
            explored: BTreeSet::from([3]),
            seen: BTreeSet::from([1]),
        }
    }

    fn classify(&self, k: i32) -> Option<Known> {
        if self.explored.contains(&k) {
            Some(Known::Explored)
        } else if self.seen.contains(&k) {
            Some(Known::Seen)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    Explored,
    Seen,
}

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

/// Ids and thresholds of the rules. Everything marked **[unverified]** is a
/// placeholder, data not a game rule.
#[derive(Debug, Clone, PartialEq)]
pub struct DungeonRules {
    /// Torch item id (provision table: `torch`).
    pub torch_item: String,
    /// Light a torch adds [wiki, second-hand: +25].
    pub torch_gain: u8,
    /// Use a torch when the light is at or below this [unverified; the
    /// research rule "keep light 50+" is grade likely].
    pub torch_use_at_or_below: u8,
    /// Shovel item id.
    pub shovel_item: String,
    /// Firewood item id [unverified id].
    pub firewood_item: String,
    /// Obstacle cleared by hand costs 20% max HP, 15 stress, 20 light
    /// [wiki]; as a 0..=1 risk term [unverified mapping]. `None`: by hand
    /// is not offered.
    pub obstacle_hand_risk: Option<f64>,
    /// A curio is not opened by hand when its by-hand risk is above this
    /// [unverified].
    pub max_hand_risk: f64,
    /// Camp only when the party need (0..=1) is at least this [unverified].
    pub camp_min_need: f64,
    /// A hero below this HP fraction triggers a retreat [unverified].
    pub retreat_hp_frac: f64,
    /// A hero at or above this stress triggers a retreat [unverified].
    pub retreat_stress: u16,
    /// The boss is entered only when the party need is below this
    /// [unverified].
    pub boss_ready_need: f64,
    /// Risk charged to every step that pushes on while a retreat trigger
    /// holds [unverified placeholder; 2.0 = double a trapped area].
    pub severe_push_risk: f64,
}

impl Default for DungeonRules {
    fn default() -> Self {
        Self {
            torch_item: "torch".into(),
            torch_gain: 25,
            torch_use_at_or_below: 50,
            shovel_item: "shovel".into(),
            firewood_item: "firewood".into(),
            obstacle_hand_risk: None,
            max_hand_risk: 0.25,
            camp_min_need: 0.25,
            retreat_hp_frac: 0.25,
            retreat_stress: 90,
            boss_ready_need: 0.5,
            severe_push_risk: 2.0,
        }
    }
}

const N_TERMS: usize = 8;
const PROGRESS: usize = 0;
const LOOT: usize = 1;
const RISK: usize = 2;
const SUPPLY: usize = 3;
const REST: usize = 4;
const LIGHT: usize = 5;
const FORFEIT: usize = 6;
const PENDING: usize = 7;
/// Sign of each term in the utility.
const SIGNS: [f64; N_TERMS] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];

/// Uncertain weights of the rule utility, one magnitude range per term:
/// progress, loot, risk, supply, rest, light, forfeit, pending. **Placeholders
/// [unverified]**: they decide how the terms trade off, nothing about the
/// game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DungeonWeights {
    /// Magnitude range per term (signs are fixed).
    pub ranges: [Range; N_TERMS],
}

impl DungeonWeights {
    /// Placeholder ranges [unverified].
    pub fn placeholder() -> Self {
        let r = |lo, hi| Range { lo, hi };
        Self {
            ranges: [
                r(0.5, 1.5),
                r(0.2, 1.0),
                r(0.5, 1.5),
                r(0.1, 0.5),
                r(0.5, 1.5),
                r(0.5, 1.5),
                r(0.5, 2.0),
                r(1.0, 3.0),
            ],
        }
    }

    fn draw(&self, rng: &mut Pcg32) -> [f64; N_TERMS] {
        let mut w = [0.0; N_TERMS];
        for (i, r) in self.ranges.iter().enumerate() {
            let u = f64::from(rng.next_u32()) / 4_294_967_296.0;
            w[i] = SIGNS[i] * (r.lo + (r.hi - r.lo) * u);
        }
        w
    }
}

/// Tuning of the ranking (all deterministic in `seed`).
#[derive(Debug, Clone, PartialEq)]
pub struct DungeonConfig {
    /// Uncertain weights.
    pub weights: DungeonWeights,
    /// Weight draws (paired across candidates).
    pub samples: u32,
    /// Bootstrap resamples.
    pub resamples: u32,
    /// Near-tie width of the bootstrap.
    pub eps: f64,
    /// Seed of draws and bootstrap.
    pub seed: u64,
    /// What the stored `knowledge` numbers mean (`None`: walking is
    /// refused, M3).
    pub knowledge: Option<KnowledgeMap>,
    /// Thresholds and ids.
    pub rules: DungeonRules,
}

impl Default for DungeonConfig {
    fn default() -> Self {
        Self {
            weights: DungeonWeights::placeholder(),
            samples: 64,
            resamples: DEFAULT_RESAMPLES,
            eps: 0.0,
            seed: 0x4455_4E47,
            knowledge: None,
            rules: DungeonRules::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

/// Why an entry is there: a closed list, each with a message key
/// (`plan-dungeon-reason-*`, catalog entries belong to dd-ui) and an English
/// default text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Walk toward the nearest unexplored visible area.
    ExploreNearest,
    /// Walk toward the boss room (kill-the-boss quest).
    GoToBoss,
    /// The party is fit and next to the boss room.
    BossReady,
    /// Open the curio with its matching provision.
    CurioWithItem,
    /// Open the curio by hand: its by-hand risk is acceptable.
    CurioByHand,
    /// Disarm the trap by hand before walking on.
    TrapDisarm,
    /// Clear the obstacle with a shovel.
    ObstacleShovel,
    /// Clear the obstacle by hand.
    ObstacleByHand,
    /// The light is low and a torch is in the pack.
    TorchLow,
    /// The party needs rest and camp is possible.
    CampRest,
    /// A hero's HP is below the retreat threshold.
    RetreatHp,
    /// A hero's stress is at the retreat threshold.
    RetreatStress,
    /// No light and no torch.
    RetreatLight,
    /// No food.
    RetreatFood,
    /// Everything on the loot window fits the pack.
    LootAllFits,
    /// The pack is short of room: take the most valuable item first.
    LootBestValue,
}

impl Reason {
    /// Every reason, for exhaustive tests.
    pub const ALL: &'static [Reason] = &[
        Reason::ExploreNearest,
        Reason::GoToBoss,
        Reason::BossReady,
        Reason::CurioWithItem,
        Reason::CurioByHand,
        Reason::TrapDisarm,
        Reason::ObstacleShovel,
        Reason::ObstacleByHand,
        Reason::TorchLow,
        Reason::CampRest,
        Reason::RetreatHp,
        Reason::RetreatStress,
        Reason::RetreatLight,
        Reason::RetreatFood,
        Reason::LootAllFits,
        Reason::LootBestValue,
    ];

    /// Message key and English default text.
    #[rustfmt::skip]
    pub fn message(self) -> (&'static str, &'static str) {
        match self {
            Reason::ExploreNearest => ("plan-dungeon-reason-explore-nearest", "nearest unexplored area"),
            Reason::GoToBoss => ("plan-dungeon-reason-go-to-boss", "on the way to the boss room"),
            Reason::BossReady => ("plan-dungeon-reason-boss-ready", "party fit, next to the boss room"),
            Reason::CurioWithItem => ("plan-dungeon-reason-curio-with-item", "curio opened with its matching item"),
            Reason::CurioByHand => ("plan-dungeon-reason-curio-by-hand", "curio risk by hand is acceptable"),
            Reason::TrapDisarm => ("plan-dungeon-reason-trap-disarm", "disarm the trap first"),
            Reason::ObstacleShovel => ("plan-dungeon-reason-obstacle-shovel", "clear the obstacle with a shovel"),
            Reason::ObstacleByHand => ("plan-dungeon-reason-obstacle-by-hand", "clear the obstacle by hand"),
            Reason::TorchLow => ("plan-dungeon-reason-torch-low", "light is low, torch in pack"),
            Reason::CampRest => ("plan-dungeon-reason-camp-rest", "party needs rest"),
            Reason::RetreatHp => ("plan-dungeon-reason-retreat-hp", "a hero's HP is too low"),
            Reason::RetreatStress => ("plan-dungeon-reason-retreat-stress", "a hero's stress is too high"),
            Reason::RetreatLight => ("plan-dungeon-reason-retreat-light", "no light and no torch"),
            Reason::RetreatFood => ("plan-dungeon-reason-retreat-food", "no food left"),
            Reason::LootAllFits => ("plan-dungeon-reason-loot-all-fits", "everything fits the pack"),
            Reason::LootBestValue => ("plan-dungeon-reason-loot-best-value", "pack is short of room: best value first"),
        }
    }
}

/// The verdict of the retreat rule (economy spec 6.4): `continue | camp |
/// retreat`, from the top entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Keep exploring (walk, interact, use an item, enter the boss).
    Continue,
    /// Make camp.
    Camp,
    /// Leave the dungeon.
    Retreat,
}

/// One entry of the output: the plan entry plus its labels.
#[derive(Debug, Clone, PartialEq)]
pub struct DungeonEntry {
    /// The task (action and click plan).
    pub task: Task,
    /// Whole percent: P(this is the best press now), uncalibrated rule
    /// weights; the entries sum to 100.
    pub percent: u32,
    /// Game id the action targets (area key, curio/trap/obstacle id, item
    /// id); `None` for `camp`, `abandon` and `take_all`.
    pub target: Option<String>,
    /// The rule reason.
    pub reason: Reason,
    /// Always [`SOURCE_LABEL`].
    pub source: &'static str,
    /// Always `true` until calibrated.
    pub uncalibrated: bool,
    /// The ConfirmGate must ask (irreversible kind; unknown kind counts).
    pub needs_confirm: bool,
    /// Whether the action ends the hero's turn: [`ITEM_USE_ENDS_TURN`] for a
    /// `use_item`, `false` for everything else (none of these is a combat
    /// action).
    pub ends_turn: bool,
}

/// The decision with its labels.
#[derive(Debug, Clone, PartialEq)]
pub struct DungeonOutput {
    /// The legalized decision (percents sum to exactly 100).
    pub decision: PlanDecision,
    /// The same entries with labels, best first.
    pub entries: Vec<DungeonEntry>,
    /// Continue, camp or retreat, from the top entry.
    pub verdict: Verdict,
    /// Party need in `0..=1` (worse of HP loss and stress); `None` = the
    /// party's health was not fully read.
    pub need: Option<f64>,
    /// Candidates left out and why.
    pub skipped: Vec<Skipped>,
}

/// Whether the ConfirmGate must ask before this action: everything outside
/// the reversible auto tier (D-083, [`Action::reversible_auto_eligible`]).
/// So `camp` and `use_item` ask, and a `walk` asks unless it carries the
/// `room = "regular"` marker. An action whose kind is not a known
/// [`ActionKind`] asks too (deny by default).
pub fn needs_confirm(action: &Action) -> bool {
    !action.reversible_auto_eligible(Phase::Dungeon)
}

// ---------------------------------------------------------------------------
// Actions and click plans
// ---------------------------------------------------------------------------

/// `walk` to map target `rank` (1..=3); `regular` states the opt-in
/// auto-tier marker (D-083) and is set only when every hazard fact is read
/// and clear.
pub fn walk_action(rank: usize, regular: bool) -> Action {
    let a = Action::new(ActionKind::Walk.name()).with("rank", rank as i64);
    if regular {
        a.with("room", "regular")
    } else {
        a
    }
}

/// `enter_boss` (no parameters: there is one boss door).
pub fn enter_boss_action() -> Action {
    Action::new(ActionKind::EnterBoss.name())
}

/// `interact` with a curio, trap or obstacle (`object`), by hand or with the
/// item in inventory `slot` (0-based).
pub fn interact_action(object: &str, item_slot: Option<u8>) -> Action {
    let a = Action::new(ActionKind::Interact.name()).with("object", object);
    match item_slot {
        Some(s) => a.with("with", "item").with("slot", i64::from(s)),
        None => a.with("with", "hand"),
    }
}

/// `abandon`: the dungeon retreat button.
pub fn abandon_action() -> Action {
    Action::new(ActionKind::Abandon.name())
}

/// `dialog_choice take_all` of the loot window.
pub fn take_all_action() -> Action {
    Action::new(ActionKind::DialogChoice.name()).with("button", "take_all")
}

/// `interact` on one loot item (0-based `slot` of the loot window).
pub fn take_item_action(slot: u8) -> Action {
    Action::new(ActionKind::Interact.name())
        .with("object", "loot")
        .with("with", "item")
        .with("slot", i64::from(slot))
}

fn step(clickable: String, screen: Screen) -> ClickStep {
    ClickStep {
        clickable,
        requires_screen: screen.name().to_string(),
    }
}

fn str_param(a: &Action, k: &str) -> String {
    match a.params.get(k) {
        Some(ParamValue::Str(v)) => v.clone(),
        _ => String::new(),
    }
}

fn int_param(a: &Action, k: &str) -> i64 {
    match a.params.get(k) {
        Some(ParamValue::Int(v)) => *v,
        _ => 0,
    }
}

/// Registry ids by name only (proposals until M-ACT-3..7 are measured).
fn click_plan(a: &Action) -> ClickPlan {
    let d = SCREEN_DUNGEON;
    let steps = match a.typed_kind() {
        Some(ActionKind::Walk) => vec![step(
            format!("dungeon.walk_target.{}", int_param(a, "rank")),
            d,
        )],
        Some(ActionKind::EnterBoss) => vec![step("dungeon.boss_door".into(), d)],
        Some(ActionKind::Interact) => {
            let object = str_param(a, "object");
            if object == "loot" {
                vec![step(
                    format!("loot.item.{}", int_param(a, "slot") + 1),
                    Screen::Popup,
                )]
            } else {
                let mut v = Vec::new();
                if str_param(a, "with") == "item" {
                    v.push(step(
                        format!("dungeon.inventory.{}", int_param(a, "slot") + 1),
                        d,
                    ));
                }
                v.push(step(format!("dungeon.{object}"), d));
                v
            }
        }
        Some(ActionKind::UseItem) => vec![step(
            format!("dungeon.inventory.{}", int_param(a, "slot") + 1),
            d,
        )],
        Some(ActionKind::Camp) => vec![step("dungeon.camp".into(), d)],
        Some(ActionKind::Abandon) => vec![step("dungeon.retreat".into(), d)],
        Some(ActionKind::DialogChoice) => vec![step("loot_take_all".into(), Screen::Popup)],
        _ => Vec::new(),
    };
    ClickPlan { steps }
}

fn task_of(action: Action) -> Task {
    let plan = click_plan(&action);
    Task {
        module: ModuleId::Dungeon,
        action,
        plan,
    }
}

fn is_legal(action: &Action, legal: &[Action]) -> bool {
    !enforce_legal(vec![RankedAction::new(action.clone(), 1.0)], legal).is_empty()
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Cand {
    action: Action,
    target: Option<String>,
    reason: Reason,
    terms: [f64; N_TERMS],
}

fn skip(out: &mut Vec<Skipped>, subject: impl Into<String>, reason: Unresolved) {
    out.push(Skipped {
        subject: subject.into(),
        reason,
    });
}

/// A probability in `0..=1`, or `None`.
fn unit(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
}

/// Party health summary.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Health {
    /// Worse of mean HP loss and mean stress fraction, 0..=1.
    need: f64,
    min_hp_frac: f64,
    max_stress: u16,
}

/// `Err` names the first unread field.
fn health(party: &[DungeonHero]) -> Result<Health, &'static str> {
    if party.is_empty() {
        return Err("party");
    }
    let (mut hp_sum, mut stress_sum, mut min_frac, mut max_stress) = (0.0, 0.0, 1.0f64, 0u16);
    for h in party {
        let hp = h.hp.ok_or("hero_hp")?;
        let max = h.max_hp.ok_or("hero_max_hp")?;
        let stress = h.stress.ok_or("hero_stress")?;
        if max == 0 || hp > max {
            return Err("hero_max_hp");
        }
        let frac = f64::from(hp) / f64::from(max);
        hp_sum += frac;
        min_frac = min_frac.min(frac);
        stress_sum += (f64::from(stress) / 100.0).min(1.0);
        max_stress = max_stress.max(stress);
    }
    let n = party.len() as f64;
    Ok(Health {
        need: (1.0 - hp_sum / n).max(stress_sum / n).clamp(0.0, 1.0),
        min_hp_frac: min_frac,
        max_stress,
    })
}

/// The name an unreadable pack stack carries in a refusal.
const UNREAD_STACK: &str = "inventory_stack";

/// Looks for a stack of `id` in the pack. `Ok(Some)` = a stack with a
/// positive amount; `Ok(None)` = every stack is read and none holds `id`;
/// `Err` = a stack with an unread id, or an `id` stack with an unread amount,
/// could hide it (rule 3: not "no item").
fn stack_state<'a>(inv: &'a [Stack], id: &str) -> Result<Option<&'a Stack>, &'static str> {
    let mut unread = false;
    for s in inv {
        match (s.id.as_deref(), s.amount) {
            (Some(i), Some(a)) if i == id && a > 0 => return Ok(Some(s)),
            (Some(i), None) if i == id => unread = true,
            (None, _) => unread = true,
            _ => {}
        }
    }
    if unread { Err(UNREAD_STACK) } else { Ok(None) }
}

fn area_of(map: &DungeonMap, id: i32) -> Option<&MapArea> {
    map.areas.iter().find(|a| a.id == id)
}

/// Path costs by Dijkstra over visible areas (cost of a step = tiles of the
/// area entered). `blocked` areas are reached but not expanded (never routed through). An unread tile
/// count is a refusal, never a default.
fn dijkstra_from(
    map: &DungeonMap,
    start: i32,
    blocked: &[i32],
    visible: &dyn Fn(&MapArea) -> bool,
) -> Result<BTreeMap<i32, u32>, &'static str> {
    let mut dist: BTreeMap<i32, u32> = BTreeMap::new();
    let mut done: BTreeSet<i32> = BTreeSet::new();
    dist.insert(start, 0);
    loop {
        let next = dist
            .iter()
            .filter(|(id, _)| !done.contains(*id))
            .min_by_key(|(id, d)| (**d, **id))
            .map(|(id, d)| (*id, *d));
        let Some((cur, d)) = next else { break };
        done.insert(cur);
        if blocked.contains(&cur) && cur != start {
            continue;
        }
        let Some(a) = area_of(map, cur) else { continue };
        for &n in &a.neighbors {
            let Some(na) = area_of(map, n) else { continue };
            if !visible(na) {
                continue;
            }
            let t = na.tiles.ok_or("area_tiles")?;
            let nd = d.saturating_add(t);
            if dist.get(&n).is_none_or(|old| nd < *old) {
                dist.insert(n, nd);
            }
        }
    }
    Ok(dist)
}

struct Ctx<'a> {
    world: &'a WorldView,
    input: &'a DungeonInput,
    cfg: &'a DungeonConfig,
    map: &'a DungeonMap,
    here: &'a MapArea,
    health: Result<Health, &'static str>,
}

impl Ctx<'_> {
    fn rules(&self) -> &DungeonRules {
        &self.cfg.rules
    }
}

/// The first retreat trigger, if any (health, light, food).
fn retreat_trigger(c: &Ctx<'_>) -> Option<Reason> {
    let r = c.rules();
    if let Ok(h) = &c.health {
        if h.min_hp_frac < r.retreat_hp_frac {
            return Some(Reason::RetreatHp);
        }
        if h.max_stress >= r.retreat_stress {
            return Some(Reason::RetreatStress);
        }
    }
    if c.world.torch == Some(0)
        && c.input
            .inventory
            .as_ref()
            .is_some_and(|inv| matches!(stack_state(inv, &r.torch_item), Ok(None)))
    {
        return Some(Reason::RetreatLight);
    }
    if c.world.food == Some(0) {
        return Some(Reason::RetreatFood);
    }
    None
}

/// Whether "the light is out and no torch is left" cannot be decided: the
/// torch is at 0 and the pack (or one of its stacks) is unread. Names the
/// unread input.
fn light_unknown(c: &Ctx<'_>) -> Option<&'static str> {
    if c.world.torch != Some(0) {
        return None;
    }
    match c.input.inventory.as_deref() {
        None => Some("inventory"),
        Some(inv) => stack_state(inv, &c.rules().torch_item).err(),
    }
}

/// Walk and enter-boss candidates.
fn walk_candidates(
    c: &Ctx<'_>,
    pending: bool,
    torch_fix: Option<u8>,
    out: &mut Vec<Cand>,
    skipped: &mut Vec<Skipped>,
) {
    let Some(km) = c.cfg.knowledge.as_ref() else {
        skip(
            skipped,
            "walk",
            Unresolved::Unsupported("area knowledge numbers not mapped (M3)"),
        );
        return;
    };
    let Some(quest) = c.input.quest_type.as_deref() else {
        skip(skipped, "walk", Unresolved::MissingInput("quest_type"));
        return;
    };
    // Visible = knowledge mapped as explored or seen; an unread or unmapped
    // number is "not visible" (never routed through).
    let known = |a: &MapArea| a.knowledge.and_then(|k| km.classify(k));
    let visible = |a: &MapArea| known(a).is_some();
    let final_id = c.map.final_room.id();
    let final_room = final_id.and_then(|f| area_of(c.map, f));
    let boss_quest = quest == "kill_monster";

    // The boss door: only from a neighbour of the boss room, only when fit.
    let mut boss_step: Option<i32> = None;
    if let (true, Some(f)) = (boss_quest, final_room)
        && c.here.neighbors.contains(&f.id)
        && visible(f)
    {
        boss_step = Some(f.id);
        match &c.health {
            Err(n) => skip(skipped, "enter_boss", Unresolved::MissingInput(n)),
            Ok(h) if h.need >= c.rules().boss_ready_need => skip(
                skipped,
                "enter_boss",
                Unresolved::Pending("party not ready for the boss"),
            ),
            Ok(h) => {
                let mut t = [0.0; N_TERMS];
                t[PROGRESS] = 1.0;
                t[RISK] = h.need;
                out.push(Cand {
                    action: enter_boss_action(),
                    target: Some(f.name.clone()),
                    reason: Reason::BossReady,
                    terms: t,
                });
            }
        }
    }

    // Target: the boss room (kill quest, visible) else the nearest
    // unexplored visible area.
    // The boss room is never routed through: it is entered only by `enter_boss`.
    let fwd = match dijkstra_from(c.map, c.here.id, final_id.as_slice(), &visible) {
        Ok(d) => d,
        Err(n) => {
            skip(skipped, "walk", Unresolved::MissingInput(n));
            return;
        }
    };
    let target: Option<&MapArea> = match (boss_quest, final_room) {
        (true, Some(f)) if visible(f) => Some(f),
        _ => c
            .map
            .areas
            .iter()
            .filter(|a| a.id != c.here.id && Some(a.id) != final_id)
            .filter(|a| known(a) == Some(Known::Seen))
            .filter(|a| fwd.contains_key(&a.id))
            .min_by_key(|a| (fwd[&a.id], a.kind != Some(AreaKind::Room), a.id)),
    };
    let Some(target) = target else {
        skip(
            skipped,
            "walk",
            Unresolved::Pending("no unexplored visible area to walk to"),
        );
        return;
    };
    if target.id == c.here.id {
        skip(
            skipped,
            "walk",
            Unresolved::Pending("the party stands in the target room"),
        );
        return;
    }
    let blocked: Vec<i32> = std::iter::once(c.here.id).chain(final_id).collect();
    let rev = match dijkstra_from(c.map, target.id, &blocked, &visible) {
        Ok(d) => d,
        Err(n) => {
            skip(skipped, "walk", Unresolved::MissingInput(n));
            return;
        }
    };
    let Some(target_tiles) = target.tiles else {
        skip(skipped, "walk", Unresolved::MissingInput("area_tiles"));
        return;
    };
    // Cost of going first to neighbour n: `rev[n]` already holds the tiles of
    // n and of every area up to (not including) the target, so the true
    // route cost is `rev[n] + tiles(target)`; n's tiles are not added again.
    let mut cands: Vec<(u32, &MapArea)> = Vec::new();
    for &nid in &c.here.neighbors {
        let Some(n) = area_of(c.map, nid) else {
            continue;
        };
        // A walk never targets the boss room (any quest string): that door
        // opens only through `enter_boss`.
        if !visible(n) || Some(nid) == final_id || nid == c.here.id {
            continue;
        }
        let Some(&rest) = rev.get(&nid) else { continue };
        cands.push((rest.saturating_add(target_tiles), n));
    }
    if cands.is_empty() {
        if boss_step.is_none() {
            skip(
                skipped,
                "walk",
                Unresolved::Pending("no visible neighbour leads to the target"),
            );
        }
        return;
    }
    cands.sort_by_key(|(cost, a)| (*cost, a.id));
    if cands.len() > MAX_WALK_RANK {
        for (_, a) in &cands[MAX_WALK_RANK..] {
            skip(
                skipped,
                format!("walk:{}", a.name),
                Unresolved::Unsupported("more than three walk targets (rank 1..=3 only)"),
            );
        }
        cands.truncate(MAX_WALK_RANK);
    }
    let best = f64::from(cands[0].0.max(1));
    // The marker needs the boss-room fact read: an unread final room, or a
    // boss quest that names none, withholds it (fail closed).
    let final_known = match c.map.final_room {
        FinalRoom::Unread => false,
        FinalRoom::NoBossRoom => !boss_quest,
        FinalRoom::Room(_) => final_room.is_some(),
    };
    let near_final = final_id.is_some_and(|f| f == c.here.id || c.here.neighbors.contains(&f));
    let props_clear = c.input.props.as_ref().is_some_and(|p| {
        p.curio == Some(Prop::Absent)
            && p.trap == Some(Prop::Absent)
            && p.obstacle == Some(Prop::Absent)
    });
    let need = c.health.as_ref().ok().map(|h| h.need);
    let severe = retreat_trigger(c).is_some();
    if need.is_none() {
        skip(
            skipped,
            "walk:rest",
            Unresolved::Pending("rest term omitted: health unread"),
        );
    }
    // The opt-in marker also needs the retreat triggers decidable and clear:
    // no active trigger, no unread torch stack or pack behind a dark torch,
    // and torch and food themselves read.
    let retreat_clear =
        !severe && light_unknown(c).is_none() && c.world.torch.is_some() && c.world.food.is_some();
    let to_boss = Some(target.id) == final_id;
    for (k, (cost, a)) in cands.iter().enumerate() {
        let mut t = [0.0; N_TERMS];
        t[PROGRESS] = best / f64::from((*cost).max(1));
        t[RISK] = f64::from(u8::from(a.trap_present == Some(true)))
            + if severe {
                c.rules().severe_push_risk
            } else {
                0.0
            };
        // The rest term is the same for every walk, so leaving it out when
        // the health is unread changes no walk ranking; it is not a guessed
        // value (no default need is assumed). Against the non-walk
        // candidates an omitted term equals need = 0 (no rest pressure on the
        // walks); the skipped list says so ("rest term omitted: health
        // unread").
        if let Some(n) = need {
            t[REST] = -n;
        }
        t[PENDING] = f64::from(u8::from(pending));
        if let Some(torch) = torch_fix {
            t[LIGHT] = -(1.0 - f64::from(torch) / 100.0);
        }
        let regular = c.health.is_ok()
            && retreat_clear
            && props_clear
            && final_known
            && a.trap_present == Some(false)
            && !near_final
            && Some(a.id) != final_id;
        out.push(Cand {
            action: walk_action(k + 1, regular),
            target: Some(a.name.clone()),
            reason: if to_boss {
                Reason::GoToBoss
            } else {
                Reason::ExploreNearest
            },
            terms: t,
        });
    }
}

/// Interaction candidates on the party's tile (curio, trap, obstacle).
fn interact_candidates(c: &Ctx<'_>, out: &mut Vec<Cand>, skipped: &mut Vec<Skipped>) {
    let Some(props) = c.input.props.as_ref() else {
        skip(skipped, "props", Unresolved::MissingInput("here_props"));
        return;
    };
    let inv = c.input.inventory.as_deref();
    // ---- curio / chest
    match &props.curio {
        None => skip(skipped, "curio", Unresolved::MissingInput("here_curio")),
        Some(Prop::Absent) => {}
        Some(Prop::Unidentified) => skip(
            skipped,
            "curio",
            Unresolved::Unsupported("curio id not resolved from its name hash"),
        ),
        Some(Prop::Present(id)) => curio_candidates(c, id, inv, out, skipped),
    }
    // ---- trap
    match &props.trap {
        None => skip(skipped, "trap", Unresolved::MissingInput("here_trap")),
        Some(Prop::Absent) => {}
        Some(Prop::Unidentified) => skip(
            skipped,
            "trap",
            Unresolved::Unsupported("trap id not resolved from its name hash"),
        ),
        Some(Prop::Present(id)) => match c.input.traps.as_ref() {
            None => skip(
                skipped,
                format!("trap:{id}"),
                Unresolved::MissingData(OocDomain::Traps),
            ),
            Some(table) => match table.get(id).and_then(|r| unit(r.p_disarm)) {
                None => skip(
                    skipped,
                    format!("trap:{id}"),
                    Unresolved::MissingInput("trap_p_disarm"),
                ),
                Some(p) => {
                    let mut t = [0.0; N_TERMS];
                    t[RISK] = 1.0 - p;
                    out.push(Cand {
                        action: interact_action("trap", None),
                        target: Some(id.clone()),
                        reason: Reason::TrapDisarm,
                        terms: t,
                    });
                }
            },
        },
    }
    // ---- obstacle
    match &props.obstacle {
        None => skip(
            skipped,
            "obstacle",
            Unresolved::MissingInput("here_obstacle"),
        ),
        Some(Prop::Absent) => {}
        Some(p @ (Prop::Present(_) | Prop::Unidentified)) => {
            let id = match p {
                Prop::Present(id) => id.clone(),
                _ => "unidentified".to_string(),
            };
            let mut has_shovel = false;
            let mut shovel_unread: Option<&'static str> = None;
            match inv {
                None => {
                    shovel_unread = Some("inventory");
                    skip(
                        skipped,
                        format!("obstacle:{id}/shovel"),
                        Unresolved::MissingInput("inventory"),
                    );
                }
                Some(inv) => match stack_state(inv, &c.rules().shovel_item) {
                    Err(n) => {
                        shovel_unread = Some(n);
                        skip(
                            skipped,
                            format!("obstacle:{id}/shovel"),
                            Unresolved::MissingInput(n),
                        );
                    }
                    Ok(None) => {}
                    Ok(Some(s)) => {
                        has_shovel = true;
                        let mut t = [0.0; N_TERMS];
                        t[PROGRESS] = 1.0;
                        t[SUPPLY] = 1.0;
                        out.push(Cand {
                            action: interact_action("obstacle", Some(s.slot)),
                            target: Some(id.clone()),
                            reason: Reason::ObstacleShovel,
                            terms: t,
                        });
                    }
                },
            }
            match unit(c.rules().obstacle_hand_risk) {
                // Research rule 11 [confirmed in the wiki, second-hand]: use
                // a shovel when one is owned; by hand costs HP, stress and
                // light.
                // Whether a shovel is owned is unknown: no by-hand guess.
                _ if shovel_unread.is_some() => skip(
                    skipped,
                    format!("obstacle:{id}/hand"),
                    Unresolved::MissingInput(shovel_unread.unwrap_or(UNREAD_STACK)),
                ),
                _ if has_shovel => skip(
                    skipped,
                    format!("obstacle:{id}/hand"),
                    Unresolved::Pending("a shovel is owned: use it"),
                ),
                None => skip(
                    skipped,
                    format!("obstacle:{id}/hand"),
                    Unresolved::MissingInput("obstacle_hand_risk"),
                ),
                Some(r) => {
                    let mut t = [0.0; N_TERMS];
                    t[PROGRESS] = 1.0;
                    t[RISK] = r;
                    out.push(Cand {
                        action: interact_action("obstacle", None),
                        target: Some(id),
                        reason: Reason::ObstacleByHand,
                        terms: t,
                    });
                }
            }
        }
    }
}

fn curio_candidates(
    c: &Ctx<'_>,
    id: &str,
    inv: Option<&[Stack]>,
    out: &mut Vec<Cand>,
    skipped: &mut Vec<Skipped>,
) {
    let Some(rule) = c.input.curios.as_ref().and_then(|t| t.get(id)) else {
        skip(
            skipped,
            format!("curio:{id}"),
            Unresolved::MissingData(OocDomain::Curios),
        );
        return;
    };
    let Some(loot) = rule.loot_hint.filter(|l| l.is_finite() && *l >= 0.0) else {
        skip(
            skipped,
            format!("curio:{id}"),
            Unresolved::MissingInput("curio_loot_hint"),
        );
        return;
    };
    // With the matching provision.
    if let (Some(item), Some(p)) = (rule.item.as_deref(), unit(rule.p_negative_with_item)) {
        match inv {
            None => skip(
                skipped,
                format!("curio:{id}/item"),
                Unresolved::MissingInput("inventory"),
            ),
            Some(inv) => match stack_state(inv, item) {
                Err(n) => skip(
                    skipped,
                    format!("curio:{id}/item"),
                    Unresolved::MissingInput(n),
                ),
                Ok(None) => {}
                Ok(Some(s)) => {
                    let mut t = [0.0; N_TERMS];
                    t[LOOT] = loot;
                    t[RISK] = p;
                    t[SUPPLY] = 1.0;
                    out.push(Cand {
                        action: interact_action("curio", Some(s.slot)),
                        target: Some(id.to_string()),
                        reason: Reason::CurioWithItem,
                        terms: t,
                    });
                }
            },
        }
    }
    // By hand, only when the risk is acceptable (hazard-aware).
    match unit(rule.p_negative_by_hand) {
        None => skip(
            skipped,
            format!("curio:{id}/hand"),
            Unresolved::MissingInput("curio_p_negative"),
        ),
        Some(p) if p > c.rules().max_hand_risk => skip(
            skipped,
            format!("curio:{id}/hand"),
            Unresolved::Unsupported("curio too risky by hand"),
        ),
        Some(p) => {
            let mut t = [0.0; N_TERMS];
            t[LOOT] = loot;
            t[RISK] = p;
            out.push(Cand {
                action: interact_action("curio", None),
                target: Some(id.to_string()),
                reason: Reason::CurioByHand,
                terms: t,
            });
        }
    }
}

fn camp_candidate(
    c: &Ctx<'_>,
    need: f64,
    out: &mut Vec<Cand>,
    skipped: &mut Vec<Skipped>,
    legal: Option<&[Action]>,
) {
    let r = c.rules();
    let Some(inv) = c.input.inventory.as_deref() else {
        skip(skipped, "camp", Unresolved::MissingInput("inventory"));
        return;
    };
    // A stack with an unread id or amount could be firewood: not "none".
    let mut firewood = 0u32;
    for s in inv {
        match (s.id.as_deref(), s.amount) {
            (Some(i), Some(a)) if i == r.firewood_item => firewood = firewood.saturating_add(a),
            (Some(i), None) if i == r.firewood_item => {
                skip(skipped, "camp", Unresolved::MissingInput("firewood"));
                return;
            }
            (None, _) => {
                skip(skipped, "camp", Unresolved::MissingInput(UNREAD_STACK));
                return;
            }
            _ => {}
        }
    }
    let camp_in = CampInput {
        in_entrance_room: c.map.entrance.map(|e| e == c.here.id),
        firewood: Some(firewood),
        ..CampInput::default()
    };
    // The camp module's own gate (raid, entrance room, firewood, legality).
    // Without a caller legal list the action is assumed legal here and the
    // final `legalize` decides.
    let probe = [crate::camp::camp_action()];
    match make_camp_task(c.world, &camp_in, legal.unwrap_or(&probe)) {
        Err(e) => skip(skipped, "camp", e),
        Ok(task) => {
            let mut t = [0.0; N_TERMS];
            t[REST] = need;
            t[SUPPLY] = 1.0;
            out.push(Cand {
                action: task.action,
                target: None,
                reason: Reason::CampRest,
                terms: t,
            });
        }
    }
}

/// World-level gate (the S0 stub's, kept): a raid is under way, the map,
/// torchlight and data tables are read.
fn world_gate(world: &WorldView) -> Resolved<()> {
    if world.raid_active == Some(false) {
        return Err(Unresolved::WrongPhase("no raid under way"));
    }
    for (name, present) in [
        ("raid_active", world.raid_active.is_some()),
        ("map_rooms_known", world.map_rooms_known.is_some()),
        ("torch", world.torch.is_some()),
    ] {
        if !present {
            return Err(Unresolved::MissingInput(name));
        }
    }
    let loaded = world
        .data_loaded
        .as_ref()
        .ok_or(Unresolved::MissingInput("data_loaded"))?;
    if let Some(d) = REQUIRED_DATA.iter().find(|d| !loaded.contains(d)) {
        return Err(Unresolved::MissingData(*d));
    }
    Ok(())
}

/// Not in a battle: the combat Brain owns fights.
fn battle_gate(input: &DungeonInput) -> Resolved<()> {
    match input.in_battle {
        None => Err(Unresolved::MissingInput("in_battle")),
        Some(true) => Err(Unresolved::WrongPhase(
            "a battle is running: the combat Brain decides",
        )),
        Some(false) => Ok(()),
    }
}

fn candidates(
    world: &WorldView,
    input: &DungeonInput,
    cfg: &DungeonConfig,
    skipped: &mut Vec<Skipped>,
    legal: Option<&[Action]>,
) -> Resolved<(Vec<Cand>, Option<f64>)> {
    world_gate(world)?;
    battle_gate(input)?;
    let map = input.map.as_ref().ok_or(Unresolved::MissingInput("map"))?;
    let pos = input.here.ok_or(Unresolved::MissingInput("here"))?;
    let here = area_of(map, pos.area).ok_or(Unresolved::MissingInput("here_in_map"))?;
    let c = Ctx {
        world,
        input,
        cfg,
        map,
        here,
        health: input.party.as_deref().map_or(Err("party"), health),
    };
    let r = c.rules();
    let torch = world.torch.ok_or(Unresolved::MissingInput("torch"))?;
    let mut out: Vec<Cand> = Vec::new();

    // Interactions here first: they make a walk "pending".
    interact_candidates(&c, &mut out, skipped);
    let pending = !out.is_empty();

    // Torch.
    let mut torch_fix: Option<u8> = None;
    if torch <= r.torch_use_at_or_below {
        match input.inventory.as_deref() {
            None => skip(skipped, "torch", Unresolved::MissingInput("inventory")),
            Some(inv) => match stack_state(inv, &r.torch_item) {
                Err(n) => skip(skipped, "torch", Unresolved::MissingInput(n)),
                Ok(None) => skip(
                    skipped,
                    "torch",
                    Unresolved::Pending("no torch in the pack"),
                ),
                Ok(Some(_)) if u16::from(torch) + u16::from(r.torch_gain) > TORCH_MAX => skip(
                    skipped,
                    "torch",
                    Unresolved::Pending("a torch would be partly wasted"),
                ),
                Ok(Some(s)) => {
                    let mut t = [0.0; N_TERMS];
                    t[LIGHT] = 1.0 - f64::from(torch) / 100.0;
                    t[SUPPLY] = 1.0;
                    torch_fix = Some(torch);
                    out.push(Cand {
                        action: Action::use_item(&r.torch_item, s.slot),
                        target: Some(r.torch_item.clone()),
                        reason: Reason::TorchLow,
                        terms: t,
                    });
                }
            },
        }
    }

    // Camp (gate shared with the camp module) and retreat.
    let need = c.health.as_ref().ok().map(|h| h.need);
    let health_unread = c.health.as_ref().err().copied().unwrap_or("party");
    match need {
        None => skip(skipped, "camp", Unresolved::MissingInput(health_unread)),
        Some(need) if need < r.camp_min_need => {
            skip(skipped, "camp", Unresolved::Pending("no need to camp"));
        }
        Some(need) => camp_candidate(&c, need, &mut out, skipped, legal),
    }
    match (retreat_trigger(&c), input.retreat_allowed) {
        // The light and food triggers need no health read, so a retreat can
        // be offered while the HP of the party is unread.
        (Some(_), None) => skip(
            skipped,
            "abandon",
            Unresolved::MissingInput("retreat_allowed"),
        ),
        (Some(_), Some(false)) => skip(
            skipped,
            "abandon",
            Unresolved::WrongPhase("retreat not allowed in this expedition"),
        ),
        (Some(reason), Some(true)) => {
            let mut t = [0.0; N_TERMS];
            t[REST] = 1.0;
            t[FORFEIT] = 1.0;
            out.push(Cand {
                action: abandon_action(),
                target: None,
                reason,
                terms: t,
            });
        }
        (None, _) => match (light_unknown(&c), need) {
            // The light may be out for good: name the unread pack input.
            (Some(n), _) => skip(skipped, "abandon", Unresolved::MissingInput(n)),
            (None, None) => skip(skipped, "abandon", Unresolved::MissingInput(health_unread)),
            (None, Some(_)) => {}
        },
    }

    // Walking and the boss door.
    walk_candidates(&c, pending, torch_fix, &mut out, skipped);
    Ok((out, need))
}

// ---------------------------------------------------------------------------
// The decision
// ---------------------------------------------------------------------------

fn dot(w: &[f64; N_TERMS], t: &[f64; N_TERMS]) -> f64 {
    w.iter().zip(t).map(|(a, b)| a * b).sum()
}

/// Splits one unit of probability over `cands` by the paired bootstrap over
/// weight draws.
fn split(cands: &[Cand], cfg: &DungeonConfig) -> Resolved<Vec<f64>> {
    if cfg.samples == 0 {
        return Err(Unresolved::BadWeights);
    }
    let draws: Vec<[f64; N_TERMS]> = (0..cfg.samples)
        .map(|k| cfg.weights.draw(&mut Pcg32::new(cfg.seed, u64::from(k))))
        .collect();
    let utils: Vec<Vec<f64>> = cands
        .iter()
        .map(|c| draws.iter().map(|w| dot(w, &c.terms)).collect())
        .collect();
    rank_by_paired_utilities(&utils, cfg.eps, cfg.resamples, cfg.seed)
        .map(|r| r.p)
        .ok_or(Unresolved::BadWeights)
}

/// The most informative reason when every candidate was left out: an unread
/// input or table first, then an unsupported mechanic, a wrong phase, then
/// the walk's own "nothing to walk to", then any other.
fn refusal(skipped: &[Skipped]) -> Unresolved {
    let class = |s: &Skipped| match s.reason {
        Unresolved::MissingInput(_) | Unresolved::MissingData(_) => 0,
        Unresolved::Unsupported(_) => 1,
        Unresolved::WrongPhase(_) => 2,
        _ if s.subject == "walk" => 3,
        _ => 4,
    };
    skipped
        .iter()
        .min_by_key(|s| class(s))
        .map_or(Unresolved::Pending("nothing to do"), |s| s.reason)
}

/// The rule-phase dungeon decision.
///
/// Errors (all "n/a", no click): a missing world field, data table or input
/// (named), a running battle, no raid, and, when every candidate was left
/// out, the first reason in [`DungeonOutput::skipped`];
/// [`Unresolved::NoLegalAction`] when `legal` holds none of the candidates.
pub fn plan(
    world: &WorldView,
    input: &DungeonInput,
    config: &DungeonConfig,
    legal: &[Action],
) -> Resolved<DungeonOutput> {
    let mut skipped = Vec::new();
    let (cands, need) = candidates(world, input, config, &mut skipped, Some(legal))?;
    if cands.is_empty() {
        return Err(refusal(&skipped));
    }
    let cands: Vec<Cand> = cands
        .into_iter()
        .filter(|c| is_legal(&c.action, legal))
        .collect();
    if cands.is_empty() {
        return Err(Unresolved::NoLegalAction);
    }
    let p = split(&cands, config)?;
    let tasks: Vec<(Task, f64)> = cands
        .iter()
        .zip(&p)
        .map(|(c, p)| (task_of(c.action.clone()), *p))
        .collect();
    let decision = legalize(PlanDecision::from_weights(tasks)?, legal)?;
    let entries: Vec<DungeonEntry> = decision
        .entries()
        .iter()
        .filter_map(|e| {
            let c = cands.iter().find(|c| c.action == e.task.action)?;
            Some(DungeonEntry {
                task: e.task.clone(),
                percent: e.percent,
                target: c.target.clone(),
                reason: c.reason,
                source: SOURCE_LABEL,
                uncalibrated: true,
                needs_confirm: needs_confirm(&e.task.action),
                ends_turn: e.task.action.typed_kind() == Some(ActionKind::UseItem)
                    && ITEM_USE_ENDS_TURN,
            })
        })
        .collect();
    let verdict = match entries.first().and_then(|e| e.task.action.typed_kind()) {
        Some(ActionKind::Abandon) => Verdict::Retreat,
        Some(ActionKind::Camp) => Verdict::Camp,
        _ => Verdict::Continue,
    };
    Ok(DungeonOutput {
        decision,
        entries,
        verdict,
        need,
        skipped,
    })
}

/// The `dungeon` module. Holds its input snapshot; `None` = nothing read
/// yet.
#[derive(Debug, Clone, Default)]
pub struct Dungeon {
    /// What the live reader obtained.
    pub input: Option<DungeonInput>,
    /// Ranking configuration.
    pub config: DungeonConfig,
}

impl Dungeon {
    /// A module over one input snapshot.
    pub fn new(input: DungeonInput, config: DungeonConfig) -> Self {
        Self {
            input: Some(input),
            config,
        }
    }

    /// The labelled output (the trait method returns only the decision).
    pub fn rank_labelled(&self, world: &WorldView, legal: &[Action]) -> Resolved<DungeonOutput> {
        world_gate(world)?;
        let input = self
            .input
            .as_ref()
            .ok_or(Unresolved::MissingInput("dungeon_input"))?;
        plan(world, input, &self.config, legal)
    }

    /// Every action the live state supports (before any legal list). Test
    /// support only: a real caller's `legal` must come from
    /// `StateSource::legal_actions`, never from the module that is being
    /// filtered; `rank` still filters through `enforce_legal`. Errors like
    /// [`plan`].
    #[cfg(test)]
    pub(crate) fn candidate_actions(&self, world: &WorldView) -> Resolved<Vec<Action>> {
        world_gate(world)?;
        let input = self
            .input
            .as_ref()
            .ok_or(Unresolved::MissingInput("dungeon_input"))?;
        let mut skipped = Vec::new();
        let (cands, _) = candidates(world, input, &self.config, &mut skipped, None)?;
        if cands.is_empty() {
            return Err(refusal(&skipped));
        }
        Ok(cands.into_iter().map(|c| c.action).collect())
    }
}

impl PlanModule for Dungeon {
    fn id(&self) -> ModuleId {
        ModuleId::Dungeon
    }

    fn rank(&self, world: &WorldView, legal: &[Action]) -> Resolved<PlanDecision> {
        self.rank_labelled(world, legal).map(|o| o.decision)
    }
}

// ---------------------------------------------------------------------------
// Loot window
// ---------------------------------------------------------------------------

/// One item of the loot window.
#[derive(Debug, Clone, PartialEq)]
pub struct LootItem {
    /// 0-based position in the loot window (`loot.item` n is `slot + 1`).
    pub slot: u8,
    /// Item id (game id).
    pub id: String,
    /// Value in caller units (>= 0, finite); `None` = not known.
    pub value: Option<f64>,
}

/// What the loot window and the pack showed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LootInput {
    /// The items on offer.
    pub items: Option<Vec<LootItem>>,
    /// Free pack slots, one per stack [unverified: stack sizes decide].
    pub free_slots: Option<u32>,
}

/// The loot-window decision.
#[derive(Debug, Clone, PartialEq)]
pub struct LootOutput {
    /// The legalized decision (percents sum to 100).
    pub decision: PlanDecision,
    /// Labelled entries, best first.
    pub entries: Vec<DungeonEntry>,
}

/// Take everything when it fits (and `take_all` is legal); otherwise the
/// best-valued legal item first (the
/// best items share the whole 100, the others stay at 0: a rule, not a
/// chance). Discarding to make room is not decided (the actuator does not
/// map `discard_item`). An unread value or room count is `Unresolved`,
/// nothing is clicked.
pub fn decide_loot(input: &LootInput, legal: &[Action]) -> Resolved<LootOutput> {
    let items = input
        .items
        .as_ref()
        .ok_or(Unresolved::MissingInput("loot_items"))?;
    let free = input
        .free_slots
        .ok_or(Unresolved::MissingInput("free_slots"))?;
    if items.is_empty() {
        return Err(Unresolved::Pending("the loot window is empty"));
    }
    let mut seen = BTreeSet::new();
    if !items.iter().all(|i| seen.insert(i.slot)) {
        return Err(Unresolved::Pending("loot slots are not unique"));
    }
    let mut tasks: Vec<(Task, f64)> = Vec::new();
    let mut meta: Vec<(Action, Option<String>, Reason)> = Vec::new();
    if items.len() as u64 <= u64::from(free) && is_legal(&take_all_action(), legal) {
        let a = take_all_action();
        meta.push((a.clone(), None, Reason::LootAllFits));
        tasks.push((task_of(a), 1.0));
    } else {
        // The best is chosen among the items that can legally be taken: a
        // more valuable item the game does not offer must not take the whole
        // 100 and leave nothing after `enforce_legal`.
        let takeable: Vec<&LootItem> = items
            .iter()
            .filter(|i| is_legal(&take_item_action(i.slot), legal))
            .collect();
        if takeable.is_empty() {
            return Err(Unresolved::NoLegalAction);
        }
        let mut best = f64::NEG_INFINITY;
        for i in &takeable {
            let v = i
                .value
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or(Unresolved::MissingInput("loot_value"))?;
            best = best.max(v);
        }
        for i in takeable {
            let a = take_item_action(i.slot);
            let w = if i.value == Some(best) { 1.0 } else { 0.0 };
            meta.push((a.clone(), Some(i.id.clone()), Reason::LootBestValue));
            tasks.push((task_of(a), w));
        }
    }
    let decision = legalize(PlanDecision::from_weights(tasks)?, legal)?;
    let entries = decision
        .entries()
        .iter()
        .filter_map(|e| {
            let (_, target, reason) = meta.iter().find(|(a, _, _)| *a == e.task.action)?;
            Some(DungeonEntry {
                task: e.task.clone(),
                percent: e.percent,
                target: target.clone(),
                reason: *reason,
                source: SOURCE_LABEL,
                uncalibrated: true,
                needs_confirm: needs_confirm(&e.task.action),
                ends_turn: false,
            })
        })
        .collect();
    Ok(LootOutput { decision, entries })
}

#[cfg(test)]
pub(crate) mod tests;
