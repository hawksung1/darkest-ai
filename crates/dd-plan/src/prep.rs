//! `prep` module, rule phase (planner.md 5.2, A3): quest, party, order,
//! trinkets and provisions before embarking.
//!
//! Pure function of [`WorldView`] plus a [`PrepInput`]; no I/O, no click path
//! (a [`ClickPlan`] is data naming registry ids that do not exist yet,
//! planner.md B8). The expedition-simulator scoring (A2) comes later: this is
//! the **rule phase** of planner.md 6.1 step 5. The percent still comes from
//! the shared paired bootstrap ([`dd_core::score::rank_by_paired_utilities`]),
//! with the "rollouts" replaced by draws of the **uncertain rule weights**
//! ([`PrepWeights`], placeholders, [unverified]). Every entry is therefore
//! labelled [`SOURCE_LABEL`] and [`UNCALIBRATED_LABEL`].
//!
//! Flow: filter quests (unread data blocks a quest, rule 3), enumerate legal
//! ordered parties ([`crate::party`]), compute the provisions for each quest
//! length and the wallet ([`crate::provision`]), score candidate plans
//! (quest x party x order + trinkets + provisions), then turn each plan into
//! its **next step** (the first thing not yet done on screen) and sum the
//! probabilities of plans that share that step (planner.md 3.2). The result
//! passes through [`legalize`] (rule 2).
//!
//! Irreversible steps (`provision`, `embark`, as classified by
//! [`dd_core::ActionKind::is_irreversible`]; an unknown kind counts as
//! irreversible) are flagged [`PrepEntry::needs_confirm`] for the ConfirmGate.

use std::collections::BTreeMap;

use dd_core::score::{DEFAULT_RESAMPLES, rank_by_paired_utilities};
use dd_core::{Action, ActionKind};
use dd_data::outofcombat::OocDomain;
use dd_sim::rng::Pcg32;

use crate::campaign::Mode;
use crate::party::{
    HeroExclusion, HeroInfo, PARTY_SIZE_MAX, QuestBlock, QuestInfo, TrinketBook, for_each_ordered,
    hero_eligibility, ordered_count, plan_trinkets,
};
use crate::provision::{
    LengthProfile, LightRules, ProvisionInput, ProvisionPlan, ProvisionPolicy, QuestLength, Shop,
    provision_plan,
};
use crate::{
    ClickPlan, ClickStep, ModuleId, PlanDecision, PlanModule, Resolved, Task, Unresolved,
    WorldView, legalize,
};

/// Data tables this module needs before it can rank anything.
pub const REQUIRED_DATA: &[OocDomain] = &[OocDomain::Campaign, OocDomain::Inventory];

/// Source label of every rule-phase entry (planner.md 6.1 step 5).
pub const SOURCE_LABEL: &str = "source-plan-rule";
/// Badge label of every entry until calibrated against real outcomes.
pub const UNCALIBRATED_LABEL: &str = "uncalibrated";
/// Screen the clicks need (`dd_core::Screen::Prep`).
const SCREEN: &str = "prep";

/// A closed range an uncertain weight is drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// Lower end.
    pub lo: f64,
    /// Upper end.
    pub hi: f64,
}

impl Range {
    fn at(self, unit: f64) -> f64 {
        self.lo + (self.hi - self.lo) * unit
    }
}

/// Uncertain weights of the rule utility. **Placeholders, [unverified]**:
/// they decide nothing about the game, only how the rule terms trade off, and
/// are drawn from these ranges (planner.md 6.1 step 5). Data, not code
/// constants: the caller may replace them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrepWeights {
    /// Quest value.
    pub value: Range,
    /// Rank fit of the party order.
    pub fit: Range,
    /// Stress of the party (subtracted).
    pub stress: Range,
    /// Trinket ratings.
    pub trinket: Range,
    /// Unaffordable provisions (subtracted).
    pub shortfall: Range,
}

impl PrepWeights {
    /// Placeholder ranges [unverified].
    pub fn placeholder() -> Self {
        let r = |lo, hi| Range { lo, hi };
        Self {
            value: r(0.5, 1.5),
            fit: r(0.5, 1.5),
            stress: r(0.2, 1.0),
            trinket: r(0.1, 0.5),
            shortfall: r(0.5, 2.0),
        }
    }

    fn mid(&self) -> [f64; 5] {
        [
            self.value.at(0.5),
            self.fit.at(0.5),
            -self.stress.at(0.5),
            self.trinket.at(0.5),
            -self.shortfall.at(0.5),
        ]
    }

    fn draw(&self, rng: &mut Pcg32) -> [f64; 5] {
        let mut u = || f64::from(rng.next_u32()) / 4_294_967_296.0;
        [
            self.value.at(u()),
            self.fit.at(u()),
            -self.stress.at(u()),
            self.trinket.at(u()),
            -self.shortfall.at(u()),
        ]
    }
}

/// Tuning of the ranking (all deterministic in `seed`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrepConfig {
    /// Uncertain weights.
    pub weights: PrepWeights,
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
    /// Most ordered parties enumerated for one quest; more is refused.
    pub max_orderings: u128,
    /// Gold kept back from provisioning (campaign plan); 0 spends freely.
    pub gold_reserve: u64,
}

impl Default for PrepConfig {
    fn default() -> Self {
        Self {
            weights: PrepWeights::placeholder(),
            samples: 64,
            resamples: DEFAULT_RESAMPLES,
            eps: 0.0,
            seed: 0x5052_4550,
            max_candidates: 40,
            max_orderings: 2_000_000,
            gold_reserve: 0,
        }
    }
}

/// What is selected on the prep screens right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// Quest chosen on the embark map.
    pub quest: Option<String>,
    /// Hero id per party slot (front to back).
    pub party: [Option<String>; PARTY_SIZE_MAX],
    /// Units in the provisioning cart, by item id.
    pub provisions: BTreeMap<String, u32>,
}

/// Everything `prep` reads besides the [`WorldView`]. Every `Option` is
/// "not read" (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrepInput {
    /// The roster.
    pub heroes: Vec<HeroInfo>,
    /// Details of the quests on offer.
    pub quests: Vec<QuestInfo>,
    /// Known trinkets (class restriction and rated effect).
    pub book: TrinketBook,
    /// Trinkets in the stash (ids, one per copy).
    pub trinket_stash: Option<Vec<String>>,
    /// The provisioning shop.
    pub shop: Option<Shop>,
    /// Provisioning policy.
    pub policy: Option<ProvisionPolicy>,
    /// Expedition profile per length.
    pub profiles: Option<BTreeMap<QuestLength, LengthProfile>>,
    /// Current selection on the prep screens.
    pub selection: Option<Selection>,
}

