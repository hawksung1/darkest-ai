//! Combat advice -> [`HudModel`]: runs a Brain on a simulator state, takes
//! its ranking only through `dd_brain::ranked_actions` (which applies
//! `dd_core::enforce_legal`, CLAUDE.md rule 2), and fills the HUD rows and
//! highlights.
//!
//! Phase 1 of `docs/design/hud-scoring.md` (D-068): with
//! [`AdviceOptions::per_action`] every legal action gets paired rollouts (the
//! same seed per rollout index), each rollout is valued by the combat-level
//! utility of [`crate::scoring`], and the number shown for an action is the
//! probability that it is the best press now (bootstrap, ties within the
//! indifference margin split, all legal actions sum to 100 %). The headline
//! shows the expedition and campaign scopes as "n/a": the per-fight win
//! estimate below is a diagnostic for the advice log only.
//!
//! Labels are honest about what the numbers are (review M-2): the rule
//! Brain's softmax over hand-set scores is a "rule score", not a policy
//! probability, and its HP balance is a "heuristic", not a value. The fight
//! win probability is separate: simulator rollouts with every hero turn
//! played greedily by the same Brain, uncalibrated (design 11.2), with a
//! 95 % Wilson interval; stalled or failed rollouts are reported and make
//! the estimate "n/a" instead of counting as losses (review M-3). The
//! rollout seed is fixed, so the same state always gives the same number
//! (no flicker between frames).

use std::time::Instant;

use dd_brain::{Brain, decide, ranked_actions};
use dd_sim::action::SimAction;
use dd_sim::content::Side;
use dd_sim::rng::Streams;
use dd_sim::{BattleState, Content, DefaultReward, Outcome, Seed, mask, step, to_core_action};
use dd_ui::model::{EstimateSource, HudAction, HudModel, ScoreKind, ValueKind};
use dd_ui::{AnchorId, Message};

use crate::scoring::{
    BOOTSTRAP_RESAMPLES, EndKind, RolloutResult, Weights, best_probabilities, largest_remainder,
};

/// What a Brain's numbers mean on the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrainSemantics {
    pub scores: ScoreKind,
    pub value: ValueKind,
}

impl BrainSemantics {
    /// By Brain name: only the trained `model` Brain has policy
    /// probabilities and a value head. Every other Brain (the rule Brain,
    /// unknown ones) is labeled conservatively as rule scores and a
    /// heuristic.
    pub fn for_brain(name: &str) -> Self {
        if name == "model" {
            BrainSemantics {
                scores: ScoreKind::Probability,
                value: ValueKind::ValueHead,
            }
        } else {
            BrainSemantics {
                scores: ScoreKind::RuleScore,
                value: ValueKind::Heuristic,
            }
        }
    }
}

/// Options for [`combat_model`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdviceOptions {
    /// Rows in the box (design 11.1 default 8).
    pub top_n: usize,
    /// Simulator rollouts for the fight win probability (0 = none, "n/a").
    pub rollouts: u32,
    /// Base seed of the rollouts.
    pub seed: u64,
    /// Overrides [`BrainSemantics::for_brain`].
    pub semantics: Option<BrainSemantics>,
    /// Score every legal action by its own paired rollouts (the action
    /// first, then the Brain plays on), value each rollout with
    /// [`AdviceOptions::weights`], and show for each action the probability
    /// that it is the best press now (design 4). Off: rows are the Brain's
    /// scores.
    pub per_action: bool,
    /// Weights of the combat-level utility (documented placeholders).
    pub weights: Weights,
    /// Step budget of one rollout (stalled beyond it).
    pub max_rollout_steps: u32,
}

impl Default for AdviceOptions {
    fn default() -> Self {
        AdviceOptions {
            top_n: 8,
            rollouts: 200,
            seed: 1,
            semantics: None,
            per_action: false,
            weights: Weights::default(),
            max_rollout_steps: MAX_ROLLOUT_STEPS,
        }
    }
}

/// Outcome counts of simulator rollouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RolloutStats {
    pub n: u32,
    pub victories: u32,
    pub defeats: u32,
    pub retreats: u32,
    /// Hit the simulator's round cap (`Outcome::Truncated`) or the step
    /// budget: no game outcome, so not a loss.
    pub stalled: u32,
    /// The Brain had no legal action or `step` failed: a tool failure, not
    /// a game outcome.
    pub failed: u32,
    /// Hero deaths summed over the rollouts that reached an outcome.
    pub hero_deaths: u32,
    /// Hero hit points lost, summed over those rollouts (heroes alive at
    /// the start; a dead hero counts its hp at the start).
    pub hero_hp_lost: u64,
    /// Sum of the party's maximum hp over those rollouts (denominator).
    pub hero_hp_max: u64,
    /// The same per hero. The index is the hero's simulator slot, which is
    /// fixed for the whole fight (the slot is the hero's identity; ranks
    /// live in `BattleState::line` and change with moves and deaths). In
    /// live advice slot `i` is the `i`-th hero of the save's party list.
    pub hp_lost_by_hero: [u64; dd_sim::state::SIDE],
    pub deaths_by_hero: [u32; dd_sim::state::SIDE],
    /// Sum over rollouts of (party hp lost in that rollout)^2, for the
    /// interval of the mean.
    pub hp_lost_sq: u64,
}

/// Steps after which a rollout counts as stalled (safety net; the
/// simulator's own round cap normally ends it first).
pub const MAX_ROLLOUT_STEPS: u32 = 10_000;

impl RolloutStats {
    /// Mean share of the party's maximum hp lost per rollout (0..=1).
    pub fn hp_lost_share(&self) -> Option<f32> {
        (self.hero_hp_max > 0).then(|| self.hero_hp_lost as f32 / self.hero_hp_max as f32)
    }

