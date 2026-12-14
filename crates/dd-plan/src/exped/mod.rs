//! Expedition simulator v0 (planner.md 3.4, sprint 2 item A2): a
//! **movement-free** run through a dungeon, written as an ordered list of
//! abstract [`Step`]s (walk, corridor, fight, camp). Fights come from a fight
//! kernel table ([`crate::kernel`]), not from re-simulating combat.
//!
//! Contract:
//! - **Deterministic**: the same spec and seed give the same [`RunOutcome`]
//!   on any thread count. Every random draw uses a stream derived from
//!   `(seed, step index, purpose)`, so two supply plans on the same seed see
//!   the same fight samples (paired comparison).
//! - **Never guesses** (CLAUDE.md rule 3): an input that is `None`, a
//!   mechanic the module does not model, or a kernel key the table lacks makes
//!   the run return [`Na`] and increments the per-mechanic counter
//!   ([`NaCounters`]); nothing is replaced by a default.
//! - **Fidelity ledger**: [`LEDGER`] lists every mechanic once as
//!   `Modelled`, `Approximated` or `Unsupported` with its source tag; a test
//!   checks that each `Unsupported` mechanic really returns "n/a".
//!
//! Source tags: **[wiki]** = second-hand wiki summary in
//! `docs/research/rules-batch1-*.md` (read through a summarising fetch; not
//! checked against the game); **[design]** = our modelling choice;
//! **[unverified]** = a guess named as a switch. Nothing here was measured in
//! the game.

pub mod provision;
pub mod sim;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use dd_sim::camp::CampRules;

use crate::kernel::ModeKey;

/// How faithfully a mechanic is simulated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fidelity {
    /// Implemented with its sourced rule.
    Modelled,
    /// Implemented with a simplification (a named switch or a documented
    /// approximation).
    Approximated,
    /// Not implemented: an input that needs it returns [`Na`].
    Unsupported,
}

/// Every mechanic the expedition simulator knows about. One ledger row each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mechanic {
    /// Required inputs present (`None` is "n/a", never a default).
    SpecInput,
    /// Light lost per step into new and explored areas.
    LightLoss,
    /// Torch use to raise light.
    TorchUse,
    /// Combat effects of the light band (through the kernel key only).
    LightBands,
    /// Corridor hunger check on re-entry.
    CorridorHunger,
    /// Corridor hunger check on first entry of a corridor.
    HungerFirstEntry,
    /// Camp meal tiers and food cost.
    CampMeal,
    /// Night ambush after camping.
    CampAmbush,
    /// Camping skills.
    CampSkills,
    /// Fights drawn from the kernel table.
    FightKernel,
    /// HP and stress carried from fight to fight.
    HpCarryOver,
    /// Map movement abstracted to steps.
    Movement,
    /// Rule-based provisioning arithmetic.
    Provisioning,
    /// Afflictions and virtues (stress 100 resolve test and act-outs).
    Afflictions,
    /// Curios.
    Curio,
    /// Traps.
    Trap,
    /// Obstacles.
    Obstacle,
    /// Boss fights.
    Boss,
    /// Shambler ambush at light 0 in hallways.
    ShamblerAmbush,
    /// Voluntary retreat during the route.
    VoluntaryRetreat,
}

impl Mechanic {
    /// Number of mechanics.
    pub const COUNT: usize = 20;

    /// All mechanics in ledger order.
    pub const ALL: [Mechanic; Mechanic::COUNT] = [
        Mechanic::SpecInput,
        Mechanic::LightLoss,
        Mechanic::TorchUse,
        Mechanic::LightBands,
        Mechanic::CorridorHunger,
        Mechanic::HungerFirstEntry,
        Mechanic::CampMeal,
        Mechanic::CampAmbush,
        Mechanic::CampSkills,
        Mechanic::FightKernel,
        Mechanic::HpCarryOver,
        Mechanic::Movement,
        Mechanic::Provisioning,
        Mechanic::Afflictions,
        Mechanic::Curio,
        Mechanic::Trap,
        Mechanic::Obstacle,
        Mechanic::Boss,
        Mechanic::ShamblerAmbush,
        Mechanic::VoluntaryRetreat,
    ];

