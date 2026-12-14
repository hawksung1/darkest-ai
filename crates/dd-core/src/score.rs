//! Shared scoring arithmetic (`docs/design/hud-scoring.md` 4,
//! `docs/design/planner.md` 2 and 6): "which action is the one to press
//! now" from paired per-rollout utilities, the largest-remainder rounding
//! that makes the shown percents sum to exactly 100, and the types of the two
//! headline probabilities with their explicit uncalibrated/unavailable state.
//!
//! Pure arithmetic on numbers: no simulator, no I/O, no dependencies. The
//! combat HUD (`dd-app`), the planner (`dd-plan`) and the HUD all use these,
//! so there is one implementation of "percent".

/// Default number of bootstrap resamples (hud-scoring 4 step 3, unverified).
pub const DEFAULT_RESAMPLES: u32 = 200;

/// splitmix64: a small deterministic generator for the bootstrap (a display
/// must not flicker, so the stream is fixed by the seed).
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform index in `0..n` (`n > 0`).
    fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }
}

/// What [`rank_by_paired_utilities`] returns.
#[derive(Debug, Clone, PartialEq)]
pub struct PairedRanking {
    /// `P(a)`: probability that action `a` is the best one to press, per
    /// action (input order), summing to 1 up to float rounding.
    pub p: Vec<f64>,
    /// `p` as whole percents summing to exactly 100 (largest remainder).
    pub percent: Vec<u32>,
    /// Mean utility per action over all rollouts.
    pub mean: Vec<f64>,
    /// Every action is within `eps` of the best mean: the choices are
    /// practically equal (saturation).
    pub near_tie: bool,
}

/// Paired-rollout bootstrap (hud-scoring 4 steps 2-5). `utils[a][k]` is the
/// utility of rollout `k` that starts with action `a`; rollout `k` is paired
/// across actions (same seed), so a resample draws the same rollout indices
/// for every action. In each of `resamples` resamples, the actions whose
/// resampled mean is within `eps` of the best one split one unit of
/// probability; `P` is the mean share. Deterministic in `seed`.
///
/// `None` when there are no actions, no rollouts, zero resamples, an action
/// with a different number of rollouts, or a non-finite utility: an estimate
/// that silently dropped them would be a guess (CLAUDE.md rule 3).
pub fn rank_by_paired_utilities(
    utils: &[Vec<f64>],
    eps: f64,
    resamples: u32,
    seed: u64,
) -> Option<PairedRanking> {
    let n = utils.first()?.len();
    if n == 0
        || resamples == 0
        || utils
            .iter()
            .any(|u| u.len() != n || u.iter().any(|v| !v.is_finite()))
    {
        return None;
    }
    let eps = if eps.is_finite() { eps.max(0.0) } else { 0.0 };
    let a_n = utils.len();
    let mean: Vec<f64> = utils
        .iter()
        .map(|u| u.iter().sum::<f64>() / n as f64)
        .collect();
    let best = mean.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let near_tie = mean.iter().all(|m| *m >= best - eps);

    let mut rng = SplitMix(seed ^ 0xD1B5_4A32_D192_ED03);
    let mut share = vec![0.0f64; a_n];
    let mut idx = vec![0usize; n];
    let mut m = vec![0.0f64; a_n];
    for _ in 0..resamples {
        for i in &mut idx {
            *i = rng.below(n);
        }
        for (a, u) in utils.iter().enumerate() {
            m[a] = idx.iter().map(|&k| u[k]).sum::<f64>() / n as f64;
        }
        let top = m.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let in_set = m.iter().filter(|v| **v >= top - eps).count();
        let each = 1.0 / in_set as f64;
        for (a, v) in m.iter().enumerate() {
            if *v >= top - eps {
                share[a] += each;
            }
        }
    }
    let total = f64::from(resamples);
    let p: Vec<f64> = share.iter().map(|s| s / total).collect();
    let percent = largest_remainder(&p)?;
    Some(PairedRanking {
        p,
        percent,
        mean,
        near_tie,
    })
}

