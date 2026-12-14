//! `camp` module, rule phase (planner.md 5.4, A6): the camp meal, camping
//! skills inside the point budget, and ending the camp, as ranked tasks with
//! click plans.
//!
//! Pure function of [`WorldView`] plus a [`CampInput`]; no I/O, no click path
//! (a [`ClickPlan`] is data naming registry ids that do not exist yet,
//! planner.md B8). The expedition simulator's camp step is not used here; the
//! percent comes from the shared paired bootstrap
//! ([`dd_core::score::rank_by_paired_utilities`]) over draws of the
//! **uncertain rule weights** ([`CampWeights`], placeholders [unverified]),
//! like `town`. Every entry is labelled [`SOURCE_LABEL`] and
//! [`UNCALIBRATED_LABEL`].
//!
//! # Method
//! 1. Sourced rules [wiki, `docs/research/rules-batch1-*.md`]: camp point
//!    budget 12 (14 with the Outsiders' Bonfire and a Leper, Hellion or
//!    Abomination in the party); meal tiers and food costs through
//!    `dd_sim::camp` (a quarter off per dead hero, reused as is); 33 % night
//!    ambush unless a skill prevents it; afflicted heroes refuse camping
//!    skills 33 % of the time. Everything else is a placeholder weight.
//! 2. **Legal first, then rank.** A meal tier or skill use that is not in
//!    `legal` (or that the ledger cannot pay) is never a candidate, so no plan
//!    contains it and every percent is the probability that its button is the
//!    one to press now (D-068). A plan is live only when **all** its steps are
//!    legal now: the irreversible meal is never proposed because of a skill
//!    that cannot be used. If the game hides the skills until the meal is
//!    eaten the caller must pass the union of the camp's actions, or only
//!    meal-only plans survive (conservative, never a wrong premise).
//! 3. **Exhaustive search**: for every legal affordable meal tier, every
//!    multiset of skill uses within the point budget (each (hero, skill)
//!    used at most its uses per camp, only skills the hero has, only living
//!    heroes) is evaluated on a state simulation (hp, stress, cures, buffs,
//!    ambush) and scored as a weighted sum of terms. More than
//!    [`CampConfig::max_nodes`] plans is [`Unresolved::Pending`], never a
//!    truncated search (the spec's "a few thousand combinations" is about
//!    100x off for a real party: 4 heroes x 4 equipped skills with the meal
//!    pending gave 638,735 plans; the default cap is 2,000,000, and the
//!    search streams its picks so memory stays bounded). The candidate set for the bootstrap is the top
//!    [`CampConfig::max_candidates`] plans at the middle weights plus the
//!    winner of every weight draw.
//! 4. A plan becomes its **first step** (the meal, else the first use in the
//!    order of standalone value, else [`end_action`]); plans that share a
//!    first step add their probabilities (planner.md 3.2). Steps whose order
//!    does not matter (equivalent uses of equal value) get an arbitrary split
//!    of the probability among the equivalent options, so the HUD can show a
//!    preference between them that does not exist.
//! 5. "End camp" ([`end_action`]) is the explicit hold entry: it competes as
//!    the plan with no further step and carries the probability that nothing
//!    more is worth doing. dd-core classes `end_camp` as irreversible (it
//!    forfeits unused points), so it carries `needs_confirm` like the meal;
//!    this deviates from "reversible hold" of `town` on purpose. It competes
//!    only when the meal is already eaten (ending the camp without a meal is
//!    not modelled), `end_camp` is legal and every living hero's camp skills
//!    were read: with an unread skill list, a skill missing from the table or
//!    uses/inputs unread (all listed in [`CampOutput::skipped`]) the hold is
//!    not offered, and with no other entry the result is
//!    `Pending("unread camp skills")`. Entries at 0 % of an irreversible
//!    kind are dropped. The result passes through [`legalize`] (rule 2).
//!
//! Skill effects come from the caller's [`SkillTable`] (hero class skills are
//! caller data); an effect no source quantifies is
//! [`crate::camp_skills::SkillEffect::Unresolved`] and the skill is left out
//! and listed in [`CampOutput::skipped`]. A use whose inputs were not read
//! (afflicted, bleed/blight/disease for a cure, hero class for a restricted
//! skill, the hero's skill list) is left out, never defaulted. A living hero
//! with unread HP or stress fails the decision while the meal is pending (the
//! meal affects everyone).
//!
//! # Action parameters (the schema a legal-action list must match)
//! - `meal`: `tier` = the `type` id of the `meals_table` row.
//! - `camp_skill`: `hero`, `skill`, and `target` (hero id) only when the
//!   skill picks a companion.
//! - `end_camp`: none. `camp` (make camp, a dungeon-screen action): none,
//!   see [`make_camp_task`].
//!
//! # Not modelled (listed in [`UNMODELLED`])
//! The night-ambush fight itself, afflicted heroes refusing meals, the
//! Tapeworm meal surcharge (the legal list is the check), the light reset and
//! the firewood's other uses (the dungeon module's decision whether to camp,
//! which can use [`CampOutput::best_gain`]), skill effects not in the table,
//! buff stacking (counted once per hero and skill), and the order rules of the
//! game's camp phases.

use std::collections::BTreeMap;

use dd_core::score::{DEFAULT_RESAMPLES, rank_by_paired_utilities};
use dd_core::{Action, ActionKind, ParamValue, RankedAction, Screen, enforce_legal};
use dd_data::outofcombat::OocDomain;
use dd_sim::camp::{CampHero, CampRules, MealRow, MealTable, eat, meal_cost};
use dd_sim::rng::Pcg32;

use crate::camp_skills::{Choose, SkillDef, SkillEffect, SkillTable, Who};
use crate::{
    ClickPlan, ClickStep, ModuleId, PlanDecision, PlanModule, Resolved, Task, Unresolved,
    WorldView, legalize,
};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Inventory];

/// Source label of every rule-phase entry (planner.md 6.1 step 5).
pub const SOURCE_LABEL: &str = "source-plan-rule";
/// Badge label of every entry until calibrated against real outcomes.
pub const UNCALIBRATED_LABEL: &str = "uncalibrated";

/// Camp point budget [wiki: Camping].
pub const POINT_CAP: u32 = 12;
/// Camp point budget with the Outsiders' Bonfire and a qualifying class
/// [wiki: Camping]; used only when both were read.
pub const POINT_CAP_BONFIRE: u32 = 14;
/// Night ambush chance after camping unless prevented [wiki: Camping].
pub const AMBUSH_CHANCE: f64 = 0.33;
/// Chance an afflicted hero refuses a camping skill [wiki: Afflictions].
pub const AFFLICTED_REFUSAL: f64 = 0.33;

/// Mechanics the rule phase does not model (see the module docs).
pub const UNMODELLED: &[&str] = &[
    "night ambush fight (only the chance avoided by prevention skills is valued)",
    "afflicted heroes refusing meals",
    "tapeworm meal surcharge",
    "light reset and firewood opportunity cost (dungeon decision whether to camp)",
    "skill effects absent from the table (class skills are caller data)",
    "buff stacking (counted once per hero and skill)",
    "order rules of the camp phases",
    "ending the camp without a meal",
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

    fn valid(self) -> bool {
        self.lo.is_finite() && self.hi.is_finite() && self.lo >= 0.0 && self.lo <= self.hi
    }
}

const TERMS: usize = 7;
const HP: usize = 0;
const STRESS: usize = 1;
const CURE: usize = 2;
const BUFF: usize = 3;
const AMBUSH: usize = 4;
const FOOD: usize = 5;
const DEATH: usize = 6;

/// Uncertain weights of the rule utility. **Placeholders, [unverified]**:
/// they decide nothing about the game, only how the terms trade off. Food and
/// death enter with a negative sign.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CampWeights {
    /// HP healed, per full bar of one hero (times worth).
    pub hp: Span,
    /// Stress relieved, per 100 points (times worth).
    pub stress: Span,
    /// One condition cured (times worth).
    pub cure: Span,
    /// One unit of "percent / 100 x battles" of less stress taken.
    pub buff: Span,
    /// Cost of one night ambush (multiplied by the 33 % chance).
    pub ambush: Span,
    /// Cost of one food.
    pub food: Span,
    /// Cost of a hero dying of starvation (times worth).
    pub death: Span,
}

impl CampWeights {
    /// Placeholder ranges [unverified].
    pub fn placeholder() -> Self {
        let r = |lo, hi| Span { lo, hi };
        Self {
            hp: r(0.5, 1.5),
            stress: r(0.5, 1.5),
            cure: r(0.1, 0.6),
            buff: r(0.05, 0.4),
            ambush: r(0.5, 2.0),
            food: r(0.02, 0.1),
            death: r(3.0, 10.0),
        }
    }

    fn spans(&self) -> [Span; TERMS] {
        [
            self.hp,
            self.stress,
            self.cure,
            self.buff,
            self.ambush,
            self.food,
            self.death,
        ]
    }

    fn valid(&self) -> bool {
        self.spans().iter().all(|s| s.valid())
    }