    /// Mean share of party hp lost with an approximate 95 % interval
    /// (normal approximation over the rollouts).
    pub fn hp_lost_interval(&self) -> Option<(f32, f32, f32)> {
        let n = f64::from(self.valid());
        if n < 2.0 || self.hero_hp_max == 0 {
            return None;
        }
        let party = self.hero_hp_max as f64 / n;
        let mean = self.hero_hp_lost as f64 / n;
        let var = (self.hp_lost_sq as f64 / n - mean * mean).max(0.0);
        let half = 1.96 * (var / n).sqrt();
        Some((
            (mean / party) as f32,
            ((mean - half) / party).max(0.0) as f32,
            ((mean + half) / party).min(1.0) as f32,
        ))
    }

    /// This action clearly loses less hp than `other` (95 % intervals of
    /// the mean do not overlap).
    pub fn clearly_less_hp_lost_than(&self, other: &RolloutStats) -> bool {
        match (self.hp_lost_interval(), other.hp_lost_interval()) {
            (Some((_, _, hi)), Some((_, lo, _))) => hi < lo,
            _ => false,
        }
    }

    /// Mean hero deaths per valid rollout.
    pub fn deaths_per_fight(&self) -> Option<f32> {
        (self.valid() > 0).then(|| self.hero_deaths as f32 / self.valid() as f32)
    }

    /// Whether this estimate is clearly better than `other`: its 95 %
    /// interval lies entirely above the other's (review 2026-12-12 M-4:
    /// overlapping intervals are no evidence of a difference).
    pub fn clearly_better_than(&self, other: &RolloutStats) -> bool {
        match (self.wilson95(), other.wilson95()) {
            (Some((lo, _)), Some((_, hi))) => lo > hi,
            _ => false,
        }
    }

    /// Rollouts that ended in a game outcome.
    pub fn valid(&self) -> u32 {
        self.victories + self.defeats + self.retreats
    }

    pub fn invalid(&self) -> u32 {
        self.stalled + self.failed
    }

    /// Victory rate over valid rollouts; `None` when there are none or any
    /// rollout was invalid (an estimate that silently drops them would be a
    /// guess, CLAUDE.md rule 3).
    pub fn win_rate(&self) -> Option<f32> {
        (self.valid() > 0 && self.invalid() == 0)
            .then(|| self.victories as f32 / self.valid() as f32)
    }

    /// 95 % Wilson score interval of the victory rate (`None` as above).
    pub fn wilson95(&self) -> Option<(f32, f32)> {
        self.win_rate()?;
        Some(wilson(self.victories, self.valid(), 1.959_964))
    }
}

/// Wilson score interval for `k` successes in `n > 0` trials at `z`.
pub fn wilson(k: u32, n: u32, z: f64) -> (f32, f32) {
    let (k, n) = (f64::from(k), f64::from(n.max(1)));
    let p = k / n;
    let z2 = z * z;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let half = z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
    (
        (center - half).clamp(0.0, 1.0) as f32,
        (center + half).clamp(0.0, 1.0) as f32,
    )
}

fn skill_side(c: &Content, id: &str) -> Option<Side> {
    c.skills.iter().find(|k| k.id == id).map(|k| k.side)
}

/// Screen elements for simulator action `a` in state `s`.
fn anchors_for(c: &Content, s: &BattleState, a: u8) -> Vec<AnchorId> {
    match SimAction::decode(a) {
        Some(SimAction::Skill { entry, target }) => {
            let mut v = vec![AnchorId::SkillSlot(entry + 1)];
            let core = to_core_action(c, s, a);
            let id = match core.params.get("id") {
                Some(dd_core::ParamValue::Str(id)) => id.clone(),
                _ => String::new(),
            };
            let targeted =
                matches!(core.params.get("target"), Some(dd_core::ParamValue::Int(t)) if *t > 0);
            match skill_side(c, &id) {
                Some(Side::Enemy) if targeted => v.push(AnchorId::EnemyRank(target + 1)),
                Some(Side::Ally) if targeted => v.push(AnchorId::HeroRank(target + 1)),
                _ => {}
            }
            v
        }
        Some(SimAction::Move { rank }) => vec![AnchorId::MoveButton, AnchorId::HeroRank(rank)],
        Some(SimAction::Pass) => vec![AnchorId::PassButton],
        Some(SimAction::Retreat) => vec![AnchorId::RetreatButton],
        // One click on the inventory slot, then a click on the hero for an
        // item that is used on a chosen hero (D-077). The inventory
        // anchors are not verified in combat, so no badge is drawn (and no
        // click is possible) until they are measured.
        // No usable stack (or an unaddressable slot): no anchor, never a
        // guessed slot.
        Some(SimAction::UseItem { item }) => dd_sim::items::first_slot(c, s, item)
            .and_then(|slot| u8::try_from(slot + 1).ok())
            .map(|n| {
                let mut v = vec![AnchorId::InventorySlot(n)];
                if let Some(h) = dd_sim::items::target_slot(c, s, item) {
                    v.push(AnchorId::HeroRank(s.rank_of(h)));
                }
                v
            })
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

/// Runs `n` rollouts from `s` (every hero turn played greedily by
/// `brain`, fresh RNG streams per rollout from `seed`) and counts outcomes.
pub fn rollouts<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    n: u32,
    seed: u64,
) -> RolloutStats {
    rollouts_with_budget(brain, c, s, n, seed, MAX_ROLLOUT_STEPS)
}

fn rollouts_with_budget<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    n: u32,
    seed: u64,
    max_steps: u32,
) -> RolloutStats {
    rollouts_from(brain, c, s, None, n, seed, max_steps)
}

