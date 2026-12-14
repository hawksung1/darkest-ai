//! Reward-model types and pure value functions (economy play, spec
//! `docs/spec/economy-play.md` section 6, work item EC3).
//!
//! What this module is: the *shape* of the economy objective. Objective
//! weights ([`PlanWeights`]), value tables ([`ValueTables`]), the closed list
//! of "n/a" reasons ([`Reason`]) and two pure functions,
//! [`expedition_value`] and [`retreat_decision`]. Nothing here is wired to a
//! planner module, the router, the HUD or any click path (that is EC4 and
//! later), and nothing does I/O or draws random numbers, so the same inputs
//! always give the same output (tests assert it).
//!
//! Rules this module keeps:
//! - **Rule 3 (no guessed state)**: every numeric field of every value table
//!   and every state input is an `Option`. `None` means "not read / not
//!   measured", never zero. A function that needs a `None` field answers
//!   `Err(`[`Unavailable`]`(reason))` and names the field; it never fills a
//!   default, an average or a previous value. The table structs derive
//!   `Default` only because the default is "everything unmeasured". A table
//!   entry that is absent (a room type, a curio id) is unmeasured too.
//! - **Weights are placeholders**: [`PlanWeights::placeholder_uncalibrated`]
//!   is the only constructor of ready-made numbers. They are arbitrary round
//!   numbers, not measured, not tuned, tagged `[unverified]` per field
//!   ([`WeightField::source`]), and every result computed with them carries
//!   `uncalibrated = true`. There is no `Default` for the weights on purpose.
//! - **No probabilities from scores**: the outputs here are *gold-equivalent
//!   values* (a weighted sum), not chances. A caller must show them as
//!   "gold-eq" or "n/a", never with a percent sign (spec 7, D-068/D-070).
//!   Probabilities appear only as table inputs (for example a disarm chance)
//!   and are range-checked, never produced.
//! - **No second exit**: the retreat verdict is advice with a reason code.
//!   It is never an `Action`; whatever consumes it still has to go through
//!   `dd_core::enforce_legal`. The verdict has no `Abandon` variant (spec
//!   6.4, open decision O2).
//!
//! This `Unavailable` is this module's own type; it is not
//! `dd_core::score::Unavailable` (the HUD headline type).
//!
//! Source tags: numbers in tests are hand-made arithmetic fixtures, not game
//! data. The qualitative rules used (a retreat keeps loot and forfeits the
//! quest reward; a party wipe loses all loot) are second-hand wiki
//! statements in `docs/research/dd1-economy-progression.md` 3.6 [wiki,
//! unverified in the game, experiment E-ECO-4].

use std::collections::BTreeMap;

/// Why a value is not available. Closed list: every `None` input and every
/// missing table has exactly one code, so a caller can print "n/a: <code>".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    /// A whole table was not provided (not loaded or not measured).
    MissingTable(Table),
    /// The room-type table has no entry for this room type (unmeasured room
    /// yield).
    UnmeasuredRoomYield(RoomType),
    /// The curio table has no entry for this curio id.
    UnmeasuredCurio,
    /// The curio entry has no outcome for this side (with or without the
    /// matching item).
    MissingCurioOutcome(Side),
    /// A numeric or boolean input is `None` (which one).
    MissingInput(Input),
    /// An input is present but not usable (not finite, negative where only
    /// non-negative makes sense, or a probability outside 0..=1).
    InvalidInput(Input),
    /// A weight is not finite or is negative.
    BadWeight(WeightField),
    /// All weights are zero, so no normalisation exists.
    WeightsAllZero,
}

impl Reason {
    /// Stable snake_case key (log key, future message key). The field or
    /// table the code refers to is in the variant payload (`Debug`).
    pub fn code(self) -> &'static str {
        match self {
            Reason::MissingTable(_) => "missing_table",
            Reason::UnmeasuredRoomYield(_) => "unmeasured_room_yield",
            Reason::UnmeasuredCurio => "unmeasured_curio",
            Reason::MissingCurioOutcome(_) => "missing_curio_outcome",
            Reason::MissingInput(_) => "missing_input",
            Reason::InvalidInput(_) => "invalid_input",
            Reason::BadWeight(_) => "bad_weight",
            Reason::WeightsAllZero => "weights_all_zero",
        }
    }
}

/// "No answer", with the reason (rule 3). Not `dd_core::score::Unavailable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable(pub Reason);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "n/a: {} ({:?})", self.0.code(), self.0)
    }
}

impl std::error::Error for Unavailable {}

/// A value or the reason there is none.
pub type Valued<T> = Result<T, Unavailable>;

/// The value tables of [`ValueTables`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    /// Loot and cost profile per room type.
    Rooms,
    /// Curio outcomes with and without the matching item.
    Curios,
    /// Trap costs.
    Traps,
    /// Obstacle costs.
    Obstacles,
    /// Light and food costs per step.
    Resources,
    /// Retreat thresholds.
    Retreat,
}

/// Which side of a curio comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// Opened with the matching item (a key, holy water, herbs ...).
    WithItem,
    /// Opened by hand, no matching item.
    WithoutItem,
}

/// Room types of the loot table (spec 6.1). Traps, obstacles and curios are
/// not here: they are visits with their own tables ([`Visit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoomType {
    /// A room with a fight.
    Battle,
    /// A treasure room (named by the research file; yield unmeasured).
    Treasure,
    /// A room with nothing in it.
    Empty,
    /// A hallway.
    Hallway,
    /// The entrance room.
    Entrance,
    /// The boss room.
    Boss,
}

/// Every numeric (or boolean) input a function here can find `None`. One
/// code per field, so "which input is missing" is never a free-text string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Input {
    /// [`RoomProfile::gold`].
    RoomGold,
    /// [`RoomProfile::heirlooms`].
    RoomHeirlooms,
    /// [`RoomProfile::trinkets`].
    RoomTrinkets,
    /// [`RoomProfile::stress`].
    RoomStress,
    /// [`RoomProfile::hp_loss_percent`].
    RoomHpLossPercent,
    /// [`CurioOutcome::gold`].
    CurioGold,
    /// [`CurioOutcome::heirlooms`].
    CurioHeirlooms,
    /// [`CurioOutcome::stress`].
    CurioStress,
    /// [`CurioOutcome::hp_loss_percent`].
    CurioHpLossPercent,
    /// [`CurioOutcome::light_delta`].
    CurioLightDelta,
    /// [`CurioOutcome::p_negative`].
    CurioPNegative,
    /// [`TrapCosts::hp_loss_percent`].
    TrapHpLossPercent,
    /// [`TrapCosts::stress`].
    TrapStress,
    /// [`TrapCosts::disarm_chance`].
    TrapDisarmChance,
    /// [`ObstacleCosts::by_hand_hp_loss_percent`].
    ObstacleHandHpLossPercent,
    /// [`ObstacleCosts::by_hand_stress`].
    ObstacleHandStress,
    /// [`ObstacleCosts::by_hand_light`].
    ObstacleHandLight,
    /// [`ObstacleCosts::shovel_cost`].
    ObstacleShovelCost,
    /// [`ResourceCosts::light_per_new_area`].
    LightPerNewArea,
    /// [`ResourceCosts::light_per_explored_area`].
    LightPerExploredArea,
    /// [`ResourceCosts::food_per_visit`].
    FoodPerVisit,
    /// [`RouteContext::expected_hero_deaths`].
    ExpectedHeroDeaths,
    /// [`RouteContext::p_wipe`].
    PWipe,
    /// [`RouteContext::weeks`].
    Weeks,
    /// [`RetreatThresholds::min_light`].
    MinLight,
    /// [`RetreatThresholds::min_food`].
    MinFood,
    /// [`RetreatThresholds::max_stress`].
    MaxStress,
    /// [`RetreatThresholds::min_hp_fraction`].
    MinHpFraction,
    /// [`RetreatThresholds::min_continue_margin`].
    MinContinueMargin,
    /// [`RetreatThresholds::camp_food_cost`].
    CampFoodCost,
    /// [`RetreatState::light`].
    StateLight,
    /// [`RetreatState::food`].
    StateFood,
    /// [`RetreatState::worst_stress`].
    StateWorstStress,
    /// [`RetreatState::worst_hp_fraction`].
    StateWorstHpFraction,
    /// [`RetreatState::camp_available`].
    CampAvailable,
    /// [`RetreatState::forfeited_reward`].
    ForfeitedReward,
}

// ---------------------------------------------------------------------------
// Weights
// ---------------------------------------------------------------------------

/// The objective weights, by name (for tags, normalisation and errors).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WeightField {
    /// Gold-equivalents per gold (the numeraire).
    Gold,
    /// Gold-equivalents per heirloom piece (spec open decision O3).
    Heirloom,
    /// Gold-equivalents per trinket.
    Trinket,
    /// Cost per stress point.
    Stress,
    /// Cost per percent of max HP lost.
    Hp,
    /// Cost per expected hero death.
    Death,
    /// Cost per party wipe.
    Wipe,
    /// Cost per light point spent.
    Light,
    /// Cost per food unit spent.
    Food,
    /// Cost per week of the campaign clock used.
    Time,
}

impl WeightField {
    /// All weights in declaration order.
    pub const ALL: [WeightField; 10] = [
        WeightField::Gold,
        WeightField::Heirloom,
        WeightField::Trinket,
        WeightField::Stress,
        WeightField::Hp,
        WeightField::Death,
        WeightField::Wipe,
        WeightField::Light,
        WeightField::Food,
        WeightField::Time,
    ];