    fn signed(mut w: [f64; TERMS]) -> [f64; TERMS] {
        for i in [FOOD, DEATH] {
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
}

/// Tuning of the ranking (all deterministic in `seed`).
#[derive(Debug, Clone, PartialEq)]
pub struct CampConfig {
    /// Uncertain weights.
    pub weights: CampWeights,
    /// Weight draws (paired across plans).
    pub samples: u32,
    /// Bootstrap resamples.
    pub resamples: u32,
    /// Near-tie width of the bootstrap.
    pub eps: f64,
    /// Seed of draws and bootstrap.
    pub seed: u64,
    /// Plans kept for the bootstrap besides the per-draw winners.
    pub max_candidates: usize,
    /// Plans the exhaustive search may visit before it gives up (`Pending`).
    pub max_nodes: usize,
    /// Meal model knobs of `dd-sim` (rounding, starvation, stress cap).
    pub rules: CampRules,
    /// Uses per camp and hero for a skill whose definition leaves it unread
    /// (`None`: such a skill is left out and listed in `skipped`, which also
    /// withholds `end_camp`). Default `None` until E-CAMP reads the real
    /// uses; `Some(n)` is a caller's explicit assumption
    /// [unverified: community habit, not in the research docs].
    pub default_uses: Option<u32>,
    /// Refusal chance of an afflicted hero (`None`: uses by or on an
    /// afflicted hero are left out). Default the wiki's 33 %.
    pub afflicted_refusal: Option<f64>,
    /// Class ids that, with the bonfire, lift the budget to 14
    /// [wiki: Leper, Hellion, Abomination; the ids are guesses].
    pub bonus_classes: Vec<String>,
}

impl Default for CampConfig {
    fn default() -> Self {
        Self {
            weights: CampWeights::placeholder(),
            samples: 64,
            resamples: DEFAULT_RESAMPLES,
            eps: 0.0,
            seed: 0x4341_4D50,
            max_candidates: 40,
            max_nodes: 2_000_000,
            rules: CampRules::default(),
            default_uses: None,
            afflicted_refusal: Some(AFFLICTED_REFUSAL),
            bonus_classes: ["leper", "hellion", "abomination"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }
}

/// A hero at camp. Every state field is an `Option`: `None` = not read.
#[derive(Debug, Clone, PartialEq)]
pub struct CampHeroState {
    /// Hero id (the game's, never a display name).
    pub id: String,
    /// Class id.
    pub class: Option<String>,
    /// Alive (dead heroes cut the meal cost).
    pub alive: Option<bool>,
    /// Current HP.
    pub hp: Option<i16>,
    /// Max HP.
    pub max_hp: Option<i16>,
    /// Stress.
    pub stress: Option<i16>,
    /// Currently afflicted (may refuse skills).
    pub afflicted: Option<bool>,
    /// Bleeding.
    pub bleed: Option<bool>,
    /// Blighted.
    pub blight: Option<bool>,
    /// Has a disease.
    pub disease: Option<bool>,
    /// Caller-normalised worth of this hero to the campaign (>= 0, finite).
    pub worth: f64,
    /// Ids of the camping skills the hero has equipped (`None`: not read,
    /// the hero uses no skill).
    pub skills: Option<Vec<String>>,
}

/// What the camp screen and the party showed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CampInput {
    /// The party (living and dead).
    pub heroes: Vec<CampHeroState>,
    /// The meal table (`dd_sim::camp::MealTable::from_rules`).
    pub meals: Option<MealTable>,
    /// Camping skills by id (caller data).
    pub skills: Option<SkillTable>,
    /// Whether the meal of this camp was eaten already.
    pub meal_done: Option<bool>,
    /// The Outsiders' Bonfire is built.
    pub bonfire: Option<bool>,
    /// The party stands in the dungeon's entrance room ([`make_camp_task`]).
    pub in_entrance_room: Option<bool>,
    /// Firewood held ([`make_camp_task`]).
    pub firewood: Option<u32>,
}

/// Camp points and food, spent through methods that refuse an overspend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampLedger {
    points: u32,
    food: u32,
}

impl CampLedger {
    /// A ledger with `points` camp points and `food` food.
    pub fn new(points: u32, food: u32) -> Self {
        Self { points, food }
    }

    /// Spends points; `false` (and no change) when not enough are left.
    pub fn try_points(&mut self, n: u32) -> bool {
        match self.points.checked_sub(n) {
            Some(left) => {
                self.points = left;
                true
            }
            None => false,
        }
    }

    /// Spends food; `false` (and no change) when not enough is left.
    pub fn try_food(&mut self, n: u32) -> bool {
        match self.food.checked_sub(n) {
            Some(left) => {
                self.food = left;
                true
            }
            None => false,
        }
    }

    /// Points left.
    pub fn points(&self) -> u32 {
        self.points
    }

    /// Food left.
    pub fn food(&self) -> u32 {
        self.food
    }
}

/// A task or table that was left out, with the reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    /// What was left out (`skill:hero/skill`, `meal_row:3`, `meal:tier`).
    pub subject: String,
    /// Why.
    pub reason: Unresolved,
}

/// One ranked plan (for the log and the tests).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanSummary {
    /// The steps in order (meal, uses); empty = end the camp now. The first
    /// is the step the plan becomes.
    pub tasks: Vec<Action>,
    /// Food the plan spends.
    pub food: u32,
    /// Camp points the plan spends.
    pub points: u32,
    /// Probability that this plan is the best one.
    pub p: f64,
    /// Mean utility over the weight draws.
    pub mean_utility: f64,
}

/// One entry of the output.
#[derive(Debug, Clone, PartialEq)]
pub struct CampEntry {
    /// The task (action and click plan).
    pub task: Task,
    /// Whole percent: the probability that this is the button to press now
    /// (uncalibrated rule weights); the entries sum to 100.
    pub percent: u32,
    /// Always [`SOURCE_LABEL`] in the rule phase.
    pub source: &'static str,
    /// Always `true` until calibrated.
    pub uncalibrated: bool,
    /// The ConfirmGate must ask (from `ActionKind::is_irreversible`).
    pub needs_confirm: bool,
}

/// The decision with its labels and the data behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct CampOutput {
    /// The legalized decision (percents sum to exactly 100).
    pub decision: PlanDecision,
    /// The same entries with labels, best first.
    pub entries: Vec<CampEntry>,
    /// Candidate plans, best first.
    pub plans: Vec<PlanSummary>,
    /// Probability that ending the camp now is the best option (the share of
    /// the [`end_action`] plan; 0 when it does not compete).
    pub hold_p: f64,
    /// Camp points the search could spend (`min(points left, cap)`).
    pub budget: u32,
    /// Plans visited by the exhaustive search.
    pub nodes: usize,
    /// Mean utility (middle-of-range weights are not used: mean over the
    /// draws) of the best plan; a camp-worth hint for the dungeon module,
    /// without ambush fight, firewood or light effects.
    pub best_gain: f64,
    /// Tasks and tables left out and why.
    pub skipped: Vec<Skipped>,
}

/// Whether the ConfirmGate must ask before this action. An action whose kind
/// is not a known [`ActionKind`] counts as irreversible (deny by default).
pub fn needs_confirm(action: &Action) -> bool {
    action.typed_kind().is_none_or(ActionKind::is_irreversible)
}

/// The `meal` action for a tier (the `meals_table` row's `type`).
pub fn meal_action(tier: &str) -> Action {
    Action::new(ActionKind::Meal.name()).with("tier", tier)
}

/// The `camp_skill` action; `target` only for a skill that picks a companion.
pub fn skill_action(hero: &str, skill: &str, target: Option<&str>) -> Action {
    let a = Action::new(ActionKind::CampSkill.name())
        .with("hero", hero)
        .with("skill", skill);
    match target {
        Some(t) => a.with("target", t),
        None => a,
    }
}

/// The `end_camp` action: the explicit hold entry.
pub fn end_action() -> Action {
    Action::new(ActionKind::EndCamp.name())
}

/// The `camp` (make camp) action of the dungeon screen.
pub fn camp_action() -> Action {
    Action::new(ActionKind::Camp.name())
}

fn step(clickable: String, screen: Screen) -> ClickStep {
    ClickStep {
        clickable,
        requires_screen: screen.name().to_string(),
    }
}

/// The click plan of one task: registry ids by name only, never coordinates;
/// proposals until the camp screen is measured (planner.md B8, E-CAMP), so
/// nothing is clicked from them.
fn click_plan(action: &Action) -> ClickPlan {
    let s = |k: &str| match action.params.get(k) {
        Some(ParamValue::Str(v)) => v.clone(),
        _ => String::new(),
    };
    let steps = match action.typed_kind() {
        Some(ActionKind::Meal) => vec![step(format!("camp.meal.{}", s("tier")), Screen::Camp)],
        Some(ActionKind::CampSkill) => {
            let mut v = vec![
                step(format!("camp.hero.{}", s("hero")), Screen::Camp),
                step(format!("camp.skill.{}", s("skill")), Screen::Camp),
            ];
            if action.params.contains_key("target") {
                v.push(step(format!("camp.target.{}", s("target")), Screen::Camp));
            }
            v
        }
        Some(ActionKind::EndCamp) => vec![step("camp.end".to_string(), Screen::Camp)],
        Some(ActionKind::Camp) => vec![step("dungeon.camp".to_string(), Screen::DungeonExplore)],
        _ => Vec::new(),
    };
    ClickPlan { steps }
}

fn task_of(action: Action) -> Task {
    let plan = click_plan(&action);
    Task {
        module: ModuleId::Camp,
        action,
        plan,
    }
}

/// Whether `legal` holds `action`, decided by `enforce_legal` (the single
/// identity rule).
fn is_legal(action: &Action, legal: &[Action]) -> bool {
    !enforce_legal(vec![RankedAction::new(action.clone(), 1.0)], legal).is_empty()
}

/// The legality gate for making camp (acceptance 4): camping is refused in
/// the entrance room and without firewood, even when a caller's legal list
/// holds `camp`; unread facts are `Unresolved`. Returns the click-ready task.
/// Whether camping is *worth* it is the dungeon module's choice (see
/// [`CampOutput::best_gain`]).
pub fn make_camp_task(world: &WorldView, input: &CampInput, legal: &[Action]) -> Resolved<Task> {
    match world.raid_active {
        None => return Err(Unresolved::MissingInput("raid_active")),
        Some(false) => return Err(Unresolved::WrongPhase("no raid under way")),
        Some(true) => {}
    }
    match input.in_entrance_room {
        None => return Err(Unresolved::MissingInput("in_entrance_room")),
        // [wiki: W-Camp, rules-coverage.md: camping is allowed in cleared
        // rooms, not in the entrance]. "The room is cleared" and "a medium or
        // longer expedition" are left to the legal list (`camp` must be in it).
        Some(true) => return Err(Unresolved::WrongPhase("no camp in the entrance room")),
        Some(false) => {}
    }
    match input.firewood {
        None => return Err(Unresolved::MissingInput("firewood")),
        Some(0) => return Err(Unresolved::WrongPhase("no firewood")),
        Some(_) => {}
    }
    let a = camp_action();
    if !is_legal(&a, legal) {
        return Err(Unresolved::NoLegalAction);
    }
    Ok(task_of(a))
}

/// The camp point budget: `min(points left, cap)`, cap 14 only when the
/// bonfire and a qualifying class were read, else 12 [unconfirmed beyond
/// that]. More points than any source allows is `Pending` (the sources
/// disagree).
fn point_budget(points: u32, input: &CampInput, config: &CampConfig) -> Resolved<u32> {
    if points > POINT_CAP_BONFIRE {
        return Err(Unresolved::Pending("camp_points above every sourced cap"));
    }
    let bonus = input.bonfire == Some(true)
        && input.heroes.iter().any(|h| {
            h.alive == Some(true)
                && h.class
                    .as_ref()
                    .is_some_and(|c| config.bonus_classes.contains(c))
        });
    let cap = if bonus { POINT_CAP_BONFIRE } else { POINT_CAP };
    Ok(points.min(cap))
}

// ---------------------------------------------------------------------------
// State simulation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Init {
    alive: bool,
    readable: bool,
    hp: f64,
    max_hp: f64,
    stress: f64,
    bleed: f64,
    blight: f64,
    disease: f64,
    worth: f64,
}

#[derive(Debug, Clone)]
struct St {
    alive: Vec<bool>,
    hp: Vec<f64>,
    stress: Vec<f64>,
    bleed: Vec<f64>,
    blight: Vec<f64>,
    disease: Vec<f64>,
    /// Probability that buff slot `b` is active on hero `h` at `h * B + b`.
    buff: Vec<f64>,
    amb: f64,
}