/// Rollouts that first take `first` (a legal simulator action), then let
/// `brain` play every hero turn: P(win | this action now).
pub fn rollouts_after<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    first: u8,
    n: u32,
    seed: u64,
) -> RolloutStats {
    rollouts_from(brain, c, s, Some(first), n, seed, MAX_ROLLOUT_STEPS)
}

fn rollouts_from<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    first: Option<u8>,
    n: u32,
    seed: u64,
    max_steps: u32,
) -> RolloutStats {
    fold_records(&rollout_records(brain, c, s, first, n, seed, max_steps), n)
}

/// How one rollout ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordEnd {
    Victory,
    Defeat,
    Retreat,
    /// Round cap or step budget: no game outcome.
    Stalled,
    /// No legal action or `step` failed: a tool failure.
    Failed,
}

/// Everything one rollout produced. Rollout `k` of every action uses the
/// same RNG streams (`Seed { run, env: k, episode: 1 }`), so records with
/// the same index are paired across actions (common random numbers,
/// design 4 step 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RolloutRecord {
    pub end: RecordEnd,
    /// Hero deaths / hp lost / party max hp / stress gained, over the heroes
    /// alive at the start; all 0 unless `end` is a game outcome.
    pub deaths: u32,
    pub hp_lost: u64,
    pub hp_max: u64,
    pub stress_gained: u64,
    /// Heroes at the start (denominator of the stress term).
    pub heroes: u32,
    /// Items consumed during the rollout (D-071 resource cost).
    pub items_used: u32,
    pub hp_lost_by_hero: [u64; dd_sim::state::SIDE],
    pub deaths_by_hero: [u32; dd_sim::state::SIDE],
}

impl RolloutRecord {
    fn invalid(end: RecordEnd) -> Self {
        RolloutRecord {
            end,
            deaths: 0,
            hp_lost: 0,
            hp_max: 0,
            stress_gained: 0,
            heroes: 0,
            items_used: 0,
            hp_lost_by_hero: [0; dd_sim::state::SIDE],
            deaths_by_hero: [0; dd_sim::state::SIDE],
        }
    }

    /// The inputs of the utility; `None` for stalled or failed rollouts.
    pub fn result(&self) -> Option<RolloutResult> {
        let end = match self.end {
            RecordEnd::Victory => EndKind::Victory,
            RecordEnd::Defeat => EndKind::Defeat,
            RecordEnd::Retreat => EndKind::Retreat,
            RecordEnd::Stalled | RecordEnd::Failed => return None,
        };
        Some(RolloutResult {
            end,
            deaths: self.deaths,
            hp_lost: self.hp_lost,
            hp_max: self.hp_max,
            stress_gained: self.stress_gained,
            heroes: self.heroes,
            items_used: self.items_used,
        })
    }
}

/// Runs `n` rollouts (optionally taking `first` before the Brain plays on)
/// and returns one record per rollout, in rollout order.
pub fn rollout_records<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    first: Option<u8>,
    n: u32,
    seed: u64,
    max_steps: u32,
) -> Vec<RolloutRecord> {
    let reward = DefaultReward::default();
    let mut out = Vec::with_capacity(n as usize);
    for k in 0..n {
        let mut st = *s;
        st.rng = Streams::from_seed(Seed {
            run: seed,
            env: k,
            episode: 1,
        });
        let mut failed = false;
        let mut steps = 0u32;
        if let Some(a) = first {
            if step(c, &mut st, a, &reward).is_err() {
                out.push(RolloutRecord::invalid(RecordEnd::Failed));
                continue;
            }
            steps += 1;
        }
        while !st.outcome.is_over() && steps < max_steps {
            let m = mask(c, &st);
            let Some(a) = decide(brain, c, &st).best(m) else {
                failed = true;
                break;
            };
            if step(c, &mut st, a, &reward).is_err() {
                failed = true;
                break;
            }
            steps += 1;
        }
        if failed {
            out.push(RolloutRecord::invalid(RecordEnd::Failed));
            continue;
        }
        let end = match st.outcome {
            Outcome::Victory => RecordEnd::Victory,
            Outcome::Defeat => RecordEnd::Defeat,
            Outcome::Retreat => RecordEnd::Retreat,
            Outcome::Truncated | Outcome::Ongoing => {
                out.push(RolloutRecord::invalid(RecordEnd::Stalled));
                continue;
            }
        };
        let mut rec = RolloutRecord::invalid(end);
        rec.items_used = dd_sim::items::consumed(s, &st);
        for h in 0..dd_sim::state::SIDE {
            if s.occupied(h) && s.has(h, dd_sim::state::flag::HERO) {
                let start = s.hp[h].max(0) as u64;
                let end_hp = if st.occupied(h) {
                    st.hp[h].max(0) as u64
                } else {
                    0
                };
                let lost = start.saturating_sub(end_hp);
                rec.hp_lost += lost;
                rec.hp_lost_by_hero[h] += lost;
                rec.hp_max += s.max_hp[h].max(0) as u64;
                rec.heroes += 1;
                if !st.occupied(h) {
                    rec.deaths += 1;
                    rec.deaths_by_hero[h] += 1;
                } else {
                    // Stress gained by a survivor; relief is not credited.
                    rec.stress_gained +=
                        (i32::from(st.stress[h]) - i32::from(s.stress[h])).max(0) as u64;
                }
            }
        }
        out.push(rec);
    }
    out
}