/// Whole percents of `ps` (any non-negative weights; they are normalized)
/// that sum to exactly 100, by the largest-remainder method (hud-scoring 4
/// step 5). Ties in the remainder go to the earlier index; an entry with zero
/// weight stays 0. `None` for an empty slice, a negative or non-finite
/// weight, or weights that do not sum to a positive finite number.
pub fn largest_remainder(ps: &[f64]) -> Option<Vec<u32>> {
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
    // Float error can leave the floors at 99 or, rarely, 101.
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

// ---------------------------------------------------------------------------
// Headline values

/// The two headline probabilities (planner.md 6.2, hud-scoring 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadlineKind {
    /// P(clear dungeon): the current expedition ends with the quest goal met
    /// and the party back in the hamlet (planner.md "P(clear expedition)").
    ClearDungeon,
    /// P(clear game): the final quest is completed before the mode's limits
    /// (planner.md "P(clear campaign)").
    ClearGame,
}

/// Why a headline has no value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Unavailable {
    /// The simulation that would produce it does not exist yet ("n/a: no
    /// expedition/campaign simulation yet").
    NoSimulation,
    /// The simulation exists but does not model a mechanic this value
    /// depends on; that is not the same as "no simulation".
    Unsupported,
    /// An input the estimate needs could not be read (a `None` upstream).
    MissingInput,
    /// The estimator returned something unusable (no rollouts, more
    /// successes than rollouts).
    InvalidEstimate,
}

/// A usable estimate: a probability with its Wilson 95 % interval.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    p: f64,
    lo: f64,
    hi: f64,
    rollouts: u32,
}

impl Estimate {
    /// `successes` clears out of `rollouts` simulated runs. `None` for zero
    /// rollouts or more successes than rollouts.
    pub fn from_counts(successes: u32, rollouts: u32) -> Option<Self> {
        if rollouts == 0 || successes > rollouts {
            return None;
        }
        let n = f64::from(rollouts);
        let p = f64::from(successes) / n;
        // Wilson score interval, z = 1.96.
        let z = 1.96_f64;
        let z2 = z * z;
        let denom = 1.0 + z2 / n;
        let centre = (p + z2 / (2.0 * n)) / denom;
        let half = z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
        Some(Self {
            p,
            // Rounding can put a bound ~1e-16 on the wrong side of p (p = 0 or
            // 1); the interval must contain p exactly.
            lo: (centre - half).clamp(0.0, 1.0).min(p),
            hi: (centre + half).clamp(0.0, 1.0).max(p),
            rollouts,
        })
    }

    /// The estimated probability, 0..=1.
    pub fn p(&self) -> f64 {
        self.p
    }

    /// The Wilson 95 % interval `(lo, hi)`, within 0..=1 and containing `p`.
    pub fn ci95(&self) -> (f64, f64) {
        (self.lo, self.hi)
    }

    /// Number of rollouts behind the estimate.
    pub fn rollouts(&self) -> u32 {
        self.rollouts
    }
}

/// A headline value. Today only `Unavailable` and `Uncalibrated` exist and
/// the type has **no** calibrated variant: nothing can claim a calibration
/// that has not been measured against real outcomes (design 11.2). A
/// calibrated variant is added together with the calibration work.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum HeadlineValue {
    /// No value; the HUD shows "n/a" and the reason, never a stand-in number.
    Unavailable(Unavailable),
    /// A simulated estimate not yet checked against real outcomes; the HUD
    /// shows it with the "uncalibrated" badge.
    Uncalibrated(Estimate),
}

/// One headline readout: which probability, and its value or why it has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Headline {
    /// Which probability this is.
    pub kind: HeadlineKind,
    /// Its value.
    pub value: HeadlineValue,
}

impl Headline {
    /// No value, with the reason.
    pub fn unavailable(kind: HeadlineKind, why: Unavailable) -> Self {
        Self {
            kind,
            value: HeadlineValue::Unavailable(why),
        }
    }

