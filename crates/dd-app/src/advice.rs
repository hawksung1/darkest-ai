//! Combat advice -> [`HudModel`]: runs a Brain on a simulator state, takes
//! its ranking only through `dd_brain::ranked_actions` (which applies
//! `dd_core::enforce_legal`, CLAUDE.md rule 2), and fills the HUD rows,
//! highlights and the fight win probability.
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
use dd_ui::model::{EstimateSource, HudAction, HudModel, Scope, ScoreKind, ValueKind, WinEstimate};
use dd_ui::{AnchorId, Message};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdviceOptions {
    /// Rows in the box (design 11.1 default 8).
    pub top_n: usize,
    /// Simulator rollouts for the fight win probability (0 = none, "n/a").
    pub rollouts: u32,
    /// Base seed of the rollouts.
    pub seed: u64,
    /// Overrides [`BrainSemantics::for_brain`].
    pub semantics: Option<BrainSemantics>,
    /// Score every legal action by its own rollouts (P(win) if this action
    /// is taken now, the Brain playing on) and order the rows by it; the
    /// fight headline is then the best row's estimate (design 5.4). Off:
    /// rows are the Brain's scores and the headline rolls out from the
    /// state.
    pub win_per_action: bool,
}

impl Default for AdviceOptions {
    fn default() -> Self {
        AdviceOptions {
            top_n: 8,
            rollouts: 200,
            seed: 1,
            semantics: None,
            win_per_action: false,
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
    let reward = DefaultReward::default();
    let mut st_out = RolloutStats {
        n,
        ..RolloutStats::default()
    };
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
                st_out.failed += 1;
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
        if !failed
            && matches!(
                st.outcome,
                Outcome::Victory | Outcome::Defeat | Outcome::Retreat
            )
        {
            let mut lost_here = 0u64;
            for h in 0..dd_sim::state::SIDE {
                if s.occupied(h) && s.has(h, dd_sim::state::flag::HERO) {
                    let start = s.hp[h].max(0) as u64;
                    let end = if st.occupied(h) {
                        st.hp[h].max(0) as u64
                    } else {
                        0
                    };
                    st_out.hero_hp_lost += start.saturating_sub(end);
                    lost_here += start.saturating_sub(end);
                    st_out.hp_lost_by_hero[h] += start.saturating_sub(end);
                    st_out.hero_hp_max += s.max_hp[h].max(0) as u64;
                    if !st.occupied(h) {
                        st_out.hero_deaths += 1;
                        st_out.deaths_by_hero[h] += 1;
                    }
                }
            }
            st_out.hp_lost_sq += lost_here * lost_here;
        }
        match (failed, st.outcome) {
            (true, _) => st_out.failed += 1,
            (false, Outcome::Victory) => st_out.victories += 1,
            (false, Outcome::Defeat) => st_out.defeats += 1,
            (false, Outcome::Retreat) => st_out.retreats += 1,
            (false, Outcome::Truncated | Outcome::Ongoing) => st_out.stalled += 1,
        }
    }
    st_out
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

/// The fight readout for `stats` of rollouts played by `policy`.
pub fn fight_estimate(stats: &RolloutStats, policy: &'static str) -> WinEstimate {
    WinEstimate {
        scope: Scope::Fight,
        p: stats.win_rate(),
        ci95: stats.wilson95(),
        calibrated: false,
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
    /// [`AdviceOptions::win_per_action`]).
    pub stats: Vec<RolloutStats>,
    /// No row is clearly better or worse than the Brain's top row (all 95 %
    /// intervals overlap): the win numbers do not separate the actions.
    pub saturated: bool,
}

/// [`combat_model`], plus for each row its index in the Brain's
/// `ranked_actions` list (the rows are reordered by win probability when
/// [`AdviceOptions::win_per_action`] is set).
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

    let mut actions = HudAction::from_ranked(&ranked, sem.scores, opts.top_n);
    for (row, r) in actions.iter_mut().zip(&ranked) {
        // The simulator index of this (legal) action, for its anchors and
        // the explicit target side in the label.
        if let Some(a) = (0..dd_sim::NUM_ACTIONS as u8)
            .filter(|a| m & (1 << a) != 0)
            .find(|&a| to_core_action(c, s, a) == r.action)
        {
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

    let mut stats = rollouts(brain, c, s, opts.rollouts, opts.seed);
    let mut score_kind = sem.scores;
    let mut order: Vec<usize> = (0..actions.len()).collect();
    let mut per_row: Vec<RolloutStats> = Vec::new();
    if opts.win_per_action && opts.rollouts > 0 {
        // P(win | action) for every listed row, then rows ordered by it
        // (ties: the Brain's order). The headline is the best row's.
        let mut scored: Vec<(usize, RolloutStats)> = Vec::new();
        for (i, r) in ranked.iter().take(opts.top_n).enumerate() {
            if let Some(a) = (0..dd_sim::NUM_ACTIONS as u8)
                .filter(|a| m & (1 << a) != 0)
                .find(|&a| to_core_action(c, s, a) == r.action)
            {
                scored.push((i, rollouts_after(brain, c, s, a, opts.rollouts, opts.seed)));
            }
        }
        // Order (review 2026-12-12 M-4): a row moves above the Brain's top
        // row only when its win estimate is clearly better (95 % intervals
        // do not overlap); everything else keeps the Brain's order, which
        // is deterministic. Rollout noise never reorders rows.
        let top = scored.iter().find(|(i, _)| *i == 0).map(|(_, st)| *st);
        let key = |st: &RolloutStats| st.win_rate().unwrap_or(-1.0);
        let better = |st: &RolloutStats| top.is_some_and(|t| st.clearly_better_than(&t));
        scored.sort_by(|a, b| {
            better(&b.1)
                .cmp(&better(&a.1))
                .then_with(|| {
                    if better(&a.1) && better(&b.1) {
                        key(&b.1).total_cmp(&key(&a.1))
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then(a.0.cmp(&b.0))
        });
        per_row = scored.iter().map(|(_, st)| *st).collect();
        let mut rows = Vec::new();
        for (i, st) in &scored {
            let mut row = actions[*i].clone();
            row.prob = st.win_rate();
            row.ci95 = st.wilson95();
            rows.push(row);
        }
        if let Some((_, best)) = scored.first() {
            stats = *best;
        }
        actions = rows;
        order = scored.iter().map(|(i, _)| *i).collect();
        score_kind = ScoreKind::WinIfChosen;
    }
    let mut model = HudModel::empty();
    model.win = vec![
        fight_estimate(&stats, brain.name()),
        WinEstimate {
            scope: Scope::Expedition,
            p: None,
            ci95: None,
            calibrated: false,
            source: None,
        },
        WinEstimate {
            scope: Scope::Campaign,
            p: None,
            ci95: None,
            calibrated: false,
            source: None,
        },
    ];
    model.score_kind = score_kind;

    model.actions = actions;
    model.value = d.value.is_finite().then_some(d.value);
    model.value_kind = sem.value;
    model.latency_ms = Some(latency_ms);
    model.notes = vec![Message::new("note-demo")];
    let saturated = per_row.len() > 1
        && per_row
            .iter()
            .all(|a| per_row.iter().all(|b| !a.clearly_better_than(b)));
    // Win % does not separate the actions (easy fights: every row ">98%"):
    // the rows and badges switch to the expected share of party hp lost if
    // chosen, which does (user requirement 2026-12-12). Same rule as for
    // win %: a row moves above the Brain's top row only when its interval
    // lies entirely below the top row's; otherwise the Brain's order stays.
    if saturated {
        let top = per_row.first().copied();
        let mut idx: Vec<usize> = (0..per_row.len()).collect();
        let better = |i: usize| top.is_some_and(|t| per_row[i].clearly_less_hp_lost_than(&t));
        let lost = |i: usize| per_row[i].hp_lost_share().unwrap_or(1.0);
        idx.sort_by(|&a, &b| {
            better(b)
                .cmp(&better(a))
                .then_with(|| {
                    if better(a) && better(b) {
                        lost(a).total_cmp(&lost(b))
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then(a.cmp(&b))
        });
        let rows: Vec<HudAction> = idx
            .iter()
            .map(|&i| {
                let mut r = model.actions[i].clone();
                let iv = per_row[i].hp_lost_interval();
                r.prob = iv.map(|v| v.0);
                r.ci95 = iv.map(|v| (v.1, v.2));
                r
            })
            .collect();
        model.actions = rows;
        order = idx.iter().map(|&i| order[i]).collect();
        per_row = idx.iter().map(|&i| per_row[i]).collect();
        model.score_kind = ScoreKind::HpLostIfChosen;
    }
    (
        model,
        RowDetails {
            order,
            stats: per_row,
            saturated,
        },
    )
}

/// The HUD while a modal popup covers the game (D-073, proposed): no combat
/// panel, one badge on the popup's single known dismiss button. The number
/// has the same meaning as everywhere: the probability that this is the
/// button to press now. A popup with one button is 100 %; a popup with
/// several real choices would split it (not built: only single-button
/// popups are recognised). `None` (no or several buttons matched): no badge.
pub fn popup_model(button: Option<crate::screen::PopupButton>) -> dd_ui::HudModel {
    use crate::screen::PopupButton;
    let mut m = dd_ui::HudModel::empty();
    m.score_kind = dd_ui::ScoreKind::Probability;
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
                    ci95: None,
                    badge: true,
                }]
            })
            .unwrap_or_default(),
    );
    m
}

#[cfg(test)]
mod tests {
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
        let p = model.win[0].p.expect("rollouts");
        assert!((0.0..=1.0).contains(&p));
        assert!(!model.win[0].calibrated);
        assert_eq!(model.win[1].p, None);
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
        assert!(snap.contains("rule policy"), "{snap}");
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
}
