//! `town` module, rule phase (planner.md 5.1, A4): stress and disease
//! treatment slots, quirk treatment, upgrade ordering with heirlooms,
//! recruiting and dismissing, as ranked tasks with click plans.
//!
//! Pure function of [`WorldView`] plus a [`TownInput`]; no I/O, no click path
//! (a [`ClickPlan`] is data naming registry ids that do not exist yet,
//! planner.md B8). This is the **rule phase** of planner.md 6.1 step 5: the
//! campaign simulator (A5) does not exist yet, so the percent comes from the
//! shared paired bootstrap ([`dd_core::score::rank_by_paired_utilities`])
//! with the "rollouts" replaced by draws of the **uncertain rule weights**
//! ([`TownWeights`], placeholders [unverified]). Every entry is labelled
//! [`SOURCE_LABEL`] and [`UNCALIBRATED_LABEL`].
//!
//! # Method
//! 1. Candidate **tasks** are generated from what was read: `treat` (stress
//!    relief, disease cure, quirk removal, quirk lock), `upgrade`,
//!    `recruit`, and `dismiss_hero`. A task whose own inputs were not read is
//!    left out and listed in [`TownOutput::skipped`] with the reason; a
//!    whole table that was not read (buildings, upgrade tree, recruit
//!    offers, roster cap, quirk rules) fails the decision with
//!    [`Unresolved::MissingInput`], because comparing "treat vs upgrade" with
//!    one side unread would be a guess (rule 3).
//! 2. Gold and heirlooms are scarce, so a decision compares **plans**, not
//!    single tasks: a plan is a seed task plus a greedy fill of the rest of
//!    the wallet, built through a [`Ledger`] (never above the wallet less the
//!    reserve), the slot pools (never above the free slots), one task per
//!    hero, and the roster cap. Two fill orders (best value first, cheapest
//!    first) are tried per seed.
//! 3. Each plan's utility is a weighted sum of its terms (stress relieved,
//!    diseases cured, negative quirk worth removed, positive quirk worth
//!    locked, upgrade worth, recruit worth, dismissed worth lost, gold and
//!    heirlooms spent) under each weight draw; "do nothing" is a candidate
//!    with utility 0.
//! 4. The probability that a plan is best comes from the bootstrap. A plan
//!    becomes its **first task**; plans that share a first task add their
//!    probabilities (planner.md 3.2). Plans with any task outside `legal` are
//!    dropped **before** ranking, so every percent is the probability that
//!    its button is the one to press now (D-068) and the entries sum to 100.
//!    "Done in town, go to embark" is an explicit reversible entry
//!    ([`done_action`], a `navigate` to the embark screen, no confirm)
//!    carrying [`TownOutput::hold_p`]; when doing nothing is best it is the
//!    top entry (there is no `Pending` for it). Entries at 0% of an
//!    irreversible kind are dropped. The result passes through [`legalize`]
//!    (rule 2). When the done entry is not legal it is not a button: it does
//!    not compete and `hold_p` is 0.
//!
//! Irreversible steps (every kind this module emits is irreversible per
//! [`dd_core::ActionKind::is_irreversible`]; an unknown kind counts as
//! irreversible) carry [`TownEntry::needs_confirm`] for the ConfirmGate.
//!
//! # Action parameters (the schema a legal-action list must match)
//! - `navigate`: `screen` = `prep` ([`done_action`]).
//! - `treat`: `building`, `activity`, `hero`, `slot` (1-based next free
//!   slot), plus `disease` or `quirk` for those services.
//! - `upgrade`: `building`, `node`.
//! - `recruit`: `offer`.
//! - `dismiss_hero`: `hero`.
//!
//! # Not modelled (listed in [`UNMODELLED`], never silently guessed)
//! Treatment side effects (37.5% per visit, good or bad, [wiki]), the
//! weekly 5 stress of idle recovery, hero absence after a visit, combined
//! negative-and-positive Sanitarium sessions, unlocking a quirk to lock
//! another, the heirloom exchange, the Stygian Blacksmith surcharge, buying a
//! prerequisite and its dependent in one plan, and any value of saving gold
//! for later (that needs the campaign simulator, A5).

use std::collections::{BTreeMap, BTreeSet};

use dd_core::score::{DEFAULT_RESAMPLES, rank_by_paired_utilities};
use dd_core::{Action, ActionKind, ParamValue, RankedAction, Screen, enforce_legal};
use dd_data::outofcombat::OocDomain;
use dd_sim::rng::Pcg32;

use crate::economy::{
    Cost, CostBracket, Ledger, UpgradeOrder, UpgradeTree, Wallet, order_upgrades,
};
use crate::quirks::{
    self, Entry, HeroQuirk, QuirkBook, QuirkRules, adjusted_worth, lock_targets, removal_targets,
};
use crate::{
    ClickPlan, ClickStep, ModuleId, PlanDecision, PlanModule, Resolved, Task, Unresolved,
    WorldView, legalize,
};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Campaign, OocDomain::Upgrades];

/// Source label of every rule-phase entry (planner.md 6.1 step 5).
pub const SOURCE_LABEL: &str = "source-plan-rule";
/// Badge label of every entry until calibrated against real outcomes.
pub const UNCALIBRATED_LABEL: &str = "uncalibrated";

/// Mechanics the rule phase does not model (see the module docs).
pub const UNMODELLED: &[&str] = &[
    "treatment side effects",
    "idle stress recovery",
    "hero absence after a visit",
    "combined sanitarium sessions",
    "quirk unlock",
    "heirloom exchange",
    "stygian blacksmith surcharge",
    "prerequisite plus dependent in one plan",
    "value of saving gold",
];

/// A closed range an uncertain weight is drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// Lower end.
    pub lo: f64,
    /// Upper end.
    pub hi: f64,
}

impl Span {
    fn at(self, unit: f64) -> f64 {
        self.lo + (self.hi - self.lo) * unit
    }
}

/// Number of utility terms.
const TERMS: usize = 9;
const STRESS: usize = 0;
const DISEASE: usize = 1;
const QUIRK: usize = 2;
const LOCK: usize = 3;
const UPGRADE: usize = 4;
const RECRUIT: usize = 5;
const DISMISS: usize = 6;
const GOLD: usize = 7;
const HEIRLOOM: usize = 8;

/// Uncertain weights of the rule utility. **Placeholders, [unverified]**:
/// they decide nothing about the game, only how the rule terms trade off, and
/// are drawn from these ranges (planner.md 6.1 step 5). Data, not code
/// constants: the caller may replace them. Terms that cost something
/// (dismissed worth, gold, heirlooms) enter with a negative sign.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TownWeights {
    /// Stress relieved, in fractions of a full 100-point bar times worth.
    pub stress: Span,
    /// Diseases cured (times worth).
    pub disease: Span,
    /// Negative quirk worth removed.
    pub quirk: Span,
    /// Positive quirk worth protected by a lock.
    pub lock: Span,
    /// Upgrade worth.
    pub upgrade: Span,
    /// Recruit worth.
    pub recruit: Span,
    /// Worth of a dismissed hero (a loss).
    pub dismiss: Span,
    /// Cost of 1000 gold.
    pub gold_per_1000: Span,
    /// Cost of one heirloom piece.
    pub heirloom: Span,
    /// Gold-equivalent of one heirloom piece, used **only** to rank upgrade
    /// chains (its midpoint; never for affordability).
    pub heirloom_in_gold: Span,
}

impl TownWeights {
    /// Placeholder ranges [unverified].
    pub fn placeholder() -> Self {
        let r = |lo, hi| Span { lo, hi };
        Self {
            stress: r(0.5, 1.5),
            disease: r(0.5, 1.5),
            quirk: r(0.5, 1.5),
            lock: r(0.1, 0.6),
            upgrade: r(0.5, 1.5),
            recruit: r(0.5, 1.5),
            dismiss: r(0.5, 1.5),
            gold_per_1000: r(0.05, 0.3),
            heirloom: r(0.01, 0.1),
            heirloom_in_gold: r(50.0, 300.0),
        }
    }

    fn spans(&self) -> [Span; TERMS] {
        [
            self.stress,
            self.disease,
            self.quirk,
            self.lock,
            self.upgrade,
            self.recruit,
            self.dismiss,
            self.gold_per_1000,
            self.heirloom,
        ]
    }

    /// The last three terms cost something: negative weights.
    fn signed(mut w: [f64; TERMS]) -> [f64; TERMS] {
        for i in [DISMISS, GOLD, HEIRLOOM] {
            w[i] = -w[i];
        }
        w
    }

    fn mid(&self) -> [f64; TERMS] {
        Self::signed(self.spans().map(|s| s.at(0.5)))
    }

    fn draw(&self, rng: &mut Pcg32) -> [f64; TERMS] {
        let mut u = || f64::from(rng.next_u32()) / 4_294_967_296.0;
        Self::signed(self.spans().map(|s| s.at(u())))
    }

    fn heirloom_gold(&self) -> f64 {
        self.heirloom_in_gold.at(0.5)
    }
}

/// Tuning of the ranking (all deterministic in `seed`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TownConfig {
    /// Uncertain weights.
    pub weights: TownWeights,
    /// Weight draws (paired across plans).
    pub samples: u32,
    /// Bootstrap resamples.
    pub resamples: u32,
    /// Near-tie width of the bootstrap.
    pub eps: f64,
    /// Seed of draws and bootstrap.
    pub seed: u64,
    /// Candidate plans kept overall (planner.md 6.1 step 1).
    pub max_candidates: usize,
    /// Most dismiss-then-recruit pairs tried.
    pub max_pairs: usize,
    /// Gold kept back from spending (campaign plan, for example the next
    /// provisions); 0 spends freely.
    pub gold_reserve: u64,
}

impl Default for TownConfig {
    fn default() -> Self {
        Self {
            weights: TownWeights::placeholder(),
            samples: 64,
            resamples: DEFAULT_RESAMPLES,
            eps: 0.0,
            seed: 0x544F_574E,
            max_candidates: 40,
            max_pairs: 16,
            gold_reserve: 0,
        }
    }
}

/// Where a hero is. Only an idle hero can be treated or dismissed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroStatus {
    /// In the hamlet and free.
    Idle,
    /// In an Abbey, Tavern or Sanitarium slot.
    InTreatment,
    /// Away for weeks (a side effect of a visit).
    Away,
    /// On an expedition.
    OnExpedition,
}

/// One roster hero as the town needs it. `None` = not read (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TownHero {
    /// Stable hero id.
    pub id: String,
    /// Availability.
    pub status: Option<HeroStatus>,
    /// Price column of the town buildings (caller data, see
    /// [`CostBracket`]).
    pub bracket: Option<CostBracket>,
    /// Current stress.
    pub stress: Option<u16>,
    /// Caller-normalised worth of the hero to the campaign plan (same unit
    /// as the other utility terms); quirks scale it
    /// ([`quirks::adjusted_worth`]).
    pub worth: Option<f64>,
    /// Disease ids carried. `Some(vec![])` = healthy.
    pub diseases: Option<Vec<String>>,
    /// Quirks carried with their lock state.
    pub quirks: Option<Vec<HeroQuirk>>,
}

/// A hero on offer at the Stage Coach. Recruiting is free [wiki: Hamlet,
/// "free recruits"], so the offer has no price field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecruitOffer {
    /// Offer id.
    pub id: String,
    /// Caller-normalised worth of the class to the campaign plan.
    pub class_need: Option<f64>,
    /// Quirk ids the recruit arrives with.
    pub quirks: Option<Vec<String>>,
}