    /// An uncalibrated estimate from simulation counts; a count that is not
    /// an estimate ([`Estimate::from_counts`] is `None`) becomes
    /// `Unavailable(InvalidEstimate)`, never a default.
    pub fn uncalibrated_from_counts(kind: HeadlineKind, successes: u32, rollouts: u32) -> Self {
        let value = match Estimate::from_counts(successes, rollouts) {
            Some(e) => HeadlineValue::Uncalibrated(e),
            None => HeadlineValue::Unavailable(Unavailable::InvalidEstimate),
        };
        Self { kind, value }
    }

    /// The estimate, if there is one.
    pub fn estimate(&self) -> Option<&Estimate> {
        match &self.value {
            HeadlineValue::Uncalibrated(e) => Some(e),
            HeadlineValue::Unavailable(_) => None,
        }
    }

    /// Whether the value is calibrated. Always `false`: no calibration
    /// exists yet.
    pub fn is_calibrated(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test-only generator so the property tests need no dependency.
    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((*seed >> 11) as f64) / ((1u64 << 53) as f64)
    }

    fn random_utils(seed: &mut u64) -> Vec<Vec<f64>> {
        let a = 1 + (lcg(seed) * 6.0) as usize;
        let n = 1 + (lcg(seed) * 40.0) as usize;
        (0..a)
            .map(|_| (0..n).map(|_| lcg(seed) * 10.0 - 5.0).collect())
            .collect()
    }

    #[test]
    fn largest_remainder_sums_to_exactly_100() {
        assert_eq!(largest_remainder(&[0.5, 0.5]).unwrap(), vec![50, 50]);
        assert_eq!(
            largest_remainder(&[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]).unwrap(),
            vec![34, 33, 33]
        );
        assert_eq!(largest_remainder(&[1.0]).unwrap(), vec![100]);
        assert_eq!(
            largest_remainder(&[0.0, 1.0, 0.0]).unwrap(),
            vec![0, 100, 0]
        );
        let v = largest_remainder(&[0.999, 0.001]).unwrap();
        assert_eq!(v.iter().sum::<u32>(), 100);
        let mut seed = 7;
        for _ in 0..500 {
            let ps: Vec<f64> = (0..1 + (lcg(&mut seed) * 9.0) as usize)
                .map(|_| lcg(&mut seed))
                .collect();
            let v = largest_remainder(&ps).unwrap();
            assert_eq!(v.iter().sum::<u32>(), 100, "{ps:?}");
        }
    }

    #[test]
    fn largest_remainder_rejects_unusable_weights() {
        assert!(largest_remainder(&[]).is_none());
        assert!(largest_remainder(&[0.0, 0.0]).is_none());
        assert!(largest_remainder(&[f64::NAN]).is_none());
        assert!(largest_remainder(&[f64::INFINITY, 1.0]).is_none());
        assert!(largest_remainder(&[-0.1, 1.0]).is_none());
    }

    #[test]
    fn rank_percents_sum_to_100_and_p_to_1() {
        let mut seed = 11;
        for _ in 0..200 {
            let u = random_utils(&mut seed);
            let r = rank_by_paired_utilities(&u, 0.05, 100, 3).unwrap();
            assert_eq!(r.percent.iter().sum::<u32>(), 100);
            assert!((r.p.iter().sum::<f64>() - 1.0).abs() < 1e-9);
            assert_eq!(r.p.len(), u.len());
            assert_eq!(r.percent.len(), u.len());
            assert!(r.p.iter().all(|p| (0.0..=1.0).contains(p)));
        }
    }