    /// Stable short name (log key).
    pub fn name(self) -> &'static str {
        match self {
            WeightField::Gold => "gold",
            WeightField::Heirloom => "heirloom",
            WeightField::Trinket => "trinket",
            WeightField::Stress => "stress",
            WeightField::Hp => "hp",
            WeightField::Death => "death",
            WeightField::Wipe => "wipe",
            WeightField::Light => "light",
            WeightField::Food => "food",
            WeightField::Time => "time",
        }
    }

    /// Source tag of the **placeholder** value (spec criterion 1: every
    /// weight has a documented source or an `[unverified]` tag). All ten are
    /// `[unverified]`: no weight is measured or tuned today.
    pub fn source(self) -> &'static str {
        match self {
            WeightField::Gold => {
                "[unverified] numeraire fixed at 1.0 by definition, not a measurement"
            }
            WeightField::Heirloom => {
                "[unverified] placeholder; the gold-equivalent of a heirloom is open decision O3 (planner tunes on paired seeds)"
            }
            WeightField::Trinket => {
                "[unverified] placeholder; wiki sell values 750-3750 (research 3.3) are not used as the weight"
            }
            WeightField::Stress => {
                "[unverified] placeholder; treatment cost per relief point is 22-31 gold (research rule 17) but is not used"
            }
            WeightField::Hp => "[unverified] placeholder",
            WeightField::Death => {
                "[unverified] placeholder; hero deaths also count against the mode clock (12 or 16)"
            }
            WeightField::Wipe => "[unverified] placeholder",
            WeightField::Light => {
                "[unverified] placeholder; a torch costs 75 gold for +25 light (research 3.7) but is not used"
            }
            WeightField::Food => {
                "[unverified] placeholder; food costs 75 gold (research 3.7) but is not used"
            }
            WeightField::Time => {
                "[unverified] placeholder; Stygian and Bloodmoon week limits are 86 and 100 [wiki]"
            }
        }
    }
}

/// Whether the weights were tuned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightStatus {
    /// Arbitrary round numbers; nothing measured or tuned. Results carry
    /// `uncalibrated = true`.
    UncalibratedPlaceholder,
    /// Tuned by a named procedure (for example paired-seed simulation). No
    /// constructor in this crate sets it yet.
    Tuned {
        /// Name of the procedure or evidence (a doc path or run id).
        source: &'static str,
    },
}

/// Objective weights: gold-equivalents per unit. Larger `gold`, `heirloom`
/// and `trinket` make loot more attractive; every other weight is a *cost*
/// per unit. Units differ per field, so the weights are not comparable with
/// each other except through [`PlanWeights::shares`] (a tuning aid).
///
/// All values must be finite and non-negative; a violation is reported as
/// [`Reason::BadWeight`] by every function that takes weights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanWeights {
    /// Per gold (the numeraire; 1.0 unless the caller rescales everything).
    pub gold: f64,
    /// Per heirloom piece.
    pub heirloom: f64,
    /// Per trinket.
    pub trinket: f64,
    /// Per stress point.
    pub stress: f64,
    /// Per percent of max HP lost.
    pub hp: f64,
    /// Per expected hero death.
    pub death: f64,
    /// Per party wipe (on top of the loot a wipe loses).
    pub wipe: f64,
    /// Per light point.
    pub light: f64,
    /// Per food unit.
    pub food: f64,
    /// Per week used (linear; week-slack shaping is not modelled yet).
    pub time: f64,
    /// Whether these numbers were tuned.
    pub status: WeightStatus,
}

impl PlanWeights {
    /// Placeholder weights, **uncalibrated**: arbitrary round numbers so the
    /// types can be exercised. They are not measured and not tuned; any
    /// ranking built on them is a rule score, not a finding. (Spec 3.3 and
    /// O3: the planner tunes them by simulation later.)
    pub fn placeholder_uncalibrated() -> Self {
        Self {
            gold: 1.0,
            heirloom: 100.0,
            trinket: 1000.0,
            stress: 10.0,
            hp: 20.0,
            death: 5000.0,
            wipe: 20000.0,
            light: 5.0,
            food: 50.0,
            time: 1000.0,
            status: WeightStatus::UncalibratedPlaceholder,
        }
    }

    /// Whether the weights were tuned. `false` for placeholders.
    pub fn is_calibrated(&self) -> bool {
        matches!(self.status, WeightStatus::Tuned { .. })
    }

    /// One weight by name. Exhaustive: adding a field breaks the build here
    /// until the new field is listed.
    pub fn get(&self, field: WeightField) -> f64 {
        let Self {
            gold,
            heirloom,
            trinket,
            stress,
            hp,
            death,
            wipe,
            light,
            food,
            time,
            status: _,
        } = *self;
        match field {
            WeightField::Gold => gold,
            WeightField::Heirloom => heirloom,
            WeightField::Trinket => trinket,
            WeightField::Stress => stress,
            WeightField::Hp => hp,
            WeightField::Death => death,
            WeightField::Wipe => wipe,
            WeightField::Light => light,
            WeightField::Food => food,
            WeightField::Time => time,
        }
    }

    /// Checks that every weight is finite and non-negative.
    pub fn validate(&self) -> Valued<()> {
        for f in WeightField::ALL {
            let v = self.get(f);
            if !v.is_finite() || v < 0.0 {
                return Err(Unavailable(Reason::BadWeight(f)));
            }
        }
        Ok(())
    }

    /// Relative shares: each weight divided by the sum of all weights, in
    /// [`WeightField::ALL`] order, summing to 1 (up to rounding). A tuning
    /// aid only: the units differ per weight, so a share is not a
    /// probability and not a value in gold. Scaling all weights by a common
    /// positive factor leaves the shares unchanged.
    pub fn shares(&self) -> Valued<[(WeightField, f64); 10]> {
        self.validate()?;
        let sum: f64 = WeightField::ALL.iter().map(|f| self.get(*f)).sum();
        if sum <= 0.0 {
            return Err(Unavailable(Reason::WeightsAllZero));
        }
        Ok(WeightField::ALL.map(|f| (f, self.get(f) / sum)))
    }
}

// ---------------------------------------------------------------------------
// Value tables (every number is an Option: None = unread / unmeasured)
// ---------------------------------------------------------------------------

/// Expected yield and cost of visiting one room type. Counts and amounts are
/// *expectations per visit* (not distributions yet). Spec 6.2 items 1, 2, 5.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoomProfile {
    /// Expected gold from loot (sell value).
    pub gold: Option<f64>,
    /// Expected heirloom pieces.
    pub heirlooms: Option<f64>,
    /// Expected trinkets.
    pub trinkets: Option<f64>,
    /// Expected stress to the party from the visit (fights, room effects).
    pub stress: Option<f64>,
    /// Expected HP lost, percent of max HP, summed over the party.
    pub hp_loss_percent: Option<f64>,
}

/// Profiles by room type. A room type with no entry is *unmeasured*
/// ([`Reason::UnmeasuredRoomYield`]); a room that really yields nothing needs
/// an explicit entry with zeros.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RoomTable {
    /// Entries.
    pub rooms: BTreeMap<RoomType, RoomProfile>,
}

/// Expected outcome of opening one curio one way (spec 6.2 item 3).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurioOutcome {
    /// Expected gold from loot.
    pub gold: Option<f64>,
    /// Expected heirloom pieces.
    pub heirlooms: Option<f64>,
    /// Expected stress change (negative = relief).
    pub stress: Option<f64>,
    /// Expected HP lost, percent of max HP (negative = heal).
    pub hp_loss_percent: Option<f64>,
    /// Expected light change (negative = light lost).
    pub light_delta: Option<f64>,
    /// Probability that the outcome is negative (stress, bleed, blight,
    /// disease, negative quirk). Reported, not part of the value.
    pub p_negative: Option<f64>,
}

/// One curio: outcome with the matching item and by hand. Either side may be
/// unmeasured.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurioEntry {
    /// With the matching item (key, holy water, herbs ...).
    pub with_item: Option<CurioOutcome>,
    /// Without it.
    pub without_item: Option<CurioOutcome>,
}

/// Curio outcomes by internal curio id (never by displayed text).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CurioTable {
    /// `p_negative` above which opening without the item is called risky
    /// ([`ReasonCode::CurioWithoutKeyRisky`]). `None`: that reason is never
    /// given (the values themselves are unaffected).
    pub risky_p_negative: Option<f64>,
    /// Entries.
    pub curios: BTreeMap<String, CurioEntry>,
}

/// Trap cost (spec 6.2 item 4). Per-hero versus per-party application is
/// unconfirmed (E-ECO-3), so these are *party totals as the caller defines
/// them*.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrapCosts {
    /// HP lost if the trap fires, percent of max HP (party total).
    pub hp_loss_percent: Option<f64>,
    /// Stress if the trap fires (party total).
    pub stress: Option<f64>,
    /// Probability the trap is disarmed (no cost then).
    pub disarm_chance: Option<f64>,
}

/// Obstacle cost (spec 6.2 item 4).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ObstacleCosts {
    /// HP lost clearing by hand, percent of max HP (party total).
    pub by_hand_hp_loss_percent: Option<f64>,
    /// Stress clearing by hand (party total).
    pub by_hand_stress: Option<f64>,
    /// Light lost clearing by hand.
    pub by_hand_light: Option<f64>,
    /// Gold-equivalent cost of one shovel (the consumed item).
    pub shovel_cost: Option<f64>,
}

/// Light and food per visit (spec 6.2 item 5). What one "step" is, is
/// unmeasured (E-LIGHT, E-HUNGER); `food_per_visit` is a model input.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResourceCosts {
    /// Light lost entering a new area.
    pub light_per_new_area: Option<f64>,
    /// Light lost passing through an explored area.
    pub light_per_explored_area: Option<f64>,
    /// Expected food units per visit.
    pub food_per_visit: Option<f64>,
}

/// Retreat thresholds (spec 6.4). A guard fires on a strict inequality:
/// `light < min_light`, `food < min_food`, `worst_stress > max_stress`,
/// `worst_hp_fraction < min_hp_fraction`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RetreatThresholds {
    /// Light below which the party should stop.
    pub min_light: Option<f64>,
    /// Food below which the party should stop.
    pub min_food: Option<f64>,
    /// Highest stress of any hero tolerated.
    pub max_stress: Option<f64>,
    /// Lowest HP fraction (0..=1) of any hero tolerated.
    pub min_hp_fraction: Option<f64>,
    /// Continuing needs a score strictly above this margin (gold-eq).
    pub min_continue_margin: Option<f64>,
    /// Food a camp costs; camping is offered only if the party has this much.
    pub camp_food_cost: Option<f64>,
}

