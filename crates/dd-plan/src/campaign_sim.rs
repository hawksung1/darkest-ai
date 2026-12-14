//! Campaign simulator v0 (sprint 2 item A5, planner.md 5.5 and 6.2): a weekly
//! loop over the expedition simulator ([`crate::exped`]) that answers "does
//! the final quest get done inside the mode's week and death limits".
//!
//! Contract (same as `exped`):
//! - **Deterministic**: a campaign depends only on its spec, its town policy
//!   and its seed; [`CampaignSim::run_batch`] gives the same vector at any
//!   thread count. Dice are drawn from streams derived from
//!   `(seed, week, purpose)`, so two town policies on the same seed see the
//!   same expedition dice in the same week (paired A/B).
//! - **Never guesses** (CLAUDE.md rule 3): an input that is `None`, a hero or
//!   stage that cannot be simulated, or an expedition that is n/a makes the
//!   run return [`CampaignNa`] and bumps a per-mechanic counter. The week
//!   counter, the hero-death counter and the boss progress have no confirmed
//!   save field yet (experiment E-CLK, `docs/research/rules-batch1-campaign-clocks.md`
//!   section 3), so they are `Option` inputs and `None` is n/a.
//! - **Fidelity ledger** ([`LEDGER`]): every mechanic is `Modelled`,
//!   `Approximated` or `Omitted`. Omitted means the mechanic is absent from
//!   the model without an n/a (the economy, hero growth, the Heart's forced
//!   deaths); the result is then a statement about the model, not the game,
//!   and the headline stays uncalibrated (`headline.rs`).
//!
//! Source tags: **[wiki]** second-hand wiki numbers in
//! `docs/research/rules-batch1-*.md` (read through a summarising fetch, never
//! checked against the game); **[design]** our modelling choice;
//! **[unverified]** a guess that is a named switch. Nothing here was measured
//! in the game and every kernel used in tests is invented.
//!
//! The planner's own town (A4) is a [`TownPolicy`] in [`crate::town_ab`], which
//! also holds the wallet-paying rules-only baseline it is compared with and
//! the synthetic economy both pay from; the A/B of "rules-only town vs
//! planner town" is [`compare`] over those two policies
//! (`docs/research/planner-ab-001.md`).

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use dd_sim::rng::{Pcg32, splitmix64};

use crate::campaign::{
    CampaignOutcome, CampaignState, Clock, ClockStatus, FailReason, FinalQuest, LimitSource,
    Limits, campaign_outcome,
};
use crate::exped::provision::{PairedDiff, paired_difference};
use crate::exped::sim::ExpedSim;
use crate::exped::{ExpedKind, ExpedSpec, HeroSnap, Na, NaReason, Step, Supplies};
use crate::kernel::KernelStamp;

/// Model version stamp written into every report.
pub const MODEL_VERSION: &str = "campaign-sim-v0";

/// Random stream purposes (mixed into the stream id).
const TOWN: u64 = 1;
const EXPED: u64 = 2;
const DEATHS: u64 = 3;

fn stream(seed: u64, week: u32, purpose: u64) -> u64 {
    splitmix64(seed ^ splitmix64(u64::from(week) | (purpose << 48)))
}

// ---------------------------------------------------------------------------
// Ledger

/// The mechanics of the campaign model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CampaignMechanic {
    /// Week and death counters against the mode limits.
    Clock,
    /// The ordered required stages (quests, bosses).
    Ladder,
    /// The roster of living heroes.
    Roster,
    /// The town visit (stress treatment, recruiting).
    TownVisit,
    /// Choosing the party for the next stage.
    PartyChoice,
    /// One expedition (the A2 simulator, with its own ledger).
    Expedition,
    /// Which hero died.
    DeathAttribution,
    /// Stress carried from an expedition into the roster.
    StressCarry,
    /// HP between expeditions.
    HpReset,
    /// Gold, heirlooms, building upgrades, prices.
    Economy,
    /// Levels, experience, equipment, trinkets, quirks, diseases.
    HeroGrowth,
    /// The Heart of Darkness fight and its forced deaths.
    FinalFight,
    /// Time spent in town: idle weeks and repeated treatment visits cost no
    /// time or gold.
    TownTime,
    /// Heroes treated in a visit are sent on the expedition of the same week.
    SameWeekDispatch,
    /// Rules for sending heroes back into a dungeon they already ran (the
    /// re-entry restriction after a quest and the stress reset after it).
    DungeonRerun,
}

impl CampaignMechanic {
    /// Number of mechanics.
    pub const COUNT: usize = 15;
    /// All mechanics, in ledger order.
    pub const ALL: [CampaignMechanic; Self::COUNT] = [
        CampaignMechanic::Clock,
        CampaignMechanic::Ladder,
        CampaignMechanic::Roster,
        CampaignMechanic::TownVisit,
        CampaignMechanic::PartyChoice,
        CampaignMechanic::Expedition,
        CampaignMechanic::DeathAttribution,
        CampaignMechanic::StressCarry,
        CampaignMechanic::HpReset,
        CampaignMechanic::Economy,
        CampaignMechanic::HeroGrowth,
        CampaignMechanic::FinalFight,
        CampaignMechanic::TownTime,
        CampaignMechanic::SameWeekDispatch,
        CampaignMechanic::DungeonRerun,
    ];

    /// Index into [`LEDGER`] and the counters.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Stable short name (log key).
    pub fn name(self) -> &'static str {
        match self {
            CampaignMechanic::Clock => "clock",
            CampaignMechanic::Ladder => "ladder",
            CampaignMechanic::Roster => "roster",
            CampaignMechanic::TownVisit => "town_visit",
            CampaignMechanic::PartyChoice => "party_choice",
            CampaignMechanic::Expedition => "expedition",
            CampaignMechanic::DeathAttribution => "death_attribution",
            CampaignMechanic::StressCarry => "stress_carry",
            CampaignMechanic::HpReset => "hp_reset",
            CampaignMechanic::Economy => "economy",
            CampaignMechanic::HeroGrowth => "hero_growth",
            CampaignMechanic::FinalFight => "final_fight",
            CampaignMechanic::TownTime => "town_time",
            CampaignMechanic::SameWeekDispatch => "same_week_dispatch",
            CampaignMechanic::DungeonRerun => "dungeon_rerun",
        }
    }
}

/// How faithfully a campaign mechanic is simulated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CampFidelity {
    /// Implemented as stated.
    Modelled,
    /// Implemented with a simplification (a named switch or a documented
    /// design choice).
    Approximated,
    /// Absent from the model; the run does not say so with an n/a, so the
    /// number is a statement about the model only.
    Omitted,
}

/// One ledger row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignLedgerEntry {
    /// The mechanic.
    pub mechanic: CampaignMechanic,
    /// Fidelity.
    pub fidelity: CampFidelity,
    /// Source tag, starting with a bracketed label.
    pub tag: &'static str,
    /// What is and is not done, and the direction of the bias if known.
    pub note: &'static str,
}

/// The fidelity ledger, one row per [`CampaignMechanic`] in order.
pub const LEDGER: [CampaignLedgerEntry; CampaignMechanic::COUNT] = [
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::Clock,
        fidelity: CampFidelity::Approximated,
        tag: "[wiki][unverified]",
        note: "limits Stygian 86 weeks / 12 deaths, Bloodmoon 100 / 16 are second-hand; \
               reaching vs exceeding a limit is a switch (Limits::fail_on_reaching); an \
               expedition advances the week by the stage's `weeks` (default 1, unverified); a \
               completion counts only with its own clock reading inside the limits; whether \
               the Heart's forced deaths count before it dies is unknown (research 1.10)",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::Ladder,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "the caller supplies the required stages in order; prerequisites, hero-level \
               brackets and optional quests are not known (research 2.5, 2.6) and are not \
               modelled; no side quests, so no levelling quests",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::Roster,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "heroes are a class, a max HP and a stress value; the roster size is not capped; \
               a hero with an unread max HP or stress is n/a when it matters",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::TownVisit,
        fidelity: CampFidelity::Approximated,
        tag: "[unverified]",
        note: "by the TownPolicy; the rules-only baseline treats a fixed number of the most \
               stressed heroes per visit and recruits free heroes up to a size; slots, amounts \
               and sizes are placeholders; treatment has no gold cost",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::PartyChoice,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "by the TownPolicy; an idle week passes when no safe party exists; party order \
               follows the policy and must match a kernel party label or the run is n/a",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::Expedition,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "one run of the A2 expedition simulator (docs/design/exped-sim.md section 3 has \
               its own ledger); any n/a there makes the campaign run n/a; boss, curio, trap \
               and obstacle steps are unsupported there, so a real final-dungeon ladder is \
               n/a until A7b-A7e",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::DeathAttribution,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "the expedition outcome has a death count, not names: the dead are drawn \
               uniformly without replacement from the party",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::StressCarry,
        fidelity: CampFidelity::Approximated,
        tag: "[design]",
        note: "the expedition outcome has the survivors' stress sum: every survivor gets the \
               rounded mean",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::HpReset,
        fidelity: CampFidelity::Approximated,
        tag: "[unverified]",
        note: "every expedition starts at full HP (HP is assumed restored in town, \
               [unverified]); no disease, no quirk effect on HP; a recruit arrives with stress \
               `TownRules::recruit_stress` (default 0, [unverified])",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::Economy,
        fidelity: CampFidelity::Omitted,
        tag: "[design]",
        note: "no gold, heirlooms, prices or building upgrades in the simulator: supplies and \
               recruits are free (bias: optimistic). The town A/B policies (`town_ab`) keep a \
               synthetic wallet in their own per-run `TownState` that the simulator never \
               reads, so the row stays Omitted",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::HeroGrowth,
        fidelity: CampFidelity::Omitted,
        tag: "[design]",
        note: "no levels, equipment, trinkets, quirks or diseases; the kernel key holds the \
               class order only (direction of the bias unknown)",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::FinalFight,
        fidelity: CampFidelity::Omitted,
        tag: "[wiki]",
        note: "the Heart's instant kills at 2/3 and 1/3 HP (research 1.9) are not modelled; a \
               final stage is whatever kernel fights the caller gives it (bias: optimistic)",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::TownTime,
        fidelity: CampFidelity::Omitted,
        tag: "[unverified]",
        note: "an idle week and a repeated stress-treatment visit cost nothing: treatment has \
               no gold cost and no slot or week limit across visits (bias: optimistic, the \
               clear rate and the week slack are too high)",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::SameWeekDispatch,
        fidelity: CampFidelity::Omitted,
        tag: "[unverified]",
        note: "a hero treated in the town visit is sent on the expedition of the same week \
               (bias: optimistic, a treated hero may not be available that week in the game)",
    },
    CampaignLedgerEntry {
        mechanic: CampaignMechanic::DungeonRerun,
        fidelity: CampFidelity::Omitted,
        tag: "[unverified]",
        note: "heroes may rerun Darkest Dungeon stages freely: the 'Never Again' re-entry \
               restriction and the stress reset after a Darkest Dungeon quest are not modelled \
               (bias: optimistic on re-entry, the stress reset would help the party and its \
               direction is not known)",
    },
];