/// One ranked plan (for the log and the tests).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanSummary {
    /// Quest id.
    pub quest: String,
    /// Party hero ids, front to back.
    pub party: Vec<String>,
    /// `(hero, trinket)` equips from the stash.
    pub equips: Vec<(String, String)>,
    /// Provisions for this quest and party size.
    pub provision: ProvisionPlan,
    /// Probability that this plan is the best one.
    pub p: f64,
    /// Mean utility over the weight draws.
    pub mean_utility: f64,
}

/// Per-quest analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestAnalysis {
    /// Quest id.
    pub quest: String,
    /// Why the quest cannot be prepared, if so.
    pub block: Option<QuestBlock>,
    /// Heroes excluded for this quest (id, reason).
    pub excluded: Vec<(String, HeroExclusion)>,
}

/// One entry of the output: the plan entry plus its labels.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepEntry {
    /// The task (action and click plan).
    pub task: Task,
    /// Whole percent.
    pub percent: u32,
    /// Always [`SOURCE_LABEL`] in the rule phase.
    pub source: &'static str,
    /// Always `true` until calibrated ([`UNCALIBRATED_LABEL`]).
    pub uncalibrated: bool,
    /// The step is irreversible: the ConfirmGate must ask.
    pub needs_confirm: bool,
}

/// The decision with its labels and the data behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepOutput {
    /// The legalized decision (percents sum to exactly 100).
    pub decision: PlanDecision,
    /// The same entries with labels and flags, best first.
    pub entries: Vec<PrepEntry>,
    /// Whether trinket choices could be made; `Err` = "n/a" with the reason
    /// (for example "trinket effects unknown"). Then no *fill* equip exists
    /// (nothing is equipped for its rating). An `equip` step can still exist
    /// when the quest requires a trinket class: a required-class trinket is
    /// reserved even when its effect is unknown, because the requirement is a
    /// legality rule, not a rating choice.
    pub trinkets: Resolved<()>,
    /// Candidate plans, best first.
    pub plans: Vec<PlanSummary>,
    /// Per-quest analysis.
    pub quests: Vec<QuestAnalysis>,
}

/// Whether the ConfirmGate must ask before this action. An action whose kind
/// is not a known [`ActionKind`] counts as irreversible (deny by default).
pub fn needs_confirm(action: &Action) -> bool {
    action.typed_kind().is_none_or(ActionKind::is_irreversible)
}

struct Prepared {
    qi: usize,
    value: f64,
    eligible: Vec<usize>,
    k: usize,
    provision: ProvisionPlan,
}

struct Candidate {
    prepared: usize,
    order: Vec<usize>,
    equips: Vec<Vec<String>>,
    terms: [f64; 5],
    mean: f64,
}

fn trinket_status(input: &PrepInput) -> Resolved<()> {
    let stash = input
        .trinket_stash
        .as_ref()
        .ok_or(Unresolved::MissingInput("trinket_stash"))?;
    let any_rated = stash
        .iter()
        .any(|t| input.book.get(t).is_some_and(|f| f.rating.is_some()));
    if stash.is_empty() || any_rated {
        Ok(())
    } else {
        Err(Unresolved::Unsupported("trinket effects unknown"))
    }
}

fn dot(w: &[f64; 5], t: &[f64; 5]) -> f64 {
    w.iter().zip(t).map(|(a, b)| a * b).sum()
}

/// Terms 0..=2 and 4 of a party (the trinket term is added later).
fn base_terms(heroes: &[&HeroInfo], value: f64, shortfall: f64) -> [f64; 5] {
    let k = heroes.len() as f64;
    // Callers pass only heroes that passed `hero_eligibility`, which proves
    // `skill_launch_masks` and `stress` are read; a failure here is a bug.
    let fit: f64 = heroes
        .iter()
        .enumerate()
        .map(|(i, h)| {
            h.rank_fit(i + 1)
                .expect("eligible hero has skill_launch_masks read")
        })
        .sum();
    let stress: f64 = heroes
        .iter()
        .map(|h| f64::from(h.stress.expect("eligible hero has stress read")) / 100.0)
        .sum();
    // Terms carry their sign through the weights, so all are non-negative.
    [value, fit / k, stress / k, 0.0, shortfall]
}

fn prepare_quest(
    world: &WorldView,
    input: &PrepInput,
    config: &PrepConfig,
    qi: usize,
    mode: Option<Mode>,
    analysis: &mut QuestAnalysis,
) -> Result<Prepared, QuestBlock> {
    let q = &input.quests[qi];
    let length = q.length.ok_or(QuestBlock::Unread("quest.length"))?;
    let value = q.value.ok_or(QuestBlock::Unread("quest.value"))?;
    if !value.is_finite() || value < 0.0 {
        // Read, but not a usable worth: a different reason from "unread".
        return Err(QuestBlock::InvalidValue);
    }
    let required = q
        .required_trinket_classes
        .as_ref()
        .ok_or(QuestBlock::Unread("quest.required_trinket_classes"))?;
    if q.bracket.is_none() {
        return Err(QuestBlock::Unread("quest.bracket"));
    }
    if !required.is_empty() && input.trinket_stash.is_none() {
        return Err(QuestBlock::Unread("trinket_stash"));
    }
    let mut eligible = Vec::new();
    for (i, h) in input.heroes.iter().enumerate() {
        match hero_eligibility(h, q) {
            Ok(()) => eligible.push(i),
            Err(e) => analysis.excluded.push((h.id.clone(), e)),
        }
    }
    if eligible.is_empty() {
        return Err(QuestBlock::NoEligibleHero);
    }
    let k = eligible.len().min(PARTY_SIZE_MAX);

    // Provisions (the wallet is checked here, never above it).
    let gold = world.gold.ok_or(QuestBlock::Unread("gold"))?;
    let mode = mode.ok_or(QuestBlock::Unread("mode"))?;
    let shop = input.shop.as_ref().ok_or(QuestBlock::Unread("shop"))?;
    let policy = input.policy.as_ref().ok_or(QuestBlock::Unread("policy"))?;
    let profiles = input
        .profiles
        .as_ref()
        .ok_or(QuestBlock::Unread("provision.profile"))?;
    let profile = profiles
        .get(&length)
        .ok_or(QuestBlock::Unread("provision.profile"))?;
    let selection = input
        .selection
        .as_ref()
        .ok_or(QuestBlock::Unread("selection"))?;
    let provision = provision_plan(&ProvisionInput {
        length,
        party_size: k as u32,
        light: LightRules::for_mode(mode),
        profile,
        policy,
        shop,
        current: &selection.provisions,
        budget: gold.saturating_sub(config.gold_reserve),
    })
    .map_err(|e| match e {
        Unresolved::MissingInput(n) => QuestBlock::Unread(n),
        _ => QuestBlock::Unread("provision"),
    })?;
    Ok(Prepared {
        qi,
        value,
        eligible,
        k,
        provision,
    })
}