/// Outcome counts of `records` (`n` rollouts were requested).
fn fold_records(records: &[RolloutRecord], n: u32) -> RolloutStats {
    let mut st = RolloutStats {
        n,
        ..RolloutStats::default()
    };
    for r in records {
        match r.end {
            RecordEnd::Victory => st.victories += 1,
            RecordEnd::Defeat => st.defeats += 1,
            RecordEnd::Retreat => st.retreats += 1,
            RecordEnd::Stalled => st.stalled += 1,
            RecordEnd::Failed => st.failed += 1,
        }
        if r.result().is_some() {
            st.hero_deaths += r.deaths;
            st.hero_hp_lost += r.hp_lost;
            st.hero_hp_max += r.hp_max;
            for h in 0..dd_sim::state::SIDE {
                st.hp_lost_by_hero[h] += r.hp_lost_by_hero[h];
                st.deaths_by_hero[h] += r.deaths_by_hero[h];
            }
            st.hp_lost_sq += r.hp_lost * r.hp_lost;
        }
    }
    st
}

/// Victory rate of `n` rollouts ([`RolloutStats::win_rate`]); `None` for
/// `n == 0` or when any rollout stalled or failed.
pub fn rollout_win_rate<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    n: u32,
    seed: u64,
) -> Option<f32> {
    rollouts(brain, c, s, n, seed).win_rate()
}

/// The fight win readout for `stats` of rollouts played by `policy`.
/// A diagnostic for the advice log (`win_p`); it is never a headline
/// (design 2: "Not shown any more").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FightEstimate {
    pub p: Option<f32>,
    pub ci95: Option<(f32, f32)>,
    pub source: Option<EstimateSource>,
}

pub fn fight_estimate(stats: &RolloutStats, policy: &'static str) -> FightEstimate {
    FightEstimate {
        p: stats.win_rate(),
        ci95: stats.wilson95(),
        source: (stats.n > 0).then_some(EstimateSource::SimRollout {
            n: stats.n,
            valid: stats.valid(),
            policy,
        }),
    }
}

/// The HUD model for the acting hero of `s`.
pub fn combat_model<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    opts: AdviceOptions,
) -> HudModel {
    combat_model_ordered(brain, c, s, opts).0
}

/// What [`combat_model_ordered`] returns besides the model.
#[derive(Debug, Clone, Default)]
pub struct RowDetails {
    /// For each row, its index in the Brain's `ranked_actions` list.
    pub order: Vec<usize>,
    /// For each row, its rollout statistics (empty without
    /// [`AdviceOptions::per_action`]).
    pub stats: Vec<RolloutStats>,
    /// For each row, `P(this action is the best press)` (0..=1).
    pub best_p: Vec<Option<f32>>,
    /// For each row, its mean utility over the rollouts.
    pub utility: Vec<Option<f32>>,
    /// Every legal action in display order with its probability and whole
    /// percent (the rows are the first `top_n` of them): what the click
    /// flow needs for command sums and per-skill renormalization.
    pub all_rows: Vec<HudAction>,
    /// All actions are within the indifference margin: the percents are
    /// (nearly) equal and the HUD says so (design 4, saturation).
    pub near_tie: bool,
    /// Some rollout of some action stalled or failed (CLAUDE.md rule 3).
    /// Such an action is excluded (its row shows "n/a"); when it could be
    /// among the best, or nothing is valid, no row has a number.
    pub estimate_invalid: bool,
    /// Per displayed row: its rollouts were invalid (reported in the log).
    pub invalid: Vec<bool>,
    /// Per-rollout utilities of every legal action in display order
    /// (`None` for an invalid action), for the conditional bootstrap.
    pub utils: Vec<Option<Vec<f64>>>,
    /// Indifference margin and seed of the bootstrap.
    pub eps: f64,
    pub seed: u64,
    /// The diagnostic fight win estimate (log only). With `per_action` it
    /// comes from the first row's rollouts, else from the state.
    pub fight: Option<FightEstimate>,
}

impl RowDetails {
    /// `all_rows` for the step where skill `slot` is selected. When every
    /// action of that skill has probability 0 (a skill the decision rules
    /// out), renormalizing is undefined, so their probabilities are replaced
    /// by a bootstrap restricted to that skill's actions (the probability of
    /// being the best press among them, same rollouts, same seed); otherwise
    /// the rows are returned as they are. Without utilities (invalid
    /// estimate) the rows stay without numbers.
    pub fn rows_for_selected_skill(&self, slot: u8) -> Vec<HudAction> {
        let mut rows = self.all_rows.clone();
        let mine: Vec<usize> = (0..rows.len())
            .filter(|&i| rows[i].highlights.first() == Some(&AnchorId::SkillSlot(slot)))
            .collect();
        let all_zero =
            !mine.is_empty() && mine.iter().all(|&i| rows[i].prob.is_some_and(|p| p <= 0.0));
        if !all_zero {
            return rows;
        }
        let utils: Option<Vec<Vec<f64>>> = mine
            .iter()
            .map(|&i| self.utils.get(i).cloned().flatten())
            .collect();
        if let Some(sh) =
            utils.and_then(|u| best_probabilities(&u, self.eps, BOOTSTRAP_RESAMPLES, self.seed))
        {
            for (k, &i) in mine.iter().enumerate() {
                rows[i].prob = Some(sh.p[k] as f32);
            }
        }
        rows
    }
}

