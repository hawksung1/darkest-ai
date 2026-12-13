//! Plan and decision data types: tasks, click plans, and the percent split
//! (`PlanDecision`, same semantics as `dd-app` `scoring`/hud-scoring: whole
//! percents that sum to exactly 100, largest-remainder rounding).
//!
//! Percents here are the *shape* only. Nothing in S0 computes weights; a
//! module passes weights in and gets the split out.

use std::collections::BTreeMap;

use dd_core::{Action, RankedAction, enforce_legal};

use crate::{ModuleId, Resolved, Unresolved};

/// One click of a plan: a registry id (name only, never a coordinate) and
/// the screen it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickStep {
    /// Clickable id in the `dd-ui` registry (resolved there; not here).
    pub clickable: String,
    /// Screen name the click requires; a plan whose precondition is false
    /// sends nothing (planner.md 3.2).
    pub requires_screen: String,
}

/// Ordered clicks that carry out one task. Pure data, no I/O.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClickPlan {
    /// The clicks, in order.
    pub steps: Vec<ClickStep>,
}

impl ClickPlan {
    /// The next click, if any.
    pub fn next(&self) -> Option<&ClickStep> {
        self.steps.first()
    }
}

/// A ranked unit of intent ("hero G to Abbey slot 2"): an [`Action`] for the
/// legality filter plus the clicks that realise it.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    /// Owning module.
    pub module: ModuleId,
    /// The action, identity-checked by `enforce_legal`.
    pub action: Action,
    /// How to carry it out.
    pub plan: ClickPlan,
}

/// A task with its whole-percent share.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanEntry {
    /// The task.
    pub task: Task,
    /// Percent of "this is the one to do now", 0..=100.
    pub percent: u32,
}

/// A ranked decision: entries sorted by percent (descending, ties keep input
/// order), percents summing to exactly 100. Never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanDecision {
    entries: Vec<PlanEntry>,
}

impl PlanDecision {
    /// Builds the split from non-negative finite weights (any scale).
    /// [`Unresolved::BadWeights`] for an empty list, a negative or non-finite
    /// weight, or a zero total. A single task gets 100.
    pub fn from_weights(tasks: Vec<(Task, f64)>) -> Resolved<Self> {
        let weights: Vec<f64> = tasks.iter().map(|(_, w)| *w).collect();
        let pcts = largest_remainder(&weights).ok_or(Unresolved::BadWeights)?;
        let mut entries: Vec<PlanEntry> = tasks
            .into_iter()
            .zip(pcts)
            .map(|((task, _), percent)| PlanEntry { task, percent })
            .collect();
        // Stable sort: ties keep the caller's order.
        entries.sort_by_key(|e| std::cmp::Reverse(e.percent));
        Ok(Self { entries })
    }

    /// The entries, best first.
    pub fn entries(&self) -> &[PlanEntry] {
        &self.entries
    }

    /// Sum of percents (always 100; exposed for invariant tests).
    pub fn total_percent(&self) -> u32 {
        self.entries.iter().map(|e| e.percent).sum()
    }

    /// Percent of each *next click*: the sum over every live task whose next
    /// click it is (planner.md 3.2). Tasks with an empty plan add nothing, so
    /// the map can sum to less than 100; such a task has no click to show.
    pub fn next_click_percents(&self) -> BTreeMap<&str, u32> {
        let mut out: BTreeMap<&str, u32> = BTreeMap::new();
        for e in &self.entries {
            if let Some(step) = e.task.plan.next() {
                *out.entry(step.clickable.as_str()).or_insert(0) += e.percent;
            }
        }
        out
    }
}

/// The legality hook: keeps only tasks whose action is in `legal`, by
/// `dd_core::enforce_legal` (the single identity rule), then renormalises the
/// remaining percents to 100 (each kept task's share of the kept total).
/// [`Unresolved::NoLegalAction`] when nothing is left: there is then nothing
/// to click. Every module's output goes through this (rule 2).
pub fn legalize(decision: PlanDecision, legal: &[Action]) -> Resolved<PlanDecision> {
    let ranked: Vec<RankedAction> = decision
        .entries
        .iter()
        .map(|e| RankedAction::new(e.task.action.clone(), e.percent as f32))
        .collect();
    let kept = enforce_legal(ranked, legal);
    let entries: Vec<PlanEntry> = decision
        .entries
        .into_iter()
        .filter(|e| kept.iter().any(|r| r.action == e.task.action))
        .collect();
    if entries.is_empty() {
        return Err(Unresolved::NoLegalAction);
    }
    let weights: Vec<f64> = entries.iter().map(|e| f64::from(e.percent)).collect();
    // All kept weights are zero only if every kept entry had 0 percent; then
    // split evenly rather than inventing a preference.
    let pcts = largest_remainder(&weights)
        .or_else(|| largest_remainder(&vec![1.0; weights.len()]))
        .ok_or(Unresolved::BadWeights)?;
    let mut entries: Vec<PlanEntry> = entries
        .into_iter()
        .zip(pcts)
        .map(|(mut e, percent)| {
            e.percent = percent;
            e
        })
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.percent));
    Ok(PlanDecision { entries })
}