/// The ledger row of a mechanic.
pub fn ledger_entry(m: CampaignMechanic) -> &'static CampaignLedgerEntry {
    &LEDGER[m.index()]
}

/// Names of the mechanics the model omits (the headline report lists them).
pub fn omitted_mechanics() -> Vec<&'static str> {
    LEDGER
        .iter()
        .filter(|e| e.fidelity == CampFidelity::Omitted)
        .map(|e| e.mechanic.name())
        .collect()
}

// ---------------------------------------------------------------------------
// n/a

/// Why a campaign run is n/a.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignNaWhy {
    /// A required input is `None` (name of the field).
    MissingInput(&'static str),
    /// The input is malformed (name of the problem).
    Invalid(&'static str),
    /// A mechanic or input the model cannot simulate (name of the problem).
    Unsupported(&'static str),
    /// The expedition simulator had no answer.
    Exped(Na),
}

/// "Not available": the campaign simulator has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignNa {
    /// The mechanic that blocked the answer.
    pub mechanic: CampaignMechanic,
    /// Why.
    pub why: CampaignNaWhy,
}

impl std::fmt::Display for CampaignNa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "n/a: {} ({:?})", self.mechanic.name(), self.why)
    }
}

impl std::error::Error for CampaignNa {}

fn na(mechanic: CampaignMechanic, why: CampaignNaWhy) -> CampaignNa {
    CampaignNa { mechanic, why }
}

/// Per-mechanic count of "n/a" answers, safe to share between threads.
#[derive(Debug, Default)]
pub struct CampaignNaCounters {
    counts: [AtomicU64; CampaignMechanic::COUNT],
}

impl CampaignNaCounters {
    /// The count for `m`.
    pub fn get(&self, m: CampaignMechanic) -> u64 {
        self.counts[m.index()].load(Ordering::Relaxed)
    }

    /// Sum over all mechanics.
    pub fn total(&self) -> u64 {
        self.counts.iter().map(|c| c.load(Ordering::Relaxed)).sum()
    }

    fn bump(&self, m: CampaignMechanic) {
        self.counts[m.index()].fetch_add(1, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Inputs

/// A living hero in the roster. `None` fields were not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeroSlot {
    /// Class id (game id).
    pub class: String,
    /// Max HP.
    pub max_hp: Option<i16>,
    /// Stress.
    pub stress: Option<i16>,
}

/// One required stage of the campaign (a quest, a boss).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// Quest id (game id) or a label.
    pub id: String,
    /// The expedition route (abstract steps, `exped::Step`).
    pub route: Vec<Step>,
    /// Supplies taken (`None` fields are n/a in the expedition simulator).
    pub supplies: Supplies,
    /// Heroes in the party, 1 to 4.
    pub party_size: usize,
    /// Weeks the stage occupies, at least 1 [unverified: 1 per expedition].
    pub weeks: u32,
    /// Counts towards "bosses killed" when cleared. Needs a [`Step::Boss`]
    /// in the route; a flag without one is `Unsupported` (the flag alone
    /// would be a guess), and a boss step is n/a in the expedition simulator
    /// until A7e, so a real boss ladder has no number yet.
    pub boss: bool,
    /// This is the final quest. Exactly the last stage of the ladder must be
    /// marked; the model does not guess which quest ends the game.
    pub is_final: bool,
}

/// A campaign to simulate from a given state.
#[derive(Debug, Clone, PartialEq)]
pub struct CampaignSpec {
    /// Mode limits (their `source` says whether the numbers are second-hand).
    pub limits: Limits,
    /// Current week and hero deaths (`None`: not read; the save field is
    /// unverified, E-CLK).
    pub clock: Clock,
    /// The living roster (`None`: not read).
    pub roster: Option<Vec<HeroSlot>>,
    /// Required stages already done (`None`: not read; the save field is
    /// unverified, E-CLK).
    pub done_stages: Option<usize>,
    /// All required stages in order, the last one is the final quest.
    pub ladder: Vec<Stage>,
}

/// Context handed to a [`TownPolicy`].
#[derive(Debug, Clone, Copy)]
pub struct TownCtx<'a> {
    /// Current week.
    pub week: u32,
    /// Hero deaths so far.
    pub deaths: u32,
    /// The mode limits.
    pub limits: &'a Limits,
    /// The stage that would be played next.
    pub stage: &'a Stage,
    /// Index of that stage in the ladder.
    pub stage_index: usize,
}

/// Per-run state a [`TownPolicy`] may keep between its visits (the synthetic
/// wallet of the town A/B, [`crate::town_ab`]). The simulator creates a
/// default one per run, hands it to every visit and never reads it: the
/// economy stays an `Omitted` row of the campaign ledger, and a policy that
/// uses this state says so in its own report (planner-ab-001 section 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TownState {
    /// Gold in the wallet (a policy-side number, never read from a save).
    pub gold: u64,
    /// Week of the previous visit (`None` before the first one).
    pub last_visit_week: Option<u32>,
    /// Ids of the building upgrades bought in this run.
    pub purchased: BTreeSet<String>,
}

/// What the campaign does in town and when choosing a party. Two kinds
/// exist: the rules-only baselines ([`RulesOnlyTown`], and the wallet-paying
/// baseline in [`crate::town_ab`]) and the planner's town (A4, also in
/// [`crate::town_ab`]).
pub trait TownPolicy: Sync {
    /// Stable id of the policy (written into reports).
    fn id(&self) -> &str;

    /// One town visit before an expedition: treat heroes, recruit. Draws
    /// only from `rng` so that the run stays deterministic. `state` is this
    /// run's private town state (fresh per run). n/a when a hero value it
    /// needs is `None`.
    fn visit(
        &self,
        ctx: &TownCtx<'_>,
        roster: &mut Vec<HeroSlot>,
        state: &mut TownState,
        rng: &mut Pcg32,
    ) -> Result<(), CampaignNa>;

    /// The party for the stage as roster indices in party order (front rank
    /// first), or `None` for an idle week (no safe party). Indices must be
    /// distinct and in range, and the length must be the stage's
    /// `party_size`.
    fn choose_party(
        &self,
        ctx: &TownCtx<'_>,
        roster: &[HeroSlot],
    ) -> Result<Option<Vec<usize>>, CampaignNa>;
}

/// Switches of the rules-only baseline town. All numbers are placeholders
/// **[unverified]**; none was read from the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TownRules {
    /// Class ids in the party order the baseline uses (front first). A hero
    /// whose class is not listed is n/a; the list also bounds recruiting.
    pub class_order: Vec<String>,
    /// Max HP of a recruit (unverified placeholder supplied by the caller).
    pub recruit_max_hp: i16,
    /// Heroes treated per visit (most stressed first).
    pub treat_slots: usize,
    /// Stress removed per treated hero.
    pub treat_amount: i16,
    /// A hero at or above this stress is not sent.
    pub send_stress_cap: i16,
    /// Recruits per visit while the roster is smaller than
    /// `class_order.len()`.
    pub recruits_per_visit: usize,
    /// Stress of a recruit (placeholder **[unverified]**: 0).
    pub recruit_stress: i16,
}

impl TownRules {
    /// Placeholder numbers: 2 treatments of 30 per visit, cap 75, 1 recruit
    /// per visit **[unverified]**.
    pub fn placeholder(class_order: Vec<String>, recruit_max_hp: i16) -> Self {
        Self {
            class_order,
            recruit_max_hp,
            treat_slots: 2,
            treat_amount: 30,
            send_stress_cap: 75,
            recruits_per_visit: 1,
            recruit_stress: 0,
        }
    }
}