/// Top `n` ordered legal parties of one quest by the mean-weight utility
/// (terms without trinkets). Ties keep enumeration order.
fn top_parties(
    input: &PrepInput,
    p: &Prepared,
    mean_w: &[f64; 5],
    n: usize,
    required: &[String],
    stash: &[String],
) -> Vec<(f64, Vec<usize>)> {
    let shortfall = p.provision.shortfall_fraction();
    let mut best: Vec<(f64, Vec<usize>)> = Vec::new();
    for_each_ordered(p.eligible.len(), p.k, &mut |sel| {
        let order: Vec<usize> = sel.iter().map(|&i| p.eligible[i]).collect();
        let party: Vec<&HeroInfo> = order.iter().map(|&i| &input.heroes[i]).collect();
        if !required.is_empty()
            && plan_trinkets(&party, required, &input.book, stash, false).is_none()
        {
            return;
        }
        let s = dot(mean_w, &base_terms(&party, p.value, shortfall));
        if best.len() == n && best.last().is_some_and(|l| s <= l.0) {
            return;
        }
        let pos = best.partition_point(|b| b.0 >= s);
        best.insert(pos, (s, order));
        best.truncate(n);
    });
    best
}

fn same_action(a: &Action, b: &Action) -> bool {
    a == b
}

/// The first step of the plan not yet done on screen (planner.md 3.2).
///
/// `None` = n/a: the plan cannot be advanced safely. That is the case when
/// the plan is done except that a party slot outside the plan (index at or
/// above the party size) is still occupied, or a planned slot holds another
/// hero. There is no "clear slot" action kind, so no click is proposed and,
/// above all, no irreversible `embark` (it would take the wrong party).
fn next_action(
    c: &Candidate,
    prepared: &[Prepared],
    input: &PrepInput,
    sel: &Selection,
) -> Option<Action> {
    let p = &prepared[c.prepared];
    let quest = &input.quests[p.qi];
    if sel.quest.as_deref() != Some(quest.id.as_str()) {
        return Some(Action::new(ActionKind::ChooseQuest.name()).with("quest", quest.id.as_str()));
    }
    for (slot, &hi) in c.order.iter().enumerate() {
        let hero = &input.heroes[hi];
        if sel.party[slot].as_deref() != Some(hero.id.as_str()) {
            return Some(
                Action::new(ActionKind::SetParty.name())
                    .with("hero", hero.id.as_str())
                    .with("slot", slot as i64 + 1),
            );
        }
    }
    for (slot, &hi) in c.order.iter().enumerate() {
        if let Some(t) = c.equips[slot].first() {
            return Some(
                Action::new(ActionKind::Equip.name())
                    .with("hero", input.heroes[hi].id.as_str())
                    .with("trinket", t.as_str()),
            );
        }
    }
    for l in &p.provision.lines {
        if l.buy > 0 {
            return Some(
                Action::new(ActionKind::Provision.name())
                    .with("item", l.item.as_str())
                    .with("count", i64::from(l.buy)),
            );
        }
    }
    // Embark takes the party as it stands: every slot must be exactly the
    // planned hero, and every slot beyond the plan must be empty.
    for (slot, have) in sel.party.iter().enumerate() {
        let want = c.order.get(slot).map(|&hi| input.heroes[hi].id.as_str());
        if have.as_deref() != want {
            return None;
        }
    }
    Some(Action::new(ActionKind::Embark.name()))
}

/// Sums the weights of plans that share the same next step (planner.md 3.2);
/// plans without a step (`None`) are dropped. Order: first appearance.
fn aggregate_steps(items: impl IntoIterator<Item = (Option<Action>, f64)>) -> Vec<(Action, f64)> {
    let mut steps: Vec<(Action, f64)> = Vec::new();
    for (a, p) in items {
        let Some(a) = a else { continue };
        match steps.iter_mut().find(|(s, _)| same_action(s, &a)) {
            Some((_, w)) => *w += p,
            None => steps.push((a, p)),
        }
    }
    steps
}

/// The class a `RequirementUnmet` names: the first required class that no
/// eligible hero plus the stash can field on its own; when each can be
/// fielded alone (the classes compete for slots or party seats), the first
/// required class.
fn unfieldable_class(
    input: &PrepInput,
    eligible: &[usize],
    required: &[String],
    stash: &[String],
) -> String {
    let all: Vec<&HeroInfo> = eligible.iter().map(|&i| &input.heroes[i]).collect();
    required
        .iter()
        .find(|c| {
            plan_trinkets(&all, std::slice::from_ref(*c), &input.book, stash, false).is_none()
        })
        .or_else(|| required.first())
        .cloned()
        .expect("no eligible party implies a non-empty requirement list")
}

fn step(clickable: String) -> ClickStep {
    ClickStep {
        clickable,
        requires_screen: SCREEN.to_string(),
    }
}

/// The click plan of one step: registry ids by name only, never coordinates.
/// The ids are proposals until the prep screens are measured (planner.md B8);
/// until then they are `verified: false` and nothing is clicked.
fn click_plan(action: &Action) -> ClickPlan {
    use dd_core::ParamValue as P;
    let s = |k: &str| match action.params.get(k) {
        Some(P::Str(v)) => v.clone(),
        _ => String::new(),
    };
    let n = |k: &str| match action.params.get(k) {
        Some(P::Int(v)) => *v,
        _ => 0,
    };
    let steps = match action.typed_kind() {
        Some(ActionKind::ChooseQuest) => vec![step(format!("prep.quest.{}", s("quest")))],
        Some(ActionKind::SetParty) => vec![
            step(format!("prep.party.pick.{}", s("hero"))),
            step(format!("prep.party.slot.{}", n("slot"))),
        ],
        Some(ActionKind::Equip) => vec![
            step(format!("prep.trinket.pick.{}", s("trinket"))),
            step(format!("prep.trinket.hero.{}", s("hero"))),
        ],
        Some(ActionKind::Provision) => (0..n("count").max(0))
            .map(|_| step(format!("prep.provision.buy.{}", s("item"))))
            .collect(),
        Some(ActionKind::Embark) => vec![step("prep.embark".to_string())],
        _ => Vec::new(),
    };
    ClickPlan { steps }
}