/// All value tables. Every table is optional; `None` is "not loaded or not
/// measured" and gives [`Reason::MissingTable`] only when a computation
/// needs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ValueTables {
    /// Room profiles.
    pub rooms: Option<RoomTable>,
    /// Curio outcomes.
    pub curios: Option<CurioTable>,
    /// Trap costs.
    pub traps: Option<TrapCosts>,
    /// Obstacle costs.
    pub obstacles: Option<ObstacleCosts>,
    /// Light and food costs.
    pub resources: Option<ResourceCosts>,
    /// Retreat thresholds.
    pub retreat: Option<RetreatThresholds>,
}

// ---------------------------------------------------------------------------
// Input validation helpers
// ---------------------------------------------------------------------------

fn missing<T>(i: Input) -> Valued<T> {
    Err(Unavailable(Reason::MissingInput(i)))
}

fn invalid<T>(i: Input) -> Valued<T> {
    Err(Unavailable(Reason::InvalidInput(i)))
}

/// Present and finite (any sign).
fn signed(v: Option<f64>, i: Input) -> Valued<f64> {
    match v {
        None => missing(i),
        Some(x) if x.is_finite() => Ok(x),
        Some(_) => invalid(i),
    }
}

/// Present, finite and not negative.
fn nonneg(v: Option<f64>, i: Input) -> Valued<f64> {
    let x = signed(v, i)?;
    if x < 0.0 { invalid(i) } else { Ok(x) }
}

/// Present and in 0..=1.
fn prob(v: Option<f64>, i: Input) -> Valued<f64> {
    let x = signed(v, i)?;
    if (0.0..=1.0).contains(&x) {
        Ok(x)
    } else {
        invalid(i)
    }
}

fn table<T>(t: &Option<T>, which: Table) -> Valued<&T> {
    t.as_ref().ok_or(Unavailable(Reason::MissingTable(which)))
}

// ---------------------------------------------------------------------------
// Curio EV
// ---------------------------------------------------------------------------

/// Closed list of reason codes for advice (spec 6.3; only codes this module
/// can produce).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReasonCode {
    /// With the matching item the curio is worth more than by hand.
    CurioWithKey,
    /// By hand, the chance of a negative outcome is above the table's risky
    /// threshold.
    CurioWithoutKeyRisky,
    /// Light is below the retreat threshold.
    LightLow,
    /// Food is below the retreat threshold.
    FoodLow,
    /// The worst stress is above the retreat threshold.
    StressHigh,
    /// The lowest HP fraction is below the retreat threshold.
    HpLow,
    /// The value of continuing is not above the margin.
    ContinueValueLow,
    /// The value of continuing is above the margin.
    ContinueValueOk,
}

impl ReasonCode {
    /// Stable snake_case key (the spec's closed list).
    pub fn code(self) -> &'static str {
        match self {
            ReasonCode::CurioWithKey => "curio_with_key",
            ReasonCode::CurioWithoutKeyRisky => "curio_without_key_risky",
            ReasonCode::LightLow => "light_low",
            ReasonCode::FoodLow => "food_low",
            ReasonCode::StressHigh => "stress_high",
            ReasonCode::HpLow => "hp_low",
            ReasonCode::ContinueValueLow => "continue_value_low",
            ReasonCode::ContinueValueOk => "continue_value_ok",
        }
    }
}

/// Value of opening one curio one way, in gold-equivalents (not a chance).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurioEv {
    /// Loot value (gold plus weighted heirlooms).
    pub gain: f64,
    /// Cost (weighted stress, HP, light; relief makes it negative).
    pub cost: f64,
    /// `gain - cost`.
    pub net: f64,
    /// Chance of a negative outcome, as given by the table.
    pub p_negative: f64,
    /// `true` while the weights are placeholders.
    pub uncalibrated: bool,
}

/// Both sides of one curio, side by side (spec criterion 3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurioComparison {
    /// With the matching item, or why there is no value.
    pub with_item: Valued<CurioEv>,
    /// Without it, or why there is no value.
    pub without_item: Valued<CurioEv>,
    /// Reason code, only when both sides (or, for the risky code, the
    /// by-hand side and the threshold) are available.
    pub reason: Option<ReasonCode>,
}

fn curio_side(entry: &CurioEntry, side: Side, weights: &PlanWeights) -> Valued<CurioEv> {
    let outcome = match side {
        Side::WithItem => entry.with_item,
        Side::WithoutItem => entry.without_item,
    }
    .ok_or(Unavailable(Reason::MissingCurioOutcome(side)))?;
    let gold = nonneg(outcome.gold, Input::CurioGold)?;
    let heirlooms = nonneg(outcome.heirlooms, Input::CurioHeirlooms)?;
    let stress = signed(outcome.stress, Input::CurioStress)?;
    let hp = signed(outcome.hp_loss_percent, Input::CurioHpLossPercent)?;
    let light = signed(outcome.light_delta, Input::CurioLightDelta)?;
    let p_negative = prob(outcome.p_negative, Input::CurioPNegative)?;
    let gain = gold * weights.gold + heirlooms * weights.heirloom;
    // A positive light delta is light gained, so it lowers the cost.
    let cost = stress * weights.stress + hp * weights.hp - light * weights.light;
    Ok(CurioEv {
        gain,
        cost,
        net: gain - cost,
        p_negative,
        uncalibrated: !weights.is_calibrated(),
    })
}

/// Value of one curio with and without the matching item (spec criterion 3).
///
/// A missing curio table, an unknown id or a missing side gives that side's
/// `Err`; the other side is still computed when it can be. The weights are
/// validated first; bad weights make both sides `Err(BadWeight)`.
pub fn curio_compare(
    tables: &ValueTables,
    weights: &PlanWeights,
    curio_id: &str,
) -> CurioComparison {
    let lookup = || -> Valued<(&CurioTable, &CurioEntry)> {
        weights.validate()?;
        let t = table(&tables.curios, Table::Curios)?;
        let e = t
            .curios
            .get(curio_id)
            .ok_or(Unavailable(Reason::UnmeasuredCurio))?;
        Ok((t, e))
    };
    let (t, e) = match lookup() {
        Ok(x) => x,
        Err(u) => {
            return CurioComparison {
                with_item: Err(u),
                without_item: Err(u),
                reason: None,
            };
        }
    };
    let with_item = curio_side(e, Side::WithItem, weights);
    let without_item = curio_side(e, Side::WithoutItem, weights);
    let risky = match (&without_item, t.risky_p_negative) {
        (Ok(w), Some(th)) => w.p_negative > th,
        _ => false,
    };
    let reason = if risky {
        Some(ReasonCode::CurioWithoutKeyRisky)
    } else {
        match (&with_item, &without_item) {
            (Ok(a), Ok(b)) if a.net > b.net => Some(ReasonCode::CurioWithKey),
            _ => None,
        }
    };
    CurioComparison {
        with_item,
        without_item,
        reason,
    }
}

// ---------------------------------------------------------------------------
// Expedition value
// ---------------------------------------------------------------------------

/// Whether a visited area is new (more light lost) or already explored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// First entry.
    New,
    /// Already explored.
    Explored,
}

/// How an obstacle is cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleMethod {
    /// With a shovel (costs the shovel).
    Shovel,
    /// By hand (HP, stress, light).
    ByHand,
}

/// One planned visit on the rest of a route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visit {
    /// A room of a given type.
    Room {
        /// Room type.
        room: RoomType,
        /// New or explored.
        area: Area,
    },
    /// A curio, opened one way.
    Curio {
        /// Internal curio id.
        id: String,
        /// Opened with the matching item (`true`) or by hand.
        with_item: bool,
        /// New or explored.
        area: Area,
    },
    /// A trap on the way.
    Trap {
        /// New or explored.
        area: Area,
    },
    /// An obstacle on the way.
    Obstacle {
        /// How it is cleared.
        method: ObstacleMethod,
        /// New or explored.
        area: Area,
    },
}

impl Visit {
    fn area(&self) -> Area {
        match self {
            Visit::Room { area, .. }
            | Visit::Curio { area, .. }
            | Visit::Trap { area }
            | Visit::Obstacle { area, .. } => *area,
        }
    }
}

/// Party-level inputs for a route, from the simulators (not from tables).
/// All `Option`: unmeasured is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RouteContext {
    /// Expected number of hero deaths on the route (not a probability, may
    /// exceed 1).
    pub expected_hero_deaths: Option<f64>,
    /// Probability of a party wipe on the route (0..=1). A wipe loses all
    /// loot [wiki, research 3.6].
    pub p_wipe: Option<f64>,
    /// Weeks of the campaign clock the route uses.
    pub weeks: Option<f64>,
}

/// Expected value of a route, in gold-equivalents. **Not a probability**:
/// show it as "gold-eq" or "n/a" only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpeditionValue {
    /// Loot value before the wipe discount.
    pub gain: f64,
    /// `gain * (1 - p_wipe)`: loot is lost on a wipe.
    pub kept_gain: f64,
    /// Weighted stress, HP, light and food costs of the visits.
    pub cost: f64,
    /// `weeks * weights.time`.
    pub time_cost: f64,
    /// `expected_hero_deaths * weights.death + p_wipe * weights.wipe`.
    pub risk_cost: f64,
    /// `kept_gain - cost - time_cost - risk_cost`.
    pub net: f64,
    /// `true` while the weights are placeholders.
    pub uncalibrated: bool,
}