    /// Stable index into [`Mechanic::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// Stable short name (log key).
    pub fn name(self) -> &'static str {
        match self {
            Mechanic::SpecInput => "spec_input",
            Mechanic::LightLoss => "light_loss",
            Mechanic::TorchUse => "torch_use",
            Mechanic::LightBands => "light_bands",
            Mechanic::CorridorHunger => "corridor_hunger",
            Mechanic::HungerFirstEntry => "hunger_first_entry",
            Mechanic::CampMeal => "camp_meal",
            Mechanic::CampAmbush => "camp_ambush",
            Mechanic::CampSkills => "camp_skills",
            Mechanic::FightKernel => "fight_kernel",
            Mechanic::HpCarryOver => "hp_carry_over",
            Mechanic::Movement => "movement",
            Mechanic::Provisioning => "provisioning",
            Mechanic::Afflictions => "afflictions",
            Mechanic::Curio => "curio",
            Mechanic::Trap => "trap",
            Mechanic::Obstacle => "obstacle",
            Mechanic::Boss => "boss",
            Mechanic::ShamblerAmbush => "shambler_ambush",
            Mechanic::VoluntaryRetreat => "voluntary_retreat",
        }
    }
}

/// One row of the fidelity ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntry {
    /// The mechanic.
    pub mechanic: Mechanic,
    /// Code module that owns it.
    pub module: &'static str,
    /// Fidelity under the default configuration.
    pub fidelity: Fidelity,
    /// Source tag of the rule or the simplification.
    pub tag: &'static str,
    /// What is and is not done.
    pub note: &'static str,
}

const fn row(
    mechanic: Mechanic,
    module: &'static str,
    fidelity: Fidelity,
    tag: &'static str,
    note: &'static str,
) -> LedgerEntry {
    LedgerEntry {
        mechanic,
        module,
        fidelity,
        tag,
        note,
    }
}

use Fidelity::{Approximated, Modelled, Unsupported};