/// [`combat_model`], plus for each row its index in the Brain's
/// `ranked_actions` list (the rows are reordered by the probability of being
/// the best press when [`AdviceOptions::per_action`] is set).
pub fn combat_model_ordered<B: Brain + ?Sized>(
    brain: &B,
    c: &Content,
    s: &BattleState,
    opts: AdviceOptions,
) -> (HudModel, RowDetails) {
    let t0 = Instant::now();
    let ranked = ranked_actions(brain, c, s);
    let latency_ms = t0.elapsed().as_secs_f32() * 1000.0;
    let d = decide(brain, c, s);
    let m = mask(c, s);
    let sem = opts
        .semantics
        .unwrap_or_else(|| BrainSemantics::for_brain(brain.name()));

    // Rows for every legal action (anchors, labels); the model shows the
    // first `top_n`, the click flow uses all of them.
    let mut all = HudAction::from_ranked(&ranked, sem.scores, usize::MAX);
    let mut sim_idx: Vec<Option<u8>> = Vec::with_capacity(all.len());
    for (row, r) in all.iter_mut().zip(&ranked) {
        // The simulator index of this (legal) action, for its anchors and
        // the explicit target side in the label.
        let found = (0..dd_sim::NUM_ACTIONS as u8)
            .filter(|a| m & (1 << a) != 0)
            .find(|&a| to_core_action(c, s, a) == r.action);
        sim_idx.push(found);
        if let Some(a) = found {
            row.highlights = anchors_for(c, s, a);
            if r.action.kind == "skill" {
                let id = match r.action.params.get("id") {
                    Some(dd_core::ParamValue::Str(id)) => id.as_str(),
                    _ => "",
                };
                let side = match skill_side(c, id) {
                    Some(Side::Enemy) => Some("enemy"),
                    Some(Side::Ally) => Some("ally"),
                    _ => None,
                };
                if let Some(side) = side {
                    row.label = dd_ui::model::action_label(&r.action.clone().with("side", side));
                }
            }
        }
    }

    let mut order: Vec<usize> = (0..all.len()).collect();
    let mut details = RowDetails::default();
    let mut score_kind = sem.scores;
    let mut other_pct: Option<u8> = None;
    let mut per_row: Vec<RolloutStats> = Vec::new();
    let mut fight_stats = None;

    if opts.per_action && opts.rollouts > 0 && !all.is_empty() {
        score_kind = ScoreKind::BestPress;
        // Paired rollouts for every legal action: rollout k of each action
        // shares its RNG streams (design 4 step 1).
        let records: Vec<Option<Vec<RolloutRecord>>> = sim_idx
            .iter()
            .map(|a| {
                a.map(|a| {
                    rollout_records(
                        brain,
                        c,
                        s,
                        Some(a),
                        opts.rollouts,
                        opts.seed,
                        opts.max_rollout_steps,
                    )
                })
            })
            .collect();
        let stats: Vec<Option<RolloutStats>> = records
            .iter()
            .map(|r| r.as_ref().map(|r| fold_records(r, opts.rollouts)))
            .collect();
        // Utilities per rollout; `None` for an action with any stalled or
        // failed rollout (invalid: excluded, never guessed).
        let utils: Vec<Option<Vec<f64>>> = records
            .iter()
            .map(|r| {
                r.as_ref()?
                    .iter()
                    .map(|rec| rec.result().map(|x| opts.weights.utility(&x)))
                    .collect::<Option<Vec<f64>>>()
            })
            .collect();
        let valid_idx: Vec<usize> = (0..all.len()).filter(|&i| utils[i].is_some()).collect();
        let valid_utils: Vec<Vec<f64>> =
            valid_idx.iter().filter_map(|&i| utils[i].clone()).collect();
        let share = best_probabilities(
            &valid_utils,
            opts.weights.eps,
            BOOTSTRAP_RESAMPLES,
            opts.seed,
        );
        // An invalid action only blanks the whole panel when it could be
        // among the best: it is the Brain's top action, or the mean of its
        // finished rollouts is within `eps` of the best valid mean.
        let blocks_all = share.as_ref().is_none_or(|sh| {
            let best = sh.mean.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (0..all.len()).filter(|i| utils[*i].is_none()).any(|i| {
                let partial: Vec<f64> = records[i]
                    .iter()
                    .flatten()
                    .filter_map(|rec| rec.result().map(|x| opts.weights.utility(&x)))
                    .collect();
                let partial_mean = (!partial.is_empty())
                    .then(|| partial.iter().sum::<f64>() / partial.len() as f64);
                i == 0 || partial_mean.is_none_or(|m| m >= best - opts.weights.eps)
            })
        });
        match share.filter(|_| !blocks_all) {
            Some(sh) => {
                let mut p_of = vec![None::<f64>; all.len()];
                let mut mean_of = vec![None::<f64>; all.len()];
                for (k, &i) in valid_idx.iter().enumerate() {
                    p_of[i] = Some(sh.p[k]);
                    mean_of[i] = Some(sh.mean[k]);
                }
                // Valid actions by descending P (stable: exact ties keep the
                // Brain's order), then the excluded ones in Brain order.
                order = valid_idx.clone();
                order.sort_by(|&a, &b| p_of[b].unwrap_or(0.0).total_cmp(&p_of[a].unwrap_or(0.0)));
                order.extend((0..all.len()).filter(|&i| p_of[i].is_none()));
                let in_order: Vec<f64> = order.iter().filter_map(|&i| p_of[i]).collect();
                let pcts = largest_remainder(&in_order);
                let mut ordered: Vec<HudAction> = Vec::with_capacity(all.len());
                for (pos, &i) in order.iter().enumerate() {
                    let mut row = all[i].clone();
                    row.prob = p_of[i].map(|p| p as f32);
                    row.pct = match (p_of[i], &pcts) {
                        (Some(_), Some(p)) => Some(p[pos].min(100) as u8),
                        _ => None,
                    };
                    ordered.push(row);
                }
                all = ordered;
                details.best_p = order.iter().map(|&i| p_of[i].map(|p| p as f32)).collect();
                details.utility = order
                    .iter()
                    .map(|&i| mean_of[i].map(|m| m as f32))
                    .collect();
                details.invalid = order.iter().map(|&i| utils[i].is_none()).collect();
                details.estimate_invalid = details.invalid.iter().any(|v| *v);
                details.utils = order.iter().map(|&i| utils[i].clone()).collect();
                details.near_tie = sh.near_tie;
                per_row = order.iter().filter_map(|&i| stats[i]).collect();
            }
            None => {
                // The best candidates are invalid, or nothing is valid:
                // Brain order, no numbers.
                details.estimate_invalid = true;
                for row in &mut all {
                    row.prob = None;
                    row.pct = None;
                }
                details.best_p = vec![None; all.len()];
                details.utility = vec![None; all.len()];
                details.invalid = utils.iter().map(|u| u.is_none()).collect();
                details.utils = vec![None; all.len()];
                per_row = stats.iter().flatten().copied().collect();
            }
        }
        details.eps = opts.weights.eps;
        details.seed = opts.seed;
        fight_stats = per_row.first().copied();
        let shown = all.len().min(opts.top_n);
        other_pct = all[shown..]
            .iter()
            .filter_map(|r| r.pct)
            .try_fold(0u8, |acc, p| acc.checked_add(p))
            .filter(|v| *v > 0);
        details.best_p.truncate(shown);
        details.utility.truncate(shown);
        details.invalid.truncate(shown);
        per_row.truncate(shown);
        order.truncate(shown);
    } else {
        order.truncate(opts.top_n);
    }

    let fight = match fight_stats {
        Some(st) => Some(fight_estimate(&st, brain.name())),
        None if opts.rollouts > 0 => Some(fight_estimate(
            &rollouts(brain, c, s, opts.rollouts, opts.seed),
            brain.name(),
        )),
        None => None,
    };

    let mut model = HudModel::empty();
    model.score_kind = score_kind;
    model.actions = all.iter().take(opts.top_n).cloned().collect();
    model.other_pct = other_pct;
    model.value = d.value.is_finite().then_some(d.value);
    model.value_kind = sem.value;
    model.latency_ms = Some(latency_ms);
    model.notes = vec![Message::new("note-demo")];
    if details.near_tie {
        model.notes.push(Message::new("live-near-tie"));
    }
    details.order = order;
    details.stats = per_row;
    details.all_rows = all;
    details.fight = fight;
    (model, details)
}