fn visit_value(tables: &ValueTables, w: &PlanWeights, visit: &Visit) -> Valued<(f64, f64)> {
    let (gain, mut cost) = match visit {
        Visit::Room { room, .. } => {
            let p = table(&tables.rooms, Table::Rooms)?
                .rooms
                .get(room)
                .ok_or(Unavailable(Reason::UnmeasuredRoomYield(*room)))?;
            let gold = nonneg(p.gold, Input::RoomGold)?;
            let heirlooms = nonneg(p.heirlooms, Input::RoomHeirlooms)?;
            let trinkets = nonneg(p.trinkets, Input::RoomTrinkets)?;
            let stress = nonneg(p.stress, Input::RoomStress)?;
            let hp = nonneg(p.hp_loss_percent, Input::RoomHpLossPercent)?;
            (
                gold * w.gold + heirlooms * w.heirloom + trinkets * w.trinket,
                stress * w.stress + hp * w.hp,
            )
        }
        Visit::Curio { id, with_item, .. } => {
            let t = table(&tables.curios, Table::Curios)?;
            let e = t
                .curios
                .get(id)
                .ok_or(Unavailable(Reason::UnmeasuredCurio))?;
            let side = if *with_item {
                Side::WithItem
            } else {
                Side::WithoutItem
            };
            let ev = curio_side(e, side, w)?;
            (ev.gain, ev.cost)
        }
        Visit::Trap { .. } => {
            let t = table(&tables.traps, Table::Traps)?;
            let hp = nonneg(t.hp_loss_percent, Input::TrapHpLossPercent)?;
            let stress = nonneg(t.stress, Input::TrapStress)?;
            let disarm = prob(t.disarm_chance, Input::TrapDisarmChance)?;
            (0.0, (1.0 - disarm) * (hp * w.hp + stress * w.stress))
        }
        Visit::Obstacle { method, .. } => {
            let t = table(&tables.obstacles, Table::Obstacles)?;
            let cost = match method {
                ObstacleMethod::Shovel => {
                    nonneg(t.shovel_cost, Input::ObstacleShovelCost)? * w.gold
                }
                ObstacleMethod::ByHand => {
                    let hp = nonneg(t.by_hand_hp_loss_percent, Input::ObstacleHandHpLossPercent)?;
                    let stress = nonneg(t.by_hand_stress, Input::ObstacleHandStress)?;
                    let light = nonneg(t.by_hand_light, Input::ObstacleHandLight)?;
                    hp * w.hp + stress * w.stress + light * w.light
                }
            };
            (0.0, cost)
        }
    };
    let r = table(&tables.resources, Table::Resources)?;
    let light = match visit.area() {
        Area::New => nonneg(r.light_per_new_area, Input::LightPerNewArea)?,
        Area::Explored => nonneg(r.light_per_explored_area, Input::LightPerExploredArea)?,
    };
    let food = nonneg(r.food_per_visit, Input::FoodPerVisit)?;
    cost += light * w.light + food * w.food;
    Ok((gain, cost))
}

/// Expected value of walking `route` (gold-equivalents).
///
/// `net = (1 - p_wipe) * gain - cost - weeks * time - (deaths * death + p_wipe * wipe)`.
/// Visits are summed in order, so the result is deterministic. Any `None` or
/// invalid input that a visit or the context needs gives
/// `Err(Unavailable(reason))`; weights are validated first. An empty route
/// still needs the context inputs.
pub fn expedition_value(
    tables: &ValueTables,
    weights: &PlanWeights,
    route: &[Visit],
    ctx: &RouteContext,
) -> Valued<ExpeditionValue> {
    weights.validate()?;
    let deaths = nonneg(ctx.expected_hero_deaths, Input::ExpectedHeroDeaths)?;
    let p_wipe = prob(ctx.p_wipe, Input::PWipe)?;
    let weeks = nonneg(ctx.weeks, Input::Weeks)?;
    let mut gain = 0.0;
    let mut cost = 0.0;
    for v in route {
        let (g, c) = visit_value(tables, weights, v)?;
        gain += g;
        cost += c;
    }
    let kept_gain = gain * (1.0 - p_wipe);
    let time_cost = weeks * weights.time;
    let risk_cost = deaths * weights.death + p_wipe * weights.wipe;
    Ok(ExpeditionValue {
        gain,
        kept_gain,
        cost,
        time_cost,
        risk_cost,
        net: kept_gain - cost - time_cost - risk_cost,
        uncalibrated: !weights.is_calibrated(),
    })
}

// ---------------------------------------------------------------------------
// Retreat decision
// ---------------------------------------------------------------------------

/// Where the party stands now. All `Option`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RetreatState {
    /// Current light.
    pub light: Option<f64>,
    /// Food units held.
    pub food: Option<f64>,
    /// Highest stress of any hero.
    pub worst_stress: Option<f64>,
    /// Lowest HP fraction (0..=1) of any hero.
    pub worst_hp_fraction: Option<f64>,
    /// Whether a camp can be made here.
    pub camp_available: Option<bool>,
    /// Gold-equivalent of the quest reward that stopping would forfeit
    /// (loot already held is kept on a retreat [wiki]).
    pub forfeited_reward: Option<f64>,
}

/// Advice verdict (spec 6.4). There is no `Abandon`: an economic abandon is
/// never produced (open decision O2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetreatVerdict {
    /// Keep going.
    Continue,
    /// Make camp.
    Camp,
    /// Leave the dungeon.
    Retreat,
}

/// The verdict with its reason codes.
#[derive(Debug, Clone, PartialEq)]
pub struct RetreatDecision {
    /// What to do.
    pub verdict: RetreatVerdict,
    /// The deciding reason (the first guard that fired, else the value
    /// reason).
    pub reason: ReasonCode,
    /// Every guard that fired, in the fixed order hp, stress, light, food.
    pub guards: Vec<ReasonCode>,
    /// Value of continuing; `None` when a guard fired (it is then not
    /// consulted).
    pub continue_score: Option<f64>,
    /// `true` while the weights are placeholders.
    pub uncalibrated: bool,
}