/// The fidelity ledger (one row per [`Mechanic`], in [`Mechanic::ALL`]
/// order). Tags: see the module docs.
pub const LEDGER: [LedgerEntry; Mechanic::COUNT] = [
    row(
        Mechanic::SpecInput,
        "exped::sim",
        Modelled,
        "[design]",
        "hero HP, max HP, stress and food/torch counts must be present; None returns n/a",
    ),
    row(
        Mechanic::LightLoss,
        "exped::sim",
        Approximated,
        "[wiki] 1 per explored, 6 per new area (7 Stygian/Bloodmoon)",
        "what one \"area\" step is (room, hall tile) is [unverified]; the route states the counts",
    ),
    row(
        Mechanic::TorchUse,
        "exped::sim",
        Approximated,
        "[wiki] torch +25; cap 100 is [unverified]",
        "at the end of a walk step, after its light loss, the party uses torches while light is at or below a policy threshold [design]; a zero torch gain or a threshold at or above the cap returns n/a",
    ),
    row(
        Mechanic::LightBands,
        "exped::sim",
        Approximated,
        "[wiki] band ranges; effects [design]",
        "band effects on combat enter only through the kernel key; scouting, surprise, loot and stress modifiers are not modelled outside fights",
    ),
    row(
        Mechanic::CorridorHunger,
        "exped::sim",
        Approximated,
        "[wiki] re-entry chance by band, heal 5%, refuse -20% HP +20 stress",
        "buffer length in corridors and food per hero when some are dead are [unverified]; refusal cannot kill by default [unverified]",
    ),
    row(
        Mechanic::HungerFirstEntry,
        "exped::sim",
        Unsupported,
        "[unverified] the wiki gives no first-entry chance",
        "an unbuffered first-entry corridor returns n/a unless the caller sets HungerRules::first_entry_chance",
    ),
    row(
        Mechanic::CampMeal,
        "exped::sim",
        Approximated,
        "[wiki] meal table via dd_sim::camp (data rows in rules.json meals_table)",
        "cost rounding and stress sign are unverified in dd-sim; an unaffordable tier falls back to the best affordable one [design]",
    ),
    row(
        Mechanic::CampAmbush,
        "exped::sim",
        Approximated,
        "[wiki] 33% unless prevented",
        "the ambush fight is named by the route; Unknown returns n/a; preventing skills are not modelled",
    ),
    row(
        Mechanic::CampSkills,
        "exped::sim",
        Unsupported,
        "[wiki] skill list only; numbers not read from data",
        "a camp step that asks for skills returns n/a",
    ),
    row(
        Mechanic::FightKernel,
        "exped::sim",
        Approximated,
        "[design] empirical kernel samples from dd-sim rollouts",
        "no per-turn combat; combat items, retreat decisions and surprise are whatever the generator policy did; a missing key returns n/a, no nearby-key fallback",
    ),
    row(
        Mechanic::HpCarryOver,
        "exped::sim",
        Approximated,
        "[design]",
        "the kernel is generated at three party-HP bands; the sampled loss is applied as a fraction of max HP to the current HP (never kills unless the sample says died)",
    ),
    row(
        Mechanic::Movement,
        "exped::sim",
        Approximated,
        "[design]",
        "no map, no positions, no travel order: the route is given as steps",
    ),
    row(
        Mechanic::Provisioning,
        "exped::provision",
        Approximated,
        "[design]",
        "dry-run torch count and expected food plus a margin; prices, inventory capacity and stack sizes beyond what the caller passes are not modelled; short-quest firewood is unknown",
    ),
    row(
        Mechanic::Afflictions,
        "exped::sim",
        Unsupported,
        "[wiki] thresholds and tables in rules-batch1-afflictions-light-food.md",
        "a hero reaching 100 stress (the resolve test) returns n/a",
    ),
    row(
        Mechanic::Curio,
        "exped::sim",
        Unsupported,
        "[unverified] outcome tables not read",
        "a curio step returns n/a",
    ),
    row(
        Mechanic::Trap,
        "exped::sim",
        Unsupported,
        "[unverified] trap rules not sourced",
        "a trap step returns n/a",
    ),
    row(
        Mechanic::Obstacle,
        "exped::sim",
        Unsupported,
        "[wiki] dd_sim::obstacle exists, not wired here (A7d)",
        "an obstacle step returns n/a",
    ),
    row(
        Mechanic::Boss,
        "exped::sim",
        Unsupported,
        "[unverified] per-boss mechanics (A7e)",
        "a boss step returns n/a",
    ),
    row(
        Mechanic::ShamblerAmbush,
        "exped::sim",
        Unsupported,
        "[wiki] 1/8/12% by dungeon rank at light 0",
        "a hallway fight at light 0 returns n/a (switch ExpedRules::shambler_strict)",
    ),
    row(
        Mechanic::VoluntaryRetreat,
        "exped::sim",
        Unsupported,
        "[design]",
        "the party always walks the whole route; a retreat step returns n/a",
    ),
];

/// The ledger row of a mechanic.
pub fn ledger_entry(m: Mechanic) -> &'static LedgerEntry {
    &LEDGER[m.index()]
}

/// "Not available": the expedition simulator has no answer, with the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Na {
    /// The mechanic that blocked the answer.
    pub mechanic: Mechanic,
    /// Why.
    pub why: NaReason,
}

/// Why a run is n/a.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NaReason {
    /// The mechanic is not modelled.
    Unsupported,
    /// A required input is `None` (name of the field).
    MissingInput(&'static str),
    /// The kernel table has no samples for the fight's key.
    KernelMiss,
    /// The kernel samples do not fit the living party.
    KernelShape,
    /// The only available kernel outcome is a truncated fight.
    KernelTruncated,
    /// The input is malformed (name of the problem).
    Invalid(&'static str),
}

impl fmt::Display for Na {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "n/a: {} ({:?})", self.mechanic.name(), self.why)
    }
}

impl std::error::Error for Na {}