/// The HUD while a modal popup covers the game (D-073, proposed): a small
/// box with the one row, and one badge on the popup's single known dismiss button. The number
/// has the same meaning as everywhere: the probability that this is the
/// button to press now. A popup with one button is 100 %; a popup with
/// several real choices would split it (not built: only single-button
/// popups are recognised). `None` (no or several buttons matched): no badge.
pub fn popup_model(button: Option<crate::screen::PopupButton>) -> dd_ui::HudModel {
    use crate::screen::PopupButton;
    let mut m = dd_ui::HudModel::empty();
    m.score_kind = dd_ui::ScoreKind::BestPress;
    // The box: the one dismiss button as a ranked row (100 %), or the named
    // reason when the button is not identified. The badge on the button
    // itself is drawn only where the position is verified.
    m.row_detail = true;
    match button {
        Some(b) => m
            .actions
            .push(crate::hudbox::popup_row(b == PopupButton::Close)),
        None => m.na_reason = Some("popup-na-no-button".into()),
    }
    m.badges = Some(
        button
            .map(|b| {
                vec![dd_ui::model::Highlight {
                    anchor: match b {
                        PopupButton::Close => dd_ui::AnchorId::PopupDismissClose,
                        PopupButton::BottomCentre => dd_ui::AnchorId::PopupDismissContinue,
                    },
                    rank: 1,
                    prob: Some(1.0),
                    // The only legal click of the popup: all 100 percent.
                    pct: Some(100),
                    badge: true,
                }]
            })
            .unwrap_or_default(),
    );
    m
}

#[cfg(test)]
mod tests {
    /// A supply used on a chosen hero is two clicks: the inventory slot,
    /// then that hero's rank (D-077); the torch is one.
    #[test]
    fn a_hero_target_item_clicks_the_slot_then_the_hero() {
        use dd_sim::items::{self, InventoryEntry};
        use dd_sim::state::Dot;
        let c = dd_sim::synthetic::supply_content();
        let mut sc = dd_sim::synthetic::mechanics_scenarios().remove(0);
        sc.torch = Some(50);
        let mut s = dd_sim::compile(&c, &sc, false).unwrap().template;
        let e = |slot, id: &str| InventoryEntry {
            slot,
            id: id.into(),
            count: 2,
        };
        items::install(&c, &mut s, &[e(2, "bandage"), e(5, "torch")]);
        dd_sim::sim::advance(&c, &mut s);
        s.torch = 50;
        s.bleed[1][0] = Dot {
            amount: 3,
            rounds: 3,
        };
        let kind = |id: &str| c.items.iter().position(|d| d.id == id).unwrap() as u8;
        let bandage = super::anchors_for(&c, &s, dd_sim::ITEM_BASE + kind("bandage"));
        assert_eq!(
            bandage,
            vec![
                dd_ui::AnchorId::InventorySlot(3),
                dd_ui::AnchorId::HeroRank(s.rank_of(1))
            ]
        );
        let torch = super::anchors_for(&c, &s, dd_sim::ITEM_BASE + kind("torch"));
        assert_eq!(torch, vec![dd_ui::AnchorId::InventorySlot(6)]);
    }