/// The rules-only baseline town: treat the most stressed heroes, recruit the
/// first missing class, send the first heroes in class order that are under
/// the stress cap. No gold, no lookahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesOnlyTown {
    /// Its switches.
    pub rules: TownRules,
}

impl RulesOnlyTown {
    fn rank(&self, class: &str) -> Result<usize, CampaignNa> {
        self.rules
            .class_order
            .iter()
            .position(|c| c == class)
            .ok_or(na(
                CampaignMechanic::Roster,
                CampaignNaWhy::Unsupported("hero class is not in the policy's class order"),
            ))
    }
}

/// The baseline's recruiting: up to `recruits_per_visit` heroes, each of the
/// first class in the class order the roster lacks, while the roster is
/// smaller than the class order. Returns how many were added.
pub(crate) fn recruit_missing(r: &TownRules, roster: &mut Vec<HeroSlot>) -> usize {
    let mut added = 0;
    for _ in 0..r.recruits_per_visit {
        if roster.len() >= r.class_order.len() {
            break;
        }
        let missing = r
            .class_order
            .iter()
            .find(|c| !roster.iter().any(|h| &h.class == *c));
        let Some(class) = missing else { break };
        roster.push(HeroSlot {
            class: class.clone(),
            max_hp: Some(r.recruit_max_hp),
            stress: Some(r.recruit_stress),
        });
        added += 1;
    }
    added
}

impl TownPolicy for RulesOnlyTown {
    fn id(&self) -> &str {
        "rules-only-town-v0"
    }

    fn visit(
        &self,
        _ctx: &TownCtx<'_>,
        roster: &mut Vec<HeroSlot>,
        _state: &mut TownState,
        _rng: &mut Pcg32,
    ) -> Result<(), CampaignNa> {
        let r = &self.rules;
        if r.treat_slots > 0 && r.treat_amount > 0 {
            let mut order: Vec<usize> = Vec::with_capacity(roster.len());
            for (i, h) in roster.iter().enumerate() {
                if h.stress.is_none() {
                    return Err(na(
                        CampaignMechanic::TownVisit,
                        CampaignNaWhy::MissingInput("hero.stress"),
                    ));
                }
                order.push(i);
            }
            // Most stressed first, roster order breaks ties.
            order.sort_by(|&a, &b| roster[b].stress.cmp(&roster[a].stress).then(a.cmp(&b)));
            for &i in order.iter().take(r.treat_slots) {
                if let Some(s) = roster[i].stress.as_mut() {
                    *s = (*s - r.treat_amount).max(0);
                }
            }
        }
        recruit_missing(r, roster);
        Ok(())
    }