/// Per-mechanic count of "n/a" answers, safe to share between threads.
#[derive(Debug, Default)]
pub struct NaCounters {
    counts: [AtomicU64; Mechanic::COUNT],
}

impl NaCounters {
    /// Counts one n/a for `m`.
    pub fn bump(&self, m: Mechanic) {
        self.counts[m.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// The count for `m`.
    pub fn get(&self, m: Mechanic) -> u64 {
        self.counts[m.index()].load(Ordering::Relaxed)
    }

    /// Sum over all mechanics.
    pub fn total(&self) -> u64 {
        self.counts.iter().map(|c| c.load(Ordering::Relaxed)).sum()
    }
}

/// A hero as the expedition starts. `None` fields were not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeroSnap {
    /// Class id (game id).
    pub class: String,
    /// Current HP.
    pub hp: Option<i16>,
    /// Max HP.
    pub max_hp: Option<i16>,
    /// Stress.
    pub stress: Option<i16>,
}

/// What the party carries. `None` fields were not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Supplies {
    /// Food items.
    pub food: Option<u32>,
    /// Torches.
    pub torches: Option<u32>,
    /// Firewood (needed only for camp steps).
    pub firewood: Option<u32>,
}

/// What a night ambush after a camp would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmbushSpec {
    /// An ambush starts this encounter (kernel id).
    Fight(String),
    /// The party has a way to prevent it; no roll.
    Prevented,
    /// The route does not say: the camp step is n/a.
    Unknown,
}

/// One abstract step of the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Walk: light is lost for `new_areas` steps into unexplored areas and
    /// `explored_areas` steps through explored ones.
    Walk {
        /// Steps into unexplored areas.
        new_areas: u16,
        /// Steps through explored areas.
        explored_areas: u16,
    },
    /// A corridor where a hunger check can happen.
    Corridor {
        /// The corridor was entered before (re-entry).
        reentry: bool,
    },
    /// A fight drawn from the kernel.
    Fight {
        /// Kernel encounter id.
        encounter: String,
        /// The fight is in a hallway (matters at light 0).
        hallway: bool,
    },
    /// Camp: eat a meal, reset light, maybe an ambush.
    Camp {
        /// Meal row id (`type` in the meals table).
        meal: String,
        /// The night ambush.
        ambush: AmbushSpec,
        /// Camping skills are used (unsupported in v0).
        skills: bool,
    },
    /// A curio (unsupported).
    Curio,
    /// A trap (unsupported).
    Trap,
    /// An obstacle (unsupported).
    Obstacle,
    /// A boss fight (unsupported).
    Boss,
    /// A voluntary retreat (unsupported).
    VoluntaryRetreat,
}

/// A run to simulate, **from the start of an expedition only**: the starting
/// light (`LightRules::start`) and the fresh hunger buffer are rule values,
/// not read values, so this spec must not be reused mid-expedition (a mid-run
/// planner needs current light and buffer as `Option` inputs; that is not
/// supported in v0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpedSpec {
    /// The party, front rank first (1 to 4 heroes).
    pub party: Vec<HeroSnap>,
    /// Carried supplies.
    pub supplies: Supplies,
    /// The route, including the way back.
    pub route: Vec<Step>,
}

/// Light economy numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightRules {
    /// Light on entering a dungeon [wiki].
    pub start: u8,
    /// Light lost per step into a new area [wiki: 6; 7 in Stygian and
    /// Bloodmoon].
    pub new_area_loss: u8,
    /// Light lost per step through an explored area [wiki].
    pub explored_loss: u8,
    /// Light after camping [wiki: refills to full].
    pub camp_reset: u8,
    /// Light a torch adds [wiki].
    pub torch_gain: u8,
    /// Highest light [unverified cap].
    pub cap: u8,
    /// Policy [design]: at the end of a walk step, after its light loss, use
    /// torches while light is at or below this and torches remain.
    pub torch_use_at_or_below: u8,
}