    #[test]
    fn identical_actions_split_equally_and_a_dominated_one_gets_zero() {
        let same = vec![0.1, -0.2, 0.3, 0.0];
        let r = rank_by_paired_utilities(&[same.clone(), same.clone(), same.clone()], 0.0, 50, 1)
            .unwrap();
        assert!(r.near_tie);
        assert_eq!(r.p[0], r.p[1]);
        assert_eq!(r.p[1], r.p[2]);
        // Rounding can differ by one point between equal entries, no more.
        let (lo, hi) = (
            r.percent.iter().min().unwrap(),
            r.percent.iter().max().unwrap(),
        );
        assert!(hi - lo <= 1, "{:?}", r.percent);

        let dominated = rank_by_paired_utilities(
            &[
                vec![1.0, 1.0, 1.0],
                vec![1.0, 1.0, 1.0],
                vec![-9.0, -9.0, -9.0],
            ],
            0.01,
            50,
            1,
        )
        .unwrap();
        assert_eq!(dominated.p[2], 0.0);
        assert_eq!(dominated.percent, vec![50, 50, 0]);
        assert!(!dominated.near_tie);

        // Duplicating an action splits its mass; it does not double it.
        let one = rank_by_paired_utilities(&[vec![1.0, 2.0], vec![0.0, 0.0]], 0.01, 50, 1).unwrap();
        let dup = rank_by_paired_utilities(
            &[vec![1.0, 2.0], vec![1.0, 2.0], vec![0.0, 0.0]],
            0.01,
            50,
            1,
        )
        .unwrap();
        assert_eq!(one.p[0], 1.0);
        assert!((dup.p[0] + dup.p[1] - 1.0).abs() < 1e-12);
        assert_eq!(dup.p[0], dup.p[1]);
    }

    #[test]
    fn same_input_same_output() {
        let mut seed = 99;
        for _ in 0..50 {
            let u = random_utils(&mut seed);
            let a = rank_by_paired_utilities(&u, 0.05, 80, 42).unwrap();
            let b = rank_by_paired_utilities(&u, 0.05, 80, 42).unwrap();
            assert_eq!(a, b);
        }
    }

    /// Raising every utility of one action never lowers its P (paired
    /// resamples are identical, so the comparison is exact, not statistical).
    #[test]
    fn p_is_monotone_in_an_actions_utility() {
        let mut seed = 5;
        for _ in 0..200 {
            let u = random_utils(&mut seed);
            let a = (lcg(&mut seed) * u.len() as f64) as usize % u.len();
            let before = rank_by_paired_utilities(&u, 0.0, 60, 8).unwrap();
            let mut better = u.clone();
            for v in &mut better[a] {
                *v += 1.0;
            }
            let after = rank_by_paired_utilities(&better, 0.0, 60, 8).unwrap();
            assert!(after.p[a] >= before.p[a] - 1e-12, "{u:?} action {a}");
        }
        // A clearly better action ranks above a clearly worse one.
        let r = rank_by_paired_utilities(
            &[vec![-3.0, -2.5, -3.2], vec![-1.0, -0.8, -1.1]],
            0.01,
            100,
            2,
        )
        .unwrap();
        assert!(r.p[1] > r.p[0]);
        assert_eq!(r.percent, vec![0, 100]);
    }

    #[test]
    fn unusable_inputs_give_none_not_a_guess() {
        assert!(rank_by_paired_utilities(&[], 0.0, 10, 1).is_none());
        assert!(rank_by_paired_utilities(&[vec![]], 0.0, 10, 1).is_none());
        assert!(rank_by_paired_utilities(&[vec![1.0]], 0.0, 0, 1).is_none());
        // Different rollout counts: not paired.
        assert!(rank_by_paired_utilities(&[vec![1.0, 2.0], vec![1.0]], 0.0, 10, 1).is_none());
        assert!(rank_by_paired_utilities(&[vec![f64::NAN], vec![1.0]], 0.0, 10, 1).is_none());
        assert!(rank_by_paired_utilities(&[vec![f64::INFINITY]], 0.0, 10, 1).is_none());
        // A single action is certain.
        let one = rank_by_paired_utilities(&[vec![0.3, 0.1]], 0.0, 10, 1).unwrap();
        assert_eq!(one.percent, vec![100]);
    }