/// What an activity does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// Relieves stress (Abbey, Tavern).
    Stress,
    /// Cures a disease (Sanitarium).
    Disease,
    /// Removes an unlocked negative quirk (Sanitarium).
    RemoveNegative,
    /// Removes a locked negative quirk (Sanitarium).
    RemoveLockedNegative,
    /// Locks a positive quirk (Sanitarium).
    LockPositive,
}

/// A group of slots that activities share (for example the Sanitarium's
/// medical slots, or one Abbey activity's slots).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotPool {
    /// Pool id within the building.
    pub id: String,
    /// Slots the building offers now. `None` = not read.
    pub total: Option<u32>,
    /// Slots in use now. `None` = not read.
    pub used: Option<u32>,
}

/// One treatment a building offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// Activity id.
    pub id: String,
    /// Pool whose slots it uses.
    pub pool: String,
    /// What it does.
    pub kind: ActivityKind,
    /// Stress relieved at the current upgrade level ([`ActivityKind::Stress`]
    /// only). `None` = not read.
    pub relief: Option<u16>,
    /// Current gold price per hero bracket (discounts already applied by the
    /// caller). `None` = not read; a missing bracket is an unknown price,
    /// never free.
    pub prices: Option<BTreeMap<CostBracket, Cost>>,
}

/// A treatment building.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Building {
    /// Building id.
    pub id: String,
    /// Slot pools.
    pub pools: Vec<SlotPool>,
    /// Activities.
    pub activities: Vec<Activity>,
}

/// Everything `town` reads besides the [`WorldView`]. Every `Option` is
/// "not read" (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TownInput {
    /// The roster.
    pub heroes: Vec<TownHero>,
    /// Treatment buildings.
    pub buildings: Option<Vec<Building>>,
    /// Building upgrade tree.
    pub tree: Option<UpgradeTree>,
    /// Recruits on offer.
    pub offers: Option<Vec<RecruitOffer>>,
    /// Quirk table (an empty table knows no quirk).
    pub quirk_book: QuirkBook,
    /// Quirk rule numbers.
    pub quirk_rules: Option<QuirkRules>,
    /// Heirlooms held per kind. `None` = not read: upgrades that cost
    /// heirlooms are then left out.
    pub heirlooms: Option<BTreeMap<String, u64>>,
    /// Roster size limit.
    pub roster_cap: Option<u32>,
}

/// A task or a table that was left out, with the reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    /// What was left out (for example `hero:a/stress`, `upgrade:x`).
    pub subject: String,
    /// Why.
    pub reason: Unresolved,
}

/// One ranked plan (for the log and the tests).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanSummary {
    /// The tasks in order; the first is the step the plan becomes. A later
    /// `treat` in a pool already used by an earlier task of the plan carries
    /// the following slot [unverified].
    pub tasks: Vec<Action>,
    /// Everything the plan spends.
    pub spent: Cost,
    /// Probability that this plan is the best one (doing nothing included in
    /// the contest).
    pub p: f64,
    /// Mean utility over the weight draws.
    pub mean_utility: f64,
}

/// One entry of the output: the plan entry plus its labels.
#[derive(Debug, Clone, PartialEq)]
pub struct TownEntry {
    /// The task (action and click plan).
    pub task: Task,
    /// Whole percent: the probability that this is the button to press now
    /// (uncalibrated rule weights); the entries sum to 100.
    pub percent: u32,
    /// Always [`SOURCE_LABEL`] in the rule phase.
    pub source: &'static str,
    /// Always `true` until calibrated ([`UNCALIBRATED_LABEL`]).
    pub uncalibrated: bool,
    /// The step is irreversible: the ConfirmGate must ask (false for the
    /// reversible done entry).
    pub needs_confirm: bool,
}

/// The decision with its labels and the data behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct TownOutput {
    /// The legalized decision (percents sum to exactly 100).
    pub decision: PlanDecision,
    /// The same entries with labels and flags, best first.
    pub entries: Vec<TownEntry>,
    /// Candidate plans, best first.
    pub plans: Vec<PlanSummary>,
    /// Probability that doing nothing is the best option, the share of the
    /// [`done_action`] entry (0 when that action is not legal).
    pub hold_p: f64,
    /// The order to buy upgrades in (prerequisites first), over the whole
    /// tree, whether or not affordable now.
    pub upgrade_order: UpgradeOrder,
    /// Tasks and items left out and why.
    pub skipped: Vec<Skipped>,
}

/// Whether the ConfirmGate must ask before this action. An action whose kind
/// is not a known [`ActionKind`] counts as irreversible (deny by default).
pub fn needs_confirm(action: &Action) -> bool {
    action.typed_kind().is_none_or(ActionKind::is_irreversible)
}

/// The `treat` action. `slot` is the next free slot, `used + 1` [unverified];
/// a later task of a plan in the same pool is shown with the slot after the
/// earlier ones (see [`PlanSummary::tasks`]). `extra` is `("disease", id)` or `("quirk", id)`.
pub fn treat_action(
    building: &str,
    activity: &str,
    hero: &str,
    slot: u32,
    extra: Option<(&str, &str)>,
) -> Action {
    let a = Action::new(ActionKind::Treat.name())
        .with("building", building)
        .with("activity", activity)
        .with("hero", hero)
        .with("slot", i64::from(slot));
    match extra {
        Some((k, v)) => a.with(k, v),
        None => a,
    }
}

/// The `upgrade` action.
pub fn upgrade_action(building: &str, node: &str) -> Action {
    Action::new(ActionKind::Upgrade.name())
        .with("building", building)
        .with("node", node)
}

/// The `recruit` action.
pub fn recruit_action(offer: &str) -> Action {
    Action::new(ActionKind::Recruit.name()).with("offer", offer)
}