impl St {
    fn from_init(init: &[Init], slots: usize) -> Self {
        St {
            alive: init.iter().map(|h| h.alive).collect(),
            hp: init.iter().map(|h| h.hp).collect(),
            stress: init.iter().map(|h| h.stress).collect(),
            bleed: init.iter().map(|h| h.bleed).collect(),
            blight: init.iter().map(|h| h.blight).collect(),
            disease: init.iter().map(|h| h.disease).collect(),
            buff: vec![0.0; init.len() * slots],
            amb: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Part {
    Stress(i16, Who),
    Heal(f64, Who),
    Cure(bool, bool, bool, Who),
    Buff { slot: usize, who: Who },
    Ambush,
}

#[derive(Debug, Clone)]
struct Cand {
    action: Action,
    user: usize,
    target: Option<usize>,
    cost: u32,
    max_uses: u32,
    /// Index of the (hero, skill) pair whose uses are limited.
    use_key: usize,
    /// Expected fraction of the effect that lands (1 - refusals).
    f: f64,
    parts: Vec<Part>,
}

struct Env<'a> {
    init: &'a [Init],
    slots: usize,
    slot_unit: &'a [f64],
    max_stress: f64,
}

fn affected(st: &St, user: usize, target: Option<usize>, who: Who) -> Vec<usize> {
    let alive = |h: usize| st.alive[h];
    match who {
        Who::User => vec![user].into_iter().filter(|&h| alive(h)).collect(),
        Who::Chosen => target.into_iter().filter(|&h| alive(h)).collect(),
        Who::Party => (0..st.alive.len()).filter(|&h| alive(h)).collect(),
        Who::Others => (0..st.alive.len())
            .filter(|&h| alive(h) && h != user)
            .collect(),
    }
}

fn apply(env: &Env<'_>, st: &mut St, c: &Cand) {
    for part in &c.parts {
        match *part {
            Part::Stress(amount, who) => {
                for h in affected(st, c.user, c.target, who) {
                    let s0 = st.stress[h];
                    let s1 = (s0 + f64::from(amount)).clamp(0.0, env.max_stress);
                    st.stress[h] = s0 + c.f * (s1 - s0);
                }
            }
            Part::Heal(fraction, who) => {
                for h in affected(st, c.user, c.target, who) {
                    let hp0 = st.hp[h];
                    let max = env.init[h].max_hp;
                    let hp1 = (hp0 + fraction * max).min(max);
                    st.hp[h] = hp0 + c.f * (hp1 - hp0).max(0.0);
                }
            }
            Part::Cure(bleed, blight, disease, who) => {
                for h in affected(st, c.user, c.target, who) {
                    if bleed {
                        st.bleed[h] *= 1.0 - c.f;
                    }
                    if blight {
                        st.blight[h] *= 1.0 - c.f;
                    }
                    if disease {
                        st.disease[h] *= 1.0 - c.f;
                    }
                }
            }
            Part::Buff { slot, who } => {
                for h in affected(st, c.user, c.target, who) {
                    let cur = st.buff[h * env.slots + slot];
                    st.buff[h * env.slots + slot] = cur + c.f * (1.0 - cur);
                }
            }
            Part::Ambush => {
                st.amb = 1.0 - (1.0 - st.amb) * (1.0 - c.f);
            }
        }
    }
}

fn terms(env: &Env<'_>, st: &St, food_spent: u32) -> [f64; TERMS] {
    let mut t = [0.0; TERMS];
    for (h, i) in env.init.iter().enumerate() {
        if !i.alive || !i.readable {
            continue;
        }
        if !st.alive[h] {
            t[DEATH] += i.worth;
            continue;
        }
        t[HP] += i.worth * (st.hp[h] - i.hp) / i.max_hp;
        t[STRESS] += i.worth * (i.stress - st.stress[h]) / 100.0;
        t[CURE] += i.worth
            * ((i.bleed - st.bleed[h]) + (i.blight - st.blight[h]) + (i.disease - st.disease[h]));
        let buff: f64 = (0..env.slots)
            .map(|b| st.buff[h * env.slots + b] * env.slot_unit[b])
            .sum();
        t[BUFF] += i.worth * buff;
    }
    t[AMBUSH] = AMBUSH_CHANCE * st.amb;
    t[FOOD] = f64::from(food_spent);
    t
}

fn dot(w: &[f64; TERMS], t: &[f64; TERMS]) -> f64 {
    w.iter().zip(t).map(|(a, b)| a * b).sum()
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct MealOpt {
    action: Action,
    cost: u32,
    after: St,
}

#[derive(Debug, Clone)]
struct PlanRec {
    /// Visit order (the tie-break of every selection below).
    seq: usize,
    meal: Option<usize>,
    uses: Vec<u16>,
    terms: [f64; TERMS],
}

struct Search<'a> {
    env: &'a Env<'a>,
    cands: &'a [Cand],
    max_nodes: usize,
    nodes: usize,
    keep: Keep<'a>,
}

/// Streaming selection of the plans the bootstrap needs, so memory stays
/// bounded however many plans the search visits: the top `max_candidates` at
/// the middle weights, the winner of each weight draw (first visited wins
/// ties), and the plain hold. Same picks as sorting all plans (stable).
struct Keep<'a> {
    mid: &'a [f64; TERMS],
    draws: &'a [[f64; TERMS]],
    top_k: usize,
    top: Vec<(f64, PlanRec)>,
    winners: Vec<Option<(f64, PlanRec)>>,
    hold: Option<PlanRec>,
    seen: usize,
}

impl Keep<'_> {
    fn offer(&mut self, rec: PlanRec) {
        self.seen += 1;
        let m = dot(self.mid, &rec.terms);
        if self.top.len() < self.top_k || m > self.top[self.top.len() - 1].0 {
            // After equal values: earlier visits rank first, as a stable sort.
            let at = self.top.partition_point(|(v, _)| *v >= m);
            self.top.insert(at, (m, rec.clone()));
            self.top.truncate(self.top_k);
        }
        for (w, slot) in self.draws.iter().zip(self.winners.iter_mut()) {
            let v = dot(w, &rec.terms);
            if slot.as_ref().is_none_or(|(b, _)| v > *b) {
                *slot = Some((v, rec.clone()));
            }
        }
        if rec.meal.is_none() && rec.uses.is_empty() && self.hold.is_none() {
            self.hold = Some(rec);
        }
    }
}

impl Search<'_> {
    fn dfs(
        &mut self,
        start: usize,
        st: &St,
        ledger: CampLedger,
        picked: &mut Vec<u16>,
        meal: Option<(usize, u32)>,
        record: bool,
    ) -> Resolved<()> {
        if record {
            self.nodes += 1;
            if self.nodes > self.max_nodes {
                return Err(Unresolved::Pending("camp search above the node cap"));
            }
            self.keep.offer(PlanRec {
                seq: self.nodes,
                meal: meal.map(|(i, _)| i),
                uses: picked.clone(),
                terms: terms(self.env, st, meal.map_or(0, |(_, c)| c)),
            });
        }
        let cands = self.cands;
        for (i, c) in cands.iter().enumerate().skip(start) {
            let used = picked
                .iter()
                .filter(|&&x| cands[x as usize].use_key == c.use_key)
                .count() as u32;
            if used >= c.max_uses {
                continue;
            }
            if !st.alive[c.user] || c.target.is_some_and(|t| !st.alive[t]) {
                continue;
            }
            let mut l = ledger;
            if !l.try_points(c.cost) {
                continue;
            }
            let mut s2 = st.clone();
            apply(self.env, &mut s2, c);
            // A use that changes nothing only ties with the plan without it
            // (and would split a true hold between them): not a plan.
            let food_spent = meal.map_or(0, |(_, f)| f);
            if terms(self.env, &s2, food_spent) == terms(self.env, st, food_spent) {
                continue;
            }
            picked.push(i as u16);
            self.dfs(i, &s2, l, picked, meal, true)?;
            picked.pop();
        }
        Ok(())
    }
}

/// Sums the weights of plans that share the same next step (planner.md 3.2);
/// order: first appearance.
fn aggregate_steps(items: impl IntoIterator<Item = (Action, f64)>) -> Vec<(Action, f64)> {
    let mut steps: Vec<(Action, f64)> = Vec::new();
    for (a, p) in items {
        match steps.iter_mut().find(|(s, _)| *s == a) {
            Some((_, w)) => *w += p,
            None => steps.push((a, p)),
        }
    }
    steps
}

// ---------------------------------------------------------------------------
// The decision
// ---------------------------------------------------------------------------

struct Built {
    init: Vec<Init>,
    slot_unit: Vec<f64>,
    cands: Vec<Cand>,
    skipped: Vec<Skipped>,
}

fn who_set(init: &[Init], user: usize, target: Option<usize>, who: Who) -> Vec<usize> {
    match who {
        Who::User => vec![user],
        Who::Chosen => target.into_iter().collect(),
        Who::Party => (0..init.len()).filter(|&h| init[h].alive).collect(),
        Who::Others => (0..init.len())
            .filter(|&h| init[h].alive && h != user)
            .collect(),
    }
}