/// Retreat rule (spec 6.4), a rule-phase heuristic, not a calibrated policy.
///
/// 1. All thresholds and all state inputs must be present and valid, else
///    `Err`: a `None` guard input never silently skips a guard.
/// 2. Guards, strict inequalities, order hp, stress, light, food. If any
///    fires: `Camp` when a camp is available, the party holds at least
///    `camp_food_cost` food and food is not itself the problem; otherwise
///    `Retreat`. The reason is the first guard.
/// 3. Otherwise `continue_score = expedition_value(remaining).net +
///    (1 - p_wipe) * forfeited_reward * weights.gold`; `Continue` if it is
///    strictly above `min_continue_margin`, else `Retreat`. Only this branch
///    needs the loot, curio and resource tables (a missing table never
///    blocks a guard-triggered retreat).
///
/// Weights are validated first.
pub fn retreat_decision(
    tables: &ValueTables,
    weights: &PlanWeights,
    state: &RetreatState,
    remaining: &[Visit],
    ctx: &RouteContext,
) -> Valued<RetreatDecision> {
    weights.validate()?;
    let th = table(&tables.retreat, Table::Retreat)?;
    let min_light = nonneg(th.min_light, Input::MinLight)?;
    let min_food = nonneg(th.min_food, Input::MinFood)?;
    let max_stress = nonneg(th.max_stress, Input::MaxStress)?;
    let min_hp = prob(th.min_hp_fraction, Input::MinHpFraction)?;
    let margin = signed(th.min_continue_margin, Input::MinContinueMargin)?;
    let camp_cost = nonneg(th.camp_food_cost, Input::CampFoodCost)?;
    let light = nonneg(state.light, Input::StateLight)?;
    let food = nonneg(state.food, Input::StateFood)?;
    let stress = nonneg(state.worst_stress, Input::StateWorstStress)?;
    let hp = prob(state.worst_hp_fraction, Input::StateWorstHpFraction)?;
    let camp_available = state
        .camp_available
        .ok_or(Unavailable(Reason::MissingInput(Input::CampAvailable)))?;
    let forfeited = nonneg(state.forfeited_reward, Input::ForfeitedReward)?;

    let mut guards = Vec::new();
    if hp < min_hp {
        guards.push(ReasonCode::HpLow);
    }
    if stress > max_stress {
        guards.push(ReasonCode::StressHigh);
    }
    if light < min_light {
        guards.push(ReasonCode::LightLow);
    }
    let food_low = food < min_food;
    if food_low {
        guards.push(ReasonCode::FoodLow);
    }
    let uncalibrated = !weights.is_calibrated();
    if let Some(first) = guards.first().copied() {
        let verdict = if camp_available && food >= camp_cost && !food_low {
            RetreatVerdict::Camp
        } else {
            RetreatVerdict::Retreat
        };
        return Ok(RetreatDecision {
            verdict,
            reason: first,
            guards,
            continue_score: None,
            uncalibrated,
        });
    }

    let ev = expedition_value(tables, weights, remaining, ctx)?;
    // `expedition_value` validated p_wipe.
    let p_wipe = prob(ctx.p_wipe, Input::PWipe)?;
    let score = ev.net + (1.0 - p_wipe) * forfeited * weights.gold;
    let (verdict, reason) = if score > margin {
        (RetreatVerdict::Continue, ReasonCode::ContinueValueOk)
    } else {
        (RetreatVerdict::Retreat, ReasonCode::ContinueValueLow)
    };
    Ok(RetreatDecision {
        verdict,
        reason,
        guards,
        continue_score: Some(score),
        uncalibrated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test weights: round numbers chosen so the hand arithmetic below is
    /// easy to check. Not game data.
    fn w() -> PlanWeights {
        PlanWeights {
            gold: 1.0,
            heirloom: 100.0,
            trinket: 1000.0,
            stress: 10.0,
            hp: 20.0,
            death: 5000.0,
            wipe: 20000.0,
            light: 5.0,
            food: 50.0,
            time: 1000.0,
            status: WeightStatus::UncalibratedPlaceholder,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn tables() -> ValueTables {
        let mut rooms = RoomTable::default();
        rooms.rooms.insert(
            RoomType::Battle,
            RoomProfile {
                gold: Some(200.0),
                heirlooms: Some(1.0),
                trinkets: Some(0.0),
                stress: Some(8.0),
                hp_loss_percent: Some(10.0),
            },
        );
        rooms.rooms.insert(
            RoomType::Treasure,
            RoomProfile {
                gold: Some(1000.0),
                heirlooms: Some(2.0),
                trinkets: Some(1.0),
                stress: Some(0.0),
                hp_loss_percent: Some(0.0),
            },
        );
        let mut curios = CurioTable {
            risky_p_negative: Some(0.3),
            ..CurioTable::default()
        };
        curios.curios.insert(
            "c1".into(),
            CurioEntry {
                with_item: Some(CurioOutcome {
                    gold: Some(500.0),
                    heirlooms: Some(0.0),
                    stress: Some(-5.0),
                    hp_loss_percent: Some(0.0),
                    light_delta: Some(0.0),
                    p_negative: Some(0.05),
                }),
                without_item: Some(CurioOutcome {
                    gold: Some(100.0),
                    heirlooms: Some(0.0),
                    stress: Some(10.0),
                    hp_loss_percent: Some(5.0),
                    light_delta: Some(-2.0),
                    p_negative: Some(0.4),
                }),
            },
        );
        ValueTables {
            rooms: Some(rooms),
            curios: Some(curios),
            traps: Some(TrapCosts {
                hp_loss_percent: Some(15.0),
                stress: Some(10.0),
                disarm_chance: Some(0.4),
            }),
            obstacles: Some(ObstacleCosts {
                by_hand_hp_loss_percent: Some(20.0),
                by_hand_stress: Some(15.0),
                by_hand_light: Some(20.0),
                shovel_cost: Some(250.0),
            }),
            resources: Some(ResourceCosts {
                light_per_new_area: Some(6.0),
                light_per_explored_area: Some(1.0),
                food_per_visit: Some(0.5),
            }),
            retreat: Some(RetreatThresholds {
                min_light: Some(25.0),
                min_food: Some(2.0),
                max_stress: Some(80.0),
                min_hp_fraction: Some(0.3),
                min_continue_margin: Some(0.0),
                camp_food_cost: Some(1.0),
            }),
        }
    }

    fn ctx() -> RouteContext {
        RouteContext {
            expected_hero_deaths: Some(0.1),
            p_wipe: Some(0.05),
            weeks: Some(0.5),
        }
    }

    fn battle_new() -> Visit {
        Visit::Room {
            room: RoomType::Battle,
            area: Area::New,
        }
    }

    fn route() -> Vec<Visit> {
        vec![
            battle_new(),
            Visit::Curio {
                id: "c1".into(),
                with_item: true,
                area: Area::Explored,
            },
            Visit::Trap { area: Area::New },
            Visit::Obstacle {
                method: ObstacleMethod::ByHand,
                area: Area::Explored,
            },
        ]
    }

    fn state() -> RetreatState {
        RetreatState {
            light: Some(60.0),
            food: Some(5.0),
            worst_stress: Some(30.0),
            worst_hp_fraction: Some(0.8),
            camp_available: Some(true),
            forfeited_reward: Some(0.0),
        }
    }

    // ---- hand-worked values ----

    /// Battle (new): gain 200 + 1*100 = 300; cost 8*10 + 10*20 = 280, plus
    /// light 6*5 = 30 and food 0.5*50 = 25 -> 335.
    #[test]
    fn single_room_hand_example() {
        let v = expedition_value(
            &tables(),
            &w(),
            &[battle_new()],
            &RouteContext {
                expected_hero_deaths: Some(0.0),
                p_wipe: Some(0.0),
                weeks: Some(0.0),
            },
        )
        .unwrap();
        assert!(close(v.gain, 300.0), "{v:?}");
        assert!(close(v.cost, 335.0), "{v:?}");
        assert!(close(v.net, -35.0), "{v:?}");
        assert!(v.uncalibrated);
    }

    /// Four visits (battle, curio with item, trap, obstacle by hand):
    /// gain 300 + 500 = 800; costs 335, -50 + (5 + 25) = -20,
    /// 0.6 * (15*20 + 10*10) + 55 = 295, (400 + 150 + 100) + (5 + 25) = 680,
    /// sum 1290; kept gain 800 * 0.95 = 760; time 0.5 * 1000 = 500;
    /// risk 0.1*5000 + 0.05*20000 = 1500; net 760 - 1290 - 500 - 1500 = -2530.
    #[test]
    fn four_visit_route_hand_example() {
        let v = expedition_value(&tables(), &w(), &route(), &ctx()).unwrap();
        assert!(close(v.gain, 800.0), "{v:?}");
        assert!(close(v.kept_gain, 760.0), "{v:?}");
        assert!(close(v.cost, 1290.0), "{v:?}");
        assert!(close(v.time_cost, 500.0), "{v:?}");
        assert!(close(v.risk_cost, 1500.0), "{v:?}");
        assert!(close(v.net, -2530.0), "{v:?}");
    }

    /// A shovel costs its price (250) instead of HP, stress and light, plus
    /// the per-visit light (explored 1 * 5) and food (25).
    #[test]
    fn obstacle_with_shovel_hand_example() {
        let v = expedition_value(
            &tables(),
            &w(),
            &[Visit::Obstacle {
                method: ObstacleMethod::Shovel,
                area: Area::Explored,
            }],
            &RouteContext {
                expected_hero_deaths: Some(0.0),
                p_wipe: Some(0.0),
                weeks: Some(0.0),
            },
        )
        .unwrap();
        assert!(close(v.cost, 280.0), "{v:?}");
        assert!(close(v.net, -280.0), "{v:?}");
    }

    /// Curio c1 with item: gain 500, cost -5*10 = -50, net 550. By hand:
    /// gain 100, cost 10*10 + 5*20 - (-2)*5 = 210, net -110.
    #[test]
    fn curio_with_and_without_item_hand_example() {
        let c = curio_compare(&tables(), &w(), "c1");
        let a = c.with_item.unwrap();
        let b = c.without_item.unwrap();
        assert!(close(a.gain, 500.0) && close(a.cost, -50.0) && close(a.net, 550.0));
        assert!(close(a.p_negative, 0.05));
        assert!(close(b.gain, 100.0) && close(b.cost, 210.0) && close(b.net, -110.0));
        assert!(close(b.p_negative, 0.4));
        assert!(a.net > b.net);
        // By-hand p_negative 0.4 is above the table's 0.3: risky wins.
        assert_eq!(c.reason, Some(ReasonCode::CurioWithoutKeyRisky));
    }

    #[test]
    fn curio_reason_with_key_when_not_risky() {
        let mut t = tables();
        t.curios.as_mut().unwrap().risky_p_negative = Some(0.9);
        assert_eq!(
            curio_compare(&t, &w(), "c1").reason,
            Some(ReasonCode::CurioWithKey)
        );
        // Threshold unmeasured: no risky code, the values stay available.
        t.curios.as_mut().unwrap().risky_p_negative = None;
        let c = curio_compare(&t, &w(), "c1");
        assert_eq!(c.reason, Some(ReasonCode::CurioWithKey));
        assert!(c.with_item.is_ok() && c.without_item.is_ok());
    }

    #[test]
    fn curio_with_key_is_not_reported_when_it_is_not_better() {
        let mut t = tables();
        let e = t.curios.as_mut().unwrap().curios.get_mut("c1").unwrap();
        std::mem::swap(&mut e.with_item, &mut e.without_item);
        t.curios.as_mut().unwrap().risky_p_negative = None;
        let c = curio_compare(&t, &w(), "c1");
        assert!(c.with_item.unwrap().net < c.without_item.unwrap().net);
        assert_eq!(c.reason, None);
    }

    // ---- None propagation: each input None gives its own reason ----

    fn na<T: std::fmt::Debug>(r: Valued<T>) -> Reason {
        r.expect_err("expected n/a").0
    }

    fn val(t: &ValueTables, route: &[Visit], c: &RouteContext) -> Valued<ExpeditionValue> {
        expedition_value(t, &w(), route, c)
    }

    #[test]
    fn missing_tables_name_the_table() {
        type Clear = fn(&mut ValueTables);
        let cases: [(Table, Clear); 5] = [
            (Table::Rooms, |t| t.rooms = None),
            (Table::Curios, |t| t.curios = None),
            (Table::Traps, |t| t.traps = None),
            (Table::Obstacles, |t| t.obstacles = None),
            (Table::Resources, |t| t.resources = None),
        ];
        for (which, clear) in cases {
            let mut t = tables();
            clear(&mut t);
            assert_eq!(
                na(val(&t, &route(), &ctx())),
                Reason::MissingTable(which),
                "{which:?}"
            );
        }
        let mut t = tables();
        t.retreat = None;
        assert_eq!(
            na(retreat_decision(&t, &w(), &state(), &route(), &ctx())),
            Reason::MissingTable(Table::Retreat)
        );
        // A missing curio table is "n/a: no curio table" on both sides.
        let mut t = tables();
        t.curios = None;
        let c = curio_compare(&t, &w(), "c1");
        assert_eq!(na(c.with_item), Reason::MissingTable(Table::Curios));
        assert_eq!(na(c.without_item), Reason::MissingTable(Table::Curios));
        assert_eq!(c.reason, None);
    }

    #[test]
    fn unmeasured_room_and_curio_are_reasons() {
        let r = [Visit::Room {
            room: RoomType::Boss,
            area: Area::New,
        }];
        assert_eq!(
            na(val(&tables(), &r, &ctx())),
            Reason::UnmeasuredRoomYield(RoomType::Boss)
        );
        let r = [Visit::Curio {
            id: "nope".into(),
            with_item: true,
            area: Area::New,
        }];
        assert_eq!(na(val(&tables(), &r, &ctx())), Reason::UnmeasuredCurio);
        assert_eq!(
            na(curio_compare(&tables(), &w(), "nope").with_item),
            Reason::UnmeasuredCurio
        );
    }

    #[test]
    fn missing_curio_side_is_reported_per_side() {
        let mut t = tables();
        t.curios
            .as_mut()
            .unwrap()
            .curios
            .get_mut("c1")
            .unwrap()
            .with_item = None;
        let c = curio_compare(&t, &w(), "c1");
        assert_eq!(na(c.with_item), Reason::MissingCurioOutcome(Side::WithItem));
        assert!(c.without_item.is_ok());
        assert_eq!(c.reason, Some(ReasonCode::CurioWithoutKeyRisky));
        let r = [Visit::Curio {
            id: "c1".into(),
            with_item: true,
            area: Area::New,
        }];
        assert_eq!(
            na(val(&t, &r, &ctx())),
            Reason::MissingCurioOutcome(Side::WithItem)
        );
    }

    /// Every field of every table, set to `None` one at a time, gives
    /// exactly `MissingInput` of that field's code.
    #[test]
    fn every_none_field_gives_its_own_reason() {
        type Edit = fn(&mut ValueTables);
        let battle = [battle_new()];
        let curio_w = [Visit::Curio {
            id: "c1".into(),
            with_item: true,
            area: Area::New,
        }];
        let curio_h = [Visit::Curio {
            id: "c1".into(),
            with_item: false,
            area: Area::New,
        }];
        let trap = [Visit::Trap { area: Area::New }];
        let hand = [Visit::Obstacle {
            method: ObstacleMethod::ByHand,
            area: Area::New,
        }];
        let shovel = [Visit::Obstacle {
            method: ObstacleMethod::Shovel,
            area: Area::New,
        }];
        let explored = [Visit::Room {
            room: RoomType::Battle,
            area: Area::Explored,
        }];
        fn room(t: &mut ValueTables) -> &mut RoomProfile {
            t.rooms
                .as_mut()
                .unwrap()
                .rooms
                .get_mut(&RoomType::Battle)
                .unwrap()
        }
        fn cw(t: &mut ValueTables) -> &mut CurioOutcome {
            t.curios
                .as_mut()
                .unwrap()
                .curios
                .get_mut("c1")
                .unwrap()
                .with_item
                .as_mut()
                .unwrap()
        }
        fn ch(t: &mut ValueTables) -> &mut CurioOutcome {
            t.curios
                .as_mut()
                .unwrap()
                .curios
                .get_mut("c1")
                .unwrap()
                .without_item
                .as_mut()
                .unwrap()
        }
        let cases: Vec<(Input, &[Visit], Edit)> = vec![
            (Input::RoomGold, &battle, |t| room(t).gold = None),
            (Input::RoomHeirlooms, &battle, |t| room(t).heirlooms = None),
            (Input::RoomTrinkets, &battle, |t| room(t).trinkets = None),
            (Input::RoomStress, &battle, |t| room(t).stress = None),
            (Input::RoomHpLossPercent, &battle, |t| {
                room(t).hp_loss_percent = None
            }),
            (Input::CurioGold, &curio_w, |t| cw(t).gold = None),
            (Input::CurioHeirlooms, &curio_w, |t| cw(t).heirlooms = None),
            (Input::CurioStress, &curio_w, |t| cw(t).stress = None),
            (Input::CurioHpLossPercent, &curio_w, |t| {
                cw(t).hp_loss_percent = None
            }),
            (Input::CurioLightDelta, &curio_w, |t| {
                cw(t).light_delta = None
            }),
            (Input::CurioPNegative, &curio_w, |t| cw(t).p_negative = None),
            (Input::CurioGold, &curio_h, |t| ch(t).gold = None),
            (Input::TrapHpLossPercent, &trap, |t| {
                t.traps.as_mut().unwrap().hp_loss_percent = None
            }),
            (Input::TrapStress, &trap, |t| {
                t.traps.as_mut().unwrap().stress = None
            }),
            (Input::TrapDisarmChance, &trap, |t| {
                t.traps.as_mut().unwrap().disarm_chance = None
            }),
            (Input::ObstacleHandHpLossPercent, &hand, |t| {
                t.obstacles.as_mut().unwrap().by_hand_hp_loss_percent = None
            }),
            (Input::ObstacleHandStress, &hand, |t| {
                t.obstacles.as_mut().unwrap().by_hand_stress = None
            }),
            (Input::ObstacleHandLight, &hand, |t| {
                t.obstacles.as_mut().unwrap().by_hand_light = None
            }),
            (Input::ObstacleShovelCost, &shovel, |t| {
                t.obstacles.as_mut().unwrap().shovel_cost = None
            }),
            (Input::LightPerNewArea, &battle, |t| {
                t.resources.as_mut().unwrap().light_per_new_area = None
            }),
            (Input::LightPerExploredArea, &explored, |t| {
                t.resources.as_mut().unwrap().light_per_explored_area = None
            }),
            (Input::FoodPerVisit, &battle, |t| {
                t.resources.as_mut().unwrap().food_per_visit = None
            }),
        ];
        for (input, r, edit) in cases {
            let mut t = tables();
            // The unedited tables must work, or the case proves nothing.
            assert!(val(&t, r, &ctx()).is_ok(), "{input:?} baseline");
            edit(&mut t);
            assert_eq!(
                na(val(&t, r, &ctx())),
                Reason::MissingInput(input),
                "{input:?}"
            );
        }
    }

    #[test]
    fn context_none_gives_its_reason_even_for_an_empty_route() {
        let t = tables();
        for (input, c) in [
            (
                Input::ExpectedHeroDeaths,
                RouteContext {
                    expected_hero_deaths: None,
                    ..ctx()
                },
            ),
            (
                Input::PWipe,
                RouteContext {
                    p_wipe: None,
                    ..ctx()
                },
            ),
            (
                Input::Weeks,
                RouteContext {
                    weeks: None,
                    ..ctx()
                },
            ),
        ] {
            assert_eq!(na(val(&t, &[], &c)), Reason::MissingInput(input));
        }
        // Empty route with a full context: zero gain and cost, time and risk
        // only: 0.5*1000 + 0.1*5000 + 0.05*20000 = 2000.
        let v = val(&t, &[], &ctx()).unwrap();
        assert!(close(v.net, -2000.0), "{v:?}");
    }

    #[test]
    fn invalid_inputs_are_refused_not_clamped() {
        let t = tables();
        for c in [
            RouteContext {
                p_wipe: Some(1.5),
                ..ctx()
            },
            RouteContext {
                p_wipe: Some(-0.1),
                ..ctx()
            },
            RouteContext {
                p_wipe: Some(f64::NAN),
                ..ctx()
            },
        ] {
            assert_eq!(na(val(&t, &[], &c)), Reason::InvalidInput(Input::PWipe));
        }
        assert_eq!(
            na(val(
                &t,
                &[],
                &RouteContext {
                    weeks: Some(-1.0),
                    ..ctx()
                }
            )),
            Reason::InvalidInput(Input::Weeks)
        );
        let mut t = tables();
        t.traps.as_mut().unwrap().disarm_chance = Some(f64::INFINITY);
        assert_eq!(
            na(val(&t, &[Visit::Trap { area: Area::New }], &ctx())),
            Reason::InvalidInput(Input::TrapDisarmChance)
        );
        let mut t = tables();
        t.rooms
            .as_mut()
            .unwrap()
            .rooms
            .get_mut(&RoomType::Battle)
            .unwrap()
            .gold = Some(-1.0);
        assert_eq!(
            na(val(&t, &[battle_new()], &ctx())),
            Reason::InvalidInput(Input::RoomGold)
        );
    }

    #[test]
    fn an_empty_table_set_is_all_na() {
        let t = ValueTables::default();
        assert_eq!(
            na(val(&t, &[battle_new()], &ctx())),
            Reason::MissingTable(Table::Rooms)
        );
        assert_eq!(
            na(curio_compare(&t, &w(), "c1").with_item),
            Reason::MissingTable(Table::Curios)
        );
    }

    // ---- weights ----

    #[test]
    fn placeholder_weights_are_tagged_and_uncalibrated() {
        let p = PlanWeights::placeholder_uncalibrated();
        assert!(!p.is_calibrated());
        assert_eq!(p.status, WeightStatus::UncalibratedPlaceholder);
        assert!(p.validate().is_ok());
        for f in WeightField::ALL {
            assert!(
                f.source().starts_with("[unverified]"),
                "{} has no [unverified] tag",
                f.name()
            );
            assert!(p.get(f) >= 0.0 && p.get(f).is_finite());
        }
        // Names are unique.
        let mut names: Vec<_> = WeightField::ALL.iter().map(|f| f.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), WeightField::ALL.len());
        // A result built on placeholders says so.
        let v = expedition_value(&tables(), &p, &[], &ctx()).unwrap();
        assert!(v.uncalibrated);
    }

    #[test]
    fn tuned_weights_clear_the_uncalibrated_flag() {
        let mut t = w();
        t.status = WeightStatus::Tuned { source: "test" };
        assert!(t.is_calibrated());
        assert!(
            !expedition_value(&tables(), &t, &[], &ctx())
                .unwrap()
                .uncalibrated
        );
        assert!(
            !curio_compare(&tables(), &t, "c1")
                .with_item
                .unwrap()
                .uncalibrated
        );
    }

    #[test]
    fn weight_shares_sum_to_one_and_are_scale_free() {
        let s = w().shares().unwrap();
        let sum: f64 = s.iter().map(|(_, x)| x).sum();
        assert!(close(sum, 1.0), "{sum}");
        // Total of the test weights: 1+100+1000+10+20+5000+20000+5+50+1000.
        let total = 27186.0;
        let gold = s.iter().find(|(f, _)| *f == WeightField::Gold).unwrap().1;
        assert!(close(gold, 1.0 / total));
        let wipe = s.iter().find(|(f, _)| *f == WeightField::Wipe).unwrap().1;
        assert!(close(wipe, 20000.0 / total));
        let mut k = w();
        k.gold *= 3.0;
        k.heirloom *= 3.0;
        k.trinket *= 3.0;
        k.stress *= 3.0;
        k.hp *= 3.0;
        k.death *= 3.0;
        k.wipe *= 3.0;
        k.light *= 3.0;
        k.food *= 3.0;
        k.time *= 3.0;
        for (a, b) in s.iter().zip(k.shares().unwrap().iter()) {
            assert!(close(a.1, b.1));
        }
    }

    #[test]
    fn bad_weights_are_refused_everywhere() {
        let mut z = w();
        z.gold = 0.0;
        z.heirloom = 0.0;
        z.trinket = 0.0;
        z.stress = 0.0;
        z.hp = 0.0;
        z.death = 0.0;
        z.wipe = 0.0;
        z.light = 0.0;
        z.food = 0.0;
        z.time = 0.0;
        assert_eq!(na(z.shares()), Reason::WeightsAllZero);
        for f in WeightField::ALL {
            for bad in [-1.0, f64::NAN, f64::INFINITY] {
                let mut x = w();
                match f {
                    WeightField::Gold => x.gold = bad,
                    WeightField::Heirloom => x.heirloom = bad,
                    WeightField::Trinket => x.trinket = bad,
                    WeightField::Stress => x.stress = bad,
                    WeightField::Hp => x.hp = bad,
                    WeightField::Death => x.death = bad,
                    WeightField::Wipe => x.wipe = bad,
                    WeightField::Light => x.light = bad,
                    WeightField::Food => x.food = bad,
                    WeightField::Time => x.time = bad,
                }
                let want = Reason::BadWeight(f);
                assert_eq!(na(x.shares()), want);
                assert_eq!(na(expedition_value(&tables(), &x, &[], &ctx())), want);
                assert_eq!(
                    na(retreat_decision(&tables(), &x, &state(), &[], &ctx())),
                    want
                );
                assert_eq!(na(curio_compare(&tables(), &x, "c1").with_item), want);
            }
        }
    }

    // ---- monotonicity ----

    /// More loot never lowers the value (and strictly raises it here).
    #[test]
    fn more_loot_never_lowers_value() {
        let mut last = f64::NEG_INFINITY;
        for gold in [0.0, 50.0, 200.0, 201.0, 5000.0] {
            let mut t = tables();
            t.rooms
                .as_mut()
                .unwrap()
                .rooms
                .get_mut(&RoomType::Battle)
                .unwrap()
                .gold = Some(gold);
            let v = val(&t, &[battle_new()], &ctx()).unwrap().net;
            assert!(v >= last, "{gold}: {v} < {last}");
            if last.is_finite() {
                assert!(v > last);
            }
            last = v;
        }
        // The same for heirlooms, trinkets and curio gold.
        for pick in 0..3 {
            let mut last = f64::NEG_INFINITY;
            for n in [0.0, 1.0, 2.0, 7.0] {
                let mut t = tables();
                let p = t
                    .rooms
                    .as_mut()
                    .unwrap()
                    .rooms
                    .get_mut(&RoomType::Battle)
                    .unwrap();
                match pick {
                    0 => p.heirlooms = Some(n),
                    1 => p.trinkets = Some(n),
                    _ => {
                        t.curios
                            .as_mut()
                            .unwrap()
                            .curios
                            .get_mut("c1")
                            .unwrap()
                            .with_item
                            .as_mut()
                            .unwrap()
                            .gold = Some(n * 100.0)
                    }
                }
                let v = val(&t, &route(), &ctx()).unwrap().net;
                assert!(v > last, "{pick} {n}");
                last = v;
            }
        }
    }

    /// Higher risk never raises the value, for every combination of loot
    /// level, deaths and wipe probability on a grid.
    #[test]
    fn higher_risk_never_raises_value() {
        let t = tables();
        let probs = [0.0, 0.01, 0.05, 0.2, 0.5, 1.0];
        let deaths = [0.0, 0.1, 0.5, 1.0, 3.0];
        for (i, &p) in probs.iter().enumerate() {
            for (j, &d) in deaths.iter().enumerate() {
                let base = val(
                    &t,
                    &route(),
                    &RouteContext {
                        expected_hero_deaths: Some(d),
                        p_wipe: Some(p),
                        weeks: Some(0.5),
                    },
                )
                .unwrap()
                .net;
                if let Some(&p2) = probs.get(i + 1) {
                    let higher = val(
                        &t,
                        &route(),
                        &RouteContext {
                            expected_hero_deaths: Some(d),
                            p_wipe: Some(p2),
                            weeks: Some(0.5),
                        },
                    )
                    .unwrap()
                    .net;
                    assert!(higher < base, "p_wipe {p} -> {p2}");
                }
                if let Some(&d2) = deaths.get(j + 1) {
                    let higher = val(
                        &t,
                        &route(),
                        &RouteContext {
                            expected_hero_deaths: Some(d2),
                            p_wipe: Some(p),
                            weeks: Some(0.5),
                        },
                    )
                    .unwrap()
                    .net;
                    assert!(higher < base, "deaths {d} -> {d2}");
                }
            }
        }
        // More weeks never raises it either.
        let a = val(&t, &route(), &ctx()).unwrap().net;
        let b = val(
            &t,
            &route(),
            &RouteContext {
                weeks: Some(2.0),
                ..ctx()
            },
        )
        .unwrap()
        .net;
        assert!(b < a);
    }

    /// A wipe loses the loot: with p_wipe 1 the kept gain is 0.
    #[test]
    fn certain_wipe_keeps_no_loot() {
        let v = val(
            &tables(),
            &route(),
            &RouteContext {
                p_wipe: Some(1.0),
                ..ctx()
            },
        )
        .unwrap();
        assert!(close(v.kept_gain, 0.0));
        assert!(close(v.risk_cost, 0.1 * 5000.0 + 20000.0));
    }

    /// Higher costs never raise the value.
    #[test]
    fn higher_costs_never_raise_value() {
        let base = val(&tables(), &route(), &ctx()).unwrap().net;
        let edits: [fn(&mut ValueTables); 6] = [
            |t| t.traps.as_mut().unwrap().hp_loss_percent = Some(40.0),
            |t| t.traps.as_mut().unwrap().disarm_chance = Some(0.1),
            |t| t.obstacles.as_mut().unwrap().by_hand_light = Some(60.0),
            |t| t.resources.as_mut().unwrap().light_per_new_area = Some(9.0),
            |t| t.resources.as_mut().unwrap().food_per_visit = Some(2.0),
            |t| {
                t.rooms
                    .as_mut()
                    .unwrap()
                    .rooms
                    .get_mut(&RoomType::Battle)
                    .unwrap()
                    .stress = Some(30.0)
            },
        ];
        for (i, e) in edits.iter().enumerate() {
            let mut t = tables();
            e(&mut t);
            assert!(val(&t, &route(), &ctx()).unwrap().net < base, "edit {i}");
        }
    }

    #[test]
    fn value_is_deterministic() {
        let a = val(&tables(), &route(), &ctx()).unwrap();
        for _ in 0..10 {
            assert_eq!(a, val(&tables(), &route(), &ctx()).unwrap());
        }
        let d = retreat_decision(&tables(), &w(), &state(), &route(), &ctx());
        assert_eq!(
            d,
            retreat_decision(&tables(), &w(), &state(), &route(), &ctx())
        );
    }

    /// The gold weight scales every gold amount (room loot, curio loot,
    /// shovel price, forfeited reward) and the heirloom weight every heirloom
    /// count, in rooms and in curios.
    #[test]
    fn gold_and_heirloom_weights_apply_to_every_amount() {
        let mut k = w();
        k.gold = 2.0;
        let mut t = tables();
        t.curios.as_mut().unwrap().curios.insert(
            "c2".into(),
            CurioEntry {
                with_item: Some(CurioOutcome {
                    gold: Some(10.0),
                    heirlooms: Some(3.0),
                    stress: Some(0.0),
                    hp_loss_percent: Some(0.0),
                    light_delta: Some(0.0),
                    p_negative: Some(0.0),
                }),
                without_item: None,
            },
        );
        // Curio: 10*2 + 3*100 = 320.
        let c = curio_compare(&t, &k, "c2").with_item.unwrap();
        assert!(close(c.gain, 320.0) && close(c.net, 320.0), "{c:?}");
        let z = RouteContext {
            expected_hero_deaths: Some(0.0),
            p_wipe: Some(0.0),
            weeks: Some(0.0),
        };
        // Room: 200*2 + 1*100 + 0 = 500 (trinkets 0).
        let v = expedition_value(&t, &k, &[battle_new()], &z).unwrap();
        assert!(close(v.gain, 500.0), "{v:?}");
        // Shovel: 250 * 2 = 500, plus light 1*5 and food 25 -> 530.
        let v = expedition_value(
            &t,
            &k,
            &[Visit::Obstacle {
                method: ObstacleMethod::Shovel,
                area: Area::Explored,
            }],
            &z,
        )
        .unwrap();
        assert!(close(v.cost, 530.0), "{v:?}");
        // Forfeited reward 100 gold, nothing else left: score 100 * 2 = 200.
        let s = RetreatState {
            forfeited_reward: Some(100.0),
            ..state()
        };
        let d = retreat_decision(&t, &k, &s, &[], &z).unwrap();
        assert!(close(d.continue_score.unwrap(), 200.0), "{d:?}");
    }

    /// Boundaries: a by-hand `p_negative` equal to the threshold is not
    /// risky.
    #[test]
    fn risky_threshold_is_strict() {
        let mut t = tables();
        t.curios.as_mut().unwrap().risky_p_negative = Some(0.4);
        assert_eq!(
            curio_compare(&t, &w(), "c1").reason,
            Some(ReasonCode::CurioWithKey)
        );
    }

    // ---- retreat ----

    fn decide(s: &RetreatState, r: &[Visit]) -> Valued<RetreatDecision> {
        retreat_decision(&tables(), &w(), s, r, &ctx())
    }

    /// With the test route the net is -2530, so a healthy party with no
    /// forfeited reward retreats on value, with the score reported.
    #[test]
    fn retreats_when_continuing_is_not_worth_it() {
        let d = decide(&state(), &route()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Retreat);
        assert_eq!(d.reason, ReasonCode::ContinueValueLow);
        assert!(d.guards.is_empty());
        assert!(close(d.continue_score.unwrap(), -2530.0));
        assert!(d.uncalibrated);
    }

    /// A forfeited reward of 4000 gold-eq: -2530 + 0.95 * 4000 = 1270 > 0.
    #[test]
    fn continues_when_reward_outweighs_the_rest() {
        let s = RetreatState {
            forfeited_reward: Some(4000.0),
            ..state()
        };
        let d = decide(&s, &route()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Continue);
        assert_eq!(d.reason, ReasonCode::ContinueValueOk);
        assert!(close(d.continue_score.unwrap(), 1270.0));
        // The margin is strict: a score equal to the margin retreats.
        let mut t = tables();
        t.retreat.as_mut().unwrap().min_continue_margin = Some(1270.0);
        let d = retreat_decision(&t, &w(), &s, &route(), &ctx()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Retreat);
        t.retreat.as_mut().unwrap().min_continue_margin = Some(1269.0);
        let d = retreat_decision(&t, &w(), &s, &route(), &ctx()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Continue);
    }

    #[test]
    fn each_guard_fires_on_a_strict_inequality() {
        // (state edit, expected reason, boundary state that must not fire)
        type Edit = fn(&mut RetreatState);
        let cases: [(Edit, ReasonCode, Edit); 4] = [
            (
                |s| s.worst_hp_fraction = Some(0.29),
                ReasonCode::HpLow,
                |s| s.worst_hp_fraction = Some(0.3),
            ),
            (
                |s| s.worst_stress = Some(81.0),
                ReasonCode::StressHigh,
                |s| s.worst_stress = Some(80.0),
            ),
            (
                |s| s.light = Some(24.0),
                ReasonCode::LightLow,
                |s| s.light = Some(25.0),
            ),
            (
                |s| s.food = Some(1.0),
                ReasonCode::FoodLow,
                |s| s.food = Some(2.0),
            ),
        ];
        let rich = RetreatState {
            forfeited_reward: Some(1.0e6),
            ..state()
        };
        for (fire, reason, edge) in cases {
            let mut s = rich;
            fire(&mut s);
            let d = decide(&s, &route()).unwrap();
            assert_eq!(d.reason, reason);
            assert_eq!(d.guards, vec![reason]);
            assert_eq!(d.continue_score, None);
            let mut s = rich;
            edge(&mut s);
            let d = decide(&s, &route()).unwrap();
            assert!(d.guards.is_empty(), "{reason:?} fired at its boundary");
            assert_eq!(d.verdict, RetreatVerdict::Continue);
        }
    }

    #[test]
    fn guard_choice_between_camp_and_retreat() {
        // Light low, camp available, food enough: camp.
        let s = RetreatState {
            light: Some(10.0),
            ..state()
        };
        let d = decide(&s, &route()).unwrap();
        assert_eq!(
            (d.verdict, d.reason),
            (RetreatVerdict::Camp, ReasonCode::LightLow)
        );
        // No camp available: retreat.
        let s2 = RetreatState {
            camp_available: Some(false),
            ..s
        };
        assert_eq!(
            decide(&s2, &route()).unwrap().verdict,
            RetreatVerdict::Retreat
        );
        // Food is the problem: never camp.
        let s3 = RetreatState {
            food: Some(1.0),
            ..state()
        };
        assert_eq!(
            decide(&s3, &route()).unwrap().verdict,
            RetreatVerdict::Retreat
        );
        // Food above the low line but below the camp cost: retreat; food
        // exactly equal to the camp cost: camp.
        let mut t = tables();
        t.retreat.as_mut().unwrap().camp_food_cost = Some(6.0);
        let d = retreat_decision(&t, &w(), &s, &route(), &ctx()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Retreat);
        t.retreat.as_mut().unwrap().camp_food_cost = Some(5.0);
        let d = retreat_decision(&t, &w(), &s, &route(), &ctx()).unwrap();
        assert_eq!(d.verdict, RetreatVerdict::Camp);
        // Several guards: all listed in the fixed order, the first decides.
        let s4 = RetreatState {
            light: Some(1.0),
            food: Some(0.0),
            worst_stress: Some(99.0),
            worst_hp_fraction: Some(0.1),
            ..state()
        };
        let d = decide(&s4, &route()).unwrap();
        assert_eq!(
            d.guards,
            vec![
                ReasonCode::HpLow,
                ReasonCode::StressHigh,
                ReasonCode::LightLow,
                ReasonCode::FoodLow
            ]
        );
        assert_eq!(d.reason, ReasonCode::HpLow);
    }

    /// A guard-triggered retreat does not need the loot tables.
    #[test]
    fn guard_retreat_does_not_need_value_tables() {
        let mut t = ValueTables {
            retreat: tables().retreat,
            ..ValueTables::default()
        };
        let s = RetreatState {
            light: Some(0.0),
            ..state()
        };
        let d = retreat_decision(&t, &w(), &s, &route(), &RouteContext::default()).unwrap();
        assert_eq!(d.reason, ReasonCode::LightLow);
        // The value branch does need them.
        assert_eq!(
            na(retreat_decision(&t, &w(), &state(), &route(), &ctx())),
            Reason::MissingTable(Table::Rooms)
        );
        t.rooms = tables().rooms;
        assert_eq!(
            na(retreat_decision(
                &t,
                &w(),
                &state(),
                &[battle_new()],
                &ctx()
            )),
            Reason::MissingTable(Table::Resources)
        );
    }

    /// Every threshold and every state field, `None` one at a time, is
    /// refused: a `None` never silently skips a guard.
    #[test]
    fn retreat_none_inputs_each_give_their_reason() {
        type TEdit = fn(&mut RetreatThresholds);
        let th: [(Input, TEdit); 6] = [
            (Input::MinLight, |t| t.min_light = None),
            (Input::MinFood, |t| t.min_food = None),
            (Input::MaxStress, |t| t.max_stress = None),
            (Input::MinHpFraction, |t| t.min_hp_fraction = None),
            (Input::MinContinueMargin, |t| t.min_continue_margin = None),
            (Input::CampFoodCost, |t| t.camp_food_cost = None),
        ];
        for (input, e) in th {
            let mut t = tables();
            e(t.retreat.as_mut().unwrap());
            assert_eq!(
                na(retreat_decision(&t, &w(), &state(), &route(), &ctx())),
                Reason::MissingInput(input)
            );
        }
        type SEdit = fn(&mut RetreatState);
        let st: [(Input, SEdit); 6] = [
            (Input::StateLight, |s| s.light = None),
            (Input::StateFood, |s| s.food = None),
            (Input::StateWorstStress, |s| s.worst_stress = None),
            (Input::StateWorstHpFraction, |s| s.worst_hp_fraction = None),
            (Input::CampAvailable, |s| s.camp_available = None),
            (Input::ForfeitedReward, |s| s.forfeited_reward = None),
        ];
        for (input, e) in st {
            let mut s = state();
            e(&mut s);
            assert_eq!(na(decide(&s, &route())), Reason::MissingInput(input));
        }
        // Invalid values are refused too.
        let s = RetreatState {
            worst_hp_fraction: Some(1.5),
            ..state()
        };
        assert_eq!(
            na(decide(&s, &route())),
            Reason::InvalidInput(Input::StateWorstHpFraction)
        );
    }

    /// Value-branch inputs reach the retreat function as the same reasons.
    #[test]
    fn retreat_value_branch_propagates_value_reasons() {
        let c = RouteContext {
            weeks: None,
            ..ctx()
        };
        assert_eq!(
            na(retreat_decision(&tables(), &w(), &state(), &route(), &c)),
            Reason::MissingInput(Input::Weeks)
        );
        let mut t = tables();
        t.traps = None;
        assert_eq!(
            na(retreat_decision(&t, &w(), &state(), &route(), &ctx())),
            Reason::MissingTable(Table::Traps)
        );
    }

    /// More loot left on the map never turns Continue into Retreat; more
    /// risk never turns Retreat into Continue.
    #[test]
    fn retreat_is_monotone_in_loot_and_risk() {
        let s = RetreatState {
            forfeited_reward: Some(0.0),
            ..state()
        };
        let mut seen_continue = false;
        for gold in [0.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0] {
            let mut t = tables();
            t.rooms
                .as_mut()
                .unwrap()
                .rooms
                .get_mut(&RoomType::Treasure)
                .unwrap()
                .gold = Some(gold);
            let r = [Visit::Room {
                room: RoomType::Treasure,
                area: Area::New,
            }];
            let d = retreat_decision(&t, &w(), &s, &r, &ctx()).unwrap();
            if d.verdict == RetreatVerdict::Continue {
                seen_continue = true;
            } else {
                assert!(!seen_continue, "loot {gold} fell back to retreat");
            }
        }
        assert!(seen_continue, "the grid never reached Continue");
        let mut was_retreat = false;
        for p in [0.0, 0.1, 0.3, 0.6, 1.0] {
            let c = RouteContext {
                p_wipe: Some(p),
                ..ctx()
            };
            let mut t = tables();
            t.rooms
                .as_mut()
                .unwrap()
                .rooms
                .get_mut(&RoomType::Treasure)
                .unwrap()
                .gold = Some(8000.0);
            let r = [Visit::Room {
                room: RoomType::Treasure,
                area: Area::New,
            }];
            let d = retreat_decision(&t, &w(), &s, &r, &c).unwrap();
            if d.verdict == RetreatVerdict::Retreat {
                was_retreat = true;
            } else {
                assert!(!was_retreat, "risk {p} flipped retreat to continue");
            }
        }
        assert!(was_retreat, "the grid never reached Retreat");
    }

    /// The verdict type has no abandon (spec 6.4, O2): the match is
    /// exhaustive over three variants.
    #[test]
    fn verdict_has_three_variants_and_no_abandon() {
        for v in [
            RetreatVerdict::Continue,
            RetreatVerdict::Camp,
            RetreatVerdict::Retreat,
        ] {
            match v {
                RetreatVerdict::Continue | RetreatVerdict::Camp | RetreatVerdict::Retreat => {}
            }
        }
    }

    #[test]
    fn reason_codes_are_unique_snake_case() {
        let codes = [
            ReasonCode::CurioWithKey,
            ReasonCode::CurioWithoutKeyRisky,
            ReasonCode::LightLow,
            ReasonCode::FoodLow,
            ReasonCode::StressHigh,
            ReasonCode::HpLow,
            ReasonCode::ContinueValueLow,
            ReasonCode::ContinueValueOk,
        ]
        .map(ReasonCode::code);
        let mut sorted = codes.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), codes.len());
        assert!(
            codes
                .iter()
                .all(|c| c.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_'))
        );
        let u = Unavailable(Reason::MissingTable(Table::Curios));
        assert_eq!(u.0.code(), "missing_table");
        assert!(u.to_string().starts_with("n/a: missing_table"));
    }
}