/// The `dismiss_hero` action.
pub fn dismiss_action(hero: &str) -> Action {
    Action::new(ActionKind::DismissHero.name()).with("hero", hero)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandKind {
    Treat,
    Upgrade,
    Recruit,
    Dismiss,
}

/// A generated task with its value terms and price.
#[derive(Debug, Clone)]
struct Cand {
    action: Action,
    kind: CandKind,
    hero: Option<usize>,
    pool: Option<usize>,
    upgrade: Option<usize>,
    offer: Option<usize>,
    cost: Cost,
    /// Value terms; gold and heirloom terms are added by [`Cand::terms`].
    value: [f64; TERMS],
}

impl Cand {
    fn terms(&self) -> [f64; TERMS] {
        let mut t = self.value;
        t[GOLD] = self.cost.gold as f64 / 1000.0;
        t[HEIRLOOM] = self.cost.heirloom_total() as f64;
        t
    }
}

struct Generated {
    cands: Vec<Cand>,
    pool_free: Vec<u32>,
    roster: u32,
    cap: u32,
    skipped: Vec<Skipped>,
}

fn skip(list: &mut Vec<Skipped>, subject: impl Into<String>, reason: Unresolved) {
    let s = Skipped {
        subject: subject.into(),
        reason,
    };
    if !list.contains(&s) {
        list.push(s);
    }
}

fn value_of(term: usize, amount: f64) -> [f64; TERMS] {
    let mut v = [0.0; TERMS];
    v[term] = amount;
    v
}

fn pool_key(building: &str, pool: &str) -> String {
    format!("{building}/{pool}")
}

/// A hero's usable worth, or why the hero cannot be planned for.
fn hero_worth(h: &TownHero) -> Result<f64, Unresolved> {
    let w = h.worth.ok_or(Unresolved::MissingInput("hero.worth"))?;
    if w.is_finite() && w >= 0.0 {
        Ok(w)
    } else {
        Err(Unresolved::Unsupported(
            "hero.worth is negative or not finite",
        ))
    }
}

/// Generates every task whose inputs were read.
fn generate(input: &TownInput, config: &TownConfig) -> Resolved<Generated> {
    let buildings = input
        .buildings
        .as_ref()
        .ok_or(Unresolved::MissingInput("buildings"))?;
    let tree = input
        .tree
        .as_ref()
        .ok_or(Unresolved::MissingInput("upgrade_tree"))?;
    let offers = input
        .offers
        .as_ref()
        .ok_or(Unresolved::MissingInput("recruit_offers"))?;
    let rules = input
        .quirk_rules
        .as_ref()
        .ok_or(Unresolved::MissingInput("quirk_rules"))?;
    let cap = input
        .roster_cap
        .ok_or(Unresolved::MissingInput("roster_cap"))?;

    let mut skipped: Vec<Skipped> = Vec::new();
    let mut cands: Vec<Cand> = Vec::new();

    // Slot pools: free slots, left out when the building did not say.
    let mut pool_free: Vec<u32> = Vec::new();
    let mut pool_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut used_slots: BTreeMap<String, u32> = BTreeMap::new();
    for b in buildings {
        for p in &b.pools {
            let key = pool_key(&b.id, &p.id);
            match (p.total, p.used) {
                (Some(t), Some(u)) if u <= t => {
                    pool_index.insert(key.clone(), pool_free.len());
                    pool_free.push(t - u);
                    used_slots.insert(key, u);
                }
                (Some(_), Some(_)) => skip(
                    &mut skipped,
                    key,
                    Unresolved::Unsupported("pool.used exceeds total"),
                ),
                _ => skip(&mut skipped, key, Unresolved::MissingInput("pool.slots")),
            }
        }
        for a in &b.activities {
            if !b.pools.iter().any(|p| p.id == a.pool) {
                skip(
                    &mut skipped,
                    format!("{}/{}", b.id, a.id),
                    Unresolved::Unsupported("activity pool unknown"),
                );
            }
        }
    }

    // Validated quirk lists of the idle heroes (the unread ones are listed
    // once here and then left out of every quirk-based task).
    let mut hero_entries: Vec<Option<Vec<Entry>>> = Vec::new();
    for h in &input.heroes {
        let list = if h.status == Some(HeroStatus::Idle) {
            match &h.quirks {
                None => {
                    skip(
                        &mut skipped,
                        format!("hero:{}/quirks", h.id),
                        Unresolved::MissingInput("hero.quirks"),
                    );
                    None
                }
                Some(q) => match quirks::entries(q, &input.quirk_book) {
                    Ok(e) => Some(e),
                    Err(e) => {
                        skip(&mut skipped, format!("hero:{}/quirks", h.id), e);
                        None
                    }
                },
            }
        } else {
            None
        };
        hero_entries.push(list);
    }

    for (hi, h) in input.heroes.iter().enumerate() {
        match h.status {
            Some(HeroStatus::Idle) => {}
            Some(_) => continue,
            None => {
                skip(
                    &mut skipped,
                    format!("hero:{}", h.id),
                    Unresolved::MissingInput("hero.status"),
                );
                continue;
            }
        }
        let worth = match hero_worth(h) {
            Ok(w) => w,
            Err(e) => {
                skip(&mut skipped, format!("hero:{}", h.id), e);
                continue;
            }
        };
        for b in buildings {
            for act in &b.activities {
                let key = pool_key(&b.id, &act.pool);
                let Some(&pi) = pool_index.get(&key) else {
                    continue;
                };
                if pool_free[pi] == 0 {
                    continue;
                }
                let slot = used_slots.get(&key).copied().unwrap_or(0) + 1;
                let subject = format!("hero:{}/{}/{}", h.id, b.id, act.id);
                // Price of this hero in this activity: unknown, never free.
                let price = match (&act.prices, h.bracket) {
                    (None, _) => Err(Unresolved::MissingInput("activity.prices")),
                    (_, None) => Err(Unresolved::MissingInput("hero.bracket")),
                    (Some(p), Some(br)) => p
                        .get(&br)
                        .cloned()
                        .ok_or(Unresolved::MissingInput("activity.price")),
                };
                let make =
                    |extra: Option<(&str, &str)>, term: usize, amount: f64, cost: &Cost| Cand {
                        action: treat_action(&b.id, &act.id, &h.id, slot, extra),
                        kind: CandKind::Treat,
                        hero: Some(hi),
                        pool: Some(pi),
                        upgrade: None,
                        offer: None,
                        cost: cost.clone(),
                        value: value_of(term, amount),
                    };
                match act.kind {
                    ActivityKind::Stress => {
                        let Some(stress) = h.stress else {
                            skip(
                                &mut skipped,
                                subject,
                                Unresolved::MissingInput("hero.stress"),
                            );
                            continue;
                        };
                        let Some(relief) = act.relief else {
                            skip(
                                &mut skipped,
                                subject,
                                Unresolved::MissingInput("activity.relief"),
                            );
                            continue;
                        };
                        let eff = stress.min(relief);
                        if eff == 0 {
                            continue;
                        }
                        match &price {
                            Ok(cost) => {
                                cands.push(make(None, STRESS, f64::from(eff) / 100.0 * worth, cost))
                            }
                            Err(e) => skip(&mut skipped, subject, *e),
                        }
                    }
                    ActivityKind::Disease => {
                        let Some(diseases) = h.diseases.as_ref() else {
                            skip(
                                &mut skipped,
                                subject,
                                Unresolved::MissingInput("hero.diseases"),
                            );
                            continue;
                        };
                        if diseases.is_empty() {
                            continue;
                        }
                        match &price {
                            Ok(cost) => {
                                for d in diseases {
                                    cands.push(make(
                                        Some(("disease", d.as_str())),
                                        DISEASE,
                                        worth,
                                        cost,
                                    ));
                                }
                            }
                            Err(e) => skip(&mut skipped, subject, *e),
                        }
                    }
                    ActivityKind::RemoveNegative
                    | ActivityKind::RemoveLockedNegative
                    | ActivityKind::LockPositive => {
                        // The reason an unreadable quirk list was left out is
                        // recorded once above.
                        let Some(list) = hero_entries[hi].as_ref() else {
                            continue;
                        };
                        let cost = match &price {
                            Ok(c) => c,
                            Err(e) => {
                                skip(&mut skipped, subject, *e);
                                continue;
                            }
                        };
                        if act.kind == ActivityKind::LockPositive {
                            for l in lock_targets(list, rules) {
                                cands.push(make(
                                    Some(("quirk", l.quirk.as_str())),
                                    LOCK,
                                    l.value * worth,
                                    cost,
                                ));
                            }
                        } else {
                            let want_locked = act.kind == ActivityKind::RemoveLockedNegative;
                            for r in removal_targets(list, rules)
                                .into_iter()
                                .filter(|r| r.locked == want_locked)
                            {
                                cands.push(make(
                                    Some(("quirk", r.quirk.as_str())),
                                    QUIRK,
                                    r.gain * worth,
                                    cost,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // Upgrades: only those whose prerequisites are all owned now.
    let gold_per_heirloom = config.weights.heirloom_gold();
    for (i, o) in tree.offers.iter().enumerate() {
        let subject = format!("upgrade:{}", o.id);
        match tree.buyable_now(i) {
            None => {
                skip(
                    &mut skipped,
                    subject,
                    Unresolved::MissingInput("upgrade.requires"),
                );
                continue;
            }
            Some(false) => continue,
            Some(true) => {}
        }
        let Some(cost) = o.cost.as_ref() else {
            skip(
                &mut skipped,
                subject,
                Unresolved::MissingInput("upgrade.cost"),
            );
            continue;
        };
        let Some(value) = o.value else {
            skip(
                &mut skipped,
                subject,
                Unresolved::MissingInput("upgrade.value"),
            );
            continue;
        };
        if !value.is_finite() || value < 0.0 {
            skip(
                &mut skipped,
                subject,
                Unresolved::Unsupported("upgrade.value is negative or not finite"),
            );
            continue;
        }
        if cost.heirloom_total() > 0 && input.heirlooms.is_none() {
            skip(&mut skipped, subject, Unresolved::MissingInput("heirlooms"));
            continue;
        }
        // A prerequisite shares the credit of what it unlocks.
        let credited = tree
            .best_ratio_through(i, gold_per_heirloom)
            .map(|r| r * cost.weighted(gold_per_heirloom));
        cands.push(Cand {
            action: upgrade_action(&o.building, &o.id),
            kind: CandKind::Upgrade,
            hero: None,
            pool: None,
            upgrade: Some(i),
            offer: None,
            cost: cost.clone(),
            value: value_of(UPGRADE, credited.unwrap_or(value).max(value)),
        });
    }

    // Recruits (free at the Stage Coach [wiki]).
    for (i, o) in offers.iter().enumerate() {
        let subject = format!("offer:{}", o.id);
        let Some(need) = o.class_need else {
            skip(
                &mut skipped,
                subject,
                Unresolved::MissingInput("offer.class_need"),
            );
            continue;
        };
        let Some(ids) = o.quirks.as_ref() else {
            skip(
                &mut skipped,
                subject,
                Unresolved::MissingInput("offer.quirks"),
            );
            continue;
        };
        if !need.is_finite() || need < 0.0 {
            skip(
                &mut skipped,
                subject,
                Unresolved::Unsupported("offer.class_need is negative or not finite"),
            );
            continue;
        }
        let sum = match quirks::value_sum(ids, &input.quirk_book) {
            Ok(s) => s,
            Err(e) => {
                skip(&mut skipped, subject, e);
                continue;
            }
        };
        cands.push(Cand {
            action: recruit_action(&o.id),
            kind: CandKind::Recruit,
            hero: None,
            pool: None,
            upgrade: None,
            offer: Some(i),
            cost: Cost::default(),
            value: value_of(RECRUIT, adjusted_worth(need, sum)),
        });
    }

    // Dismissals are only worth planning when the roster is full: freeing a
    // slot is their only gain. They become the first half of a
    // dismiss-then-recruit pair, never a fill item.
    let roster = input.heroes.len() as u32;
    if roster >= cap {
        for (hi, h) in input.heroes.iter().enumerate() {
            let (Some(list), Ok(worth)) = (hero_entries[hi].as_ref(), hero_worth(h)) else {
                continue;
            };
            let sum: f64 = list.iter().map(|e| e.known.value).sum();
            cands.push(Cand {
                action: dismiss_action(&h.id),
                kind: CandKind::Dismiss,
                hero: Some(hi),
                pool: None,
                upgrade: None,
                offer: None,
                cost: Cost::default(),
                value: value_of(DISMISS, adjusted_worth(worth, sum)),
            });
        }
    }

    Ok(Generated {
        cands,
        pool_free,
        roster,
        cap,
        skipped,
    })
}

/// A plan under construction. Every addition is checked against the ledger,
/// the free slots, the hero set and the roster cap, so a finished plan never
/// exceeds any of them.
struct Builder<'a> {
    g: &'a Generated,
    ledger: Ledger,
    pool_free: Vec<u32>,
    heroes: BTreeSet<usize>,
    upgrades: BTreeSet<usize>,
    offers: BTreeSet<usize>,
    roster: u32,
    picked: Vec<usize>,
}

impl<'a> Builder<'a> {
    fn new(g: &'a Generated, wallet: &Wallet, reserve: u64) -> Self {
        Self {
            g,
            ledger: Ledger::new(wallet, reserve),
            pool_free: g.pool_free.clone(),
            heroes: BTreeSet::new(),
            upgrades: BTreeSet::new(),
            offers: BTreeSet::new(),
            roster: g.roster,
            picked: Vec::new(),
        }
    }

    fn try_add(&mut self, ci: usize) -> bool {
        let g = self.g;
        let c = &g.cands[ci];
        let ok = match c.kind {
            CandKind::Treat => {
                c.hero.is_some_and(|h| !self.heroes.contains(&h))
                    && c.pool.is_some_and(|p| self.pool_free[p] > 0)
            }
            CandKind::Upgrade => c.upgrade.is_some_and(|u| !self.upgrades.contains(&u)),
            CandKind::Recruit => {
                c.offer.is_some_and(|o| !self.offers.contains(&o)) && self.roster < g.cap
            }
            CandKind::Dismiss => c.hero.is_some_and(|h| !self.heroes.contains(&h)),
        };
        if !ok || !self.ledger.try_spend(&c.cost) {
            return false;
        }
        match c.kind {
            CandKind::Treat => {
                self.heroes.extend(c.hero);
                if let Some(p) = c.pool {
                    self.pool_free[p] -= 1;
                }
            }
            CandKind::Upgrade => {
                self.upgrades.extend(c.upgrade);
            }
            CandKind::Recruit => {
                self.offers.extend(c.offer);
                self.roster += 1;
            }
            CandKind::Dismiss => {
                self.heroes.extend(c.hero);
                self.roster -= 1;
            }
        }
        self.picked.push(ci);
        true
    }
}

fn dot(w: &[f64; TERMS], t: &[f64; TERMS]) -> f64 {
    w.iter().zip(t).map(|(a, b)| a * b).sum()
}

fn plan_terms(g: &Generated, picked: &[usize]) -> [f64; TERMS] {
    let mut t = [0.0; TERMS];
    for &ci in picked {
        for (acc, x) in t.iter_mut().zip(g.cands[ci].terms()) {
            *acc += x;
        }
    }
    t
}

/// Sums the weights of plans that share the same next step (planner.md 3.2);
/// plans without a step (`None`) are dropped. Order: first appearance.
fn aggregate_steps(items: impl IntoIterator<Item = (Option<Action>, f64)>) -> Vec<(Action, f64)> {
    let mut steps: Vec<(Action, f64)> = Vec::new();
    for (a, p) in items {
        let Some(a) = a else { continue };
        match steps.iter_mut().find(|(s, _)| *s == a) {
            Some((_, w)) => *w += p,
            None => steps.push((a, p)),
        }
    }
    steps
}

fn step(clickable: String) -> ClickStep {
    ClickStep {
        clickable,
        requires_screen: Screen::Town.name().to_string(),
    }
}

/// The click plan of one task: registry ids by name only, never coordinates.
/// The ids are proposals until the town screens are measured (planner.md B8);
/// until then they are `verified: false` and nothing is clicked.
fn click_plan(action: &Action) -> ClickPlan {
    let s = |k: &str| match action.params.get(k) {
        Some(ParamValue::Str(v)) => v.clone(),
        _ => String::new(),
    };
    let steps = match action.typed_kind() {
        Some(ActionKind::Treat) => {
            let mut v = vec![
                step(format!("town.building.{}", s("building"))),
                step(format!("town.treat.hero.{}", s("hero"))),
                step(format!("town.treat.activity.{}", s("activity"))),
            ];
            for key in ["disease", "quirk"] {
                if action.params.contains_key(key) {
                    v.push(step(format!("town.treat.{key}.{}", s(key))));
                }
            }
            v.push(step("town.treat.confirm".to_string()));
            v
        }
        Some(ActionKind::Upgrade) => vec![
            step(format!("town.building.{}", s("building"))),
            step(format!("town.upgrade.node.{}", s("node"))),
            step("town.upgrade.confirm".to_string()),
        ],
        Some(ActionKind::Recruit) => vec![
            step("town.building.stage_coach".to_string()),
            step(format!("town.recruit.pick.{}", s("offer"))),
            step("town.recruit.confirm".to_string()),
        ],
        Some(ActionKind::DismissHero) => vec![
            step(format!("town.roster.hero.{}", s("hero"))),
            step("town.hero.dismiss".to_string()),
            step("town.dismiss.confirm".to_string()),
        ],
        Some(ActionKind::Navigate) => vec![step("town.embark".to_string())],
        _ => Vec::new(),
    };
    ClickPlan { steps }
}

/// The rule-phase town decision.
///
/// Errors (all "n/a", no click): a missing world field or data table, an
/// unread top-level table of the input, disagreeing roster counts
/// ([`Unresolved::Pending`]). Doing nothing is not an error: it is the
/// [`done_action`] entry (also when no task is available at all, unless that
/// action is not legal, then [`Unresolved::Pending`]).
/// [`Unresolved::NoLegalAction`] when `legal` holds no live plan and not the
/// done action. A task whose own data are unread is skipped and
/// listed in [`TownOutput::skipped`].
pub fn plan(
    world: &WorldView,
    input: &TownInput,
    config: &TownConfig,
    legal: &[Action],
) -> Resolved<TownOutput> {
    let gold = world.gold.ok_or(Unresolved::MissingInput("gold"))?;
    let roster = world
        .roster_size
        .ok_or(Unresolved::MissingInput("roster_size"))?;
    let loaded = world
        .data_loaded
        .as_ref()
        .ok_or(Unresolved::MissingInput("data_loaded"))?;
    if let Some(d) = REQUIRED_DATA.iter().find(|d| !loaded.contains(d)) {
        return Err(Unresolved::MissingData(*d));
    }
    if roster as usize != input.heroes.len() {
        // Two sources disagree: no decision (planner.md 3.1).
        return Err(Unresolved::Pending(
            "roster_size and the hero list disagree",
        ));
    }
    if config.samples == 0 || config.max_candidates == 0 {
        return Err(Unresolved::BadWeights);
    }
    let g = generate(input, config)?;
    let wallet = Wallet {
        gold,
        heirlooms: input.heirlooms.clone().unwrap_or_default(),
    };
    // `generate` proved the tree was read.
    let tree = input
        .tree
        .as_ref()
        .ok_or(Unresolved::MissingInput("upgrade_tree"))?;
    let upgrade_order = order_upgrades(tree, config.weights.heirloom_gold());

    let mid = config.weights.mid();
    let net = |ci: usize| dot(&mid, &g.cands[ci].terms());
    let fill: Vec<usize> = (0..g.cands.len())
        .filter(|&i| g.cands[i].kind != CandKind::Dismiss && net(i) > 0.0)
        .collect();
    let mut by_net = fill.clone();
    by_net.sort_by(|&a, &b| net(b).total_cmp(&net(a)));
    let mut by_price = fill;
    by_price.sort_by(|&a, &b| {
        g.cands[a]
            .cost
            .gold
            .cmp(&g.cands[b].cost.gold)
            .then(net(b).total_cmp(&net(a)))
    });

    // Seeds: the best single tasks, and dismiss-then-recruit pairs.
    let mut seeds: Vec<Vec<usize>> = by_net
        .iter()
        .take(config.max_candidates)
        .map(|&i| vec![i])
        .collect();
    let dismissals = (0..g.cands.len()).filter(|&i| g.cands[i].kind == CandKind::Dismiss);
    let recruits: Vec<usize> = by_net
        .iter()
        .copied()
        .filter(|&i| g.cands[i].kind == CandKind::Recruit)
        .collect();
    let mut pairs: Vec<(f64, Vec<usize>)> = Vec::new();
    for d in dismissals {
        for &r in &recruits {
            pairs.push((net(r) + net(d), vec![d, r]));
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    seeds.extend(pairs.into_iter().take(config.max_pairs).map(|(_, s)| s));

    let mut plans: Vec<(Vec<usize>, Cost, [f64; TERMS])> = Vec::new();
    for seed in &seeds {
        for order in [&by_net, &by_price] {
            let mut b = Builder::new(&g, &wallet, config.gold_reserve);
            if !seed.iter().all(|&i| b.try_add(i)) {
                continue;
            }
            for &i in order {
                if !b.picked.contains(&i) {
                    b.try_add(i);
                }
            }
            if plans.iter().any(|(p, _, _)| *p == b.picked) {
                continue;
            }
            let terms = plan_terms(&g, &b.picked);
            if dot(&mid, &terms) > 0.0 {
                plans.push((b.picked.clone(), b.ledger.spent().clone(), terms));
            }
        }
    }
    let hold = done_action();
    let hold_legal = is_legal(&hold, legal);
    if plans.is_empty() {
        // Nothing worth doing. Name an unread table when that is the cause.
        let unread = g.skipped.iter().find_map(|s| match s.reason {
            Unresolved::MissingInput(n) => Some(n),
            _ => None,
        });
        if let (Some(n), true) = (unread, g.cands.is_empty()) {
            return Err(Unresolved::MissingInput(n));
        }
        if !hold_legal {
            return Err(Unresolved::Pending("no town task beats doing nothing"));
        }
        // Doing nothing is the button to press: the explicit entry.
        return hold_only(&hold, g.skipped, upgrade_order);
    }
    // Stable sort: equal means keep generation order.
    plans.sort_by(|a, b| dot(&mid, &b.2).total_cmp(&dot(&mid, &a.2)));
    // Legal first (rule 2): a plan is live only when every one of its tasks
    // is legal, so a dismiss-then-recruit pair never starts with a dismissal
    // whose recruit cannot follow. Then rank what is left against doing
    // nothing, so the percents describe what can actually be pressed.
    plans.retain(|(picked, _, _)| picked.iter().all(|&i| is_legal(&g.cands[i].action, legal)));
    plans.truncate(config.max_candidates);
    if plans.is_empty() {
        if !hold_legal {
            return Err(Unresolved::NoLegalAction);
        }
        return hold_only(&hold, g.skipped, upgrade_order);
    }

    // Paired draws; the last row is "do nothing" (utility 0 in every draw),
    // present only when the done entry is legal (otherwise it is not a
    // button, and `hold_p` is 0).
    let draws: Vec<[f64; TERMS]> = (0..config.samples)
        .map(|k| {
            config
                .weights
                .draw(&mut Pcg32::new(config.seed, u64::from(k)))
        })
        .collect();
    let mut utils: Vec<Vec<f64>> = plans
        .iter()
        .map(|(_, _, t)| draws.iter().map(|w| dot(w, t)).collect())
        .collect();
    if hold_legal {
        utils.push(vec![0.0; draws.len()]);
    }
    let ranking = rank_by_paired_utilities(&utils, config.eps, config.resamples, config.seed)
        .ok_or(Unresolved::BadWeights)?;
    let hold_p = if hold_legal {
        ranking.p[plans.len()]
    } else {
        0.0
    };

    // Plans that share a first task add their probabilities (planner.md 3.2).
    let steps = aggregate_steps(
        plans
            .iter()
            .zip(&ranking.p)
            .map(|((picked, _, _), p)| (picked.first().map(|&i| g.cands[i].action.clone()), *p)),
    );
    let mut tasks: Vec<(Task, f64)> = steps
        .into_iter()
        .map(|(action, w)| {
            let plan = click_plan(&action);
            (
                Task {
                    module: ModuleId::Town,
                    action,
                    plan,
                },
                w,
            )
        })
        .collect();
    if hold_legal {
        tasks.push((done_task(&hold), hold_p));
    }
    let (decision, entries) = finish(PlanDecision::from_weights(tasks)?, legal)?;
    let mut summaries: Vec<PlanSummary> = plans
        .iter()
        .zip(&ranking.p)
        .zip(&ranking.mean)
        .map(|(((picked, spent, _), p), mean)| PlanSummary {
            tasks: plan_actions(&g, picked),
            spent: spent.clone(),
            p: *p,
            mean_utility: *mean,
        })
        .collect();
    summaries.sort_by(|a, b| b.p.total_cmp(&a.p));
    Ok(TownOutput {
        decision,
        entries,
        plans: summaries,
        hold_p,
        upgrade_order,
        skipped: g.skipped,
    })
}

/// Every action the town screens would offer for `input` now: each task
/// [`plan`] can generate (a treatment per idle hero, activity and free slot, a
/// buyable upgrade, a recruit, a dismissal when the roster is full) plus
/// [`done_action`]. This is the legal list of a caller that has no live
/// screen to read it from (the campaign A/B, tests); live, the legal list
/// comes from the reader. Errors as [`plan`]'s input checks (an unread table).
pub fn legal_actions(input: &TownInput, config: &TownConfig) -> Resolved<Vec<Action>> {
    let g = generate(input, config)?;
    let mut v: Vec<Action> = g.cands.iter().map(|c| c.action.clone()).collect();
    v.push(done_action());
    Ok(v)
}

/// The "done in town, go to embark" entry. Reversible: it only changes the
/// screen, so it needs no confirm.
pub fn done_action() -> Action {
    Action::new(ActionKind::Navigate.name()).with("screen", Screen::Prep.name())
}

fn done_task(action: &Action) -> Task {
    Task {
        module: ModuleId::Town,
        action: action.clone(),
        plan: click_plan(action),
    }
}

/// Whether `legal` holds `action`, decided by `enforce_legal` (the single
/// identity rule).
fn is_legal(action: &Action, legal: &[Action]) -> bool {
    !enforce_legal(vec![RankedAction::new(action.clone(), 1.0)], legal).is_empty()
}

/// The output when doing nothing is the only live option: the done entry
/// alone at 100.
fn hold_only(
    hold: &Action,
    skipped: Vec<Skipped>,
    upgrade_order: UpgradeOrder,
) -> Resolved<TownOutput> {
    let (decision, entries) = finish(
        PlanDecision::from_weights(vec![(done_task(hold), 1.0)])?,
        std::slice::from_ref(hold),
    )?;
    Ok(TownOutput {
        decision,
        entries,
        plans: Vec::new(),
        hold_p: 1.0,
        upgrade_order,
        skipped,
    })
}

/// Legalizes the decision (rule 2), drops 0% entries of irreversible kinds
/// (nobody should be invited to press them) and labels the rest.
fn finish(decision: PlanDecision, legal: &[Action]) -> Resolved<(PlanDecision, Vec<TownEntry>)> {
    let decision = legalize(decision, legal)?;
    let kept: Vec<(Task, f64)> = decision
        .entries()
        .iter()
        .filter(|e| e.percent > 0 || !needs_confirm(&e.task.action))
        .map(|e| (e.task.clone(), f64::from(e.percent)))
        .collect();
    let decision = if kept.len() == decision.entries().len() {
        decision
    } else {
        // The kept percents already sum to 100: the split is unchanged.
        PlanDecision::from_weights(kept)?
    };
    let entries = decision
        .entries()
        .iter()
        .map(|e| TownEntry {
            task: e.task.clone(),
            percent: e.percent,
            source: SOURCE_LABEL,
            uncalibrated: true,
            needs_confirm: needs_confirm(&e.task.action),
        })
        .collect();
    Ok((decision, entries))
}

/// The actions of a plan in order. A `treat` after another task of the same
/// slot pool takes the next slot (`used + 1 + earlier uses`) [unverified:
/// that the game fills slots in this order]; the legal list and the first
/// task keep the base slot.
fn plan_actions(g: &Generated, picked: &[usize]) -> Vec<Action> {
    let mut taken: BTreeMap<usize, i64> = BTreeMap::new();
    picked
        .iter()
        .map(|&i| {
            let c = &g.cands[i];
            let mut a = c.action.clone();
            if let (CandKind::Treat, Some(pi)) = (c.kind, c.pool) {
                let before = taken.entry(pi).or_insert(0);
                if let Some(ParamValue::Int(base)) = a.params.get("slot").cloned() {
                    a.params
                        .insert("slot".to_string(), ParamValue::Int(base + *before));
                }
                *before += 1;
            }
            a
        })
        .collect()
}

/// The `town` module. Holds its input snapshot; `None` = nothing read yet.
#[derive(Debug, Clone, Default)]
pub struct Town {
    /// What the town screens and the roster showed.
    pub input: Option<TownInput>,
    /// Ranking configuration.
    pub config: TownConfig,
}

impl Town {
    /// A module over one input snapshot.
    pub fn new(input: TownInput, config: TownConfig) -> Self {
        Self {
            input: Some(input),
            config,
        }
    }

    /// The labelled output (the trait method returns only the decision).
    pub fn rank_labelled(&self, world: &WorldView, legal: &[Action]) -> Resolved<TownOutput> {
        let input = self
            .input
            .as_ref()
            .ok_or(Unresolved::MissingInput("town_input"))?;
        plan(world, input, &self.config, legal)
    }
}

impl PlanModule for Town {
    fn id(&self) -> ModuleId {
        ModuleId::Town
    }

    fn rank(&self, world: &WorldView, legal: &[Action]) -> Resolved<PlanDecision> {
        self.rank_labelled(world, legal).map(|o| o.decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::Mode;
    use crate::economy::{UpgradeOffer, wiki};
    use crate::quirks::fixtures::{book, hq};

    fn world(gold: u64, roster: u32) -> WorldView {
        WorldView {
            mode: Some(Mode::Stygian),
            gold: Some(gold),
            roster_size: Some(roster),
            data_loaded: Some(REQUIRED_DATA.iter().copied().collect()),
            ..WorldView::default()
        }
    }

    fn hero(id: &str, stress: u16, worth: f64, quirks: &[(&str, bool)]) -> TownHero {
        TownHero {
            id: id.into(),
            status: Some(HeroStatus::Idle),
            bracket: Some(CostBracket::Veteran),
            stress: Some(stress),
            worth: Some(worth),
            diseases: Some(vec![]),
            quirks: Some(quirks.iter().map(|(q, l)| hq(q, *l)).collect()),
        }
    }

    fn pool(id: &str, total: u32, used: u32) -> SlotPool {
        SlotPool {
            id: id.into(),
            total: Some(total),
            used: Some(used),
        }
    }

    fn act(
        id: &str,
        pool: &str,
        kind: ActivityKind,
        svc: Option<wiki::SanitariumService>,
    ) -> Activity {
        Activity {
            id: id.into(),
            pool: pool.into(),
            kind,
            relief: (kind == ActivityKind::Stress).then_some(45),
            prices: match svc {
                Some(s) => Some(wiki::sanitarium_prices(s, 0)),
                None => wiki::abbey_prices(0, 0),
            },
        }
    }

    fn buildings() -> Vec<Building> {
        use wiki::SanitariumService as S;
        vec![
            Building {
                id: "abbey".into(),
                pools: vec![pool("cloister", 1, 0)],
                activities: vec![act("cloister", "cloister", ActivityKind::Stress, None)],
            },
            Building {
                id: "sanitarium".into(),
                pools: vec![pool("medical", 1, 0), pool("treatment", 1, 0)],
                activities: vec![
                    act(
                        "disease",
                        "medical",
                        ActivityKind::Disease,
                        Some(S::Disease),
                    ),
                    act(
                        "remove",
                        "treatment",
                        ActivityKind::RemoveNegative,
                        Some(S::RemoveNegative),
                    ),
                    act(
                        "remove_locked",
                        "treatment",
                        ActivityKind::RemoveLockedNegative,
                        Some(S::RemoveLockedNegative),
                    ),
                    act(
                        "lock",
                        "treatment",
                        ActivityKind::LockPositive,
                        Some(S::LockPositive),
                    ),
                ],
            },
        ]
    }

    fn up(id: &str, cost: u64, value: f64, req: &[&str]) -> UpgradeOffer {
        UpgradeOffer {
            id: id.into(),
            building: "abbey".into(),
            cost: Some(Cost::gold(cost)),
            value: Some(value),
            requires: Some(req.iter().map(|s| s.to_string()).collect()),
        }
    }

    fn input(heroes: Vec<TownHero>, ups: Vec<UpgradeOffer>) -> TownInput {
        let cap = heroes.len() as u32 + 3;
        TownInput {
            heroes,
            buildings: Some(buildings()),
            tree: Some(UpgradeTree {
                offers: ups,
                purchased: BTreeSet::new(),
            }),
            offers: Some(vec![]),
            quirk_book: book(),
            quirk_rules: Some(QuirkRules::wiki_unverified()),
            heirlooms: Some(BTreeMap::new()),
            roster_cap: Some(cap),
        }
    }

    fn offer(id: &str, need: f64) -> RecruitOffer {
        RecruitOffer {
            id: id.into(),
            class_need: Some(need),
            quirks: Some(vec![]),
        }
    }

    fn all_actions(i: &TownInput) -> Vec<Action> {
        let mut v: Vec<Action> = generate(i, &TownConfig::default())
            .map(|g| g.cands.iter().map(|c| c.action.clone()).collect())
            .unwrap_or_default();
        v.push(done_action());
        v
    }

    #[test]
    fn legal_actions_are_the_generated_tasks_plus_done() {
        let heroes = vec![hero("a", 60, 1.0, &[]), hero("b", 0, 1.0, &[])];
        let i = input(heroes, vec![up("u1", 3000, 1.0, &[])]);
        let l = legal_actions(&i, &TownConfig::default()).unwrap();
        assert_eq!(l, all_actions(&i));
        assert_eq!(l.last(), Some(&done_action()));
        assert!(l.contains(&upgrade_action("abbey", "u1")));
        // An unread table is the same "no answer" as for plan().
        let mut bad = i.clone();
        bad.buildings = None;
        assert_eq!(
            legal_actions(&bad, &TownConfig::default()),
            Err(Unresolved::MissingInput("buildings"))
        );
    }

    fn run(w: &WorldView, i: &TownInput) -> Resolved<TownOutput> {
        plan(w, i, &TownConfig::default(), &all_actions(i))
    }

    fn kinds(o: &TownOutput) -> Vec<&str> {
        o.entries
            .iter()
            .map(|e| e.task.action.kind.as_str())
            .collect()
    }

    fn str_param<'a>(a: &'a Action, k: &str) -> &'a str {
        match a.params.get(k) {
            Some(ParamValue::Str(s)) => s,
            _ => "",
        }
    }

    // ---- planner.md 9.7 whole-run cases -------------------------------

    #[test]
    fn case_spend_on_a_sanitarium_slot_not_the_upgrade_when_the_quirk_is_bad() {
        // 3000 gold buys either the quirk removal (2100) or the upgrade
        // (3000), not both.
        let heroes = vec![hero("a", 0, 2.0, &[("awful", false)])];
        let i = input(heroes, vec![up("u1", 3000, 0.5, &[])]);
        let o = run(&world(3000, 1), &i).unwrap();
        let top = &o.entries[0];
        assert_eq!(top.task.action.kind, "treat");
        assert_eq!(str_param(&top.task.action, "quirk"), "awful");
        assert_eq!(str_param(&top.task.action, "activity"), "remove");
        assert!(top.needs_confirm);
        let upgrade_pct = o
            .entries
            .iter()
            .find(|e| e.task.action.kind == "upgrade")
            .map_or(0, |e| e.percent);
        assert!(
            top.percent > upgrade_pct,
            "{} vs {upgrade_pct}",
            top.percent
        );
        assert!(top.percent >= 60, "{}", top.percent);
    }

    #[test]
    fn case_spend_on_the_upgrade_when_the_quirk_is_mild() {
        // A -0.02 quirk is not worth 2100 gold; a worthwhile upgrade is.
        let heroes = vec![hero("a", 0, 1.0, &[("meh", false)])];
        let i = input(heroes, vec![up("u1", 3000, 3.0, &[])]);
        let o = run(&world(3000, 1), &i).unwrap();
        assert_eq!(kinds(&o), vec!["upgrade", "navigate"]);
        assert_eq!(o.entries[0].task.action, upgrade_action("abbey", "u1"));
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        // The mild quirk never became a task.
        assert!(o.plans.iter().all(|p| p.tasks.len() == 1));
    }

    #[test]
    fn case_two_treatments_beat_the_single_best_upgrade() {
        // 3600 gold. Greedy by single value takes the 3000 upgrade (value
        // 1.8) and strands 600; the two treatments (1.35 + 1.2 for 3500) are
        // worth more together.
        let heroes = vec![
            hero("a", 90, 3.0, &[]),
            hero("b", 0, 2.0, &[("awful", false)]),
        ];
        let i = input(heroes, vec![up("u1", 3000, 1.8, &[])]);
        let o = run(&world(3600, 2), &i).unwrap();
        let best = &o.plans[0];
        assert_eq!(best.tasks.len(), 2, "{:?}", best.tasks);
        assert!(best.tasks.iter().all(|t| t.kind == "treat"));
        assert!(best.spent.gold <= 3600);
        assert_eq!(o.entries[0].task.action.kind, "treat");
        let upgrade_pct = o
            .entries
            .iter()
            .find(|e| e.task.action.kind == "upgrade")
            .map_or(0, |e| e.percent);
        assert!(o.entries[0].percent > upgrade_pct);
    }

    #[test]
    fn case_dismiss_a_hero_with_one_terrible_quirk_when_the_roster_is_full() {
        // Full roster, no gold for a removal, a strong recruit waiting.
        let heroes = vec![
            hero("a", 0, 1.0, &[("awful", false)]),
            hero("b", 0, 1.0, &[]),
        ];
        let mut i = input(heroes, vec![]);
        i.roster_cap = Some(2);
        i.offers = Some(vec![offer("r1", 2.0)]);
        let o = run(&world(0, 2), &i).unwrap();
        let top = &o.entries[0];
        assert_eq!(top.task.action, dismiss_action("a"));
        assert!(top.needs_confirm);
        // The plan behind it goes on to recruit.
        let best = &o.plans[0];
        assert_eq!(best.tasks, vec![dismiss_action("a"), recruit_action("r1")]);
        // The healthy hero is a weaker dismissal.
        let b_pct = o
            .entries
            .iter()
            .find(|e| e.task.action == dismiss_action("b"))
            .map_or(0, |e| e.percent);
        assert!(top.percent > b_pct);
    }

    #[test]
    fn case_keep_a_hero_with_one_mild_bad_quirk() {
        // The recruit is worth less than the hero keeps: nothing is
        // dismissed, nothing is proposed.
        let heroes = vec![hero("a", 0, 1.0, &[("bad", false)]), hero("b", 0, 1.0, &[])];
        let mut i = input(heroes, vec![]);
        i.roster_cap = Some(2);
        i.offers = Some(vec![offer("r1", 0.5)]);
        let o = run(&world(0, 2), &i).unwrap();
        assert_eq!(kinds(&o), vec!["navigate"]);
        assert_eq!(o.entries[0].percent, 100);
        // With gold to spare nothing changes about the dismissal: only
        // treatments may appear.
        let o = run(&world(5000, 2), &i).unwrap();
        assert!(!kinds(&o).contains(&"dismiss_hero"), "{:?}", kinds(&o));
        assert!(
            o.plans
                .iter()
                .all(|p| p.tasks.iter().all(|t| t.kind != "dismiss_hero"))
        );
        assert_eq!(o.decision.total_percent(), 100);
    }

    #[test]
    fn case_remove_the_bad_quirk_instead_of_dismissing_when_gold_allows() {
        let heroes = vec![
            hero("a", 0, 2.0, &[("awful", false)]),
            hero("b", 0, 1.0, &[]),
        ];
        let mut i = input(heroes, vec![]);
        i.roster_cap = Some(2);
        i.offers = Some(vec![offer("r1", 0.5)]);
        let o = run(&world(2100, 2), &i).unwrap();
        assert_eq!(o.entries[0].task.action.kind, "treat");
        assert_eq!(str_param(&o.entries[0].task.action, "quirk"), "awful");
    }

    // ---- limits: wallet, heirlooms, slots, roster ---------------------

    #[test]
    fn upgrades_wait_for_their_heirlooms() {
        let mut o1 = up("u1", 1000, 5.0, &[]);
        o1.cost = Some(Cost::gold(1000).with_heirloom("bust", 3));
        let mut i = input(vec![], vec![o1]);
        i.heirlooms = Some([("bust".to_string(), 2u64)].into());
        // 2 of 3 heirlooms: not offered at all.
        let r = run(&world(5000, 0), &i).unwrap();
        assert_eq!(kinds(&r), vec!["navigate"]);
        i.heirlooms = Some([("bust".to_string(), 3u64)].into());
        let o = run(&world(5000, 0), &i).unwrap();
        assert_eq!(o.entries[0].task.action, upgrade_action("abbey", "u1"));
        assert_eq!(o.plans[0].spent.heirlooms["bust"], 3);
        // Heirlooms not read: the heirloom upgrade is left out, a gold-only
        // one is still offered.
        i.heirlooms = None;
        i.tree
            .as_mut()
            .unwrap()
            .offers
            .push(up("u2", 500, 2.0, &[]));
        let o = run(&world(5000, 0), &i).unwrap();
        assert_eq!(o.entries[0].task.action, upgrade_action("abbey", "u2"));
        assert!(o.skipped.contains(&Skipped {
            subject: "upgrade:u1".into(),
            reason: Unresolved::MissingInput("heirlooms"),
        }));
    }

    #[test]
    fn gold_reserve_is_never_touched() {
        let heroes = vec![hero("a", 90, 3.0, &[])];
        let i = input(heroes, vec![]);
        let cfg = TownConfig {
            gold_reserve: 1000,
            ..TownConfig::default()
        };
        // 1400 needed, 2000 held, 1000 reserved: only 1000 spendable.
        let r = plan(&world(2000, 1), &i, &cfg, &all_actions(&i));
        let r = r.unwrap();
        assert_eq!(kinds(&r), vec!["navigate"]);
        assert_eq!((r.entries[0].percent, r.hold_p), (100, 1.0));
        assert!(r.plans.is_empty());
        let o = plan(&world(2400, 1), &i, &cfg, &all_actions(&i)).unwrap();
        assert!(o.plans.iter().all(|p| p.spent.gold <= 1400));
    }

    #[test]
    fn full_slot_pools_and_slot_numbers() {
        let heroes = vec![hero("a", 90, 3.0, &[]), hero("b", 90, 3.0, &[])];
        let mut i = input(heroes, vec![]);
        // Abbey: 3 slots, 1 used: the next free slot is number 2, one more
        // visit fits.
        i.buildings.as_mut().unwrap()[0].pools[0] = pool("cloister", 2, 1);
        let o = run(&world(10_000, 2), &i).unwrap();
        for e in o.entries.iter().filter(|e| e.task.action.kind == "treat") {
            assert_eq!(
                e.task.action.params.get("slot"),
                Some(&ParamValue::Int(2)),
                "{:?}",
                e.task.action
            );
        }
        assert!(o.plans.iter().all(|p| p.tasks.len() == 1));
        // Full pool: no treatment at all.
        i.buildings.as_mut().unwrap()[0].pools[0] = pool("cloister", 2, 2);
        assert_eq!(
            kinds(&run(&world(10_000, 2), &i).unwrap()),
            vec!["navigate"]
        );
        // Two free slots (next free is 2): the second task of a plan shows
        // slot 3, the first (the step itself) slot 2.
        i.buildings.as_mut().unwrap()[0].pools[0] = pool("cloister", 3, 1);
        let o = run(&world(10_000, 2), &i).unwrap();
        let two = o
            .plans
            .iter()
            .find(|p| p.tasks.len() == 2)
            .expect("a two-visit plan");
        let slots: Vec<_> = two
            .tasks
            .iter()
            .map(|t| t.params.get("slot").cloned())
            .collect();
        assert_eq!(
            slots,
            vec![Some(ParamValue::Int(2)), Some(ParamValue::Int(3))]
        );
        for e in o.entries.iter().filter(|e| e.task.action.kind == "treat") {
            assert_eq!(e.task.action.params.get("slot"), Some(&ParamValue::Int(2)));
        }
    }

    #[test]
    fn a_hero_gets_one_task_per_plan() {
        // Hero with stress and a bad quirk and a disease: three services
        // compete for one hero; no plan holds two of them.
        let mut h = hero("a", 90, 3.0, &[("awful", false)]);
        h.diseases = Some(vec!["rot".into()]);
        let i = input(vec![h], vec![]);
        let o = run(&world(20_000, 1), &i).unwrap();
        assert!(o.plans.iter().all(|p| p.tasks.len() == 1));
        let first: Vec<&str> = o
            .entries
            .iter()
            .map(|e| str_param(&e.task.action, "activity"))
            .collect();
        assert!(first.contains(&"disease") || first.contains(&"remove"));
    }

    #[test]
    fn no_recruit_when_the_roster_is_full() {
        let heroes = vec![hero("a", 0, 1.0, &[]), hero("b", 0, 1.0, &[])];
        let mut i = input(heroes, vec![]);
        i.roster_cap = Some(2);
        i.offers = Some(vec![offer("r1", 9.0)]);
        // The strong recruit is only reachable through a dismissal; a recruit
        // is never the first step of a full roster.
        let o = run(&world(0, 2), &i).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action.kind != "recruit"));
        for p in &o.plans {
            let mut roster = 2i32;
            for t in &p.tasks {
                match t.kind.as_str() {
                    "recruit" => roster += 1,
                    "dismiss_hero" => roster -= 1,
                    _ => {}
                }
                assert!(roster <= 2, "{:?}", p.tasks);
            }
        }
    }

    #[test]
    fn recruit_with_room_picks_the_better_offer() {
        let mut i = input(vec![hero("a", 0, 1.0, &[])], vec![]);
        i.offers = Some(vec![offer("weak", 0.3), offer("strong", 1.5)]);
        i.roster_cap = Some(2); // one free place: only one recruit fits
        let o = run(&world(0, 1), &i).unwrap();
        assert_eq!(o.entries[0].task.action, recruit_action("strong"));
        assert!(o.plans.iter().all(|p| p.tasks.len() == 1));
    }

    #[test]
    fn lock_cap_blocks_the_fourth_lock() {
        let q = [
            ("good", true),
            ("good", true),
            ("good", true),
            ("great", false),
        ];
        let i = input(vec![hero("a", 0, 30.0, &q)], vec![]);
        let r = run(&world(50_000, 1), &i).unwrap();
        // Nothing else to do, and the only candidate would be the 4th lock.
        assert_eq!(kinds(&r), vec!["navigate"]);
        // With two locked, a lock is offered.
        let q = [("good", true), ("good", true), ("great", false)];
        let i = input(vec![hero("a", 0, 30.0, &q)], vec![]);
        let o = run(&world(50_000, 1), &i).unwrap();
        assert_eq!(str_param(&o.entries[0].task.action, "activity"), "lock");
    }

    // ---- upgrade ordering ---------------------------------------------

    #[test]
    fn a_gate_upgrade_is_bought_first_for_what_it_unlocks() {
        let i = input(
            vec![],
            vec![
                up("prize", 1000, 8.0, &["gate"]),
                up("gate", 1000, 0.0, &[]),
            ],
        );
        let o = run(&world(1000, 0), &i).unwrap();
        // Only the gate is buyable now.
        let ups: Vec<&TownEntry> = o
            .entries
            .iter()
            .filter(|e| e.task.action.kind == "upgrade")
            .collect();
        assert_eq!(ups.len(), 1);
        assert_eq!(ups[0].task.action, upgrade_action("abbey", "gate"));
        assert_eq!(o.upgrade_order.order, vec!["gate", "prize"]);
    }

    // ---- rule 3: unread fields -----------------------------------------

    #[test]
    fn unread_hero_fields_exclude_only_that_hero() {
        let mut bad = hero("x", 90, 3.0, &[]);
        bad.bracket = None;
        let mut nostress = hero("y", 0, 3.0, &[]);
        nostress.stress = None;
        let mut noquirks = hero("z", 0, 3.0, &[]);
        noquirks.quirks = None;
        let mut unknown = hero("w", 0, 3.0, &[("not_in_book", false)]);
        unknown.diseases = Some(vec![]);
        let mut noworth = hero("v", 90, 3.0, &[]);
        noworth.worth = None;
        let mut nostatus = hero("u", 90, 3.0, &[]);
        nostatus.status = None;
        let good = hero("g", 90, 3.0, &[]);
        let i = input(
            vec![bad, nostress, noquirks, unknown, noworth, nostatus, good],
            vec![],
        );
        let o = run(&world(20_000, 7), &i).unwrap();
        for p in &o.plans {
            for t in &p.tasks {
                assert_eq!(str_param(t, "hero"), "g", "{t:?}");
            }
        }
        let has = |s: &str, r: Unresolved| {
            o.skipped.contains(&Skipped {
                subject: s.into(),
                reason: r,
            })
        };
        assert!(has(
            "hero:x/abbey/cloister",
            Unresolved::MissingInput("hero.bracket")
        ));
        assert!(has(
            "hero:y/abbey/cloister",
            Unresolved::MissingInput("hero.stress")
        ));
        assert!(has(
            "hero:z/quirks",
            Unresolved::MissingInput("hero.quirks")
        ));
        assert!(has("hero:w/quirks", Unresolved::MissingInput("quirk.info")));
        assert!(has("hero:v", Unresolved::MissingInput("hero.worth")));
        assert!(has("hero:u", Unresolved::MissingInput("hero.status")));
    }

    #[test]
    fn unknown_prices_are_not_free() {
        let h = hero("a", 90, 3.0, &[]);
        let mut i = input(vec![h], vec![]);
        // No price for the hero's bracket, and an upgrade with no price.
        i.buildings.as_mut().unwrap()[0].activities[0]
            .prices
            .as_mut()
            .unwrap()
            .remove(&CostBracket::Veteran);
        let mut u = up("u1", 0, 9.0, &[]);
        u.cost = None;
        i.tree.as_mut().unwrap().offers.push(u);
        let r = run(&world(100_000, 1), &i);
        assert_eq!(r, Err(Unresolved::MissingInput("activity.price")));
    }

    #[test]
    fn unread_tables_fail_the_whole_decision() {
        let ok = input(vec![hero("a", 90, 3.0, &[])], vec![]);
        let w = world(5000, 1);
        let check = |f: &dyn Fn(&mut TownInput), name: &'static str| {
            let mut i = ok.clone();
            f(&mut i);
            assert_eq!(run(&w, &i), Err(Unresolved::MissingInput(name)), "{name}");
        };
        check(&|i| i.buildings = None, "buildings");
        check(&|i| i.tree = None, "upgrade_tree");
        check(&|i| i.offers = None, "recruit_offers");
        check(&|i| i.quirk_rules = None, "quirk_rules");
        check(&|i| i.roster_cap = None, "roster_cap");
        let mut w2 = w.clone();
        w2.gold = None;
        assert_eq!(run(&w2, &ok), Err(Unresolved::MissingInput("gold")));
        let mut w3 = w.clone();
        w3.roster_size = None;
        assert_eq!(run(&w3, &ok), Err(Unresolved::MissingInput("roster_size")));
        let mut w4 = w.clone();
        w4.data_loaded = Some(BTreeSet::new());
        assert!(matches!(run(&w4, &ok), Err(Unresolved::MissingData(_))));
        let mut w5 = w.clone();
        w5.data_loaded = None;
        assert_eq!(run(&w5, &ok), Err(Unresolved::MissingInput("data_loaded")));
        // Two sources disagree about the roster.
        assert!(matches!(
            run(&world(5000, 3), &ok),
            Err(Unresolved::Pending(_))
        ));
    }

    // ---- percents, labels, confirm, legality ---------------------------

    fn rich() -> (WorldView, TownInput) {
        let mut a = hero("a", 90, 3.0, &[("awful", false)]);
        a.diseases = Some(vec!["rot".into()]);
        let b = hero("b", 60, 2.0, &[("good", false)]);
        let mut i = input(
            vec![a, b],
            vec![up("u1", 1500, 2.0, &[]), up("u2", 800, 1.0, &[])],
        );
        i.offers = Some(vec![offer("r1", 1.0)]);
        (world(6000, 2), i)
    }

    #[test]
    fn percents_are_whole_sum_to_100_and_labelled() {
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        assert_eq!(o.decision.total_percent(), 100);
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        assert!(o.entries.len() > 1);
        for e in &o.entries {
            assert_eq!(e.source, "source-plan-rule");
            assert_eq!(SOURCE_LABEL, "source-plan-rule");
            assert!(e.uncalibrated);
            assert_eq!(UNCALIBRATED_LABEL, "uncalibrated");
        }
        // Best first.
        assert!(o.entries.windows(2).all(|p| p[0].percent >= p[1].percent));
        assert!(o.hold_p >= 0.0 && o.hold_p < 1.0);
        assert!(UNMODELLED.contains(&"treatment side effects"));
    }

    #[test]
    fn needs_confirm_matches_the_irreversibility_of_every_kind() {
        for k in ActionKind::ALL {
            let a = Action::new(k.name());
            assert_eq!(needs_confirm(&a), k.is_irreversible(), "{}", k.name());
        }
        // An unknown kind is treated as irreversible.
        assert!(needs_confirm(&Action::new("sneaky")));
        // Every kind this module emits is irreversible, and every produced
        // entry carries the flag.
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        for e in &o.entries {
            let kind = e.task.action.typed_kind().expect("known kind");
            if kind == ActionKind::Navigate {
                // The done entry only changes the screen: reversible.
                assert_eq!(e.task.action, done_action());
                assert!(!kind.is_irreversible());
                assert!(!e.needs_confirm);
                continue;
            }
            assert!(
                [
                    ActionKind::Treat,
                    ActionKind::Upgrade,
                    ActionKind::Recruit,
                    ActionKind::DismissHero
                ]
                .contains(&kind)
            );
            assert!(kind.is_irreversible());
            assert!(e.needs_confirm, "{}", e.task.action.kind);
        }
        for p in &o.plans {
            for t in &p.tasks {
                assert!(needs_confirm(t));
            }
        }
    }

    #[test]
    fn aggregation_sums_shared_next_steps_exactly() {
        let a = treat_action("abbey", "cloister", "x", 1, None);
        let b = upgrade_action("abbey", "u");
        let out = aggregate_steps([
            (Some(a.clone()), 0.25),
            (Some(b.clone()), 0.5),
            (Some(a.clone()), 0.125),
            (None, 0.0625),
            (Some(a.clone()), 0.0625),
        ]);
        assert_eq!(out, vec![(a, 0.25 + 0.125 + 0.0625), (b, 0.5)]);
    }

    #[test]
    fn entry_percent_is_the_share_of_the_plans_that_start_with_it() {
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        // Plans and doing nothing share the probability mass.
        let acting: f64 = o.plans.iter().map(|p| p.p).sum::<f64>() + o.hold_p;
        assert!((acting - 1.0).abs() < 1e-9, "{acting}");
        // Plans sharing a first step exist (fill orders), so this pins that
        // their probabilities are added, not split or dropped.
        let mut shared = false;
        for e in &o.entries {
            let mut firsts: Vec<f64> = o
                .plans
                .iter()
                .filter(|p| p.tasks[0] == e.task.action)
                .map(|p| p.p)
                .collect();
            shared |= firsts.len() > 1;
            if e.task.action == done_action() {
                firsts.push(o.hold_p);
            }
            let expect = 100.0 * firsts.iter().sum::<f64>() / acting;
            assert!(
                (f64::from(e.percent) - expect).abs() <= 1.0,
                "{}: {} vs {expect}",
                e.task.action.kind,
                e.percent
            );
        }
        assert!(shared, "fixture should have plans that share a first step");
    }

    #[test]
    fn next_click_percent_sums_over_tasks_that_share_the_click() {
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        let m = o.decision.next_click_percents();
        assert_eq!(m.values().sum::<u32>(), 100);
        let sani: u32 = o
            .entries
            .iter()
            .filter(|e| str_param(&e.task.action, "building") == "sanitarium")
            .map(|e| e.percent)
            .sum();
        assert_eq!(
            m.get("town.building.sanitarium").copied().unwrap_or(0),
            sani
        );
        for e in &o.entries {
            assert!(!e.task.plan.steps.is_empty());
            assert!(
                e.task
                    .plan
                    .steps
                    .iter()
                    .all(|s| s.requires_screen == "town")
            );
        }
    }

    #[test]
    fn legal_filter_is_applied() {
        let (w, i) = rich();
        let all = all_actions(&i);
        let top = run(&w, &i).unwrap().entries[0].task.action.clone();
        let without: Vec<Action> = all.iter().filter(|a| **a != top).cloned().collect();
        let o = plan(&w, &i, &TownConfig::default(), &without).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action != top));
        assert_eq!(o.decision.total_percent(), 100);
        assert_eq!(
            plan(&w, &i, &TownConfig::default(), &[]),
            Err(Unresolved::NoLegalAction)
        );
    }

    #[test]
    fn same_input_same_output() {
        let (w, i) = rich();
        assert_eq!(run(&w, &i), run(&w, &i));
    }

    #[test]
    fn module_wiring() {
        let (w, i) = rich();
        let t = Town::new(i.clone(), TownConfig::default());
        assert_eq!(t.id(), ModuleId::Town);
        let d = t.rank(&w, &all_actions(&i)).unwrap();
        assert_eq!(d.total_percent(), 100);
        assert_eq!(
            Town::default().rank(&w, &[]),
            Err(Unresolved::MissingInput("town_input"))
        );
    }

    // ---- property: never overspend --------------------------------------

    fn pick<'a, T>(rng: &mut Pcg32, xs: &'a [T]) -> &'a T {
        &xs[rng.below(xs.len() as u32) as usize]
    }

    fn random_case(rng: &mut Pcg32) -> (WorldView, TownInput, TownConfig) {
        let ids = ["good", "great", "bad", "awful", "meh", "ghost"];
        let n = rng.below(7) as usize;
        let heroes: Vec<TownHero> = (0..n)
            .map(|k| {
                let nq = rng.below(5) as usize;
                let quirks: Vec<HeroQuirk> = (0..nq)
                    .map(|_| HeroQuirk {
                        id: pick(rng, &ids).to_string(),
                        locked: (rng.below(10) > 0).then(|| rng.below(3) == 0),
                    })
                    .collect();
                TownHero {
                    id: format!("h{k}"),
                    status: match rng.below(10) {
                        0 => None,
                        1 => Some(HeroStatus::InTreatment),
                        2 => Some(HeroStatus::Away),
                        _ => Some(HeroStatus::Idle),
                    },
                    bracket: (rng.below(10) > 0).then(|| *pick(rng, &CostBracket::ALL)),
                    stress: (rng.below(10) > 0).then(|| rng.below(160) as u16),
                    worth: (rng.below(10) > 0).then(|| f64::from(rng.below(300)) / 100.0),
                    diseases: (rng.below(10) > 0)
                        .then(|| (0..rng.below(3)).map(|d| format!("d{d}")).collect()),
                    quirks: (rng.below(10) > 0).then_some(quirks),
                }
            })
            .collect();
        let mut buildings = buildings();
        for b in &mut buildings {
            for p in &mut b.pools {
                let total = rng.below(4);
                p.total = (rng.below(12) > 0).then_some(total);
                p.used = (rng.below(12) > 0).then(|| rng.below(total + 2));
            }
            for a in &mut b.activities {
                if rng.below(8) == 0 {
                    a.prices = None;
                } else if rng.below(8) == 0
                    && let Some(p) = a.prices.as_mut()
                {
                    p.remove(pick(rng, &CostBracket::ALL));
                }
            }
        }
        let n_up = rng.below(6) as usize;
        let offers: Vec<UpgradeOffer> = (0..n_up)
            .map(|k| UpgradeOffer {
                id: format!("u{k}"),
                building: "abbey".into(),
                cost: (rng.below(10) > 0).then(|| {
                    let mut c = Cost::gold(u64::from(rng.below(4500)));
                    if rng.below(3) == 0 {
                        c = c.with_heirloom(pick(rng, &["bust", "deed"]), u64::from(rng.below(4)));
                    }
                    c
                }),
                value: (rng.below(10) > 0).then(|| f64::from(rng.below(500)) / 100.0),
                requires: (rng.below(10) > 0).then(|| {
                    (0..k)
                        .filter(|_| rng.below(4) == 0)
                        .map(|j| format!("u{j}"))
                        .collect()
                }),
            })
            .collect();
        let purchased: BTreeSet<String> = (0..n_up)
            .filter(|_| rng.below(5) == 0)
            .map(|k| format!("u{k}"))
            .collect();
        let n_off = rng.below(4);
        let recruits: Vec<RecruitOffer> = (0..n_off)
            .map(|k| RecruitOffer {
                id: format!("r{k}"),
                class_need: (rng.below(10) > 0).then(|| f64::from(rng.below(300)) / 100.0),
                quirks: (rng.below(10) > 0).then(|| {
                    (0..rng.below(3))
                        .map(|_| pick(rng, &ids).to_string())
                        .collect()
                }),
            })
            .collect();
        let cap = n as u32 + rng.below(3);
        let input = TownInput {
            heroes,
            buildings: Some(buildings),
            tree: Some(UpgradeTree { offers, purchased }),
            offers: Some(recruits),
            quirk_book: book(),
            quirk_rules: Some(QuirkRules::wiki_unverified()),
            heirlooms: (rng.below(8) > 0).then(|| {
                [
                    ("bust".to_string(), u64::from(rng.below(4))),
                    ("deed".to_string(), u64::from(rng.below(4))),
                ]
                .into()
            }),
            roster_cap: Some(cap),
        };
        let cfg = TownConfig {
            samples: 16,
            resamples: 20,
            gold_reserve: u64::from(rng.below(1500)),
            seed: rng.next_u32().into(),
            ..TownConfig::default()
        };
        (world(u64::from(rng.below(9000)), n as u32), input, cfg)
    }

    /// Price of an action from the raw input, computed without any of the
    /// planner's own candidate code.
    fn price_of(i: &TownInput, a: &Action) -> Cost {
        match a.typed_kind() {
            Some(ActionKind::Treat) => {
                let h = i
                    .heroes
                    .iter()
                    .find(|h| h.id == str_param(a, "hero"))
                    .unwrap();
                i.buildings
                    .as_ref()
                    .unwrap()
                    .iter()
                    .find(|b| b.id == str_param(a, "building"))
                    .unwrap()
                    .activities
                    .iter()
                    .find(|x| x.id == str_param(a, "activity"))
                    .unwrap()
                    .prices
                    .as_ref()
                    .unwrap()[&h.bracket.unwrap()]
                    .clone()
            }
            Some(ActionKind::Upgrade) => i
                .tree
                .as_ref()
                .unwrap()
                .offers
                .iter()
                .find(|o| o.id == str_param(a, "node"))
                .unwrap()
                .cost
                .clone()
                .unwrap(),
            _ => Cost::default(),
        }
    }

    #[test]
    fn property_random_wallets_never_overspend_or_overfill() {
        let mut rng = Pcg32::new(0xA4, 1);
        let mut decided = 0;
        let mut multi = 0;
        for case in 0..400 {
            let (w, i, cfg) = random_case(&mut rng);
            let legal = all_actions(&i);
            let Ok(o) = plan(&w, &i, &cfg, &legal) else {
                continue;
            };
            decided += 1;
            let gold = w.gold.unwrap();
            let spendable = u128::from(gold.saturating_sub(cfg.gold_reserve));
            let held = i.heirlooms.clone().unwrap_or_default();
            let cap = i.roster_cap.unwrap();
            assert_eq!(o.decision.total_percent(), 100, "case {case}");
            for p in &o.plans {
                multi += usize::from(p.tasks.len() > 1);
                // Costs recomputed from the raw input.
                let mut g: u128 = 0;
                let mut heir: BTreeMap<String, u128> = BTreeMap::new();
                let mut heroes = BTreeSet::new();
                let mut nodes = BTreeSet::new();
                let mut pool_use: BTreeMap<(String, String), u32> = BTreeMap::new();
                let mut roster = i.heroes.len() as u32;
                for t in &p.tasks {
                    // Every task is legal; a later `treat` of a pool already
                    // used by the plan carries the following slot.
                    let mut base = t.clone();
                    base.params.remove("slot");
                    let found = legal.iter().find(|l| {
                        let mut x = (*l).clone();
                        x.params.remove("slot");
                        x == base
                    });
                    let Some(found) = found else {
                        panic!("case {case}: {t:?} not legal");
                    };
                    if t.typed_kind() == Some(ActionKind::Treat) {
                        let (b, a) = (str_param(t, "building"), str_param(t, "activity"));
                        let pool = i
                            .buildings
                            .as_ref()
                            .unwrap()
                            .iter()
                            .find(|x| x.id == b)
                            .and_then(|x| x.activities.iter().find(|y| y.id == a))
                            .map(|y| y.pool.clone())
                            .unwrap();
                        let before =
                            i64::from(pool_use.get(&(b.to_string(), pool)).copied().unwrap_or(0));
                        let Some(ParamValue::Int(base_slot)) = found.params.get("slot") else {
                            panic!("treat without slot");
                        };
                        assert_eq!(
                            t.params.get("slot"),
                            Some(&ParamValue::Int(base_slot + before)),
                            "case {case}"
                        );
                    }
                    let c = price_of(&i, t);
                    g += u128::from(c.gold);
                    for (k, n) in &c.heirlooms {
                        *heir.entry(k.clone()).or_default() += u128::from(*n);
                    }
                    match t.typed_kind() {
                        Some(ActionKind::Treat) => {
                            assert!(heroes.insert(str_param(t, "hero").to_string()));
                            let b = i
                                .buildings
                                .as_ref()
                                .unwrap()
                                .iter()
                                .find(|b| b.id == str_param(t, "building"))
                                .unwrap();
                            let pool = b
                                .activities
                                .iter()
                                .find(|x| x.id == str_param(t, "activity"))
                                .unwrap()
                                .pool
                                .clone();
                            *pool_use.entry((b.id.clone(), pool)).or_default() += 1;
                        }
                        Some(ActionKind::Upgrade) => {
                            assert!(nodes.insert(str_param(t, "node").to_string()));
                        }
                        Some(ActionKind::Recruit) => roster += 1,
                        Some(ActionKind::DismissHero) => {
                            assert!(heroes.insert(str_param(t, "hero").to_string()));
                            roster -= 1;
                        }
                        other => panic!("unexpected kind {other:?}"),
                    }
                    assert!(roster <= cap, "case {case}: roster over cap");
                }
                assert!(g <= spendable, "case {case}: {g} > {spendable}");
                assert_eq!(g, u128::from(p.spent.gold), "case {case}");
                for (k, n) in &heir {
                    let have = u128::from(held.get(k).copied().unwrap_or(0));
                    assert!(*n <= have, "case {case}: heirloom {k} {n} > {have}");
                }
                for ((b, pool), used) in &pool_use {
                    let pl = i
                        .buildings
                        .as_ref()
                        .unwrap()
                        .iter()
                        .find(|x| x.id == *b)
                        .unwrap()
                        .pools
                        .iter()
                        .find(|x| x.id == *pool)
                        .unwrap();
                    let free = pl.total.unwrap() - pl.used.unwrap();
                    assert!(
                        *used <= free,
                        "case {case}: pool {b}/{pool} {used} > {free}"
                    );
                }
            }
            for e in &o.entries {
                assert_eq!(e.needs_confirm, e.task.action != done_action());
            }
        }
        // The generator must actually exercise the planner.
        assert!(decided >= 60, "only {decided} of 400 cases decided");
        assert!(multi >= 20, "only {multi} multi-task plans");
    }

    /// 3000 gold; u1 is the best buy and shares its first step between a
    /// plan with u2 (best-value fill) and one with the cheaper u3
    /// (cheapest-first fill). Placeholder numbers, tuned so both are large.
    fn shared_first_step_fixture() -> (WorldView, TownInput) {
        let i = input(
            vec![],
            vec![
                up("u1", 1500, 3.0, &[]),
                up("u2", 1500, 1.1, &[]),
                up("u3", 1000, 1.01, &[]),
            ],
        );
        (world(3000, 0), i)
    }

    #[test]
    fn two_plans_with_a_shared_first_step_add_their_large_shares() {
        let (w, i) = shared_first_step_fixture();
        let o = run(&w, &i).unwrap();
        let u1 = upgrade_action("abbey", "u1");
        let sharing: Vec<f64> = o
            .plans
            .iter()
            .filter(|p| p.tasks[0] == u1)
            .map(|p| p.p)
            .collect();
        assert!(sharing.len() >= 2, "{sharing:?}");
        assert!(sharing.iter().all(|p| *p >= 0.08), "{sharing:?}");
        let total: f64 = sharing.iter().sum();
        let e = o.entries.iter().find(|e| e.task.action == u1).unwrap();
        // The sum, not the first plan alone (which would read ~44%).
        let single = sharing.iter().copied().fold(0.0, f64::max);
        assert!(total - single >= 0.08, "{total} {single}");
        assert!(
            (f64::from(e.percent) - 100.0 * total).abs() <= 1.0,
            "{} vs {}",
            e.percent,
            100.0 * total
        );
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
    }

    #[test]
    fn done_entry_is_reversible_and_carries_hold_p_so_percents_sum_to_100() {
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        assert_eq!(o.decision.total_percent(), 100);
        let on_plans: f64 = o.plans.iter().map(|p| p.p).sum();
        assert!((on_plans + o.hold_p - 1.0).abs() < 1e-9);
        // Doing nothing best: no Pending, the done entry is on top.
        let i2 = input(vec![hero("a", 0, 1.0, &[])], vec![]);
        let o2 = run(&world(0, 1), &i2).unwrap();
        let top = &o2.entries[0];
        assert_eq!(top.task.action, done_action());
        assert_eq!(top.task.action.params.get("screen"), Some(&"prep".into()));
        assert!(!top.needs_confirm);
        assert!(top.uncalibrated);
        assert_eq!(top.source, SOURCE_LABEL);
        assert_eq!(top.percent, 100);
        assert_eq!(o2.hold_p, 1.0);
        assert_eq!(top.task.plan.steps.len(), 1);
    }

    #[test]
    fn a_dismissal_whose_recruit_is_not_legal_is_never_proposed() {
        let heroes = vec![
            hero("a", 0, 1.0, &[("awful", false)]),
            hero("b", 0, 1.0, &[]),
        ];
        let mut i = input(heroes, vec![]);
        i.roster_cap = Some(2);
        i.offers = Some(vec![offer("r1", 2.0)]);
        let w = world(0, 2);
        let full = run(&w, &i).unwrap();
        assert_eq!(full.entries[0].task.action, dismiss_action("a"));
        let without: Vec<Action> = all_actions(&i)
            .into_iter()
            .filter(|a| *a != recruit_action("r1"))
            .collect();
        let o = plan(&w, &i, &TownConfig::default(), &without).unwrap();
        assert!(
            o.entries
                .iter()
                .all(|e| e.task.action.kind != "dismiss_hero"),
            "{:?}",
            kinds(&o)
        );
        assert!(
            o.plans
                .iter()
                .all(|p| p.tasks.iter().all(|t| t.kind != "dismiss_hero"))
        );
        assert_eq!(kinds(&o), vec!["navigate"]);
        // Without the done action either, nothing is left to press.
        let neither: Vec<Action> = without
            .into_iter()
            .filter(|a| *a != done_action())
            .collect();
        assert_eq!(
            plan(&w, &i, &TownConfig::default(), &neither),
            Err(Unresolved::NoLegalAction)
        );
    }

    #[test]
    fn an_illegal_best_step_does_not_inflate_the_next_step_against_doing_nothing() {
        let i = input(
            vec![],
            vec![up("u1", 4000, 0.74, &[]), up("u2", 4000, 0.76, &[])],
        );
        let w = world(4000, 0);
        let top = run(&w, &i).unwrap().entries[0].task.action.clone();
        let without: Vec<Action> = all_actions(&i).into_iter().filter(|a| *a != top).collect();
        let o = plan(&w, &i, &TownConfig::default(), &without).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action != top));
        assert_eq!(o.decision.total_percent(), 100);
        // The remaining step is ranked against doing nothing: its percent is
        // its own probability, not 100 by default.
        let rest = o
            .entries
            .iter()
            .find(|e| e.task.action.kind == "upgrade")
            .unwrap();
        assert!(
            (f64::from(rest.percent) - 100.0 * o.plans[0].p).abs() <= 1.0,
            "{} vs {}",
            rest.percent,
            o.plans[0].p
        );
        assert!(o.plans.iter().all(|p| p.tasks[0] != top));
        let done = o.entries.iter().find(|e| e.task.action == done_action());
        let done_pct = done.map_or(0, |e| e.percent);
        assert!((f64::from(done_pct) - 100.0 * o.hold_p).abs() <= 1.0);
        assert_eq!(rest.percent + done_pct, 100);
    }

    #[test]
    fn zero_percent_irreversible_entries_are_dropped() {
        let (w, i) = rich();
        let o = run(&w, &i).unwrap();
        assert!(o.entries.iter().all(|e| e.percent > 0 || !e.needs_confirm));
        let mut big = i.clone();
        // Many upgrades with one far better: the weak ones sit at 0%.
        let t = big.tree.as_mut().unwrap();
        for n in 0..6 {
            t.offers
                .push(up(&format!("w{n}"), 1500, 0.01 + f64::from(n) * 0.001, &[]));
        }
        let o = run(&world(20_000, 2), &big).unwrap();
        assert!(o.entries.iter().all(|e| e.percent > 0 || !e.needs_confirm));
        assert_eq!(o.decision.total_percent(), 100);
        assert_eq!(o.entries.len(), o.decision.entries().len());
    }
}