impl LightRules {
    /// The numbers for a mode [wiki].
    pub fn for_mode(mode: ModeKey) -> Self {
        Self {
            start: 100,
            new_area_loss: match mode {
                ModeKey::Base => 6,
                ModeKey::Stygian | ModeKey::Bloodmoon => 7,
            },
            explored_loss: 1,
            camp_reset: 100,
            torch_gain: 25,
            cap: 100,
            torch_use_at_or_below: 50,
        }
    }
}

/// Corridor hunger numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HungerRules {
    /// Re-entry check chance per [`crate::kernel::LightBand`] (indexed by
    /// [`crate::kernel::LightBand::index`]) [wiki: 7.5, 7.5, 10, 10, 12.5 percent].
    pub reentry_chance: [f32; 5],
    /// Chance on first entry of a corridor. `None` = unknown [unverified];
    /// an unbuffered first-entry corridor is then n/a.
    pub first_entry_chance: Option<f32>,
    /// Corridors after a check, a camp or the start in which no check
    /// happens [unverified reading of the wiki's "buffer"].
    pub buffer_corridors: u8,
    /// Food one living hero eats [wiki: 1 per party member].
    pub food_per_hero: u32,
    /// Fraction of max HP healed by eating [wiki: 5%].
    pub eat_heal: f32,
    /// Fraction of max HP lost by refusing [wiki: 20%].
    pub refuse_hp_loss: f32,
    /// Stress gained by refusing [wiki: 20].
    pub refuse_stress: i16,
    /// Refusing may kill [unverified; default false: HP stays at least 1].
    pub refusal_can_kill: bool,
}

impl Default for HungerRules {
    fn default() -> Self {
        Self {
            reentry_chance: [0.075, 0.075, 0.10, 0.10, 0.125],
            first_entry_chance: None,
            buffer_corridors: 2,
            food_per_hero: 1,
            eat_heal: 0.05,
            refuse_hp_loss: 0.20,
            refuse_stress: 20,
            refusal_can_kill: false,
        }
    }
}

/// All switches of one simulator.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpedRules {
    /// Mode overlay (selects light numbers and the kernel key).
    pub mode: ModeKey,
    /// Light.
    pub light: LightRules,
    /// Hunger.
    pub hunger: HungerRules,
    /// Camp meal model of `dd-sim`.
    pub camp: CampRules,
    /// Night ambush chance after camping [wiki 33%].
    pub ambush_chance: f32,
    /// A hallway fight at light 0 is n/a (Shambler not modelled).
    pub shambler_strict: bool,
}

impl ExpedRules {
    /// Defaults for a mode.
    pub fn for_mode(mode: ModeKey) -> Self {
        Self {
            mode,
            light: LightRules::for_mode(mode),
            hunger: HungerRules::default(),
            camp: CampRules::default(),
            ambush_chance: 0.33,
            shambler_strict: true,
        }
    }
}

impl Default for ExpedRules {
    fn default() -> Self {
        Self::for_mode(ModeKey::Base)
    }
}