/// Reads the party into the simulation start state and builds the legal skill
/// uses. Unread inputs exclude the use (listed), never default.
fn build(
    input: &CampInput,
    config: &CampConfig,
    budget: u32,
    meal_pending: bool,
    legal: &[Action],
) -> Resolved<Built> {
    let mut init = Vec::with_capacity(input.heroes.len());
    for h in &input.heroes {
        let alive = h.alive.ok_or(Unresolved::MissingInput("hero.alive"))?;
        if !h.worth.is_finite() || h.worth < 0.0 {
            return Err(Unresolved::BadWeights);
        }
        let state = (h.hp, h.max_hp, h.stress);
        let readable = matches!(state, (Some(_), Some(m), Some(_)) if m > 0);
        if alive && !readable && meal_pending {
            // The meal reaches every living hero: no decision on a guess.
            return Err(Unresolved::MissingInput("hero.hp, max_hp or stress"));
        }
        let (hp, max_hp, stress) = match state {
            (Some(a), Some(b), Some(c)) if readable => (f64::from(a), f64::from(b), f64::from(c)),
            _ => (0.0, 1.0, 0.0),
        };
        let flag = |f: Option<bool>| f.map_or(0.0, |x| if x { 1.0 } else { 0.0 });
        init.push(Init {
            alive,
            readable,
            hp,
            max_hp,
            stress,
            bleed: flag(h.bleed),
            blight: flag(h.blight),
            disease: flag(h.disease),
            worth: h.worth,
        });
    }

    let mut skipped = Vec::new();
    let mut cands: Vec<Cand> = Vec::new();
    let mut slot_unit: Vec<f64> = Vec::new();
    let mut slot_of: BTreeMap<(String, usize), usize> = BTreeMap::new();
    let mut use_keys = 0usize;
    if budget == 0 {
        return Ok(Built {
            init,
            slot_unit,
            cands,
            skipped,
        });
    }
    let table = input.skills.as_ref();
    for (ui, hero) in input.heroes.iter().enumerate() {
        if !init[ui].alive {
            continue;
        }
        let subject = |s: &str| format!("skill:{}/{}", hero.id, s);
        let Some(owned) = hero.skills.as_ref() else {
            skipped.push(Skipped {
                subject: format!("hero:{}/skills", hero.id),
                reason: Unresolved::MissingInput("hero.skills"),
            });
            continue;
        };
        let Some(table) = table else {
            skipped.push(Skipped {
                subject: "skills".to_string(),
                reason: Unresolved::MissingInput("skill_table"),
            });
            break;
        };
        for sid in owned {
            let Some(def) = table.get(sid) else {
                skipped.push(Skipped {
                    subject: subject(sid),
                    reason: Unresolved::Unsupported("camp skill not in the table"),
                });
                continue;
            };
            if let Err(reason) = def.validate() {
                skipped.push(Skipped {
                    subject: subject(sid),
                    reason,
                });
                continue;
            }
            if !init[ui].readable {
                skipped.push(Skipped {
                    subject: subject(sid),
                    reason: Unresolved::MissingInput("hero.hp, max_hp or stress"),
                });
                continue;
            }
            if !def.forbidden_classes.is_empty() {
                match hero.class.as_ref() {
                    None => {
                        skipped.push(Skipped {
                            subject: subject(sid),
                            reason: Unresolved::MissingInput("hero.class"),
                        });
                        continue;
                    }
                    Some(c) if def.forbidden_classes.contains(c) => continue,
                    Some(_) => {}
                }
            }
            let Some(max_uses) = def.uses_per_camp.or(config.default_uses) else {
                skipped.push(Skipped {
                    subject: subject(sid),
                    reason: Unresolved::MissingInput("camp skill uses"),
                });
                continue;
            };
            let cost = def.cost.unwrap_or(u32::MAX);
            if cost > budget || max_uses == 0 {
                continue;
            }
            let targets: Vec<Option<usize>> = match def.choose {
                Choose::None => vec![None],
                Choose::Ally => (0..input.heroes.len())
                    .filter(|&t| t != ui && init[t].alive)
                    .map(Some)
                    .collect(),
            };
            let use_key = use_keys;
            use_keys += 1;
            for target in targets {
                match build_cand(
                    input,
                    config,
                    &init,
                    def,
                    ui,
                    target,
                    use_key,
                    max_uses,
                    (&mut slot_unit, &mut slot_of),
                ) {
                    Ok(mut c) => {
                        let target_id = target.map(|t| input.heroes[t].id.as_str());
                        c.action = skill_action(&hero.id, sid, target_id);
                        if is_legal(&c.action, legal) {
                            cands.push(c);
                        }
                    }
                    Err(reason) => skipped.push(Skipped {
                        subject: format!(
                            "{}{}",
                            subject(sid),
                            target.map_or(String::new(), |t| format!("->{}", input.heroes[t].id))
                        ),
                        reason,
                    }),
                }
            }
        }
    }
    if cands.len() >= usize::from(u16::MAX) {
        return Err(Unresolved::Pending("too many camp skill uses"));
    }
    Ok(Built {
        init,
        slot_unit,
        cands,
        skipped,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_cand(
    input: &CampInput,
    config: &CampConfig,
    init: &[Init],
    def: &SkillDef,
    user: usize,
    target: Option<usize>,
    use_key: usize,
    max_uses: u32,
    (slot_unit, slot_of): (&mut Vec<f64>, &mut BTreeMap<(String, usize), usize>),
) -> Resolved<Cand> {
    // Refusal by afflicted heroes: the user and the picked companion.
    // [unverified/guess] That an afflicted *companion* also refuses (the
    // wiki speaks of the hero who is asked) is a reading, not a sourced
    // fact, and it is applied inconsistently: a Party/Others effect does not
    // scale by the other heroes' afflictions. E-CAMP checks it.
    let mut f = 1.0;
    for h in std::iter::once(user).chain(target) {
        match input.heroes[h].afflicted {
            None => return Err(Unresolved::MissingInput("hero.afflicted")),
            Some(false) => {}
            Some(true) => {
                let p = config
                    .afflicted_refusal
                    .ok_or(Unresolved::MissingInput("afflicted_refusal"))?;
                if !(0.0..=1.0).contains(&p) {
                    return Err(Unresolved::BadWeights);
                }
                f *= 1.0 - p;
            }
        }
    }
    let mut parts = Vec::new();
    for (ei, e) in def.effects.iter().enumerate() {
        match *e {
            SkillEffect::Stress { amount, who } => parts.push(Part::Stress(amount, who)),
            SkillEffect::Heal { fraction, who } => parts.push(Part::Heal(fraction, who)),
            SkillEffect::Cure {
                bleed,
                blight,
                disease,
                who,
            } => {
                // A cure is valued only against a flag that was read.
                for h in who_set(init, user, target, who) {
                    let hero = &input.heroes[h];
                    if !init[h].readable
                        || (bleed && hero.bleed.is_none())
                        || (blight && hero.blight.is_none())
                        || (disease && hero.disease.is_none())
                    {
                        return Err(Unresolved::MissingInput("hero.bleed, blight or disease"));
                    }
                }
                parts.push(Part::Cure(bleed, blight, disease, who));
            }
            SkillEffect::StressTakenReduction {
                percent,
                battles,
                who,
            } => {
                let key = (def.id.clone(), ei);
                let next = slot_unit.len();
                let slot = *slot_of.entry(key).or_insert(next);
                if slot == next {
                    slot_unit.push(percent / 100.0 * f64::from(battles));
                }
                parts.push(Part::Buff { slot, who });
            }
            SkillEffect::PreventAmbush => parts.push(Part::Ambush),
            SkillEffect::Unresolved(why) => return Err(Unresolved::Unsupported(why)),
        }
    }
    // Every hero the effects reach must have been read (hp and stress).
    for e in &def.effects {
        let who = match *e {
            SkillEffect::Stress { who, .. }
            | SkillEffect::Heal { who, .. }
            | SkillEffect::Cure { who, .. }
            | SkillEffect::StressTakenReduction { who, .. } => who,
            _ => continue,
        };
        if who_set(init, user, target, who)
            .iter()
            .any(|&h| !init[h].readable)
        {
            return Err(Unresolved::MissingInput("hero.hp, max_hp or stress"));
        }
    }
    Ok(Cand {
        action: Action::new(ActionKind::CampSkill.name()),
        user,
        target,
        cost: def.cost.unwrap_or(u32::MAX),
        max_uses,
        use_key,
        f,
        parts,
    })
}

/// The rule-phase camp decision.
///
/// Errors (all "n/a", no click): a missing world field, data table or hero
/// field, no raid ([`Unresolved::WrongPhase`]), a bad config, a search above
/// the node cap or points above every cap ([`Unresolved::Pending`]),
/// [`Unresolved::NoLegalAction`] when no live plan is left.
pub fn plan(
    world: &WorldView,
    input: &CampInput,
    config: &CampConfig,
    legal: &[Action],
) -> Resolved<CampOutput> {
    match world.raid_active {
        None => return Err(Unresolved::MissingInput("raid_active")),
        Some(false) => return Err(Unresolved::WrongPhase("no raid under way")),
        Some(true) => {}
    }
    let points = world
        .camp_points
        .ok_or(Unresolved::MissingInput("camp_points"))?;
    let food = world.food.ok_or(Unresolved::MissingInput("food"))?;
    let loaded = world
        .data_loaded
        .as_ref()
        .ok_or(Unresolved::MissingInput("data_loaded"))?;
    if let Some(d) = REQUIRED_DATA.iter().find(|d| !loaded.contains(d)) {
        return Err(Unresolved::MissingData(*d));
    }
    let meal_done = input
        .meal_done
        .ok_or(Unresolved::MissingInput("meal_done"))?;
    if input.heroes.is_empty() {
        return Err(Unresolved::MissingInput("heroes"));
    }
    if config.samples == 0
        || config.max_candidates == 0
        || config.max_nodes == 0
        || !config.weights.valid()
    {
        return Err(Unresolved::BadWeights);
    }
    let budget = point_budget(points, input, config)?;
    let built = build(input, config, budget, !meal_done, legal)?;
    let Built {
        init,
        slot_unit,
        mut cands,
        mut skipped,
    } = built;
    let slots = slot_unit.len();
    let env = Env {
        init: &init,
        slots,
        slot_unit: &slot_unit,
        max_stress: f64::from(config.rules.max_stress),
    };
    let mid = config.weights.mid();
    let st0 = St::from_init(&init, slots);

    // Order the uses by standalone value so "the first step" is the use one
    // would press first (ties: action order, deterministic).
    let standalone = |c: &Cand| {
        let mut s = st0.clone();
        apply(&env, &mut s, c);
        dot(&mid, &terms(&env, &s, 0))
    };
    let mut keyed: Vec<(f64, Cand)> = cands.drain(..).map(|c| (standalone(&c), c)).collect();
    keyed.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| format!("{:?}", a.1.action).cmp(&format!("{:?}", b.1.action)))
    });
    let cands: Vec<Cand> = keyed.into_iter().map(|(_, c)| c).collect();

    // Meal options (legal first, then affordable).
    let alive_count = init.iter().filter(|h| h.alive).count().min(255) as u8;
    let mut meals: Vec<MealOpt> = Vec::new();
    if !meal_done {
        let table: &MealTable = input
            .meals
            .as_ref()
            .ok_or(Unresolved::MissingInput("meals"))?;
        for (i, field) in &table.rejected {
            skipped.push(Skipped {
                subject: format!("meal_row:{i}"),
                reason: Unresolved::MissingInput(field),
            });
        }
        if table.rows.is_empty() {
            return Err(Unresolved::MissingInput("meals"));
        }
        for row in &table.rows {
            let action = meal_action(&row.kind);
            if !is_legal(&action, legal) {
                continue;
            }
            let cost = meal_cost(row, alive_count, &config.rules);
            let mut ledger = CampLedger::new(budget, food);
            if !ledger.try_food(cost) {
                skipped.push(Skipped {
                    subject: format!("meal:{}", row.kind),
                    reason: Unresolved::Pending("not enough food"),
                });
                continue;
            }
            meals.push(MealOpt {
                action,
                cost,
                after: apply_meal(&init, slots, row, food, &config.rules)?,
            });
        }
        if meals.is_empty() {
            return Err(Unresolved::NoLegalAction);
        }
    }

    // Candidate plans for the bootstrap are kept while the search streams.
    let draws: Vec<[f64; TERMS]> = (0..config.samples)
        .map(|k| {
            config
                .weights
                .draw(&mut Pcg32::new(config.seed, u64::from(k)))
        })
        .collect();

    // Exhaustive search. `end_camp` forfeits the unused points for good, so
    // it is never offered while a living hero's camp skills were not read
    // (unread skill list, skill missing from the table, uses or inputs
    // unread): those are listed in `skipped`. Deliberate exclusions (a
    // forbidden class, a cost above the budget) are not listed and do not
    // count.
    let unread_skills = skipped.iter().any(|s| {
        s.subject.starts_with("skill:") || s.subject.starts_with("hero:") || s.subject == "skills"
    });
    let hold_legal = meal_done && !unread_skills && is_legal(&end_action(), legal);
    let mut search = Search {
        env: &env,
        cands: &cands,
        max_nodes: config.max_nodes,
        nodes: 0,
        keep: Keep {
            mid: &mid,
            draws: &draws,
            top_k: config.max_candidates,
            top: Vec::new(),
            winners: vec![None; draws.len()],
            hold: None,
            seen: 0,
        },
    };
    if meal_done {
        let ledger = CampLedger::new(budget, food);
        search.dfs(0, &st0, ledger, &mut Vec::new(), None, hold_legal)?;
    } else {
        for (mi, m) in meals.iter().enumerate() {
            let mut ledger = CampLedger::new(budget, food);
            // The meal was priced against the food in hand above.
            if !ledger.try_food(m.cost) {
                continue;
            }
            search.dfs(
                0,
                &m.after,
                ledger,
                &mut Vec::new(),
                Some((mi, m.cost)),
                true,
            )?;
        }
    }
    let nodes = search.nodes;
    let keep = search.keep;
    if keep.seen == 0 {
        return Err(if meal_done && unread_skills {
            Unresolved::Pending("unread camp skills")
        } else {
            Unresolved::NoLegalAction
        });
    }

    // Top at the middle weights, plus the winner of each weight draw (and the
    // hold), each plan once, in visit order.
    let mut recs: Vec<PlanRec> = keep.top.into_iter().map(|(_, r)| r).collect();
    recs.extend(keep.winners.into_iter().flatten().map(|(_, r)| r));
    if hold_legal {
        recs.extend(keep.hold);
    }
    recs.sort_by_key(|r| r.seq);
    recs.dedup_by_key(|r| r.seq);
    let chosen: Vec<usize> = (0..recs.len()).collect();

    let utils: Vec<Vec<f64>> = chosen
        .iter()
        .map(|&i| draws.iter().map(|w| dot(w, &recs[i].terms)).collect())
        .collect();
    let ranking = rank_by_paired_utilities(&utils, config.eps, config.resamples, config.seed)
        .ok_or(Unresolved::BadWeights)?;

    let actions_of = |r: &PlanRec| -> Vec<Action> {
        let mut v: Vec<Action> = r
            .meal
            .map(|m| meals[m].action.clone())
            .into_iter()
            .collect();
        v.extend(r.uses.iter().map(|&u| cands[u as usize].action.clone()));
        v
    };
    // A plan becomes its first step; plans sharing one add their p.
    let steps = aggregate_steps(chosen.iter().zip(&ranking.p).map(|(&i, p)| {
        let first = actions_of(&recs[i])
            .into_iter()
            .next()
            .unwrap_or_else(end_action);
        (first, *p)
    }));
    let hold = end_action();
    let hold_p = steps
        .iter()
        .find(|(a, _)| *a == hold)
        .map_or(0.0, |(_, p)| *p);
    let tasks: Vec<(Task, f64)> = steps.into_iter().map(|(a, w)| (task_of(a), w)).collect();
    let (decision, entries) = finish(PlanDecision::from_weights(tasks)?, legal)?;

    let mut plans: Vec<PlanSummary> = chosen
        .iter()
        .zip(&ranking.p)
        .zip(&ranking.mean)
        .map(|((&i, p), mean)| {
            let r = &recs[i];
            PlanSummary {
                tasks: actions_of(r),
                food: r.meal.map_or(0, |m| meals[m].cost),
                points: r.uses.iter().map(|&u| cands[u as usize].cost).sum(),
                p: *p,
                mean_utility: *mean,
            }
        })
        .collect();
    plans.sort_by(|a, b| b.p.total_cmp(&a.p));
    let best_gain = ranking
        .mean
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    Ok(CampOutput {
        decision,
        entries,
        plans,
        hold_p,
        budget,
        nodes,
        best_gain,
        skipped,
    })
}