    /// A selected skill the decision rules out (all P = 0) gets a bootstrap
    /// restricted to its own actions: its targets are numbered and sum to 1.
    #[test]
    fn a_ruled_out_skill_gets_a_restricted_bootstrap() {
        use dd_ui::AnchorId::{EnemyRank, SkillSlot};
        let row = |slot: u8, enemy: u8, p: f32| HudAction {
            label: dd_ui::Message::new("action-pass"),
            prob: Some(p),
            reason: None,
            highlights: vec![SkillSlot(slot), EnemyRank(enemy)],
            pct: Some((p * 100.0) as u8),
            confirm: false,
        };
        let d = RowDetails {
            all_rows: vec![row(1, 1, 1.0), row(2, 1, 0.0), row(2, 2, 0.0)],
            utils: vec![
                Some(vec![0.0; 20]),
                Some(vec![-5.0; 20]),
                Some((0..20).map(|k| -3.0 - f64::from(k % 2)).collect()),
            ],
            eps: 0.01,
            seed: 7,
            ..RowDetails::default()
        };
        let r = d.rows_for_selected_skill(2);
        let (a, b) = (r[1].prob.unwrap(), r[2].prob.unwrap());
        assert!(a + b > 0.999 && a + b < 1.001 && b > a, "{a} {b}");
        assert_eq!(r[0].prob, Some(1.0));
        // A skill with some probability is left alone; missing utilities
        // leave the rows without numbers.
        assert_eq!(d.rows_for_selected_skill(1), d.all_rows);
        let none = RowDetails {
            utils: vec![None; 3],
            ..d.clone()
        };
        assert_eq!(none.rows_for_selected_skill(2)[1].prob, Some(0.0));
    }

    use super::*;
    use dd_brain::RuleBrain;
    use dd_sim::{compile, synthetic};

    fn state() -> (Content, BattleState) {
        let c = synthetic::content();
        let sc = compile(&c, &synthetic::scenarios()[0], true).expect("compiles");
        let s = sc.spawn(&c, Seed::single(1));
        (c, s)
    }

    /// Review follow-up: hp lost and deaths are counted per hero (slot =
    /// identity), independent of ranks: reversing the line before the
    /// rollouts gives the same per-hero numbers.
    #[test]
    fn hp_lost_and_deaths_are_per_hero_not_per_rank() {
        let (c, s) = state();
        let b = RuleBrain::default();
        let a = rollouts(&b, &c, &s, 30, 3);
        assert!(a.valid() > 0);
        assert_eq!(a.hero_hp_lost, a.hp_lost_by_hero.iter().sum::<u64>());
        assert_eq!(a.hero_deaths, a.deaths_by_hero.iter().sum::<u32>());
        let max_per: u64 = (0..dd_sim::state::SIDE)
            .filter(|&h| s.occupied(h))
            .map(|h| s.max_hp[h] as u64)
            .sum();
        assert_eq!(a.hero_hp_max, max_per * u64::from(a.valid()));
        for h in 0..dd_sim::state::SIDE {
            assert!(a.deaths_by_hero[h] <= a.valid());
            assert!(a.hp_lost_by_hero[h] <= s.max_hp[h].max(0) as u64 * u64::from(a.valid()));
        }
    }

    #[test]
    fn model_rows_are_legal_ranked_and_labeled() {
        let (c, s) = state();
        let model = combat_model(
            &RuleBrain::default(),
            &c,
            &s,
            AdviceOptions {
                rollouts: 20,
                ..Default::default()
            },
        );
        assert!(!model.actions.is_empty());
        assert!(model.actions.len() <= 8);
        let probs: Vec<f32> = model
            .actions
            .iter()
            .map(|a| a.prob.expect("prob"))
            .collect();
        assert!(probs.windows(2).all(|w| w[0] >= w[1]));
        assert!(probs.iter().sum::<f32>() <= 1.0 + 1e-4);
        let cat = dd_ui::Catalog::english();
        for a in &model.actions {
            assert!(cat.has(&a.label.key));
        }
        // The headline is n/a for both scopes; the fight estimate is a
        // diagnostic in the details only.
        assert_eq!(model.win.len(), 2);
        assert!(model.win.iter().all(|w| w.p.is_none() && !w.calibrated));
        let (_, d) = combat_model_ordered(
            &RuleBrain::default(),
            &c,
            &s,
            AdviceOptions {
                rollouts: 20,
                ..Default::default()
            },
        );
        let p = d.fight.and_then(|f| f.p).expect("rollouts");
        assert!((0.0..=1.0).contains(&p));
    }

    /// Review M-2: the rule Brain is labeled "rule score" / "heuristic".
    #[test]
    fn rule_brain_is_not_labeled_policy_or_value() {
        let (c, s) = state();
        let model = combat_model(
            &RuleBrain::default(),
            &c,
            &s,
            AdviceOptions {
                rollouts: 4,
                ..Default::default()
            },
        );
        assert_eq!(model.score_kind, ScoreKind::RuleScore);
        assert_eq!(model.value_kind, ValueKind::Heuristic);
        assert_eq!(
            BrainSemantics::for_brain("model").scores,
            ScoreKind::Probability
        );
        assert_eq!(
            BrainSemantics::for_brain("something-new").value,
            ValueKind::Heuristic
        );
        let cat = dd_ui::Catalog::english();
        let scene = dd_ui::layout(
            &model,
            &cat,
            &dd_ui::FontSet::embedded(),
            &dd_ui::AnchorSet::none(),
            1920,
            1080,
            &dd_ui::LayoutOptions::default(),
        );
        let snap = scene.snapshot();
        assert!(snap.contains("\"rule score\""), "{snap}");
        assert!(!snap.contains("policy %"));
        assert!(snap.contains("heuristic "));
    }