    fn choose_party(
        &self,
        ctx: &TownCtx<'_>,
        roster: &[HeroSlot],
    ) -> Result<Option<Vec<usize>>, CampaignNa> {
        let mut fit: Vec<(usize, usize)> = Vec::new();
        for (i, h) in roster.iter().enumerate() {
            let stress = h.stress.ok_or(na(
                CampaignMechanic::PartyChoice,
                CampaignNaWhy::MissingInput("hero.stress"),
            ))?;
            if stress < self.rules.send_stress_cap {
                fit.push((self.rank(&h.class)?, i));
            }
        }
        if fit.len() < ctx.stage.party_size {
            return Ok(None);
        }
        fit.sort_unstable();
        Ok(Some(
            fit.iter()
                .take(ctx.stage.party_size)
                .map(|&(_, i)| i)
                .collect(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Results

/// How a campaign run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameEnd {
    /// The final quest was completed with its own clock reading inside the
    /// limits.
    Cleared,
    /// A limit was breached first (or at completion).
    Failed(FailReason),
}

/// The result of one campaign run. Integers only, so equality is bit-exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameRun {
    /// How it ended.
    pub end: GameEnd,
    /// Week counter at the end (the completion week when cleared).
    pub week_end: u32,
    /// Weeks consumed: `expeditions * stage weeks + idle_weeks`. For a run
    /// that reached a completion it is `week_end + 1 - start week` (the
    /// completion week is consumed); otherwise `week_end - start week`.
    pub weeks_elapsed: u32,
    /// Hero deaths in the run (not counting deaths before the start).
    pub deaths_in_run: u32,
    /// Expeditions run.
    pub expeditions: u32,
    /// Weeks with no expedition (no safe party).
    pub idle_weeks: u32,
    /// Required stages cleared in the run.
    pub stages_cleared: u32,
    /// Boss stages cleared in the run.
    pub bosses_killed: u32,
    /// Playable weeks left after the completion week; `Some` only when
    /// cleared. With `fail_on_reaching` the limit week itself is not
    /// playable, so the slack is `limit - 1 - week_end` (0 for a completion
    /// in the last playable week); otherwise `limit - week_end`.
    pub week_slack: Option<u32>,
}

impl GameRun {
    /// The campaign was cleared.
    pub fn cleared(&self) -> bool {
        self.end == GameEnd::Cleared
    }
}

// ---------------------------------------------------------------------------
// The simulator

/// Safety bound on weeks simulated in one run (a run ends at the week limit,
/// but a limit set absurdly high must not loop for long).
pub const MAX_WEEKS_SIMULATED: u32 = 2_000;

/// Bound on the weeks one stage may occupy (keeps `week + weeks` far from
/// overflow).
pub const MAX_STAGE_WEEKS: u32 = 1_000;

/// The campaign simulator: an expedition simulator and the stamp of the
/// fight kernel behind it. Shareable between threads.
#[derive(Debug)]
pub struct CampaignSim<'a, 'k> {
    exped: &'a ExpedSim<'k>,
    kernel_stamp: KernelStamp,
    counters: CampaignNaCounters,
}

impl<'a, 'k> CampaignSim<'a, 'k> {
    /// A simulator over `exped`; `kernel_stamp` is the stamp of the kernel
    /// table behind it (`KernelTable::stamp().clone()`), kept for reports.
    pub fn new(exped: &'a ExpedSim<'k>, kernel_stamp: KernelStamp) -> Self {
        Self {
            exped,
            kernel_stamp,
            counters: CampaignNaCounters::default(),
        }
    }

    /// The expedition simulator.
    pub fn exped(&self) -> &ExpedSim<'k> {
        self.exped
    }

    /// The stamp of the fight kernel.
    pub fn kernel_stamp(&self) -> &KernelStamp {
        &self.kernel_stamp
    }

    /// The per-mechanic "n/a" counters of the campaign layer (the
    /// expedition simulator keeps its own).
    pub fn counters(&self) -> &CampaignNaCounters {
        &self.counters
    }

    /// One campaign. `Err(CampaignNa)` when the answer is not available; the
    /// matching counter is incremented.
    pub fn run(
        &self,
        spec: &CampaignSpec,
        policy: &dyn TownPolicy,
        seed: u64,
    ) -> Result<GameRun, CampaignNa> {
        let r = self.run_inner(spec, policy, seed);
        if let Err(n) = &r {
            self.counters.bump(n.mechanic);
        }
        r
    }

    /// Runs `seeds` and returns the results in seed order; the result does
    /// not depend on `threads`.
    pub fn run_batch(
        &self,
        spec: &CampaignSpec,
        policy: &dyn TownPolicy,
        seeds: Range<u64>,
        threads: usize,
    ) -> Vec<Result<GameRun, CampaignNa>> {
        let seeds: Vec<u64> = seeds.collect();
        if seeds.is_empty() {
            return Vec::new();
        }
        let threads = threads.clamp(1, seeds.len());
        if threads == 1 {
            return seeds.iter().map(|&s| self.run(spec, policy, s)).collect();
        }
        let chunk = seeds.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let handles: Vec<_> = seeds
                .chunks(chunk)
                .map(|c| {
                    scope.spawn(move || {
                        c.iter()
                            .map(|&s| self.run(spec, policy, s))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("campaign worker panicked"))
                .collect()
        })
    }

    fn run_inner(
        &self,
        spec: &CampaignSpec,
        policy: &dyn TownPolicy,
        seed: u64,
    ) -> Result<GameRun, CampaignNa> {
        let week0 = spec.clock.week.ok_or(na(
            CampaignMechanic::Clock,
            CampaignNaWhy::MissingInput("clock.week"),
        ))?;
        let deaths0 = spec.clock.hero_deaths.ok_or(na(
            CampaignMechanic::Clock,
            CampaignNaWhy::MissingInput("clock.hero_deaths"),
        ))?;
        let mut roster = spec.roster.clone().ok_or(na(
            CampaignMechanic::Roster,
            CampaignNaWhy::MissingInput("roster"),
        ))?;
        let done = spec.done_stages.ok_or(na(
            CampaignMechanic::Ladder,
            CampaignNaWhy::MissingInput("done_stages"),
        ))?;
        validate_ladder(&spec.ladder, done)?;

        let limits = &spec.limits;
        let mut week = week0;
        let mut deaths = deaths0;
        let mut progress = done;
        let mut town_state = TownState::default();
        let mut run = GameRun {
            end: GameEnd::Failed(FailReason::WeekLimit),
            week_end: week0,
            weeks_elapsed: 0,
            deaths_in_run: 0,
            expeditions: 0,
            idle_weeks: 0,
            stages_cleared: 0,
            bosses_killed: 0,
            week_slack: None,
        };
        loop {
            let clock = Clock {
                week: Some(week),
                hero_deaths: Some(deaths),
            };
            match clock.status(limits).map_err(|_| {
                na(
                    CampaignMechanic::Clock,
                    CampaignNaWhy::Invalid("clock status unresolved"),
                )
            })? {
                ClockStatus::Failed(r) => {
                    run.end = GameEnd::Failed(r);
                    break;
                }
                ClockStatus::Within { .. } => {}
            }
            if week - week0 >= MAX_WEEKS_SIMULATED {
                return Err(na(
                    CampaignMechanic::Clock,
                    CampaignNaWhy::Invalid("run exceeds MAX_WEEKS_SIMULATED"),
                ));
            }
            let stage = &spec.ladder[progress];
            if week.checked_add(stage.weeks).is_none() {
                return Err(na(
                    CampaignMechanic::Clock,
                    CampaignNaWhy::Invalid("week counter overflow"),
                ));
            }
            let ctx = TownCtx {
                week,
                deaths,
                limits,
                stage,
                stage_index: progress,
            };
            let mut town_rng = Pcg32::new(stream(seed, week, TOWN), splitmix64(TOWN));
            policy.visit(&ctx, &mut roster, &mut town_state, &mut town_rng)?;
            let Some(party_idx) = policy.choose_party(&ctx, &roster)? else {
                run.idle_weeks += 1;
                week += 1;
                continue;
            };
            check_party(&party_idx, roster.len(), stage.party_size)?;

            let party: Vec<HeroSnap> = party_idx
                .iter()
                .map(|&i| HeroSnap {
                    class: roster[i].class.clone(),
                    hp: roster[i].max_hp,
                    max_hp: roster[i].max_hp,
                    stress: roster[i].stress,
                })
                .collect();
            let espec = ExpedSpec {
                party,
                supplies: stage.supplies,
                route: stage.route.clone(),
            };
            let out = self
                .exped
                .run(&espec, stream(seed, week, EXPED))
                .map_err(|n| na(CampaignMechanic::Expedition, CampaignNaWhy::Exped(n)))?;
            run.expeditions += 1;

            let dead = usize::from(out.deaths).min(party_idx.len());
            let mut death_rng = Pcg32::new(stream(seed, week, DEATHS), splitmix64(DEATHS));
            settle(
                &mut roster,
                &party_idx,
                dead,
                out.stress_sum,
                &mut death_rng,
            );
            deaths += dead as u32;
            run.deaths_in_run += dead as u32;

            let cleared = out.kind == ExpedKind::Clear;
            let weeks_used = stage.weeks;
            if cleared {
                run.stages_cleared += 1;
                if stage.boss {
                    run.bosses_killed += 1;
                }
                progress += 1;
                if progress == spec.ladder.len() {
                    // The completion clock: the week the last expedition
                    // week falls in, and the deaths including this run.
                    let at = Clock {
                        week: Some(week + weeks_used - 1),
                        hero_deaths: Some(deaths),
                    };
                    let state = CampaignState {
                        final_quest: Some(FinalQuest::DoneAt(at)),
                        clock: at,
                    };
                    let outcome = campaign_outcome(&state, limits).map_err(|_| {
                        na(
                            CampaignMechanic::Clock,
                            CampaignNaWhy::Invalid("completion clock unresolved"),
                        )
                    })?;
                    run.week_end = week + weeks_used - 1;
                    match outcome {
                        CampaignOutcome::Cleared => {
                            run.end = GameEnd::Cleared;
                            let last_playable = if limits.fail_on_reaching {
                                limits.week_limit.saturating_sub(1)
                            } else {
                                limits.week_limit
                            };
                            run.week_slack = Some(last_playable.saturating_sub(run.week_end));
                        }
                        CampaignOutcome::Failed(r) => run.end = GameEnd::Failed(r),
                        CampaignOutcome::InProgress => {
                            return Err(na(
                                CampaignMechanic::Clock,
                                CampaignNaWhy::Invalid("completion left the campaign in progress"),
                            ));
                        }
                    }
                    run.weeks_elapsed = (run.week_end + 1).saturating_sub(week0);
                    return Ok(run);
                }
            }
            week = week.checked_add(weeks_used).ok_or(na(
                CampaignMechanic::Clock,
                CampaignNaWhy::Invalid("week counter overflow"),
            ))?;
        }
        run.week_end = week;
        run.weeks_elapsed = week.saturating_sub(week0);
        Ok(run)
    }
}

/// Applies an expedition's outcome to the roster: `dead` heroes are drawn
/// uniformly without replacement from the party and removed, and every
/// survivor gets the rounded mean of the survivors' stress sum (the outcome
/// has a sum, not per-hero values).
fn settle(
    roster: &mut Vec<HeroSlot>,
    party_idx: &[usize],
    dead: usize,
    stress_sum: i32,
    rng: &mut Pcg32,
) {
    let mut pool = party_idx.to_vec();
    let mut gone: Vec<usize> = Vec::with_capacity(dead);
    for _ in 0..dead {
        let k = rng.below(pool.len() as u32) as usize;
        gone.push(pool.swap_remove(k));
    }
    // `pool` now holds the survivors.
    if !pool.is_empty() {
        let mean = (f64::from(stress_sum) / pool.len() as f64).round();
        let mean = mean.clamp(0.0, f64::from(i16::MAX)) as i16;
        for &i in &pool {
            roster[i].stress = Some(mean);
        }
    }
    gone.sort_unstable_by(|a, b| b.cmp(a));
    for i in gone {
        roster.remove(i);
    }
}

fn validate_ladder(ladder: &[Stage], done: usize) -> Result<(), CampaignNa> {
    let bad = |why| na(CampaignMechanic::Ladder, CampaignNaWhy::Invalid(why));
    if ladder.is_empty() {
        return Err(bad("the ladder has no stage"));
    }
    if done >= ladder.len() {
        return Err(bad("the final quest is already done"));
    }
    let unsupported = |why| na(CampaignMechanic::Ladder, CampaignNaWhy::Unsupported(why));
    for (i, s) in ladder.iter().enumerate() {
        if s.weeks == 0 {
            return Err(bad("a stage occupies 0 weeks"));
        }
        if s.weeks > MAX_STAGE_WEEKS {
            return Err(bad("a stage occupies more than MAX_STAGE_WEEKS weeks"));
        }
        if s.boss && !s.route.iter().any(|x| matches!(x, Step::Boss)) {
            return Err(unsupported("a boss stage has no boss step in its route"));
        }
        if s.is_final != (i + 1 == ladder.len()) {
            return Err(unsupported(
                "exactly the last stage of the ladder must be marked final",
            ));
        }
        if !(1..=4).contains(&s.party_size) {
            return Err(bad("a stage's party size is not 1 to 4"));
        }
    }
    Ok(())
}

fn check_party(idx: &[usize], roster_len: usize, party_size: usize) -> Result<(), CampaignNa> {
    let bad = |why| na(CampaignMechanic::PartyChoice, CampaignNaWhy::Invalid(why));
    if idx.len() != party_size {
        return Err(bad("the policy's party has the wrong size"));
    }
    for (k, &i) in idx.iter().enumerate() {
        if i >= roster_len {
            return Err(bad("the policy's party names a hero out of range"));
        }
        if idx[..k].contains(&i) {
            return Err(bad("the policy's party names a hero twice"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Paired A/B on the campaign plan

/// Mean of a per-campaign metric under two policies and the paired
/// difference with a 95 % interval (normal approximation of the mean of the
/// paired differences; needs at least [`PAIRED_MEAN_MIN_N`] pairs, below
/// which the normal quantile 1.96 would be too narrow).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairedMean {
    /// Pairs behind the numbers.
    pub n: u32,
    /// Mean under arm A.
    pub mean_a: f64,
    /// Mean under arm B.
    pub mean_b: f64,
    /// `mean_a - mean_b`.
    pub delta: f64,
    /// Lower end of the 95 % interval of `delta`.
    pub lo: f64,
    /// Upper end.
    pub hi: f64,
}

impl PairedMean {
    /// The interval does not contain zero.
    pub fn excludes_zero(&self) -> bool {
        self.lo > 0.0 || self.hi < 0.0
    }
}

/// Fewest pairs [`paired_mean`] accepts (the normal approximation of the
/// interval is not trusted below it).
pub const PAIRED_MEAN_MIN_N: usize = 30;

/// Paired mean difference. `None` for slices of different length, fewer than
/// [`PAIRED_MEAN_MIN_N`] pairs or a non-finite value.
pub fn paired_mean(a: &[f64], b: &[f64]) -> Option<PairedMean> {
    if a.len() != b.len()
        || a.len() < PAIRED_MEAN_MIN_N
        || a.iter().chain(b).any(|v| !v.is_finite())
    {
        return None;
    }
    let n = a.len() as f64;
    let diffs: Vec<f64> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    let delta = diffs.iter().sum::<f64>() / n;
    let var = diffs.iter().map(|d| (d - delta).powi(2)).sum::<f64>() / (n - 1.0);
    let half = 1.96 * (var / n).sqrt();
    Some(PairedMean {
        n: a.len() as u32,
        mean_a: a.iter().sum::<f64>() / n,
        mean_b: b.iter().sum::<f64>() / n,
        delta,
        lo: delta - half,
        hi: delta + half,
    })
}

/// The A/B report of two town policies on paired campaign seeds
/// (planner.md 9.7 / sprint-2 A5 acceptance 3): deaths per N weeks, bosses
/// killed, week slack, and the clear rate, each with an interval.
#[derive(Debug, Clone, PartialEq)]
pub struct AbReport {
    /// Id of arm A.
    pub policy_a: String,
    /// Id of arm B.
    pub policy_b: String,
    /// Seeds given.
    pub seeds: u32,
    /// Seeds where either arm was n/a. When non-zero the report is
    /// `incomplete` and carries no metric: an estimate that dropped the n/a
    /// seeds would be a guess (rule 3, same as the headline).
    pub dropped_na: u32,
    /// `dropped_na > 0`: every metric below is `None`.
    pub incomplete: bool,
    /// Model version that produced the numbers.
    pub model: &'static str,
    /// Stamp of the fight kernel behind them.
    pub kernel: KernelStamp,
    /// Where the mode limits came from (`WikiUnverified` means second-hand).
    pub limit_source: LimitSource,
    /// Mechanics the model omits; the numbers are about the model only.
    pub omitted: Vec<&'static str>,
    /// The N of "deaths per N weeks".
    pub per_weeks: u32,
    /// P(clear game) of the two arms and the paired difference (Newcombe,
    /// from the Wilson intervals of `dd_core::score::Estimate`).
    pub clear: Option<PairedDiff>,
    /// Hero deaths per `per_weeks` weeks, per campaign (campaigns that ran
    /// 0 weeks are left out of this one).
    pub deaths_per_n_weeks: Option<PairedMean>,
    /// Deaths per `per_weeks` weeks pooled over all campaigns (total deaths
    /// over total weeks), arm A and arm B; a point value, no interval.
    pub pooled_deaths_per_n_weeks: Option<(f64, f64)>,
    /// Boss stages cleared per campaign.
    pub bosses_killed: Option<PairedMean>,
    /// Week slack (see [`GameRun::week_slack`]) over the seeds where **both** arms cleared the game.
    pub week_slack: Option<PairedMean>,
}

/// Runs both policies on `seeds` and builds the report. `None` when no seed
/// has an answer under both arms or `per_weeks` is 0.
pub fn compare(
    sim: &CampaignSim<'_, '_>,
    spec: &CampaignSpec,
    a: &dyn TownPolicy,
    b: &dyn TownPolicy,
    seeds: Range<u64>,
    threads: usize,
    per_weeks: u32,
) -> Option<AbReport> {
    if per_weeks == 0 {
        return None;
    }
    let ra = sim.run_batch(spec, a, seeds.clone(), threads);
    let rb = sim.run_batch(spec, b, seeds, threads);
    let total = ra.len() as u32;
    let pairs: Vec<(&GameRun, &GameRun)> = ra
        .iter()
        .zip(&rb)
        .filter_map(|(x, y)| Some((x.as_ref().ok()?, y.as_ref().ok()?)))
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let dropped_na = total - pairs.len() as u32;
    let incomplete = dropped_na > 0;
    let flag = |r: &GameRun| Some(r.cleared());
    let fa: Vec<Option<bool>> = pairs.iter().map(|(x, _)| flag(x)).collect();
    let fb: Vec<Option<bool>> = pairs.iter().map(|(_, y)| flag(y)).collect();

    let n = f64::from(per_weeks);
    let rate = |r: &GameRun| f64::from(r.deaths_in_run) / f64::from(r.weeks_elapsed) * n;
    let timed: Vec<&(&GameRun, &GameRun)> = pairs
        .iter()
        .filter(|(x, y)| x.weeks_elapsed > 0 && y.weeks_elapsed > 0)
        .collect();
    let rates_a: Vec<f64> = timed.iter().map(|(x, _)| rate(x)).collect();
    let rates_b: Vec<f64> = timed.iter().map(|(_, y)| rate(y)).collect();

    let pooled = |sel: fn(&(&GameRun, &GameRun)) -> GameRun| -> Option<f64> {
        let weeks: u64 = pairs.iter().map(|p| u64::from(sel(p).weeks_elapsed)).sum();
        let deaths: u64 = pairs.iter().map(|p| u64::from(sel(p).deaths_in_run)).sum();
        (weeks > 0).then(|| deaths as f64 / weeks as f64 * n)
    };
    let pooled_a = pooled(|p| *p.0);
    let pooled_b = pooled(|p| *p.1);

    let bosses_a: Vec<f64> = pairs
        .iter()
        .map(|(x, _)| f64::from(x.bosses_killed))
        .collect();
    let bosses_b: Vec<f64> = pairs
        .iter()
        .map(|(_, y)| f64::from(y.bosses_killed))
        .collect();

    let both: Vec<(u32, u32)> = pairs
        .iter()
        .filter_map(|(x, y)| Some((x.week_slack?, y.week_slack?)))
        .collect();
    let slack_a: Vec<f64> = both.iter().map(|(x, _)| f64::from(*x)).collect();
    let slack_b: Vec<f64> = both.iter().map(|(_, y)| f64::from(*y)).collect();

    let keep = !incomplete;
    Some(AbReport {
        policy_a: a.id().to_owned(),
        policy_b: b.id().to_owned(),
        seeds: total,
        dropped_na,
        incomplete,
        model: MODEL_VERSION,
        kernel: sim.kernel_stamp().clone(),
        limit_source: spec.limits.source,
        omitted: omitted_mechanics(),
        per_weeks,
        clear: paired_difference(&fa, &fb).filter(|_| keep),
        deaths_per_n_weeks: paired_mean(&rates_a, &rates_b).filter(|_| keep),
        pooled_deaths_per_n_weeks: pooled_a.zip(pooled_b).filter(|_| keep),
        bosses_killed: paired_mean(&bosses_a, &bosses_b).filter(|_| keep),
        week_slack: paired_mean(&slack_a, &slack_b).filter(|_| keep),
    })
}

/// Why a campaign result list is unusable for a headline: the first n/a in
/// seed order.
pub fn first_na(rs: &[Result<GameRun, CampaignNa>]) -> Option<CampaignNa> {
    rs.iter().find_map(|r| r.as_ref().err().copied())
}

/// Maps an expedition n/a reason into the coarse class the headline uses.
pub(crate) fn exped_reason_class(why: NaReason) -> NaClass {
    match why {
        NaReason::MissingInput(_) => NaClass::Missing,
        NaReason::Invalid(_) => NaClass::Invalid,
        NaReason::Unsupported
        | NaReason::KernelMiss
        | NaReason::KernelShape
        | NaReason::KernelTruncated => NaClass::NoSimulation,
    }
}

/// Coarse class of an n/a answer (see `headline.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NaClass {
    Missing,
    Invalid,
    NoSimulation,
}

impl CampaignNa {
    pub(crate) fn class(&self) -> NaClass {
        match self.why {
            CampaignNaWhy::MissingInput(_) => NaClass::Missing,
            CampaignNaWhy::Invalid(_) => NaClass::Invalid,
            CampaignNaWhy::Unsupported(_) => NaClass::NoSimulation,
            CampaignNaWhy::Exped(n) => exped_reason_class(n.why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::Mode;
    use crate::exped::ExpedRules;
    use crate::exped::{AmbushSpec, Mechanic};
    use crate::kernel::demo::{self, CLASSES, ENCOUNTER};
    use dd_sim::camp::{MealRow, MealTable};

    fn meals() -> MealTable {
        MealTable {
            rows: vec![
                MealRow {
                    kind: "none".into(),
                    rations: 0.0,
                    healing: -0.20,
                    stress: 15.0,
                },
                MealRow {
                    kind: "feast".into(),
                    rations: 8.0,
                    healing: 0.25,
                    stress: -10.0,
                },
            ],
            rejected: vec![],
        }
    }

    fn fight() -> Step {
        Step::Fight {
            encounter: ENCOUNTER.into(),
            hallway: false,
        }
    }

    fn stage(id: &str, fights: usize, torches: u32, is_final: bool) -> Stage {
        let mut route = vec![Step::Walk {
            new_areas: 4,
            explored_areas: 2,
        }];
        for _ in 0..fights {
            route.push(fight());
            route.push(Step::Walk {
                new_areas: 2,
                explored_areas: 1,
            });
        }
        route.push(Step::Camp {
            meal: "feast".into(),
            ambush: AmbushSpec::Prevented,
            skills: false,
        });
        route.push(fight());
        Stage {
            id: id.into(),
            route,
            supplies: Supplies {
                food: Some(14),
                torches: Some(torches),
                firewood: Some(1),
            },
            party_size: 4,
            weeks: 1,
            boss: false,
            is_final,
        }
    }

    pub(crate) fn hero(class: &str, stress: i16) -> HeroSlot {
        HeroSlot {
            class: class.into(),
            max_hp: Some(40),
            stress: Some(stress),
        }
    }

    fn roster() -> Vec<HeroSlot> {
        CLASSES.iter().map(|c| hero(c, 0)).collect()
    }

    fn town(cap: i16, slots: usize) -> RulesOnlyTown {
        let mut r = TownRules::placeholder(CLASSES.iter().map(|c| (*c).to_owned()).collect(), 40);
        r.send_stress_cap = cap;
        r.treat_slots = slots;
        RulesOnlyTown { rules: r }
    }

    fn spec(ladder_len: usize, limits: Limits) -> CampaignSpec {
        CampaignSpec {
            limits,
            clock: Clock {
                week: Some(1),
                hero_deaths: Some(0),
            },
            roster: Some(roster()),
            done_stages: Some(0),
            ladder: (0..ladder_len)
                .map(|i| stage(&format!("stage_{i}"), 2, 4, i + 1 == ladder_len))
                .collect(),
        }
    }

    /// A harsh variant: long walks into the dark with no torches, so the
    /// demo kernel kills heroes and some campaigns fail.
    fn grim(mut s: CampaignSpec) -> CampaignSpec {
        for st in &mut s.ladder {
            for step in &mut st.route {
                if let Step::Walk { new_areas, .. } = step {
                    *new_areas = 8;
                }
            }
            st.supplies.torches = Some(0);
        }
        s
    }

    /// A variant in which stress matters: no camp (no stress relief on the
    /// way), enough light that fights are safe, so only stress limits who may
    /// go.
    fn stressy(mut s: CampaignSpec) -> CampaignSpec {
        for st in &mut s.ladder {
            st.route.retain(|x| !matches!(x, Step::Camp { .. }));
            for step in &mut st.route {
                if let Step::Walk { new_areas, .. } = step {
                    *new_areas = 6;
                }
            }
            st.supplies.torches = Some(4);
        }
        s
    }

    fn limits() -> Limits {
        Limits::wiki_unverified(Mode::Stygian)
    }

    /// Runs `f` with a campaign simulator over the demo kernel.
    fn with_sim<R>(f: impl FnOnce(&CampaignSim<'_, '_>) -> R) -> R {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        f(&sim)
    }

    #[test]
    fn ledger_has_one_row_per_mechanic_in_order() {
        for (i, (m, e)) in CampaignMechanic::ALL.iter().zip(LEDGER.iter()).enumerate() {
            assert_eq!(m.index(), i);
            assert_eq!(e.mechanic, *m, "row {i} is out of order");
            assert!(e.tag.starts_with('['), "{}: tag", m.name());
            assert!(!e.note.is_empty());
            assert_eq!(ledger_entry(*m).mechanic, *m);
        }
        let names: std::collections::BTreeSet<_> =
            CampaignMechanic::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(names.len(), CampaignMechanic::COUNT);
        assert_eq!(
            omitted_mechanics(),
            [
                "economy",
                "hero_growth",
                "final_fight",
                "town_time",
                "same_week_dispatch",
                "dungeon_rerun"
            ]
        );
    }

    #[test]
    fn a_campaign_finishes_and_is_deterministic_at_any_thread_count() {
        with_sim(|sim| {
            let s = grim(spec(3, limits()));
            let p = town(75, 2);
            let one = sim.run_batch(&s, &p, 0..60, 1);
            let four = sim.run_batch(&s, &p, 0..60, 4);
            let three = sim.run_batch(&s, &p, 0..60, 3);
            assert_eq!(one.len(), 60);
            assert_eq!(one, four);
            assert_eq!(one, three);
            assert_eq!(one, sim.run_batch(&s, &p, 0..60, 1));
            let runs: Vec<&GameRun> = one.iter().map(|r| r.as_ref().unwrap()).collect();
            let cleared = runs.iter().filter(|r| r.cleared()).count();
            assert!(cleared > 0 && cleared < runs.len(), "{cleared} of 60");
            for r in &runs {
                assert!(r.weeks_elapsed >= 1);
                assert!(r.week_end >= 1);
                if r.cleared() {
                    assert_eq!(r.stages_cleared, 3);
                    assert_eq!(r.bosses_killed, 0, "no boss step can be simulated yet");
                    assert!(r.week_slack.is_some());
                } else {
                    assert!(r.week_slack.is_none());
                }
            }
            assert_ne!(one, sim.run_batch(&s, &p, 60..120, 2));
        });
    }

    #[test]
    fn missing_inputs_are_na_with_a_counter_and_never_defaulted() {
        with_sim(|sim| {
            let p = town(75, 2);
            let base = spec(2, limits());
            let case = |f: &dyn Fn(&mut CampaignSpec)| {
                let mut s = base.clone();
                f(&mut s);
                sim.run(&s, &p, 1).unwrap_err()
            };
            let e = case(&|s| s.clock.week = None);
            assert_eq!(
                (e.mechanic, e.why),
                (
                    CampaignMechanic::Clock,
                    CampaignNaWhy::MissingInput("clock.week")
                )
            );
            let e = case(&|s| s.clock.hero_deaths = None);
            assert_eq!(e.why, CampaignNaWhy::MissingInput("clock.hero_deaths"));
            let e = case(&|s| s.roster = None);
            assert_eq!(e.mechanic, CampaignMechanic::Roster);
            let e = case(&|s| s.done_stages = None);
            assert_eq!(e.why, CampaignNaWhy::MissingInput("done_stages"));
            // An unread hero value reaches the town policy and is n/a there.
            let e = case(&|s| s.roster.as_mut().unwrap()[0].stress = None);
            assert_eq!(e.why, CampaignNaWhy::MissingInput("hero.stress"));
            // An unread max HP, or unread supplies, are n/a in the
            // expedition simulator.
            let e = case(&|s| s.roster.as_mut().unwrap()[1].max_hp = None);
            assert!(matches!(e.why, CampaignNaWhy::Exped(_)), "{e}");
            assert_eq!(e.mechanic, CampaignMechanic::Expedition);
            let e = case(&|s| s.ladder[0].supplies.food = None);
            assert!(matches!(
                e.why,
                CampaignNaWhy::Exped(Na {
                    why: NaReason::MissingInput(_),
                    ..
                })
            ));
            // An unsupported expedition step (a boss) is n/a, never skipped.
            let e = case(&|s| s.ladder[0].route.push(Step::Boss));
            assert!(matches!(
                e.why,
                CampaignNaWhy::Exped(Na {
                    mechanic: Mechanic::Boss,
                    why: NaReason::Unsupported
                })
            ));
            // Malformed ladders.
            assert!(matches!(
                case(&|s| s.ladder.clear()).why,
                CampaignNaWhy::Invalid(_)
            ));
            assert!(matches!(
                case(&|s| s.done_stages = Some(2)).why,
                CampaignNaWhy::Invalid(_)
            ));
            assert!(matches!(
                case(&|s| s.ladder[0].weeks = 0).why,
                CampaignNaWhy::Invalid(_)
            ));
            assert!(matches!(
                case(&|s| s.ladder[0].party_size = 5).why,
                CampaignNaWhy::Invalid(_)
            ));
            // A hero class the policy does not know.
            let e = case(&|s| s.roster.as_mut().unwrap()[0].class = "stranger".into());
            assert!(matches!(e.why, CampaignNaWhy::Unsupported(_)));
            assert!(sim.counters().get(CampaignMechanic::Clock) >= 2);
            assert!(sim.counters().get(CampaignMechanic::Expedition) >= 3);
            assert!(sim.counters().total() >= 12);
        });
    }

    #[test]
    fn clock_boundaries_end_the_run_without_an_expedition() {
        with_sim(|sim| {
            let p = town(75, 2);
            let mut s = spec(2, limits());
            s.clock.week = Some(86);
            let r = sim.run(&s, &p, 1).unwrap();
            assert_eq!(r.end, GameEnd::Failed(FailReason::WeekLimit));
            assert_eq!((r.expeditions, r.weeks_elapsed), (0, 0));
            s.clock = Clock {
                week: Some(1),
                hero_deaths: Some(12),
            };
            let r = sim.run(&s, &p, 1).unwrap();
            assert_eq!(r.end, GameEnd::Failed(FailReason::DeathLimit));
            // Bloodmoon limits: week 99 is inside, 100 is not.
            let mut b = spec(2, Limits::wiki_unverified(Mode::Bloodmoon));
            b.clock.week = Some(100);
            assert_eq!(
                sim.run(&b, &p, 1).unwrap().end,
                GameEnd::Failed(FailReason::WeekLimit)
            );
            // Exceeding instead of reaching (switch): week 86 still plays.
            let mut l = limits();
            l.fail_on_reaching = false;
            let mut s2 = spec(1, l);
            s2.clock.week = Some(86);
            assert!(sim.run(&s2, &p, 1).unwrap().expeditions >= 1);
        });
    }

    #[test]
    fn the_last_playable_week_can_clear_and_the_limit_week_cannot() {
        with_sim(|sim| {
            let p = town(75, 2);
            // Week 85 of Stygian: a one-stage ladder can still finish.
            let mut s = spec(1, limits());
            s.clock.week = Some(85);
            let rs = sim.run_batch(&s, &p, 0..100, 2);
            let clears: Vec<&GameRun> = rs
                .iter()
                .map(|r| r.as_ref().unwrap())
                .filter(|r| r.cleared())
                .collect();
            assert!(!clears.is_empty());
            assert!(clears.iter().all(|r| r.week_end == 85));
            // Cleared in the last playable week: no week remains.
            assert!(clears.iter().all(|r| r.week_slack == Some(0)));
            assert!(clears.iter().all(|r| r.weeks_elapsed == 1));
            // Exceeding instead of reaching (switch): week 86 is playable.
            let mut l = limits();
            l.fail_on_reaching = false;
            let mut s2 = spec(1, l);
            s2.clock.week = Some(85);
            let rs = sim.run_batch(&s2, &p, 0..100, 2);
            assert!(
                rs.iter()
                    .map(|r| r.as_ref().unwrap())
                    .any(|r| { r.cleared() && r.week_slack == Some(1) })
            );
        });
    }

    #[test]
    fn a_death_limit_reached_by_the_final_expedition_fails_the_campaign() {
        with_sim(|sim| {
            let p = town(75, 2);
            // Eleven deaths so far; with a full party the final stage clears
            // with 0 deaths on most seeds and fails with deaths on others.
            let mut s = grim(spec(1, limits()));
            s.clock.hero_deaths = Some(11);
            let rs = sim.run_batch(&s, &p, 0..300, 2);
            let runs: Vec<GameRun> = rs.into_iter().map(|r| r.unwrap()).collect();
            assert!(runs.iter().any(|r| r.cleared() && r.deaths_in_run == 0));
            assert!(
                runs.iter()
                    .any(|r| r.end == GameEnd::Failed(FailReason::DeathLimit))
            );
            assert!(!runs.iter().any(|r| r.cleared() && r.deaths_in_run >= 1));
        });
    }

    #[test]
    fn idle_weeks_pass_when_no_party_is_safe_and_the_run_still_ends() {
        with_sim(|sim| {
            // Cap 0: nobody is ever fit; the run idles to the week limit.
            let p = town(0, 0);
            let s = spec(1, limits());
            let r = sim.run(&s, &p, 5).unwrap();
            assert_eq!(r.end, GameEnd::Failed(FailReason::WeekLimit));
            assert_eq!(r.expeditions, 0);
            assert_eq!(r.idle_weeks, 85);
            assert_eq!(r.weeks_elapsed, 85);
        });
    }

    #[test]
    fn a_policy_that_returns_a_bad_party_is_na() {
        struct Bad(Vec<usize>);
        impl TownPolicy for Bad {
            fn id(&self) -> &str {
                "bad"
            }
            fn visit(
                &self,
                _: &TownCtx<'_>,
                _: &mut Vec<HeroSlot>,
                _: &mut TownState,
                _: &mut Pcg32,
            ) -> Result<(), CampaignNa> {
                Ok(())
            }
            fn choose_party(
                &self,
                _: &TownCtx<'_>,
                _: &[HeroSlot],
            ) -> Result<Option<Vec<usize>>, CampaignNa> {
                Ok(Some(self.0.clone()))
            }
        }
        with_sim(|sim| {
            let s = spec(1, limits());
            for idx in [vec![0, 1, 2], vec![0, 1, 2, 9], vec![0, 1, 1, 2]] {
                let e = sim.run(&s, &Bad(idx), 1).unwrap_err();
                assert_eq!(e.mechanic, CampaignMechanic::PartyChoice);
                assert!(matches!(e.why, CampaignNaWhy::Invalid(_)));
            }
        });
    }

    #[test]
    fn heroes_die_and_deaths_end_some_campaigns() {
        with_sim(|sim| {
            let p = town(75, 2);
            let s = grim(spec(4, limits()));
            let rs = sim.run_batch(&s, &p, 0..80, 2);
            let runs: Vec<GameRun> = rs.into_iter().map(|r| r.unwrap()).collect();
            let total_deaths: u32 = runs.iter().map(|r| r.deaths_in_run).sum();
            assert!(total_deaths > 0, "the dark kills heroes in the demo kernel");
            // Deaths never exceed the clock's limit by more than one
            // expedition's party.
            assert!(runs.iter().all(|r| r.deaths_in_run <= 12 + 4));
            // Some campaigns lose a death-limit race.
            assert!(
                runs.iter()
                    .any(|r| matches!(r.end, GameEnd::Failed(FailReason::DeathLimit)))
            );
        });
    }

    #[test]
    fn paired_mean_arithmetic() {
        assert!(paired_mean(&[1.0], &[1.0]).is_none());
        assert!(paired_mean(&[1.0, 2.0], &[1.0]).is_none());
        let rep = |v: &[f64], k: usize| -> Vec<f64> { v.iter().cycle().take(k).copied().collect() };
        // Below the minimum number of pairs there is no interval.
        let few = PAIRED_MEAN_MIN_N - 1;
        assert!(paired_mean(&rep(&[3.0, 5.0], few), &rep(&[1.0], few)).is_none());
        let mut nan = rep(&[1.0, 2.0], 40);
        nan[3] = f64::NAN;
        assert!(paired_mean(&nan, &rep(&[1.0, 2.0], 40)).is_none());
        let m = paired_mean(&rep(&[3.0, 5.0, 4.0, 6.0], 32), &rep(&[1.0], 32)).unwrap();
        assert_eq!(m.n, 32);
        assert!((m.delta - 3.5).abs() < 1e-12);
        assert!(m.lo < m.delta && m.delta < m.hi);
        assert!(m.excludes_zero());
        // Identical arms: delta 0, interval collapsed to 0.
        let z = paired_mean(&rep(&[2.0, 3.0, 4.0], 30), &rep(&[2.0, 3.0, 4.0], 30)).unwrap();
        assert_eq!((z.delta, z.lo, z.hi), (0.0, 0.0, 0.0));
        assert!(!z.excludes_zero());
    }

    #[test]
    fn ab_of_a_policy_against_itself_is_a_tie_and_zero_per_week_is_refused() {
        with_sim(|sim| {
            let p = town(75, 2);
            let s = grim(spec(3, limits()));
            assert!(compare(sim, &s, &p, &p, 0..10, 1, 0).is_none());
            let r = compare(sim, &s, &p, &p, 0..120, 2, 10).unwrap();
            assert_eq!(r.dropped_na, 0);
            assert_eq!(r.seeds, 120);
            let c = r.clear.unwrap();
            assert_eq!(c.delta, 0.0);
            assert!(!c.excludes_zero());
            let d = r.deaths_per_n_weeks.unwrap();
            assert_eq!(d.delta, 0.0);
            let (pa, pb) = r.pooled_deaths_per_n_weeks.unwrap();
            assert_eq!(pa, pb);
            assert_eq!(r.bosses_killed.unwrap().delta, 0.0);
            assert_eq!(r.week_slack.unwrap().delta, 0.0);
        });
    }

    #[test]
    fn ab_reports_the_effect_of_the_town_on_paired_seeds() {
        with_sim(|sim| {
            // No deaths happen in this scenario (safe light, no camp), so
            // only stress limits who may go: the death rate is 0 in both
            // arms and the town decides how many weeks the ladder takes.
            let s = stressy(spec(3, limits()));
            let two = town(14, 2);
            let one = town(14, 1);
            let none = town(14, 0);

            // 2 treatments per visit vs 1: both clear, one finishes sooner.
            let r = compare(sim, &s, &two, &one, 0..300, 2, 10).unwrap();
            assert_eq!((r.dropped_na, r.seeds), (0, 300));
            let slack = r.week_slack.unwrap();
            assert_eq!(slack.n, 300, "both arms cleared on every seed");
            assert!(
                slack.delta > 1.0 && slack.excludes_zero(),
                "more treatment leaves more week slack: {slack:?}"
            );
            assert!(slack.lo <= slack.delta && slack.delta <= slack.hi);
            let d = r.deaths_per_n_weeks.unwrap();
            assert_eq!((d.mean_a, d.mean_b), (0.0, 0.0));
            assert!(r.bosses_killed.unwrap().delta == 0.0);

            // 2 treatments vs none: B's heroes are benched for good, it
            // never clears and there is no week slack to compare.
            let r = compare(sim, &s, &two, &none, 0..300, 2, 10).unwrap();
            let c = r.clear.unwrap();
            assert_eq!((c.a_successes, c.b_successes), (300, 0));
            assert!(c.delta > 0.9 && c.excludes_zero(), "{c:?}");
            assert_eq!(r.bosses_killed.unwrap().delta, 0.0);
            assert!(r.week_slack.is_none(), "slack needs both arms to clear");
            assert_eq!(r.policy_a, "rules-only-town-v0");
        });
    }

    #[test]
    fn determinism_of_the_ab_report() {
        with_sim(|sim| {
            let s = grim(spec(2, limits()));
            let a = town(20, 2);
            let b = town(20, 1);
            let one = compare(sim, &s, &a, &b, 0..80, 1, 10).unwrap();
            let four = compare(sim, &s, &a, &b, 0..80, 4, 10).unwrap();
            assert_eq!(one, four);
        });
    }

    #[test]
    fn a_never_ending_limit_is_bounded_not_looped() {
        with_sim(|sim| {
            let p = town(0, 0);
            let mut l = limits();
            l.week_limit = u32::MAX;
            let e = sim.run(&spec(1, l), &p, 1).unwrap_err();
            assert_eq!(e.mechanic, CampaignMechanic::Clock);
            assert!(matches!(e.why, CampaignNaWhy::Invalid(_)));
        });
    }

    #[test]
    fn ab_with_deaths_reports_the_rate_with_an_interval() {
        with_sim(|sim| {
            // Arm B never recruits: after the first deaths it cannot field a
            // party, idles to the week limit and so dies less per week.
            let s = grim(spec(3, limits()));
            let a = town(75, 2);
            let mut rb = a.rules.clone();
            rb.recruits_per_visit = 0;
            let b = RulesOnlyTown { rules: rb };
            let r = compare(sim, &s, &a, &b, 0..300, 2, 10).unwrap();
            assert_eq!(r.dropped_na, 0);
            let c = r.clear.unwrap();
            assert!(c.delta > 0.0 && c.excludes_zero(), "{c:?}");
            let d = r.deaths_per_n_weeks.unwrap();
            assert!(d.mean_a > 0.0 && d.mean_b > 0.0, "{d:?}");
            assert!(d.lo <= d.delta && d.delta <= d.hi);
            let (pa, pb) = r.pooled_deaths_per_n_weeks.unwrap();
            assert!(pa > 0.0 && pb > 0.0);
            assert_eq!(r.bosses_killed.unwrap().delta, 0.0);
        });
    }
    /// A policy that is n/a on about half of the seeds (its town dice).
    struct Flaky;

    impl TownPolicy for Flaky {
        fn id(&self) -> &str {
            "flaky"
        }
        fn visit(
            &self,
            _: &TownCtx<'_>,
            _: &mut Vec<HeroSlot>,
            _: &mut TownState,
            rng: &mut Pcg32,
        ) -> Result<(), CampaignNa> {
            if rng.below(2) == 0 {
                return Err(na(
                    CampaignMechanic::TownVisit,
                    CampaignNaWhy::MissingInput("test"),
                ));
            }
            Ok(())
        }
        fn choose_party(
            &self,
            ctx: &TownCtx<'_>,
            roster: &[HeroSlot],
        ) -> Result<Option<Vec<usize>>, CampaignNa> {
            Ok((roster.len() >= ctx.stage.party_size).then(|| (0..ctx.stage.party_size).collect()))
        }
    }

    fn four() -> Vec<HeroSlot> {
        CLASSES.iter().map(|c| hero(c, 0)).collect()
    }

    #[test]
    fn the_dead_hero_is_drawn_uniformly_from_the_party() {
        // Party = roster indices [3, 1, 0] of a 4-hero roster; hero 2 stays
        // home. With one death each party member must die about 1/3 of the
        // time (a "always the first" mutation gives 100 % for one hero).
        let party = [3usize, 1, 0];
        let n = 6000u64;
        let mut died = [0u32; 4];
        for seed in 0..n {
            let mut r = four();
            let mut rng = Pcg32::new(stream(seed, 1, DEATHS), splitmix64(DEATHS));
            settle(&mut r, &party, 1, 0, &mut rng);
            assert_eq!(r.len(), 3);
            let dead = CLASSES
                .iter()
                .position(|c| !r.iter().any(|h| h.class == *c))
                .unwrap();
            died[dead] += 1;
        }
        assert_eq!(died[2], 0, "a hero outside the party never dies");
        for i in [0usize, 1, 3] {
            let share = f64::from(died[i]) / n as f64;
            assert!((share - 1.0 / 3.0).abs() < 0.03, "hero {i}: {share:.3}");
        }
        // Two deaths: every pair of the party is possible.
        let mut pairs = std::collections::BTreeSet::new();
        for seed in 0..400 {
            let mut r = four();
            let mut rng = Pcg32::new(stream(seed, 1, DEATHS), splitmix64(DEATHS));
            settle(&mut r, &party, 2, 0, &mut rng);
            let left: Vec<_> = r.iter().map(|h| h.class.clone()).collect();
            pairs.insert(left);
        }
        assert_eq!(pairs.len(), 3);
    }

    #[test]
    fn survivors_get_the_stress_sum_over_the_survivor_count() {
        // One death in a party of 4, stress sum 91 over 3 survivors: 30.33
        // rounds to 30 (dividing by the party of 4 would give 23).
        let party = [0usize, 1, 2, 3];
        let mut r = four();
        let mut rng = Pcg32::new(stream(7, 1, DEATHS), splitmix64(DEATHS));
        settle(&mut r, &party, 1, 91, &mut rng);
        assert_eq!(r.len(), 3);
        assert!(r.iter().all(|h| h.stress == Some(30)), "{r:?}");
        // No death: the sum is split over the whole party (and rounds).
        let mut r = four();
        settle(&mut r, &party, 0, 62, &mut rng);
        assert!(r.iter().all(|h| h.stress == Some(16)), "{r:?}");
        // A hero outside the party keeps its stress; a wipe leaves nobody
        // to carry stress and does not panic.
        let mut r = four();
        r[3].stress = Some(11);
        settle(&mut r, &[0, 1, 2], 3, 500, &mut rng);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].stress, Some(11));
    }
    #[test]
    fn weeks_elapsed_is_expeditions_times_weeks_plus_idle_weeks() {
        with_sim(|sim| {
            let p = town(75, 2);
            // A 3-stage clear with one-week stages consumes exactly 3 weeks;
            // a one-stage clear 1.
            let s = stressy(spec(3, limits()));
            for r in sim.run_batch(&s, &p, 0..50, 2) {
                let r = r.unwrap();
                if r.cleared() {
                    assert_eq!(r.expeditions, 3);
                    assert_eq!(r.weeks_elapsed, 3);
                }
            }
            let one = stressy(spec(1, limits()));
            for r in sim.run_batch(&one, &p, 0..50, 2) {
                let r = r.unwrap();
                assert!(r.cleared());
                assert_eq!(r.weeks_elapsed, 1);
            }
            // The identity holds for every end, multi-week stages included.
            let mut multi = grim(spec(3, limits()));
            multi.ladder[1].weeks = 2;
            for sp in [&s, &multi] {
                for r in sim.run_batch(sp, &p, 0..200, 2) {
                    let r = r.unwrap();
                    let weeks: u32 = r.expeditions + r.idle_weeks;
                    if sp == &s {
                        assert_eq!(r.weeks_elapsed, weeks, "{r:?}");
                    } else {
                        // One stage takes 2 weeks: at most one extra week
                        // per expedition of that stage.
                        assert!(
                            r.weeks_elapsed >= weeks && r.weeks_elapsed <= weeks + r.expeditions
                        );
                    }
                }
            }
            // Death rate per N weeks uses these weeks: a cleared 1-stage run
            // with 0 deaths has rate 0 over 1 week, not an excluded run.
            let r = compare(sim, &one, &p, &p, 0..60, 1, 10).unwrap();
            assert_eq!(r.deaths_per_n_weeks.unwrap().n, 60);
        });
    }

    #[test]
    fn a_boss_flag_without_a_boss_step_and_a_missing_final_mark_are_unsupported() {
        with_sim(|sim| {
            let p = town(75, 2);
            let base = spec(2, limits());
            let mut s = base.clone();
            s.ladder[1].boss = true;
            let e = sim.run(&s, &p, 1).unwrap_err();
            assert_eq!(e.mechanic, CampaignMechanic::Ladder);
            assert!(matches!(e.why, CampaignNaWhy::Unsupported(_)), "{e}");
            let mut s = base.clone();
            s.ladder[1].is_final = false;
            assert!(matches!(
                sim.run(&s, &p, 1).unwrap_err().why,
                CampaignNaWhy::Unsupported(_)
            ));
            let mut s = base.clone();
            s.ladder[0].is_final = true;
            assert!(matches!(
                sim.run(&s, &p, 1).unwrap_err().why,
                CampaignNaWhy::Unsupported(_)
            ));
            // A real boss step stays n/a through the expedition simulator.
            let mut s = base.clone();
            s.ladder[1].boss = true;
            s.ladder[1].route.push(Step::Boss);
            assert!(matches!(
                sim.run(&s, &p, 1).unwrap_err().why,
                CampaignNaWhy::Exped(_)
            ));
            // An absurd stage length is refused before it can overflow.
            let mut s = base;
            s.ladder[0].weeks = u32::MAX;
            assert!(matches!(
                sim.run(&s, &p, 1).unwrap_err().why,
                CampaignNaWhy::Invalid(_)
            ));
            let mut s = spec(1, limits());
            s.clock.week = Some(u32::MAX - 1);
            s.limits.week_limit = u32::MAX;
            s.ladder[0].weeks = 5;
            assert!(sim.run(&s, &p, 1).is_err());
        });
    }

    #[test]
    fn compare_with_n_a_seeds_is_incomplete_and_carries_no_metric() {
        with_sim(|sim| {
            let a = town(75, 2);
            let flaky = Flaky;
            let s = stressy(spec(2, limits()));
            let r = compare(sim, &s, &a, &flaky, 0..100, 2, 10).unwrap();
            assert!(r.dropped_na > 10 && r.dropped_na < 100, "{}", r.dropped_na);
            assert!(r.incomplete);
            assert!(r.clear.is_none() && r.deaths_per_n_weeks.is_none());
            assert!(r.pooled_deaths_per_n_weeks.is_none());
            assert!(r.bosses_killed.is_none() && r.week_slack.is_none());
            // The stamps and the omitted list still travel with it.
            assert_eq!(r.model, MODEL_VERSION);
            assert!(r.omitted.contains(&"economy"));
            assert_eq!(r.limit_source, s.limits.source);
            // A complete report is not flagged.
            let ok = compare(sim, &s, &a, &a, 0..40, 1, 10).unwrap();
            assert!(!ok.incomplete && ok.dropped_na == 0);
        });
    }
}