/// Uses torches while `light` is at or below the policy threshold, one at a
/// time, as long as `available` allows and the light is below the cap.
/// Returns how many were used. Shared by the simulator and the provisioning
/// dry run so that the two cannot disagree.
///
/// n/a (`Invalid`) when the torch gain is 0 or the threshold is at or above
/// the cap: the policy would never settle (an unbounded dry run when
/// `available` is `None`).
pub(crate) fn use_torches(
    light: &mut u8,
    available: Option<u32>,
    r: &LightRules,
) -> Result<u32, Na> {
    if r.torch_gain == 0 {
        return Err(Na {
            mechanic: Mechanic::TorchUse,
            why: NaReason::Invalid("torch gain is 0"),
        });
    }
    if r.torch_use_at_or_below >= r.cap {
        return Err(Na {
            mechanic: Mechanic::TorchUse,
            why: NaReason::Invalid("torch threshold at or above the cap"),
        });
    }
    let mut used = 0u32;
    while *light <= r.torch_use_at_or_below && *light < r.cap && available.is_none_or(|a| used < a)
    {
        *light = (*light).saturating_add(r.torch_gain).min(r.cap);
        used += 1;
    }
    Ok(used)
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpedKind {
    /// The route was completed with at least one hero alive (goal met and
    /// party back; deaths do not disqualify, planner open question Q1).
    Clear,
    /// The party retreated (a fight kernel sample ended in a retreat).
    Retreat,
    /// Every hero died.
    Wipe,
}

/// The result of one run. Integers only, so equality is bit-exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunOutcome {
    /// How it ended.
    pub kind: ExpedKind,
    /// Heroes dead at the end.
    pub deaths: u8,
    /// Steps completed.
    pub steps_done: u16,
    /// Light at the end.
    pub light: u8,
    /// Food left.
    pub food: u32,
    /// Torches left.
    pub torches: u32,
    /// Firewood left (`None`: the spec did not give any).
    pub firewood: Option<u32>,
    /// Sum of living heroes' HP at the end.
    pub hp_sum: i32,
    /// Sum of living heroes' stress at the end.
    pub stress_sum: i32,
    /// Corridor hunger prompts the party could not meet (refused).
    pub hunger_refusals: u8,
    /// Camp steps skipped because no firewood was left.
    pub camps_skipped: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_has_one_row_per_mechanic_in_order() {
        for (i, (m, e)) in Mechanic::ALL.iter().zip(LEDGER.iter()).enumerate() {
            assert_eq!(m.index(), i);
            assert_eq!(e.mechanic, *m, "row {i} is out of order");
            assert!(!e.tag.is_empty() && !e.note.is_empty());
            assert_eq!(ledger_entry(*m).mechanic, *m);
        }
        let names: std::collections::BTreeSet<_> = Mechanic::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(names.len(), Mechanic::COUNT, "names are unique");
    }

    #[test]
    fn every_non_modelled_row_carries_a_tag() {
        for e in &LEDGER {
            if e.fidelity != Fidelity::Modelled {
                assert!(
                    e.tag.starts_with('['),
                    "{}: tag must start with a bracketed source label",
                    e.mechanic.name()
                );
            }
        }
    }

    #[test]
    fn torch_policy_stops_at_threshold_and_stock() {
        let r = LightRules::for_mode(ModeKey::Base);
        let mut light = 10u8;
        // 10 -> 35 -> 60 (above 50): two torches.
        assert_eq!(use_torches(&mut light, None, &r), Ok(2));
        assert_eq!(light, 60);
        let mut light = 10u8;
        assert_eq!(use_torches(&mut light, Some(1), &r), Ok(1));
        assert_eq!(light, 35);
        let mut light = 10u8;
        assert_eq!(use_torches(&mut light, Some(0), &r), Ok(0));
        assert_eq!(light, 10);
        let mut light = 51u8;
        assert_eq!(use_torches(&mut light, None, &r), Ok(0));
        // Exactly on the threshold counts as at or below.
        let mut light = 50u8;
        assert_eq!(use_torches(&mut light, None, &r), Ok(1));
        assert_eq!(light, 75);
    }

    #[test]
    fn torch_policy_that_cannot_settle_is_na() {
        let mut r = LightRules::for_mode(ModeKey::Base);
        r.torch_gain = 0;
        let mut light = 10u8;
        let e = use_torches(&mut light, None, &r).unwrap_err();
        assert_eq!(
            (e.mechanic, e.why),
            (Mechanic::TorchUse, NaReason::Invalid("torch gain is 0"))
        );
        let mut r = LightRules::for_mode(ModeKey::Base);
        r.torch_use_at_or_below = r.cap;
        assert!(use_torches(&mut light, None, &r).is_err());
        assert_eq!(light, 10);
    }

    #[test]
    fn counters_count_per_mechanic() {
        let c = NaCounters::default();
        c.bump(Mechanic::Curio);
        c.bump(Mechanic::Curio);
        c.bump(Mechanic::Trap);
        assert_eq!(c.get(Mechanic::Curio), 2);
        assert_eq!(c.get(Mechanic::Trap), 1);
        assert_eq!(c.get(Mechanic::Boss), 0);
        assert_eq!(c.total(), 3);
    }
}