    #[test]
    fn headline_estimates_are_uncalibrated_or_unavailable() {
        let h = Headline::uncalibrated_from_counts(HeadlineKind::ClearDungeon, 30, 100);
        let e = h.estimate().unwrap();
        assert_eq!(e.rollouts(), 100);
        assert!((e.p() - 0.3).abs() < 1e-12);
        let (lo, hi) = e.ci95();
        assert!(lo < e.p() && e.p() < hi && (0.0..=1.0).contains(&lo) && hi <= 1.0);
        // Known value of the Wilson interval for 30/100 (about 0.219..0.396).
        assert!(
            (lo - 0.2189).abs() < 1e-3 && (hi - 0.3958).abs() < 1e-3,
            "{lo} {hi}"
        );
        assert!(!h.is_calibrated());
        assert!(matches!(h.value, HeadlineValue::Uncalibrated(_)));

        // Extremes stay inside 0..=1 and keep a non-degenerate interval.
        let zero = Estimate::from_counts(0, 20).unwrap();
        assert_eq!((zero.p(), zero.ci95().0), (0.0, 0.0));
        assert!(zero.ci95().1 > 0.0);
        let all = Estimate::from_counts(20, 20).unwrap();
        assert!(all.ci95().0 < 1.0 && all.ci95().1 <= 1.0);

        // Bad counts are "invalid", never a default probability.
        for (s, n) in [(0, 0), (5, 4)] {
            let h = Headline::uncalibrated_from_counts(HeadlineKind::ClearGame, s, n);
            assert_eq!(
                h.value,
                HeadlineValue::Unavailable(Unavailable::InvalidEstimate)
            );
            assert!(h.estimate().is_none());
        }
        let n = Headline::unavailable(HeadlineKind::ClearGame, Unavailable::NoSimulation);
        assert_eq!(n.kind, HeadlineKind::ClearGame);
        assert!(n.estimate().is_none() && !n.is_calibrated());
    }

    #[test]
    fn wilson_interval_contains_p_exactly() {
        for n in 1..=10_000u32 {
            for s in [0, n] {
                let e = Estimate::from_counts(s, n).unwrap();
                let (lo, hi) = e.ci95();
                assert!(lo <= e.p() && e.p() <= hi, "n={n} s={s} {lo} {hi}");
                assert!((0.0..=1.0).contains(&lo) && (0.0..=1.0).contains(&hi));
            }
        }
        for n in [2u32, 3, 7, 10, 50, 100, 997, 10_000] {
            for k in 0..=20u32 {
                let s = (u64::from(n) * u64::from(k) / 20) as u32;
                let e = Estimate::from_counts(s, n).unwrap();
                let (lo, hi) = e.ci95();
                assert!(lo <= e.p() && e.p() <= hi, "n={n} s={s} {lo} {hi}");
                // The clamp must not move interior bounds beyond float noise.
                let nf = f64::from(n);
                let z2 = 1.96_f64 * 1.96;
                let d = 1.0 + z2 / nf;
                let c = (e.p() + z2 / (2.0 * nf)) / d;
                let h = 1.96 * (e.p() * (1.0 - e.p()) / nf + z2 / (4.0 * nf * nf)).sqrt() / d;
                if s > 0 && s < n {
                    assert!((lo - (c - h)).abs() < 1e-12 && (hi - (c + h)).abs() < 1e-12);
                }
            }
        }
        // The cases from the review.
        let (_, hi) = Estimate::from_counts(6, 6).unwrap().ci95();
        assert_eq!(hi, 1.0);
        let (lo, _) = Estimate::from_counts(0, 11).unwrap().ci95();
        assert_eq!(lo, 0.0);
    }

    #[test]
    fn unsupported_is_distinct_from_no_simulation() {
        let u = Headline::unavailable(HeadlineKind::ClearDungeon, Unavailable::Unsupported);
        assert_eq!(
            u.value,
            HeadlineValue::Unavailable(Unavailable::Unsupported)
        );
        assert_ne!(Unavailable::Unsupported, Unavailable::NoSimulation);
        assert!(u.estimate().is_none() && !u.is_calibrated());
    }
}