/// Whole percents of `ps` (non-negative weights, normalised) summing to
/// exactly 100 by the largest-remainder method; ties go to the earlier
/// index; zero weight stays 0. Same rule as `dd-app` `scoring::largest_remainder`
/// (dd-plan cannot depend on dd-app; planner.md 2 plans one shared copy in
/// `dd-core`). `None` for an empty slice, a negative/non-finite weight or a
/// non-positive total.
pub(crate) fn largest_remainder(ps: &[f64]) -> Option<Vec<u32>> {
    if ps.is_empty() || ps.iter().any(|p| !p.is_finite() || *p < 0.0) {
        return None;
    }
    let total: f64 = ps.iter().sum();
    if !(total.is_finite() && total > 0.0) {
        return None;
    }
    let exact: Vec<f64> = ps.iter().map(|p| p / total * 100.0).collect();
    let mut out: Vec<u32> = exact.iter().map(|e| e.floor() as u32).collect();
    let mut order: Vec<usize> = (0..ps.len()).filter(|&i| ps[i] > 0.0).collect();
    order.sort_by(|&a, &b| {
        let (fa, fb) = (exact[a] - exact[a].floor(), exact[b] - exact[b].floor());
        fb.total_cmp(&fa).then(a.cmp(&b))
    });
    let mut left = 100u32.saturating_sub(out.iter().sum());
    for &i in order.iter().cycle().take(order.len() * 2) {
        if left == 0 {
            break;
        }
        out[i] += 1;
        left -= 1;
    }
    while out.iter().sum::<u32>() > 100 {
        let i = (0..out.len()).max_by_key(|&i| out[i])?;
        out[i] -= 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(kind: &str, n: i64, click: Option<&str>) -> Task {
        Task {
            module: ModuleId::Town,
            action: Action::new(kind).with("n", n),
            plan: ClickPlan {
                steps: click
                    .map(|c| {
                        vec![ClickStep {
                            clickable: c.into(),
                            requires_screen: "hamlet".into(),
                        }]
                    })
                    .unwrap_or_default(),
            },
        }
    }

    #[test]
    fn thirds_sum_to_100_and_ties_keep_order() {
        let d = PlanDecision::from_weights(vec![
            (task("upgrade", 1, None), 1.0),
            (task("upgrade", 2, None), 1.0),
            (task("upgrade", 3, None), 1.0),
        ])
        .unwrap();
        assert_eq!(d.total_percent(), 100);
        let p: Vec<u32> = d.entries().iter().map(|e| e.percent).collect();
        assert_eq!(p, vec![34, 33, 33]);
        assert_eq!(
            d.entries()[0].task.action,
            Action::new("upgrade").with("n", 1)
        );
    }

    #[test]
    fn single_task_is_100_and_scale_does_not_matter() {
        let d = PlanDecision::from_weights(vec![(task("embark", 0, None), 0.0001)]).unwrap();
        assert_eq!(d.entries()[0].percent, 100);
        let a = PlanDecision::from_weights(vec![
            (task("spend", 1, None), 3.0),
            (task("spend", 2, None), 1.0),
        ])
        .unwrap();
        let b = PlanDecision::from_weights(vec![
            (task("spend", 1, None), 300.0),
            (task("spend", 2, None), 100.0),
        ])
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.entries()[0].percent, 75);
    }

    #[test]
    fn bad_weights_are_unresolved() {
        for w in [
            vec![],
            vec![0.0, 0.0],
            vec![-1.0, 2.0],
            vec![f64::NAN, 1.0],
            vec![f64::INFINITY],
        ] {
            let tasks = w
                .iter()
                .enumerate()
                .map(|(i, x)| (task("spend", i as i64, None), *x))
                .collect();
            assert_eq!(
                PlanDecision::from_weights(tasks),
                Err(Unresolved::BadWeights)
            );
        }
    }

    #[test]
    fn always_sums_to_100() {
        for n in 1..=12usize {
            let tasks = (0..n)
                .map(|i| (task("spend", i as i64, None), (i as f64 + 1.0).powf(1.7)))
                .collect();
            assert_eq!(
                PlanDecision::from_weights(tasks).unwrap().total_percent(),
                100
            );
        }
    }

    #[test]
    fn next_click_percent_is_sum_over_live_tasks() {
        let d = PlanDecision::from_weights(vec![
            (task("treat", 1, Some("abbey")), 2.0),
            (task("treat", 2, Some("abbey")), 1.0),
            (task("treat", 3, Some("tavern")), 1.0),
            (task("treat", 4, None), 0.0),
        ])
        .unwrap();
        let m = d.next_click_percents();
        assert_eq!(m["abbey"], 75);
        assert_eq!(m["tavern"], 25);
        assert_eq!(m.values().sum::<u32>(), 100);
    }

    #[test]
    fn legalize_filters_and_renormalises() {
        let d = PlanDecision::from_weights(vec![
            (task("upgrade", 1, None), 2.0),
            (task("upgrade", 2, None), 1.0),
            (task("treat", 9, None), 1.0),
        ])
        .unwrap();
        let legal = [
            Action::new("upgrade").with("n", 2),
            Action::new("treat").with("n", 9),
        ];
        let out = legalize(d, &legal).unwrap();
        assert_eq!(out.entries().len(), 2);
        assert_eq!(out.total_percent(), 100);
        assert!(out.entries().iter().all(|e| e.percent == 50));
    }

    #[test]
    fn legalize_rejects_invented_actions_and_params() {
        let d = PlanDecision::from_weights(vec![(task("upgrade", 1, None), 1.0)]).unwrap();
        // Same kind, different params: not legal.
        assert_eq!(
            legalize(d.clone(), &[Action::new("upgrade").with("n", 2)]),
            Err(Unresolved::NoLegalAction)
        );
        assert_eq!(legalize(d, &[]), Err(Unresolved::NoLegalAction));
    }

    #[test]
    fn legalize_single_survivor_gets_100() {
        let d = PlanDecision::from_weights(vec![
            (task("upgrade", 1, None), 9.0),
            (task("upgrade", 2, None), 1.0),
        ])
        .unwrap();
        let out = legalize(d, &[Action::new("upgrade").with("n", 2)]).unwrap();
        assert_eq!(out.entries()[0].percent, 100);
    }
}