    /// Review M-3: 200/200 wins shows an interval and never a bare "100%".
    #[test]
    fn all_wins_show_an_interval_not_certainty() {
        let stats = RolloutStats {
            n: 200,
            victories: 200,
            ..RolloutStats::default()
        };
        let (lo, hi) = stats.wilson95().expect("interval");
        assert!((lo - 0.9812).abs() < 1e-3 && hi == 1.0, "{lo} {hi}");
        let w = fight_estimate(&stats, "rule");
        let cat = dd_ui::Catalog::english();
        let text = cat.tr(&dd_ui::layout::estimate_message(w.p.expect("p"), w.ci95));
        assert_eq!(text, ">98%");
        // Wilson at p = 0.5, n = 200: about +-6.9 points.
        let (lo, hi) = wilson(100, 200, 1.959_964);
        assert!((hi - lo - 0.137).abs() < 0.005, "{lo} {hi}");
        let zero = RolloutStats {
            n: 200,
            defeats: 200,
            ..RolloutStats::default()
        };
        assert_eq!(
            cat.tr(&dd_ui::layout::estimate_message(0.0, zero.wilson95())),
            "<2%"
        );
    }

    /// Review M-3: stalled or failed rollouts are invalid, reported, and
    /// make the estimate "n/a" instead of counting as losses.
    #[test]
    fn invalid_rollouts_are_reported_not_counted_as_losses() {
        let stats = RolloutStats {
            n: 10,
            victories: 6,
            defeats: 2,
            stalled: 1,
            failed: 1,
            ..RolloutStats::default()
        };
        assert_eq!(stats.valid(), 8);
        assert_eq!(stats.invalid(), 2);
        assert_eq!(stats.win_rate(), None);
        let w = fight_estimate(&stats, "rule");
        assert_eq!(w.p, None);
        assert_eq!(w.ci95, None);
        let cat = dd_ui::Catalog::english();
        let src = cat.tr(&w.source.expect("source").message());
        assert_eq!(
            src,
            "2 of 10 sim rollouts invalid (stalled or failed), rule policy"
        );
        let ok = RolloutStats {
            n: 10,
            victories: 6,
            defeats: 3,
            retreats: 1,
            ..RolloutStats::default()
        };
        assert_eq!(ok.win_rate(), Some(0.6));

        // Rollouts cut by the step budget are stalled, not losses, and the
        // HUD shows "n/a" with the count.
        let (c, s) = state();
        let st = rollouts_with_budget(&RuleBrain::default(), &c, &s, 6, 1, 1);
        assert_eq!(st.n, 6);
        assert_eq!(st.stalled, 6, "{st:?}");
        assert_eq!(st.defeats, 0);
        assert_eq!(fight_estimate(&st, "rule").p, None);

        // A Brain whose value is NaN: the status shows "n/a", not NaN.
        struct NanValue;
        impl Brain for NanValue {
            fn name(&self) -> &'static str {
                "nan"
            }
            fn evaluate(&self, _c: &Content, _s: &BattleState, m: u32) -> dd_brain::Decision {
                dd_brain::Decision::uniform(m, f32::NAN)
            }
        }
        let model = combat_model(
            &NanValue,
            &c,
            &s,
            AdviceOptions {
                rollouts: 2,
                ..Default::default()
            },
        );
        assert_eq!(model.value, None);
    }

    #[test]
    fn rollouts_are_deterministic_and_zero_means_none() {
        let (c, s) = state();
        let b = RuleBrain::default();
        assert_eq!(
            rollout_win_rate(&b, &c, &s, 16, 7),
            rollout_win_rate(&b, &c, &s, 16, 7)
        );
        assert_eq!(rollout_win_rate(&b, &c, &s, 0, 7), None);
    }

    /// Rows beyond `top_n` go to the "other" mass; everything sums to 100.
    #[test]
    fn rows_and_other_sum_to_100_and_records_are_paired() {
        let (c, s) = state();
        let b = RuleBrain::default();
        let opts = AdviceOptions {
            rollouts: 16,
            top_n: 2,
            per_action: true,
            ..Default::default()
        };
        let (model, d) = combat_model_ordered(&b, &c, &s, opts);
        assert_eq!(model.score_kind, ScoreKind::BestPress);
        assert_eq!(model.actions.len(), 2);
        assert!(
            d.all_rows.len() > 2,
            "synthetic state has more legal actions"
        );
        let shown: u32 = model
            .actions
            .iter()
            .map(|a| u32::from(a.pct.unwrap()))
            .sum();
        let all: u32 = d.all_rows.iter().map(|a| u32::from(a.pct.unwrap())).sum();
        assert_eq!(all, 100);
        assert_eq!(shown + u32::from(model.other_pct.unwrap_or(0)), 100);
        // Same rollout index = same seed: the same action twice gives the
        // same record, so differences between actions are not seed noise.
        let m = mask(&c, &s);
        let a = (0..dd_sim::NUM_ACTIONS as u8)
            .find(|a| m & (1 << a) != 0)
            .unwrap();
        let r1 = rollout_records(&b, &c, &s, Some(a), 8, 5, MAX_ROLLOUT_STEPS);
        let r2 = rollout_records(&b, &c, &s, Some(a), 8, 5, MAX_ROLLOUT_STEPS);
        assert_eq!(r1, r2);
        assert_eq!(fold_records(&r1, 8), rollouts_after(&b, &c, &s, a, 8, 5));
    }
}