/// Runs the meal through the `dd-sim` camp model (cost with dead heroes,
/// healing, stress, starvation) and returns the state after it.
fn apply_meal(
    init: &[Init],
    slots: usize,
    row: &MealRow,
    food: u32,
    rules: &CampRules,
) -> Resolved<St> {
    let mut heroes: Vec<CampHero> = init
        .iter()
        .map(|h| CampHero {
            hp: h.hp as i16,
            max_hp: h.max_hp as i16,
            stress: h.stress as i16,
            alive: h.alive,
        })
        .collect();
    let mut food = food;
    eat(row, &mut heroes, &mut food, rules)
        .map_err(|_| Unresolved::Pending("meal not affordable"))?;
    let mut st = St::from_init(init, slots);
    for (i, h) in heroes.iter().enumerate() {
        st.alive[i] = h.alive;
        st.hp[i] = f64::from(h.hp);
        st.stress[i] = f64::from(h.stress);
    }
    Ok(st)
}

/// Legalizes the decision (rule 2), drops 0% entries of irreversible kinds
/// and labels the rest.
fn finish(decision: PlanDecision, legal: &[Action]) -> Resolved<(PlanDecision, Vec<CampEntry>)> {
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
        .map(|e| CampEntry {
            task: e.task.clone(),
            percent: e.percent,
            source: SOURCE_LABEL,
            uncalibrated: true,
            needs_confirm: needs_confirm(&e.task.action),
        })
        .collect();
    Ok((decision, entries))
}

/// The `camp` module. Holds its input snapshot; `None` = nothing read yet.
#[derive(Debug, Clone, Default)]
pub struct Camp {
    /// What the camp screen and the party showed.
    pub input: Option<CampInput>,
    /// Ranking configuration.
    pub config: CampConfig,
}

impl Camp {
    /// A module over one input snapshot.
    pub fn new(input: CampInput, config: CampConfig) -> Self {
        Self {
            input: Some(input),
            config,
        }
    }

    /// The labelled output (the trait method returns only the decision).
    pub fn rank_labelled(&self, world: &WorldView, legal: &[Action]) -> Resolved<CampOutput> {
        let input = self
            .input
            .as_ref()
            .ok_or(Unresolved::MissingInput("camp_input"))?;
        plan(world, input, &self.config, legal)
    }
}

impl PlanModule for Camp {
    fn id(&self) -> ModuleId {
        ModuleId::Camp
    }