/// The rule-phase prep decision.
///
/// Errors (all "n/a", no click): a missing world field or data table, an
/// unread `selection`, and [`Unresolved::NoLegalAction`] when no quest can be
/// prepared or `legal` holds none of the planned steps. A quest whose own
/// data are unread is skipped and listed in [`PrepOutput::quests`].
pub fn plan(
    world: &WorldView,
    input: &PrepInput,
    config: &PrepConfig,
    legal: &[Action],
) -> Resolved<PrepOutput> {
    let offered = world
        .quests_on_offer
        .as_ref()
        .ok_or(Unresolved::MissingInput("quests_on_offer"))?;
    let roster = world
        .roster_size
        .ok_or(Unresolved::MissingInput("roster_size"))?;
    world.gold.ok_or(Unresolved::MissingInput("gold"))?;
    let loaded = world
        .data_loaded
        .as_ref()
        .ok_or(Unresolved::MissingInput("data_loaded"))?;
    if let Some(d) = REQUIRED_DATA.iter().find(|d| !loaded.contains(d)) {
        return Err(Unresolved::MissingData(*d));
    }
    let selection = input
        .selection
        .as_ref()
        .ok_or(Unresolved::MissingInput("selection"))?;
    if roster as usize != input.heroes.len() {
        // Two sources disagree: no decision (planner.md 3.1).
        return Err(Unresolved::Pending(
            "roster_size and the hero list disagree",
        ));
    }
    if config.samples == 0 || config.max_candidates == 0 {
        return Err(Unresolved::BadWeights);
    }

    let trinkets = trinket_status(input);
    let stash: &[String] = input.trinket_stash.as_deref().unwrap_or(&[]);
    let mean_w = config.weights.mid();

    let mut quests_out = Vec::new();
    let mut prepared: Vec<Prepared> = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    for (qi, q) in input.quests.iter().enumerate() {
        if !offered.contains(&q.id) {
            continue;
        }
        let mut analysis = QuestAnalysis {
            quest: q.id.clone(),
            block: None,
            excluded: Vec::new(),
        };
        match prepare_quest(world, input, config, qi, world.mode, &mut analysis) {
            Err(b) => analysis.block = Some(b),
            Ok(p) => {
                let required: &[String] = q.required_trinket_classes.as_deref().unwrap_or(&[]);
                if ordered_count(p.eligible.len(), p.k) > config.max_orderings {
                    analysis.block = Some(QuestBlock::SpaceTooLarge);
                } else {
                    let tops =
                        top_parties(input, &p, &mean_w, config.max_candidates, required, stash);
                    if tops.is_empty() {
                        analysis.block = Some(QuestBlock::RequirementUnmet(unfieldable_class(
                            input,
                            &p.eligible,
                            required,
                            stash,
                        )));
                    } else {
                        let shortfall = p.provision.shortfall_fraction();
                        for (_, order) in tops {
                            let party: Vec<&HeroInfo> =
                                order.iter().map(|&i| &input.heroes[i]).collect();
                            let tp = plan_trinkets(
                                &party,
                                required,
                                &input.book,
                                stash,
                                trinkets.is_ok(),
                            );
                            let Some(tp) = tp else { continue };
                            let mut terms = base_terms(&party, p.value, shortfall);
                            terms[3] = tp.rating / party.len() as f64;
                            candidates.push(Candidate {
                                prepared: prepared.len(),
                                order,
                                equips: tp.equips,
                                mean: dot(&mean_w, &terms),
                                terms,
                            });
                        }
                        prepared.push(p);
                    }
                }
            }
        }
        quests_out.push(analysis);
    }
    if candidates.is_empty() {
        let unread = quests_out.iter().find_map(|a| match a.block {
            Some(QuestBlock::Unread(n)) => Some(n),
            _ => None,
        });
        // No quest field was unread: a hero left out for an unread field
        // (level, stress, class...) is still the named reason the party
        // cannot be chosen (rule 3), not an anonymous "no legal action".
        let unread = unread.or_else(|| {
            quests_out
                .iter()
                .flat_map(|a| &a.excluded)
                .find_map(|(_, e)| match e {
                    HeroExclusion::Unread(n) => Some(*n),
                    _ => None,
                })
        });
        return Err(unread.map_or(Unresolved::NoLegalAction, Unresolved::MissingInput));
    }
    // Stable sort: equal means keep enumeration order.
    candidates.sort_by(|a, b| b.mean.total_cmp(&a.mean));
    candidates.truncate(config.max_candidates);

    // Paired draws: utility[plan][k] under weight draw k.
    let draws: Vec<[f64; 5]> = (0..config.samples)
        .map(|k| {
            config
                .weights
                .draw(&mut Pcg32::new(config.seed, u64::from(k)))
        })
        .collect();
    let utils: Vec<Vec<f64>> = candidates
        .iter()
        .map(|c| draws.iter().map(|w| dot(w, &c.terms)).collect())
        .collect();
    let ranking = rank_by_paired_utilities(&utils, config.eps, config.resamples, config.seed)
        .ok_or(Unresolved::BadWeights)?;

    // Steps shared by several plans add their probabilities (planner.md 3.2).
    // A plan with no safe next step is left out (the rest renormalise).
    let steps = aggregate_steps(
        candidates
            .iter()
            .zip(&ranking.p)
            .map(|(c, p)| (next_action(c, &prepared, input, selection), *p)),
    );
    let total: f64 = steps.iter().map(|(_, w)| *w).sum();
    if total.is_nan() || total <= 0.0 {
        return Err(Unresolved::Pending(
            "a party slot holds a hero outside the plan and there is no clear-slot action",
        ));
    }
    let tasks: Vec<(Task, f64)> = steps
        .into_iter()
        .map(|(action, w)| {
            let plan = click_plan(&action);
            (
                Task {
                    module: ModuleId::Prep,
                    action,
                    plan,
                },
                w,
            )
        })
        .collect();
    let decision = legalize(PlanDecision::from_weights(tasks)?, legal)?;

    let entries = decision
        .entries()
        .iter()
        .map(|e| PrepEntry {
            task: e.task.clone(),
            percent: e.percent,
            source: SOURCE_LABEL,
            uncalibrated: true,
            needs_confirm: needs_confirm(&e.task.action),
        })
        .collect();
    let mut plans: Vec<PlanSummary> = candidates
        .iter()
        .zip(&ranking.p)
        .zip(&ranking.mean)
        .map(|((c, p), mean)| {
            let pr = &prepared[c.prepared];
            PlanSummary {
                quest: input.quests[pr.qi].id.clone(),
                party: c
                    .order
                    .iter()
                    .map(|&i| input.heroes[i].id.clone())
                    .collect(),
                equips: c
                    .order
                    .iter()
                    .zip(&c.equips)
                    .flat_map(|(&i, ts)| {
                        ts.iter()
                            .map(move |t| (input.heroes[i].id.clone(), t.clone()))
                    })
                    .collect(),
                provision: pr.provision.clone(),
                p: *p,
                mean_utility: *mean,
            }
        })
        .collect();
    plans.sort_by(|a, b| b.p.total_cmp(&a.p));
    Ok(PrepOutput {
        decision,
        entries,
        trinkets,
        plans,
        quests: quests_out,
    })
}

/// The `prep` module. Holds its input snapshot; `None` = nothing read yet.
#[derive(Debug, Clone, Default)]
pub struct Prep {
    /// What the prep screens and the roster showed.
    pub input: Option<PrepInput>,
    /// Ranking configuration.
    pub config: PrepConfig,
}

impl Prep {
    /// A module over one input snapshot.
    pub fn new(input: PrepInput, config: PrepConfig) -> Self {
        Self {
            input: Some(input),
            config,
        }
    }

    /// The labelled output (the trait method returns only the decision).
    pub fn rank_labelled(&self, world: &WorldView, legal: &[Action]) -> Resolved<PrepOutput> {
        let input = self
            .input
            .as_ref()
            .ok_or(Unresolved::MissingInput("prep_input"))?;
        plan(world, input, &self.config, legal)
    }
}

impl PlanModule for Prep {
    fn id(&self) -> ModuleId {
        ModuleId::Prep
    }

    fn rank(&self, world: &WorldView, legal: &[Action]) -> Resolved<PlanDecision> {
        self.rank_labelled(world, legal).map(|o| o.decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::party::fixtures::{hero, quest};
    use crate::party::{TrinketFact, party_is_legal};
    use crate::provision::fixtures::{policy, profiles, shop};

    fn world(gold: u64, roster: u32, quests: &[&str]) -> WorldView {
        WorldView {
            mode: Some(Mode::Stygian),
            gold: Some(gold),
            roster_size: Some(roster),
            quests_on_offer: Some(quests.iter().map(|s| s.to_string()).collect()),
            data_loaded: Some(REQUIRED_DATA.iter().copied().collect()),
            ..WorldView::default()
        }
    }

    fn base_input() -> PrepInput {
        let mut book = TrinketBook::new();
        book.insert(
            "ring".into(),
            TrinketFact {
                classes: vec![],
                rating: Some(1.0),
            },
        );
        PrepInput {
            heroes: vec![
                hero("a", "crusader", 3, 10, &[0b0011, 0b0011, 0b1100, 0b1100]),
                hero("b", "vestal", 3, 20, &[0b1100, 0b1100, 0b1100, 0b0110]),
                hero("c", "highwayman", 3, 0, &[0b0011, 0b0111, 0b0001, 0b0011]),
                hero(
                    "d",
                    "plague_doctor",
                    4,
                    30,
                    &[0b1100, 0b1000, 0b1110, 0b1100],
                ),
                hero("e", "leper", 3, 40, &[0b0001, 0b0011, 0b0010, 0b0001]),
            ],
            quests: vec![quest("q1", 3, 4), quest("q2", 3, 4)],
            book,
            trinket_stash: Some(vec!["ring".into()]),
            shop: Some(shop()),
            policy: Some(policy()),
            profiles: Some(profiles()),
            selection: Some(Selection::default()),
        }
    }

    fn legal_for(input: &PrepInput) -> Vec<Action> {
        let mut v = Vec::new();
        for q in &input.quests {
            v.push(Action::new("choose_quest").with("quest", q.id.as_str()));
        }
        v
    }

    fn run(w: &WorldView, i: &PrepInput, legal: &[Action]) -> Resolved<PrepOutput> {
        plan(w, i, &PrepConfig::default(), legal)
    }

    #[test]
    fn gate_never_guesses() {
        let i = base_input();
        let mut w = WorldView::default();
        let l = legal_for(&i);
        assert_eq!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingInput("quests_on_offer")
        );
        w.quests_on_offer = Some(vec!["q1".into()]);
        assert_eq!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingInput("roster_size")
        );
        w.roster_size = Some(5);
        assert_eq!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingInput("gold")
        );
        w.gold = Some(1000);
        assert_eq!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingInput("data_loaded")
        );
        w.data_loaded = Some(Default::default());
        assert!(matches!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingData(_)
        ));
        w.data_loaded = Some(REQUIRED_DATA.iter().copied().collect());
        // mode unread: provisioning is unknown, so the quest is blocked.
        assert_eq!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::MissingInput("mode")
        );
        w.mode = Some(Mode::Stygian);
        assert!(run(&w, &i, &l).is_ok());
        let mut no_sel = i.clone();
        no_sel.selection = None;
        assert_eq!(
            run(&w, &no_sel, &l).unwrap_err(),
            Unresolved::MissingInput("selection")
        );
        w.roster_size = Some(9);
        assert!(matches!(
            run(&w, &i, &l).unwrap_err(),
            Unresolved::Pending(_)
        ));
        // Module without input.
        assert_eq!(
            Prep::default().rank(&w, &l).unwrap_err(),
            Unresolved::MissingInput("prep_input")
        );
    }

    #[test]
    fn output_is_labelled_whole_percents_and_legal() {
        let i = base_input();
        let w = world(2000, 5, &["q1", "q2"]);
        let l = legal_for(&i);
        let o = run(&w, &i, &l).unwrap();
        assert_eq!(o.decision.total_percent(), 100);
        assert_eq!(o.entries.iter().map(|e| e.percent).sum::<u32>(), 100);
        for e in &o.entries {
            assert_eq!(e.source, "source-plan-rule");
            assert!(e.uncalibrated);
            assert!(l.contains(&e.task.action));
            assert!(!e.needs_confirm, "choose_quest is reversible");
            assert_eq!(e.task.module, ModuleId::Prep);
            assert!(e.task.plan.next().is_some());
        }
        let m = o.decision.next_click_percents();
        assert_eq!(m.values().sum::<u32>(), 100);
        // The same through the trait.
        let p = Prep::new(i, PrepConfig::default());
        assert_eq!(p.rank(&w, &l).unwrap(), o.decision);
    }

    #[test]
    fn legalize_is_applied_and_empty_legal_is_na() {
        let i = base_input();
        let w = world(2000, 5, &["q1", "q2"]);
        assert_eq!(run(&w, &i, &[]).unwrap_err(), Unresolved::NoLegalAction);
        let only_q2 = [Action::new("choose_quest").with("quest", "q2")];
        let o = run(&w, &i, &only_q2).unwrap();
        assert_eq!(o.entries.len(), 1);
        assert_eq!(o.entries[0].percent, 100);
    }

    #[test]
    fn treatment_overbracket_and_unread_heroes_are_in_no_plan() {
        let mut i = base_input();
        i.heroes[0].in_treatment = Some(true); // a
        i.heroes[1].level = Some(6); // b over bracket 3..=4
        i.heroes[2].stress = None; // c unread
        let w = world(2000, 5, &["q1"]);
        let o = run(&w, &i, &legal_for(&i)).unwrap();
        for p in &o.plans {
            assert_eq!(p.party.len(), 2, "only d and e are eligible");
            for banned in ["a", "b", "c"] {
                assert!(!p.party.iter().any(|h| h == banned));
            }
        }
        let a = &o.quests[0];
        assert!(
            a.excluded
                .contains(&("a".into(), HeroExclusion::InTreatment))
        );
        assert!(
            a.excluded
                .iter()
                .any(|(h, e)| h == "b"
                    && matches!(e, HeroExclusion::OverBracket { level: 6, max: 4 }))
        );
        assert!(
            a.excluded
                .contains(&("c".into(), HeroExclusion::Unread("hero.stress")))
        );
    }

    #[test]
    fn nobody_eligible_means_the_quest_is_blocked() {
        let mut i = base_input();
        for h in &mut i.heroes {
            h.in_treatment = Some(true);
        }
        let w = world(2000, 5, &["q1"]);
        assert_eq!(
            run(&w, &i, &legal_for(&i)).unwrap_err(),
            Unresolved::NoLegalAction
        );
    }

    #[test]
    fn nobody_eligible_because_of_an_unread_field_names_the_field() {
        let mut i = base_input();
        for h in &mut i.heroes {
            h.level = None;
        }
        let w = world(2000, 5, &["q1"]);
        assert_eq!(
            run(&w, &i, &legal_for(&i)).unwrap_err(),
            Unresolved::MissingInput("hero.level")
        );
    }

    #[test]
    fn required_trinket_class_is_enforced_in_every_plan() {
        let mut i = base_input();
        i.quests[0].required_trinket_classes = Some(vec!["crusader".into()]);
        i.book.insert(
            "crusader_charm".into(),
            TrinketFact {
                classes: vec!["crusader".into()],
                rating: Some(2.0),
            },
        );
        let w = world(2000, 5, &["q1"]);
        // No charm in the stash: no legal party for q1.
        assert_eq!(
            run(&w, &i, &legal_for(&i)).unwrap_err(),
            Unresolved::NoLegalAction
        );
        i.trinket_stash = Some(vec!["crusader_charm".into(), "ring".into()]);
        let o = run(&w, &i, &legal_for(&i)).unwrap();
        for p in &o.plans {
            assert!(p.party.iter().any(|h| h == "a"), "the crusader must go");
            assert!(p.equips.contains(&("a".into(), "crusader_charm".into())));
            let party: Vec<&HeroInfo> = p
                .party
                .iter()
                .map(|id| i.heroes.iter().find(|h| &h.id == id).unwrap())
                .collect();
            assert_eq!(
                party_is_legal(
                    &party,
                    &i.quests[0],
                    &i.book,
                    i.trinket_stash.as_deref().unwrap()
                ),
                Ok(())
            );
        }
        // Unread requirement blocks the quest instead of passing it.
        i.quests[0].required_trinket_classes = None;
        assert_eq!(
            run(&w, &i, &legal_for(&i)).unwrap_err(),
            Unresolved::MissingInput("quest.required_trinket_classes")
        );
    }

    #[test]
    fn unknown_trinket_effects_are_na_and_never_equipped() {
        let mut i = base_input();
        i.book.get_mut("ring").unwrap().rating = None;
        let w = world(2000, 5, &["q1"]);
        let mut sel = Selection {
            quest: Some("q1".into()),
            ..Selection::default()
        };
        let o0 = run(&w, &i, &legal_for(&i)).unwrap();
        assert_eq!(
            o0.trinkets,
            Err(Unresolved::Unsupported("trinket effects unknown"))
        );
        // Party already selected: the next step is provisioning, never an
        // equip, even though an equip action is legal.
        let best = &o0.plans[0];
        sel.party = [0, 1, 2, 3].map(|s| best.party.get(s).cloned());
        i.selection = Some(sel);
        let o = run(&w, &i, &all_actions(&i, &w)).unwrap();
        assert!(o.entries.iter().all(|e| e.task.action.kind != "equip"));
        assert!(o.plans.iter().all(|p| p.equips.is_empty()));
        // Stash unread is a different n/a.
        i.trinket_stash = None;
        let o = run(&w, &i, &all_actions(&i, &w)).unwrap();
        assert_eq!(o.trinkets, Err(Unresolved::MissingInput("trinket_stash")));
        assert!(o.plans.iter().all(|p| p.equips.is_empty()));
    }

    #[test]
    fn steps_follow_the_screen_state_and_flag_irreversible_ones() {
        let mut i = base_input();
        i.quests.truncate(1);
        let w = world(5000, 5, &["q1"]);
        let first = |i: &PrepInput| {
            // Wide-open legal list: everything the plan may ask for.
            let o = plan(&w, i, &PrepConfig::default(), &all_actions(i, &w)).unwrap();
            o.entries[0].clone()
        };
        let e = first(&i);
        assert_eq!(e.task.action.kind, "choose_quest");
        assert!(!e.needs_confirm);

        let best = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w))
            .unwrap()
            .plans[0]
            .clone();
        let mut sel = Selection {
            quest: Some("q1".into()),
            ..Selection::default()
        };
        i.selection = Some(sel.clone());
        let e = first(&i);
        assert_eq!(e.task.action.kind, "set_party");
        assert!(!e.needs_confirm);

        sel.party = [0, 1, 2, 3].map(|s| best.party.get(s).cloned());
        i.selection = Some(sel.clone());
        let e = first(&i);
        assert_eq!(e.task.action.kind, "equip");
        assert!(!e.needs_confirm);

        // Equip done (the stash and the hero update on the next snapshot).
        i.trinket_stash = Some(vec![]);
        let e = first(&i);
        assert_eq!(e.task.action.kind, "provision");
        assert!(e.needs_confirm, "provision spends gold");
        assert!(e.task.plan.steps.len() > 1, "one click per unit");
        assert!(
            e.task
                .plan
                .steps
                .iter()
                .all(|s| s.requires_screen == "prep")
        );

        // Everything bought: embark, irreversible.
        let p = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w))
            .unwrap()
            .plans[0]
            .clone();
        for l in &p.provision.lines {
            sel.provisions.insert(l.item.clone(), l.want);
        }
        i.selection = Some(sel);
        let e = first(&i);
        assert_eq!(e.task.action.kind, "embark");
        assert!(e.needs_confirm);
    }

    /// Every action the planner might emit, as the "legal" list (the screen
    /// reader supplies the real one).
    fn all_actions(i: &PrepInput, _w: &WorldView) -> Vec<Action> {
        let mut v = vec![Action::new("embark")];
        for q in &i.quests {
            v.push(Action::new("choose_quest").with("quest", q.id.as_str()));
        }
        for h in &i.heroes {
            for slot in 1..=4i64 {
                v.push(
                    Action::new("set_party")
                        .with("hero", h.id.as_str())
                        .with("slot", slot),
                );
            }
            for t in i.trinket_stash.iter().flatten() {
                v.push(
                    Action::new("equip")
                        .with("hero", h.id.as_str())
                        .with("trinket", t.as_str()),
                );
            }
        }
        for n in 0..=100i64 {
            for item in ["torch", "food", "shovel"] {
                v.push(Action::new("provision").with("item", item).with("count", n));
            }
        }
        v
    }

    #[test]
    fn wallet_is_never_exceeded_and_poverty_changes_the_choice() {
        let mut i = base_input();
        // q1 is worth slightly more but is long and costly; q2 is short.
        i.quests[0].value = Some(1.2);
        i.quests[0].length = Some(QuestLength::Long);
        i.quests[1].value = Some(1.0);
        i.quests[1].length = Some(QuestLength::Short);
        let l = all_actions(&i, &world(0, 5, &["q1", "q2"]));
        // Rich: the greedy "highest value" quest wins.
        let rich = run(&world(100_000, 5, &["q1", "q2"]), &i, &l).unwrap();
        assert_eq!(rich.plans[0].quest, "q1");
        // Poor: q1's provisions are unaffordable, the short quest wins.
        let poor = run(&world(30, 5, &["q1", "q2"]), &i, &l).unwrap();
        assert_eq!(poor.plans[0].quest, "q2");
        for o in [&rich, &poor] {
            for p in &o.plans {
                assert!(p.provision.total_cost <= p.provision.budget);
            }
        }
        for p in &poor.plans {
            assert!(p.provision.total_cost <= 30);
        }
    }

    #[test]
    fn provision_counts_exist_for_every_length() {
        for len in QuestLength::ALL {
            let mut i = base_input();
            i.quests[0].length = Some(len);
            let o = run(&world(5000, 5, &["q1"]), &i, &legal_for(&i)).unwrap();
            assert_eq!(o.plans[0].provision.length, len);
            assert!(o.plans[0].provision.total_cost <= 5000);
        }
    }

    #[test]
    fn unread_quest_data_blocks_only_that_quest() {
        let mut i = base_input();
        i.quests[0].value = None;
        let o = run(&world(2000, 5, &["q1", "q2"]), &i, &legal_for(&i)).unwrap();
        assert!(o.plans.iter().all(|p| p.quest == "q2"));
        assert_eq!(o.quests[0].block, Some(QuestBlock::Unread("quest.value")));
    }

    #[test]
    fn decision_is_deterministic() {
        let i = base_input();
        let w = world(2000, 5, &["q1", "q2"]);
        let l = legal_for(&i);
        assert_eq!(run(&w, &i, &l).unwrap(), run(&w, &i, &l).unwrap());
    }

    #[test]
    fn needs_confirm_matches_the_core_classification() {
        for k in ActionKind::ALL {
            assert_eq!(needs_confirm(&Action::new(k.name())), k.is_irreversible());
        }
        assert!(needs_confirm(&Action::new("teleport")));
    }

    /// Everything but the party is done: quest chosen, party as given.
    fn state_with_party(i: &mut PrepInput, party: [Option<&str>; 4]) {
        i.selection = Some(Selection {
            quest: Some("q1".into()),
            party: party.map(|h| h.map(String::from)),
            ..Selection::default()
        });
    }

    #[test]
    fn embark_is_never_proposed_while_a_slot_outside_the_plan_is_occupied() {
        // Only two heroes are eligible (d, e); a (level 1, under bracket 3..=4)
        // is left in slot 3 from an earlier attempt.
        let mut i = base_input();
        i.quests.truncate(1);
        i.heroes[0].level = Some(1);
        for h in &mut i.heroes[1..3] {
            h.in_treatment = Some(true);
        }
        let w = world(100_000, 5, &["q1"]);
        let first = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w)).unwrap();
        let best = first.plans[0].party.clone();
        assert_eq!(best.len(), 2);
        // Provisions already in the cart, so only embark would be left.
        let mut provisions = BTreeMap::new();
        for l in &first.plans[0].provision.lines {
            provisions.insert(l.item.clone(), l.want);
        }
        i.trinket_stash = Some(vec![]);
        state_with_party(&mut i, [Some(&best[0]), Some(&best[1]), Some("a"), None]);
        i.selection.as_mut().unwrap().provisions = provisions.clone();
        let r = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w));
        match r {
            Ok(o) => assert!(o.entries.iter().all(|e| e.task.action.kind != "embark")),
            Err(e) => assert!(matches!(e, Unresolved::Pending(_)), "{e:?}"),
        }
        // Slot cleaned: embark is the step.
        state_with_party(&mut i, [Some(&best[0]), Some(&best[1]), None, None]);
        i.selection.as_mut().unwrap().provisions = provisions;
        let o = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w)).unwrap();
        assert_eq!(o.entries[0].task.action.kind, "embark");
    }

    #[test]
    fn a_planned_slot_holding_another_hero_is_never_embarked() {
        // d and e are the only eligible heroes; slot 2 holds the ineligible a
        // instead of the planned hero.
        let mut i = base_input();
        i.quests.truncate(1);
        i.heroes[0].level = Some(1);
        for h in &mut i.heroes[1..3] {
            h.in_treatment = Some(true);
        }
        let w = world(100_000, 5, &["q1"]);
        let best = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w))
            .unwrap()
            .plans[0]
            .clone();
        let mut provisions = BTreeMap::new();
        for l in &best.provision.lines {
            provisions.insert(l.item.clone(), l.want);
        }
        i.trinket_stash = Some(vec![]);
        state_with_party(&mut i, [Some(&best.party[0]), Some("a"), None, None]);
        i.selection.as_mut().unwrap().provisions = provisions;
        match plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w)) {
            Ok(o) => assert!(o.entries.iter().all(|e| e.task.action.kind != "embark")),
            Err(e) => assert!(matches!(e, Unresolved::Pending(_)), "{e:?}"),
        }
    }

    #[test]
    fn aggregation_sums_shared_next_steps_exactly() {
        let a = Action::new("set_party")
            .with("hero", "x")
            .with("slot", 1i64);
        let b = Action::new("set_party")
            .with("hero", "y")
            .with("slot", 1i64);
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
    fn entry_weights_are_the_sum_of_plan_probabilities_per_first_step() {
        // Quest chosen, no party yet: the next step of a plan is
        // set_party(its front hero, slot 1); parties share it by front hero.
        let mut i = base_input();
        i.quests.truncate(1);
        state_with_party(&mut i, [None; 4]);
        let w = world(5000, 5, &["q1"]);
        let o = plan(&w, &i, &PrepConfig::default(), &all_actions(&i, &w)).unwrap();
        let mut by_front: BTreeMap<String, f64> = BTreeMap::new();
        for p in &o.plans {
            *by_front.entry(p.party[0].clone()).or_default() += p.p;
        }
        assert!(
            by_front.len() < o.plans.len(),
            "the hand case needs parties sharing the first step"
        );
        assert_eq!(o.entries.len(), by_front.len());
        for e in &o.entries {
            let hero = match e.task.action.params.get("hero") {
                Some(dd_core::ParamValue::Str(h)) => h.clone(),
                other => panic!("no hero param: {other:?}"),
            };
            let expect = 100.0 * by_front[&hero];
            // Largest-remainder rounding moves an entry by less than 1.
            assert!(
                (f64::from(e.percent) - expect).abs() < 1.0,
                "{hero}: {} vs {expect}",
                e.percent
            );
        }
        // next_click_percents is the per-click sum of the entry percents.
        let mut expect: BTreeMap<&str, u32> = BTreeMap::new();
        for e in &o.entries {
            *expect
                .entry(e.task.plan.next().unwrap().clickable.as_str())
                .or_insert(0) += e.percent;
        }
        assert_eq!(o.decision.next_click_percents(), expect);
    }

    #[test]
    fn negative_or_nan_quest_value_has_its_own_reason() {
        for v in [-1.0, f64::NAN, f64::INFINITY] {
            let mut i = base_input();
            i.quests[0].value = Some(v);
            let o = run(&world(2000, 5, &["q1", "q2"]), &i, &legal_for(&i)).unwrap();
            assert_eq!(o.quests[0].block, Some(QuestBlock::InvalidValue));
        }
    }

    #[test]
    fn unmet_requirement_names_the_class_that_failed() {
        let mut i = base_input();
        i.book.insert(
            "crusader_charm".into(),
            TrinketFact {
                classes: vec!["crusader".into()],
                rating: Some(2.0),
            },
        );
        // The crusader has a charm available; the vestal does not.
        i.trinket_stash = Some(vec!["crusader_charm".into()]);
        i.quests[0].required_trinket_classes = Some(vec!["crusader".into(), "vestal".into()]);
        let o = run(&world(2000, 5, &["q1", "q2"]), &i, &legal_for(&i)).unwrap();
        assert_eq!(
            o.quests[0].block,
            Some(QuestBlock::RequirementUnmet("vestal".into()))
        );
    }

    /// Random worlds: the invariants hold whatever the roster looks like.
    #[test]
    fn property_random_worlds() {
        let mut rng = Pcg32::new(2026, 12);
        for case in 0..150 {
            let mut i = base_input();
            i.heroes.clear();
            let n = 1 + rng.below(7) as usize;
            for h in 0..n {
                let mut hero = hero(
                    &format!("h{h}"),
                    ["crusader", "vestal", "leper"][rng.below(3) as usize],
                    rng.below(7) as u8,
                    rng.below(120) as u16,
                    &[
                        rng.below(16) as u8,
                        rng.below(16) as u8,
                        rng.below(16) as u8,
                    ],
                );
                hero.in_treatment = [Some(false), Some(true), None][rng.below(3) as usize];
                if rng.below(10) == 0 {
                    hero.level = None;
                }
                if rng.below(8) == 0 {
                    hero.class = None;
                }
                i.heroes.push(hero);
            }
            i.quests = (0..1 + rng.below(3))
                .map(|q| {
                    let mut x = quest(&format!("q{q}"), rng.below(4) as u8, 2 + rng.below(5) as u8);
                    x.length = Some(QuestLength::ALL[rng.below(3) as usize]);
                    x.value = Some(f64::from(rng.below(100)) / 50.0);
                    if rng.below(3) == 0 {
                        x.required_trinket_classes = Some(vec!["crusader".into()]);
                    }
                    x
                })
                .collect();
            i.book.insert(
                "crusader_charm".into(),
                TrinketFact {
                    classes: vec!["crusader".into()],
                    rating: Some(1.0),
                },
            );
            i.trinket_stash = Some(match rng.below(3) {
                0 => vec![],
                1 => vec!["ring".into()],
                _ => vec!["crusader_charm".into(), "ring".into()],
            });
            let gold = u64::from(rng.below(3000));
            let ids: Vec<String> = i.quests.iter().map(|q| q.id.clone()).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let w = world(gold, n as u32, &ids);
            let l = all_actions(&i, &w);
            let Ok(o) = run(&w, &i, &l) else { continue };
            assert_eq!(o.decision.total_percent(), 100, "case {case}");
            for e in &o.entries {
                assert!(l.contains(&e.task.action), "case {case}: not legal");
                assert_eq!(e.needs_confirm, needs_confirm(&e.task.action));
                assert_eq!(e.source, SOURCE_LABEL);
            }
            let sum_p: f64 = o.plans.iter().map(|p| p.p).sum();
            assert!((sum_p - 1.0).abs() < 1e-9);
            for p in &o.plans {
                assert!(p.provision.total_cost <= gold, "case {case}: over wallet");
                let q = i.quests.iter().find(|q| q.id == p.quest).unwrap();
                let party: Vec<&HeroInfo> = p
                    .party
                    .iter()
                    .map(|id| i.heroes.iter().find(|h| &h.id == id).unwrap())
                    .collect();
                assert_eq!(
                    party_is_legal(&party, q, &i.book, i.trinket_stash.as_deref().unwrap()),
                    Ok(()),
                    "case {case}: illegal party {:?}",
                    p.party
                );
                for h in &party {
                    assert_ne!(h.in_treatment, Some(true));
                    assert!(h.class.is_some(), "case {case}: unread class in a plan");
                }
            }
        }
    }
}