    fn rank(&self, world: &WorldView, legal: &[Action]) -> Resolved<PlanDecision> {
        self.rank_labelled(world, legal).map(|o| o.decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camp_skills::shared_wiki_table;

    fn param_str(a: &Action, k: &str) -> Option<String> {
        match a.params.get(k) {
            Some(ParamValue::Str(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn world(points: u32, food: u32) -> WorldView {
        WorldView {
            raid_active: Some(true),
            camp_points: Some(points),
            food: Some(food),
            data_loaded: Some(REQUIRED_DATA.iter().copied().collect()),
            ..WorldView::default()
        }
    }

    fn hero(id: &str, hp: i16, stress: i16, skills: &[&str]) -> CampHeroState {
        CampHeroState {
            id: id.into(),
            class: Some("syn_class".into()),
            alive: Some(true),
            hp: Some(hp),
            max_hp: Some(40),
            stress: Some(stress),
            afflicted: Some(false),
            bleed: Some(false),
            blight: Some(false),
            disease: Some(false),
            worth: 1.0,
            skills: Some(skills.iter().map(|s| s.to_string()).collect()),
        }
    }

    /// Invented ids; numbers copy the wiki's tiers.
    fn meals() -> MealTable {
        let row = |k: &str, r: f32, h: f32, s: f32| MealRow {
            kind: k.into(),
            rations: r,
            healing: h,
            stress: s,
        };
        MealTable {
            rows: vec![
                row("syn_starve", 0.0, -0.2, 15.0),
                row("syn_half", 2.0, 0.0, 0.0),
                row("syn_full", 4.0, 0.1, 0.0),
                row("syn_feast", 8.0, 0.25, -10.0),
            ],
            rejected: vec![],
        }
    }

    fn def(id: &str, cost: u32, choose: Choose, effects: Vec<SkillEffect>) -> SkillDef {
        SkillDef {
            id: id.into(),
            cost: Some(cost),
            uses_per_camp: Some(1),
            choose,
            effects,
            forbidden_classes: vec![],
        }
    }

    fn table() -> SkillTable {
        let mut t = SkillTable::new();
        for d in [
            def(
                "syn_encourage",
                2,
                Choose::Ally,
                vec![SkillEffect::Stress {
                    amount: -15,
                    who: Who::Chosen,
                }],
            ),
            def(
                "syn_party_calm",
                4,
                Choose::None,
                vec![SkillEffect::Stress {
                    amount: -20,
                    who: Who::Party,
                }],
            ),
            def(
                "syn_patch",
                3,
                Choose::Ally,
                vec![
                    SkillEffect::Heal {
                        fraction: 0.2,
                        who: Who::Chosen,
                    },
                    SkillEffect::Cure {
                        bleed: true,
                        blight: false,
                        disease: false,
                        who: Who::Chosen,
                    },
                ],
            ),
            def(
                "syn_vigil",
                4,
                Choose::None,
                vec![SkillEffect::PreventAmbush],
            ),
            def(
                "syn_guard",
                3,
                Choose::None,
                vec![SkillEffect::StressTakenReduction {
                    percent: 15.0,
                    battles: 4,
                    who: Who::Party,
                }],
            ),
        ] {
            t.insert(d.id.clone(), d);
        }
        t
    }

    fn input(heroes: Vec<CampHeroState>, meal_done: bool) -> CampInput {
        CampInput {
            heroes,
            meals: Some(meals()),
            skills: Some(table()),
            meal_done: Some(meal_done),
            bonfire: Some(false),
            in_entrance_room: Some(false),
            firewood: Some(1),
        }
    }

    fn cfg() -> CampConfig {
        CampConfig {
            samples: 24,
            resamples: 200,
            ..CampConfig::default()
        }
    }

    /// Every action the camp could offer for `input`.
    fn all_legal(input: &CampInput) -> Vec<Action> {
        let mut v = vec![end_action()];
        for r in &input.meals.as_ref().unwrap().rows {
            v.push(meal_action(&r.kind));
        }
        let t = input.skills.as_ref().unwrap();
        for h in &input.heroes {
            for s in h.skills.iter().flatten() {
                match t[s].choose {
                    Choose::None => v.push(skill_action(&h.id, s, None)),
                    Choose::Ally => {
                        for o in input.heroes.iter().filter(|o| o.id != h.id) {
                            v.push(skill_action(&h.id, s, Some(&o.id)));
                        }
                    }
                }
            }
        }
        v
    }

    fn party4(hp: i16, stress: i16, skills: &[&str]) -> Vec<CampHeroState> {
        ["a", "b", "c", "d"]
            .iter()
            .map(|id| hero(id, hp, stress, skills))
            .collect()
    }

    fn pct(o: &CampOutput, a: &Action) -> u32 {
        o.entries
            .iter()
            .find(|e| e.task.action == *a)
            .map_or(0, |e| e.percent)
    }

    // ---- gating --------------------------------------------------------

    #[test]
    fn unread_inputs_are_unresolved_never_defaulted() {
        let i = input(party4(20, 50, &[]), false);
        let legal = all_legal(&i);
        let mut w = world(12, 8);
        w.raid_active = None;
        assert_eq!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::MissingInput("raid_active"))
        );
        w.raid_active = Some(false);
        assert_eq!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::WrongPhase("no raid under way"))
        );
        let mut w = world(12, 8);
        w.camp_points = None;
        assert_eq!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::MissingInput("camp_points"))
        );
        let mut w = world(12, 8);
        w.food = None;
        assert_eq!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::MissingInput("food"))
        );
        let mut w = world(12, 8);
        w.data_loaded = None;
        assert_eq!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::MissingInput("data_loaded"))
        );
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            plan(&w, &i, &cfg(), &legal),
            Err(Unresolved::MissingData(_))
        ));
        let mut j = i.clone();
        j.meal_done = None;
        assert_eq!(
            plan(&world(12, 8), &j, &cfg(), &legal),
            Err(Unresolved::MissingInput("meal_done"))
        );
        let mut j = i.clone();
        j.heroes[1].alive = None;
        assert_eq!(
            plan(&world(12, 8), &j, &cfg(), &legal),
            Err(Unresolved::MissingInput("hero.alive"))
        );
        let mut j = i.clone();
        j.meals = None;
        assert_eq!(
            plan(&world(12, 8), &j, &cfg(), &legal),
            Err(Unresolved::MissingInput("meals"))
        );
    }

    #[test]
    fn module_without_input_is_unresolved() {
        assert_eq!(
            Camp::default().rank(&world(12, 8), &[]),
            Err(Unresolved::MissingInput("camp_input"))
        );
        assert_eq!(Camp::default().id(), ModuleId::Camp);
    }

    #[test]
    fn make_camp_is_refused_in_the_entrance_room_and_without_firewood() {
        let mut i = input(party4(20, 50, &[]), false);
        let legal = [camp_action()];
        let w = world(12, 8);
        let ok = make_camp_task(&w, &i, &legal).unwrap();
        assert_eq!(ok.action, camp_action());
        assert_eq!(ok.plan.steps[0].requires_screen, "dungeon_explore");
        // The legal list holds `camp`, but the premise is false.
        i.in_entrance_room = Some(true);
        assert!(matches!(
            make_camp_task(&w, &i, &legal),
            Err(Unresolved::WrongPhase(_))
        ));
        i.in_entrance_room = Some(false);
        i.firewood = Some(0);
        assert!(matches!(
            make_camp_task(&w, &i, &legal),
            Err(Unresolved::WrongPhase(_))
        ));
        i.firewood = None;
        assert_eq!(
            make_camp_task(&w, &i, &legal),
            Err(Unresolved::MissingInput("firewood"))
        );
        i.firewood = Some(1);
        i.in_entrance_room = None;
        assert_eq!(
            make_camp_task(&w, &i, &legal),
            Err(Unresolved::MissingInput("in_entrance_room"))
        );
        i.in_entrance_room = Some(false);
        assert_eq!(make_camp_task(&w, &i, &[]), Err(Unresolved::NoLegalAction));
        let mut w2 = w.clone();
        w2.raid_active = Some(false);
        assert!(matches!(
            make_camp_task(&w2, &i, &legal),
            Err(Unresolved::WrongPhase(_))
        ));
    }

    // ---- meal choice and the food ledger -------------------------------

    #[test]
    fn hurt_party_with_food_feasts_and_percents_sum_to_100() {
        let i = input(party4(15, 60, &[]), false);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert_eq!(o.decision.total_percent(), 100);
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        let top = &o.entries[0];
        assert_eq!(top.task.action, meal_action("syn_feast"));
        assert!(top.percent > 50);
        // No plan spends more food than held.
        assert!(o.plans.iter().all(|p| p.food <= 8));
    }

    #[test]
    fn food_ledger_never_overspends_and_unaffordable_tiers_are_listed() {
        let i = input(party4(15, 60, &[]), false);
        let legal = all_legal(&i);
        for food in 0..=9 {
            let o = plan(&world(12, food), &i, &cfg(), &legal).unwrap();
            assert!(o.plans.iter().all(|p| p.food <= food), "food {food}");
            for e in &o.entries {
                if let Some(ParamValue::Str(t)) = e.task.action.params.get("tier") {
                    let row = i.meals.as_ref().unwrap().row(t).unwrap();
                    assert!(meal_cost(row, 4, &CampRules::default()) <= food);
                }
            }
        }
        // 3 food: the feast is unaffordable and is listed.
        let o = plan(&world(12, 3), &i, &cfg(), &legal).unwrap();
        assert!(o.skipped.iter().any(|s| s.subject == "meal:syn_feast"));
        assert_eq!(pct(&o, &meal_action("syn_feast")), 0);
    }

    #[test]
    fn dead_hero_cuts_the_meal_cost_like_the_sim_model() {
        // 3 living heroes: the feast costs 6 (sim model), so 6 food buys it.
        let mut heroes = party4(15, 60, &[]);
        heroes[3].alive = Some(false);
        let i = input(heroes, false);
        let legal = all_legal(&i);
        let o = plan(&world(12, 6), &i, &cfg(), &legal).unwrap();
        assert_eq!(o.entries[0].task.action, meal_action("syn_feast"));
        let feast = o
            .plans
            .iter()
            .find(|p| p.tasks.first() == Some(&meal_action("syn_feast")))
            .unwrap();
        assert_eq!(feast.food, 6);
        // With 4 living it is not affordable.
        let j = input(party4(15, 60, &[]), false);
        let o = plan(&world(12, 6), &j, &cfg(), &all_legal(&j)).unwrap();
        assert_ne!(o.entries[0].task.action, meal_action("syn_feast"));
    }

    #[test]
    fn healthy_calm_party_takes_a_cheap_meal_not_the_feast() {
        // Nothing to heal or relieve: the feast costs food for nothing.
        let i = input(party4(40, 0, &[]), false);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert_ne!(o.entries[0].task.action, meal_action("syn_feast"));
    }

    // ---- unread hero fields --------------------------------------------

    #[test]
    fn unread_hp_fails_the_decision_while_the_meal_is_pending() {
        let mut i = input(party4(20, 50, &[]), false);
        i.heroes[2].hp = None;
        assert_eq!(
            plan(&world(12, 8), &i, &cfg(), &all_legal(&i)),
            Err(Unresolved::MissingInput("hero.hp, max_hp or stress"))
        );
    }

    #[test]
    fn unread_fields_exclude_the_use_not_the_camp() {
        // Meal eaten: an unread hero only removes the uses that touch it.
        let mut heroes = party4(20, 60, &["syn_encourage", "syn_patch", "syn_party_calm"]);
        heroes[2].stress = None;
        heroes[1].bleed = None;
        heroes[0].afflicted = None;
        let i = input(heroes, true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        let used: Vec<&Action> = o.plans.iter().flat_map(|p| &p.tasks).collect();
        for a in used {
            let hero = param_str(a, "hero");
            let target = param_str(a, "target");
            // Hero c (stress unread) never acts, is never the target, and the
            // party-wide skill is out while one living hero is unread.
            assert_ne!(hero.as_deref(), Some("c"));
            assert_ne!(target.as_deref(), Some("c"));
            assert_ne!(param_str(a, "skill").as_deref(), Some("syn_party_calm"));
            // a: afflicted unread: never acts or is targeted.
            assert_ne!(hero.as_deref(), Some("a"));
            assert_ne!(target.as_deref(), Some("a"));
            // b: bleed unread: its cure-skill target is out.
            if param_str(a, "skill").as_deref() == Some("syn_patch") {
                assert_ne!(target.as_deref(), Some("b"));
            }
        }
        for subject in ["skill:c/syn_encourage", "skill:a/syn_encourage->b"] {
            assert!(
                o.skipped.iter().any(|s| s.subject.starts_with(subject)),
                "{subject} {:?}",
                o.skipped
            );
        }
        assert!(o.skipped.iter().any(|s| s.subject == "skill:d/syn_patch->b"
            && s.reason == Unresolved::MissingInput("hero.bleed, blight or disease")));
    }

    #[test]
    fn skill_with_unresolved_effect_or_no_cost_is_left_out() {
        let heroes = party4(20, 60, &["encourage", "wound_care", "syn_free"]);
        let mut i = input(heroes, true);
        let mut t = shared_wiki_table();
        t.insert(
            "syn_free".into(),
            SkillDef {
                id: "syn_free".into(),
                cost: None,
                uses_per_camp: Some(1),
                choose: Choose::None,
                effects: vec![SkillEffect::PreventAmbush],
                forbidden_classes: vec![],
            },
        );
        i.skills = Some(t);
        let mut legal = vec![end_action()];
        for h in &i.heroes {
            for o in i.heroes.iter().filter(|o| o.id != h.id) {
                legal.push(skill_action(&h.id, "encourage", Some(&o.id)));
            }
            legal.push(skill_action(&h.id, "wound_care", None));
            legal.push(skill_action(&h.id, "syn_free", None));
        }
        // The wiki table gives no uses count: an explicit assumption fills it.
        let assume = CampConfig {
            default_uses: Some(1),
            ..cfg()
        };
        let o = plan(&world(12, 8), &i, &assume, &legal).unwrap();
        let skills: Vec<String> = o
            .plans
            .iter()
            .flat_map(|p| &p.tasks)
            .filter_map(|a| param_str(a, "skill"))
            .collect();
        assert!(skills.iter().any(|s| s == "encourage"));
        assert!(!skills.iter().any(|s| s == "wound_care" || s == "syn_free"));
        assert!(
            o.skipped.iter().any(|s| s.subject == "skill:a/wound_care"
                && matches!(s.reason, Unresolved::Unsupported(_)))
        );
        assert!(o.skipped.iter().any(|s| s.subject == "skill:a/syn_free"
            && s.reason == Unresolved::MissingInput("camp skill cost")));
        // No default for the uses count when the config has none.
        let c = CampConfig {
            default_uses: None,
            ..cfg()
        };
        // Unread uses and unresolved effects: nothing is plannable and the
        // hold stays out.
        assert_eq!(
            plan(&world(12, 8), &i, &c, &legal),
            Err(Unresolved::Pending("unread camp skills"))
        );
    }

    // ---- point budget, uses, slots -------------------------------------

    #[test]
    fn point_budget_is_12_unless_bonfire_and_class_are_read() {
        let heroes = party4(20, 60, &[]);
        let mut i = input(heroes, true);
        let c = cfg();
        assert_eq!(
            point_budget(20, &i, &c),
            Err(Unresolved::Pending("camp_points above every sourced cap"))
        );
        assert_eq!(point_budget(14, &i, &c), Ok(12));
        assert_eq!(point_budget(5, &i, &c), Ok(5));
        // Bonfire without a qualifying class: still 12.
        i.bonfire = Some(true);
        assert_eq!(point_budget(14, &i, &c), Ok(12));
        i.heroes[1].class = Some("leper".into());
        assert_eq!(point_budget(14, &i, &c), Ok(14));
        // Bonfire unread: 12, never 14.
        i.bonfire = None;
        assert_eq!(point_budget(14, &i, &c), Ok(12));
        // A dead qualifying hero does not count.
        i.bonfire = Some(true);
        i.heroes[1].alive = Some(false);
        assert_eq!(point_budget(14, &i, &c), Ok(12));
    }

    #[test]
    fn no_plan_spends_more_points_than_the_budget() {
        let skills = [
            "syn_encourage",
            "syn_party_calm",
            "syn_patch",
            "syn_vigil",
            "syn_guard",
        ];
        for pts in [0u32, 1, 2, 3, 5, 8, 12, 13, 14] {
            let i = input(party4(20, 70, &skills), true);
            let o = plan(&world(pts, 8), &i, &cfg(), &all_legal(&i)).unwrap();
            let cap = pts.min(12);
            assert_eq!(o.budget, cap);
            assert!(o.plans.iter().all(|p| p.points <= cap), "points {pts}");
            assert!(o.plans.iter().all(|p| p.points <= pts));
        }
        // With budget, the search does spend points (not a vacuous test).
        let i = input(party4(20, 70, &skills), true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert!(o.plans.iter().any(|p| p.points >= 8));
    }

    #[test]
    fn a_skill_is_used_at_most_its_uses_per_camp_and_only_if_equipped() {
        // Only hero a has the skill, one use per camp.
        let mut heroes = party4(20, 90, &[]);
        heroes[0].skills = Some(vec!["syn_encourage".into()]);
        let i = input(heroes.clone(), true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        for p in &o.plans {
            let n = p
                .tasks
                .iter()
                .filter(|a| param_str(a, "skill").is_some())
                .count();
            assert!(n <= 1, "{:?}", p.tasks);
            assert!(
                p.tasks
                    .iter()
                    .all(|a| param_str(a, "hero").is_none_or(|h| h == "a"))
            );
        }
        // Two uses allowed: a plan with two uses appears (so the limit above
        // is what held the first run to one).
        let mut t = table();
        t.get_mut("syn_encourage").unwrap().uses_per_camp = Some(2);
        let mut j = i.clone();
        j.skills = Some(t);
        let o = plan(&world(12, 8), &j, &cfg(), &all_legal(&j)).unwrap();
        assert!(o.plans.iter().any(|p| {
            p.tasks
                .iter()
                .filter(|a| param_str(a, "skill").is_some())
                .count()
                == 2
        }));
        // A legal list that names an unequipped skill does not make it a
        // candidate.
        let mut legal = all_legal(&i);
        legal.push(skill_action("b", "syn_encourage", Some("a")));
        let o = plan(&world(12, 8), &i, &cfg(), &legal).unwrap();
        assert!(
            o.plans
                .iter()
                .flat_map(|p| &p.tasks)
                .all(|a| param_str(a, "hero").is_none_or(|h| h == "a"))
        );
    }

    #[test]
    fn restricted_class_and_dead_heroes_cannot_use_skills() {
        let mut heroes = party4(20, 90, &["syn_encourage"]);
        heroes[0].class = Some("flagellant".into());
        heroes[1].alive = Some(false);
        heroes[2].class = None;
        let mut i = input(heroes, true);
        i.skills
            .as_mut()
            .unwrap()
            .get_mut("syn_encourage")
            .unwrap()
            .forbidden_classes = vec!["flagellant".into()];
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        for a in o.plans.iter().flat_map(|p| &p.tasks) {
            let h = param_str(a, "hero");
            let t = param_str(a, "target");
            assert_eq!(h.as_deref(), Some("d"), "{a:?}");
            assert_ne!(t.as_deref(), Some("b"));
        }
        assert!(o.skipped.iter().any(|s| s.subject.starts_with("skill:c/")
            && s.reason == Unresolved::MissingInput("hero.class")));
    }

    // ---- legal first ----------------------------------------------------

    #[test]
    fn illegal_tiers_are_never_proposed_and_percents_stay_true() {
        let i = input(party4(15, 60, &[]), false);
        let legal: Vec<Action> = all_legal(&i)
            .into_iter()
            .filter(|a| *a != meal_action("syn_feast"))
            .collect();
        let o = plan(&world(12, 8), &i, &cfg(), &legal).unwrap();
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        assert!(
            o.entries
                .iter()
                .all(|e| e.task.action != meal_action("syn_feast"))
        );
        assert_eq!(o.entries[0].task.action, meal_action("syn_full"));
        assert!(
            o.plans
                .iter()
                .all(|p| !p.tasks.contains(&meal_action("syn_feast")))
        );
        assert_eq!(
            plan(&world(12, 8), &i, &cfg(), &[]),
            Err(Unresolved::NoLegalAction)
        );
    }

    #[test]
    fn no_irreversible_meal_on_a_skill_that_is_not_legal() {
        // The best plan pairs the meal with a skill; the skill is not legal,
        // so no plan has it, and the meal is chosen for what it does alone.
        let i = input(party4(20, 90, &["syn_party_calm"]), false);
        let legal: Vec<Action> = all_legal(&i)
            .into_iter()
            .filter(|a| a.typed_kind() != Some(ActionKind::CampSkill))
            .collect();
        let o = plan(&world(12, 8), &i, &cfg(), &legal).unwrap();
        assert!(o.plans.iter().all(|p| p.tasks.len() == 1 && p.points == 0));
        // With the skill legal, plans carry it.
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert!(o.plans.iter().any(|p| p.tasks.len() > 1));
    }

    // ---- end camp / hold -------------------------------------------------

    #[test]
    fn nothing_worth_doing_ends_the_camp_with_100_and_asks_for_confirm() {
        // Meal eaten, healthy calm party, a skill with no effect to gain.
        let i = input(party4(40, 0, &["syn_encourage", "syn_party_calm"]), true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        let top = &o.entries[0];
        assert_eq!(top.task.action, end_action());
        assert_eq!(top.percent, 100);
        assert!(top.needs_confirm);
        assert_eq!(top.task.plan.steps[0].clickable, "camp.end");
        assert_eq!(top.task.plan.steps[0].requires_screen, "camp");
        assert_eq!(o.hold_p, 1.0);
    }

    #[test]
    fn end_camp_carries_the_stay_idle_probability_and_zero_is_dropped() {
        // A stressed party and a good skill: ending now is nearly never best.
        let i = input(party4(40, 90, &["syn_party_calm"]), true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert_eq!(
            o.entries[0].task.action,
            skill_action("a", "syn_party_calm", None)
        );
        // A 0% irreversible entry is not offered.
        assert!(o.entries.iter().all(|e| e.percent > 0 || !e.needs_confirm));
        assert!(
            o.entries
                .iter()
                .all(|e| e.task.action != end_action() || e.percent > 0)
        );
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
    }

    #[test]
    fn end_camp_is_not_offered_while_the_meal_is_pending() {
        let i = input(party4(15, 60, &["syn_party_calm"]), false);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action != end_action()));
        assert_eq!(o.hold_p, 0.0);
    }

    #[test]
    fn end_camp_that_is_not_legal_does_not_compete() {
        let i = input(party4(40, 0, &[]), true);
        let legal: Vec<Action> = all_legal(&i)
            .into_iter()
            .filter(|a| *a != end_action())
            .collect();
        assert_eq!(
            plan(&world(12, 8), &i, &cfg(), &legal),
            Err(Unresolved::NoLegalAction)
        );
    }

    // ---- shared next step -------------------------------------------------

    #[test]
    fn aggregate_steps_adds_plans_with_the_same_first_step() {
        let a = meal_action("x");
        let b = meal_action("y");
        let out = aggregate_steps(vec![
            (a.clone(), 0.25),
            (b.clone(), 0.25),
            (a.clone(), 0.25),
            (a.clone(), 0.125),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], (a, 0.625));
        assert_eq!(out[1], (b, 0.25));
    }

    #[test]
    fn entry_percent_is_the_sum_over_plans_that_start_with_it() {
        // Meal pending: every plan starts with its meal, so each meal's
        // percent is the sum over many plans (meal alone and with skills).
        let skills = ["syn_encourage", "syn_party_calm", "syn_patch", "syn_vigil"];
        let i = input(party4(18, 60, &skills), false);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        let mut multi = 0;
        for e in &o.entries {
            let mass: f64 = o
                .plans
                .iter()
                .filter(|p| p.tasks.first() == Some(&e.task.action))
                .map(|p| p.p)
                .sum();
            assert!(
                (mass * 100.0 - f64::from(e.percent)).abs() <= 1.5,
                "{:?}: {} vs {}",
                e.task.action,
                mass * 100.0,
                e.percent
            );
            let n = o
                .plans
                .iter()
                .filter(|p| p.tasks.first() == Some(&e.task.action) && p.p > 0.0)
                .count();
            if n > 1 {
                multi += 1;
            }
        }
        // The test is not vacuous: some entry sums several plans.
        assert!(multi >= 1);
        // And the click percent map agrees.
        let m = o.decision.next_click_percents();
        assert_eq!(m.values().sum::<u32>(), 100);
    }

    #[test]
    fn tied_plans_with_one_first_step_add_up_end_to_end() {
        // Heroes a, b, c each hold the same party skill (3 points each) and
        // two uses fit the budget of 6: the pairs {a,b}, {a,c}, {b,c} tie at
        // a third each. Their first steps are a, a, b (the order of uses is
        // fixed), so "a calms" is 2/3 and "b calms" 1/3. Summing is what
        // makes 67/33; taking one plan per step would give 50/50.
        let mut heroes = party4(40, 80, &[]);
        let mut t = table();
        t.get_mut("syn_party_calm").unwrap().cost = Some(3);
        for h in heroes.iter_mut().take(3) {
            h.skills = Some(vec!["syn_party_calm".into()]);
        }
        let mut i = input(heroes, true);
        i.skills = Some(t);
        let o = plan(&world(6, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        let a = pct(&o, &skill_action("a", "syn_party_calm", None));
        let b = pct(&o, &skill_action("b", "syn_party_calm", None));
        let c = pct(&o, &skill_action("c", "syn_party_calm", None));
        assert_eq!((a, b, c), (67, 33, 0), "{:?}", o.entries);
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        // The plan list agrees: the two plans starting with a hold 2/3.
        let first_a: f64 = o
            .plans
            .iter()
            .filter(|p| p.tasks.first() == Some(&skill_action("a", "syn_party_calm", None)))
            .map(|p| p.p)
            .sum();
        assert!((first_a - 2.0 / 3.0).abs() < 0.02, "{first_a}");
    }

    // ---- skills, afflictions, labels -------------------------------------

    #[test]
    fn stressed_hero_gets_encouraged_with_a_three_step_click_plan() {
        let mut heroes = party4(40, 0, &["syn_encourage"]);
        heroes[1].stress = Some(120);
        let i = input(heroes, true);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        let top = &o.entries[0];
        assert_eq!(top.task.action.kind, "camp_skill");
        assert_eq!(param_str(&top.task.action, "target").as_deref(), Some("b"));
        assert_ne!(param_str(&top.task.action, "hero").as_deref(), Some("b"));
        let ids: Vec<&str> = top
            .task
            .plan
            .steps
            .iter()
            .map(|s| s.clickable.as_str())
            .collect();
        assert_eq!(ids.len(), 3);
        assert!(ids[0].starts_with("camp.hero."));
        assert_eq!(ids[1], "camp.skill.syn_encourage");
        assert_eq!(ids[2], "camp.target.b");
        assert!(!top.needs_confirm);
    }

    #[test]
    fn afflicted_users_lower_the_value_by_the_refusal_chance() {
        let mut heroes = party4(40, 0, &[]);
        heroes[0].skills = Some(vec!["syn_encourage".into()]);
        heroes[1].stress = Some(100);
        let clean = input(heroes.clone(), true);
        let mut sick = clean.clone();
        sick.heroes[0].afflicted = Some(true);
        let mean_of = |i: &CampInput| {
            let o = plan(&world(12, 8), i, &cfg(), &all_legal(i)).unwrap();
            o.plans
                .iter()
                .find(|p| p.tasks == vec![skill_action("a", "syn_encourage", Some("b"))])
                .unwrap()
                .mean_utility
        };
        let (m_clean, m_sick) = (mean_of(&clean), mean_of(&sick));
        assert!(m_sick > 0.0 && m_sick < m_clean);
        assert!(
            (m_sick / m_clean - 0.67).abs() < 0.02,
            "{}",
            m_sick / m_clean
        );
        // No refusal figure: such uses are left out and listed.
        let c = CampConfig {
            afflicted_refusal: None,
            ..cfg()
        };
        // Every use is left out, so the hold is not offered either.
        assert_eq!(
            plan(&world(12, 8), &sick, &c, &all_legal(&sick)),
            Err(Unresolved::Pending("unread camp skills"))
        );
    }

    #[test]
    fn labels_and_confirm_flags_follow_the_action_kind() {
        let skills = ["syn_encourage", "syn_vigil"];
        let i = input(party4(15, 60, &skills), false);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        for e in &o.entries {
            assert_eq!(e.source, "source-plan-rule");
            assert_eq!(SOURCE_LABEL, "source-plan-rule");
            assert!(e.uncalibrated);
            assert_eq!(UNCALIBRATED_LABEL, "uncalibrated");
            let k = e.task.action.typed_kind().unwrap();
            assert_eq!(e.needs_confirm, k.is_irreversible());
        }
        assert!(o.entries.iter().any(|e| e.needs_confirm));
        let meal = o
            .entries
            .iter()
            .find(|e| e.task.action.kind == "meal")
            .unwrap();
        assert!(meal.needs_confirm);
        assert_eq!(meal.task.plan.steps.len(), 1);
        assert!(meal.task.plan.steps[0].clickable.starts_with("camp.meal."));
        for k in ActionKind::ALL {
            assert_eq!(needs_confirm(&Action::new(k.name())), k.is_irreversible());
        }
        assert!(needs_confirm(&Action::new("sneaky")));
        for a in [meal_action("x"), end_action()] {
            assert!(needs_confirm(&a));
        }
        assert!(!needs_confirm(&skill_action("a", "s", None)));
        assert!(!needs_confirm(&camp_action()));
    }

    #[test]
    fn starvation_that_can_kill_is_costed_as_a_death() {
        // A hero at 5 hp: starving would kill (when allowed); the plan set
        // must put no weight on it either way, but the death term shows.
        let mut heroes = party4(30, 10, &[]);
        heroes[0].hp = Some(5);
        let i = input(heroes, false);
        let c = CampConfig {
            rules: CampRules {
                starvation_can_kill: true,
                ..CampRules::default()
            },
            ..cfg()
        };
        let o = plan(&world(12, 8), &i, &c, &all_legal(&i)).unwrap();
        let starve = o
            .plans
            .iter()
            .find(|p| p.tasks == vec![meal_action("syn_starve")]);
        let s = starve.unwrap();
        assert!(s.mean_utility < -2.0, "{}", s.mean_utility);
        assert_eq!(pct(&o, &meal_action("syn_starve")), 0);
    }

    // ---- hold guard: unread skills never end the camp ---------------------

    fn stressed(skills: Option<&[&str]>) -> CampInput {
        let mut heroes = party4(40, 90, &[]);
        for h in &mut heroes {
            h.skills = skills.map(|s| s.iter().map(|x| x.to_string()).collect());
        }
        input(heroes, true)
    }

    #[test]
    fn unread_skill_lists_do_not_offer_the_hold() {
        // Probe: meal eaten, stressed party, every hero's skills unread,
        // end_camp legal: nothing but the irreversible hold was left.
        let i = stressed(None);
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i));
        assert_eq!(o, Err(Unresolved::Pending("unread camp skills")));
    }

    #[test]
    fn class_skills_missing_from_the_table_do_not_offer_the_hold() {
        let i = stressed(Some(&["class_skill_1", "class_skill_2"]));
        let legal = vec![end_action()];
        assert_eq!(
            plan(&world(12, 8), &i, &cfg(), &legal),
            Err(Unresolved::Pending("unread camp skills"))
        );
        // One readable skill still plans, and the hold stays out.
        let j = stressed(Some(&["syn_party_calm", "class_skill_1"]));
        let mut legal = vec![end_action()];
        for h in &j.heroes {
            legal.push(skill_action(&h.id, "syn_party_calm", None));
        }
        let o = plan(&world(12, 8), &j, &cfg(), &legal).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action != end_action()));
        assert_eq!(o.hold_p, 0.0);
    }

    #[test]
    fn skills_with_unread_uses_do_not_offer_the_hold() {
        // Default: no assumed uses, the skill is listed and the hold is out.
        assert_eq!(CampConfig::default().default_uses, None);
        let mut i = stressed(Some(&["syn_party_calm"]));
        i.skills
            .as_mut()
            .unwrap()
            .get_mut("syn_party_calm")
            .unwrap()
            .uses_per_camp = None;
        let o = plan(&world(12, 8), &i, &cfg(), &all_legal(&i));
        assert_eq!(o, Err(Unresolved::Pending("unread camp skills")));
        // A caller's explicit assumption (cap) reads them and plans.
        let c = CampConfig {
            default_uses: Some(1),
            ..cfg()
        };
        let o = plan(&world(12, 8), &i, &c, &all_legal(&i)).unwrap();
        assert!(o.skipped.is_empty());
    }

    #[test]
    fn deliberate_exclusions_do_not_block_the_hold() {
        // A skill above the budget is left out on purpose: not unread.
        let i = stressed(Some(&["syn_party_calm"]));
        let o = plan(&world(3, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        assert_eq!(o.entries[0].task.action, end_action());
        assert_eq!(o.hold_p, 1.0);
        // A forbidden class likewise.
        let mut j = stressed(Some(&["syn_party_calm"]));
        j.skills
            .as_mut()
            .unwrap()
            .get_mut("syn_party_calm")
            .unwrap()
            .forbidden_classes = vec!["syn_class".into()];
        let o = plan(&world(12, 8), &j, &cfg(), &all_legal(&j)).unwrap();
        assert_eq!(o.entries[0].task.action, end_action());
    }

    #[test]
    fn the_search_spends_up_to_14_with_bonfire_and_leper_else_12() {
        let skills = ["syn_party_calm", "syn_vigil", "syn_guard", "syn_patch"];
        let mut i = input(party4(20, 90, &skills), true);
        let spent = |i: &CampInput| {
            let o = plan(&world(14, 8), i, &cfg(), &all_legal(i)).unwrap();
            (
                o.budget,
                o.plans.iter().map(|p| p.points).max().unwrap_or(0),
            )
        };
        let (b, m) = spent(&i);
        assert_eq!(b, 12);
        assert!(m <= 12);
        i.bonfire = Some(true);
        i.heroes[1].class = Some("leper".into());
        let (b, m) = spent(&i);
        assert_eq!(b, 14);
        assert!(m <= 14);
    }

    // ---- search size, determinism, time ----------------------------------

    #[test]
    fn exhaustive_search_is_deterministic_and_the_time_is_recorded() {
        let skills = [
            "syn_encourage",
            "syn_party_calm",
            "syn_patch",
            "syn_vigil",
            "syn_guard",
        ];
        let i = input(party4(20, 70, &skills), false);
        let legal = all_legal(&i);
        let t = std::time::Instant::now();
        let a = plan(&world(12, 8), &i, &cfg(), &legal).unwrap();
        let ms = t.elapsed().as_millis();
        let b = plan(&world(12, 8), &i, &cfg(), &legal).unwrap();
        assert_eq!(a, b);
        eprintln!("camp search: {} plans in {ms} ms (debug build)", a.nodes);
        assert!(a.nodes > 1000, "{}", a.nodes);
        assert!(ms < 20_000);
    }

    #[test]
    fn a_realistic_party_fits_the_default_cap() {
        // 4 heroes x 4 equipped skills, meal pending: 638,735 plans once
        // (above the old 400k cap, 100x the spec's "few thousand").
        let skills = [
            "syn_encourage",
            "syn_party_calm",
            "syn_patch",
            "syn_guard",
            "syn_vigil",
        ];
        let mut i = input(party4(20, 70, &skills), false);
        for d in i.skills.as_mut().unwrap().values_mut() {
            d.uses_per_camp = Some(2);
        }
        let t = std::time::Instant::now();
        let o = plan(&world(14, 8), &i, &cfg(), &all_legal(&i)).unwrap();
        eprintln!(
            "realistic camp: {} plans in {} ms",
            o.nodes,
            t.elapsed().as_millis()
        );
        assert!(o.nodes > 400_000, "{}", o.nodes);
        assert!(o.nodes <= CampConfig::default().max_nodes);
    }

    #[test]
    fn a_search_above_the_node_cap_is_pending_not_truncated() {
        let skills = [
            "syn_encourage",
            "syn_party_calm",
            "syn_patch",
            "syn_vigil",
            "syn_guard",
        ];
        let i = input(party4(20, 70, &skills), false);
        let c = CampConfig {
            max_nodes: 50,
            ..cfg()
        };
        assert_eq!(
            plan(&world(12, 8), &i, &c, &all_legal(&i)),
            Err(Unresolved::Pending("camp search above the node cap"))
        );
    }

    #[test]
    fn bad_config_is_unresolved() {
        let i = input(party4(20, 70, &[]), false);
        let legal = all_legal(&i);
        for c in [
            CampConfig {
                samples: 0,
                ..cfg()
            },
            CampConfig {
                max_candidates: 0,
                ..cfg()
            },
            CampConfig {
                max_nodes: 0,
                ..cfg()
            },
            CampConfig {
                weights: CampWeights {
                    hp: Span { lo: 2.0, hi: 1.0 },
                    ..CampWeights::placeholder()
                },
                ..cfg()
            },
        ] {
            assert_eq!(
                plan(&world(12, 8), &i, &c, &legal),
                Err(Unresolved::BadWeights)
            );
        }
        let mut j = i.clone();
        j.heroes[0].worth = f64::NAN;
        assert_eq!(
            plan(&world(12, 8), &j, &cfg(), &legal),
            Err(Unresolved::BadWeights)
        );
    }

    #[test]
    fn ledger_refuses_an_overspend_and_changes_nothing() {
        let mut l = CampLedger::new(3, 4);
        assert!(l.try_points(2));
        assert!(!l.try_points(2));
        assert_eq!(l.points(), 1);
        assert!(l.try_food(4));
        assert!(!l.try_food(1));
        assert_eq!((l.points(), l.food()), (1, 0));
    }

    #[test]
    fn module_trait_returns_the_same_decision() {
        let i = input(party4(15, 60, &[]), false);
        let legal = all_legal(&i);
        let m = Camp::new(i, cfg());
        let w = world(12, 8);
        let d = m.rank(&w, &legal).unwrap();
        assert_eq!(d, m.rank_labelled(&w, &legal).unwrap().decision);
    }
}
