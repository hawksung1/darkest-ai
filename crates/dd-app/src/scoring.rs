//! Phase-1 scoring of `docs/design/hud-scoring.md` (D-068): a combat-level
//! utility per rollout, and the probability that each legal action is the
//! best one to press now (paired rollouts + bootstrap, ties within an
//! indifference margin split, sums to exactly 1), plus the largest-remainder
//! rounding the HUD shows.
//!
//! Everything here is pure arithmetic on numbers (no simulator, no UI), so
//! the properties of design 10 (sum to 100, ties, determinism, monotonicity)
//! are unit-tested directly.

/// How a rollout ended, for the utility. Stalled and failed rollouts are
/// not game outcomes (design 5) and have no utility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    Victory,
    Defeat,
    Retreat,
}

/// What one finished rollout produced; the inputs of [`Weights::utility`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RolloutResult {
    pub end: EndKind,
    /// Heroes that died.
    pub deaths: u32,
    /// Party hit points lost (a dead hero counts its hp at the start).
    pub hp_lost: u64,
    /// Party maximum hit points at the start.
    pub hp_max: u64,
    /// Stress gained, summed over heroes (never negative per hero).
    pub stress_gained: u64,
    /// Heroes at the start (denominator of the stress term).
    pub heroes: u32,
    /// Combat items consumed (the resource term `X`, hud-scoring 5a).
    pub items_used: u32,
}

/// Maximum stress of one hero (heart attack at 200, ledger row in
/// `docs/design/dd-sim.md`).
const STRESS_MAX: f64 = 200.0;

/// Weights of `U = O - D - H - S` (design 5). **Placeholders, not tuned
/// values**: they only encode the ordering constraints of design 5 (a
/// defeat dominates everything; one hero death costs more than any HP loss
/// of a surviving party; full stress costs about as much as full HP loss).
/// The head and the user set real values after the hand-labelled cases of
/// design 10 test 5 exist; phase 2 replaces them with a learned value.
/// Not modelled yet (design 5, needs sim support): resolve tests,
/// afflictions at the end, heart attacks. Item costs are one constant per
/// item (`item`), the light left after the fight is not valued (phase 2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weights {
    /// `L_def`: the party was wiped.
    pub defeat: f64,
    /// `L_ret`: the party retreated (heroes alive, progress lost). Less
    /// than `defeat`.
    pub retreat: f64,
    /// `c_death`: per hero death.
    pub death: f64,
    /// `lambda_H`: per whole party HP lost (share 0..=1).
    pub hp: f64,
    /// `lambda_S`: per whole party stress bar gained (share 0..=1).
    pub stress: f64,
    /// `X`: per combat item consumed (a placeholder constant for every item
    /// class; phase 2 learns it from the expedition value). Small on
    /// purpose: an item must buy about this much utility to be worth using.
    pub item: f64,
    /// `eps`: the indifference margin in utility units. Actions whose mean
    /// utility is within it of the best share the "best" probability.
    pub eps: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            // 20 > 4 deaths * 3 + full hp + full stress (14): wiping the
            // party is worse than any survivable result.
            defeat: 20.0,
            retreat: 6.0,
            // 3 > hp (1): a death outweighs losing all the party's hp.
            death: 3.0,
            hp: 1.0,
            stress: 1.0,
            // About 2 % of the party's HP, above `eps`: a useless item
            // never ties with a free action.
            item: 0.02,
            eps: 0.01,
        }
    }
}

impl Weights {
    /// The utility of one finished rollout: `U = O - D - H - S`, at most 0
    /// (a victory with nobody hurt and no stress), higher is better.
    pub fn utility(&self, r: &RolloutResult) -> f64 {
        let o = match r.end {
            EndKind::Victory => 0.0,
            EndKind::Defeat => self.defeat,
            EndKind::Retreat => self.retreat,
        };
        let d = self.death * f64::from(r.deaths);
        let h = if r.hp_max > 0 {
            self.hp * r.hp_lost as f64 / r.hp_max as f64
        } else {
            0.0
        };
        let s = if r.heroes > 0 {
            self.stress * r.stress_gained as f64 / (STRESS_MAX * f64::from(r.heroes))
        } else {
            0.0
        };
        let x = self.item * f64::from(r.items_used);
        -(o + d + h + s + x)
    }
}

/// splitmix64: a small deterministic generator for the bootstrap (the
/// display must not flicker, so the stream is fixed by the seed).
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

/// Default number of bootstrap resamples (design 4 step 3, unverified).
pub const BOOTSTRAP_RESAMPLES: u32 = 200;

/// What [`best_probabilities`] returns.
#[derive(Debug, Clone, PartialEq)]
pub struct BestShare {
    /// `P(a)`: probability that action `a` is the best one to press, per
    /// action, summing to 1 (up to float rounding).
    pub p: Vec<f64>,
    /// Mean utility per action over all rollouts.
    pub mean: Vec<f64>,
    /// Every action is within `eps` of the best mean: the choices are
    /// practically equal (design 4, saturation).
    pub near_tie: bool,
}

/// Design 4 steps 2-3. `utils[a][k]` is the utility of rollout `k` that
/// starts with action `a`; rollout `k` is paired across actions (same seed),
/// so a bootstrap resample draws the same rollout indices for every action.
/// In each of `resamples` resamples, the actions whose resampled mean is
/// within `eps` of the best one split one unit of probability; `P` is the
/// mean share. `None` when there are no actions, no rollouts, an action
/// with a different number of rollouts, or a non-finite utility (an
/// estimate that silently dropped them would be a guess, CLAUDE.md rule 3).
pub fn best_probabilities(
    utils: &[Vec<f64>],
    eps: f64,
    resamples: u32,
    seed: u64,
) -> Option<BestShare> {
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
    Some(BestShare { p, mean, near_tie })
}

/// Whole percents of `ps` (any non-negative weights; they are normalized)
/// that sum to exactly 100, by the largest-remainder method (design 4 step
/// 5). Ties in the remainder go to the earlier index; an entry with zero
/// weight stays 0. `None` when the weights do not sum to a positive finite
/// number.
pub fn largest_remainder(ps: &[f64]) -> Option<Vec<u32>> {
    if ps.iter().any(|p| !p.is_finite() || *p < 0.0) {
        return None;
    }
    let total: f64 = ps.iter().sum();
    if !(total.is_finite() && total > 0.0) {
        return None;
    }
    let exact: Vec<f64> = ps.iter().map(|p| p / total * 100.0).collect();
    let mut out: Vec<u32> = exact.iter().map(|e| e.floor() as u32).collect();
    let assigned: u32 = out.iter().sum();
    let mut order: Vec<usize> = (0..ps.len()).filter(|&i| ps[i] > 0.0).collect();
    order.sort_by(|&a, &b| {
        let (fa, fb) = (exact[a] - exact[a].floor(), exact[b] - exact[b].floor());
        fb.total_cmp(&fa).then(a.cmp(&b))
    });
    // Float error can leave `assigned` at 99 or, rarely, 101.
    let mut left = 100u32.saturating_sub(assigned);
    for &i in order.iter().cycle().take(order.len().max(1) * 2) {
        if left == 0 {
            break;
        }
        out[i] += 1;
        left -= 1;
    }
    while out.iter().sum::<u32>() > 100 {
        let Some(i) = (0..out.len()).max_by_key(|&i| out[i]) else {
            break;
        };
        out[i] -= 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(end: EndKind, deaths: u32, hp_lost: u64, stress: u64) -> RolloutResult {
        RolloutResult {
            end,
            deaths,
            hp_lost,
            hp_max: 100,
            stress_gained: stress,
            heroes: 4,
            items_used: 0,
        }
    }

    #[test]
    fn an_item_costs_a_little_and_a_useless_one_never_ties_with_a_free_action() {
        let w = Weights::default();
        let free = r(EndKind::Victory, 0, 0, 0);
        let used = RolloutResult {
            items_used: 1,
            ..free
        };
        assert_eq!(w.utility(&free), 0.0);
        assert!(w.utility(&used) < w.utility(&free) - w.eps);
        // Cheaper than any hero death and than losing a fifth of the hp.
        assert!(w.item < w.death && w.item < w.hp / 5.0);
    }

    /// Design 5 ordering constraints, not numbers.
    #[test]
    fn utility_orders_outcomes_as_designed() {
        let w = Weights::default();
        let clean = w.utility(&r(EndKind::Victory, 0, 0, 0));
        assert_eq!(clean, 0.0);
        let hurt = w.utility(&r(EndKind::Victory, 0, 100, 0));
        let one_death = w.utility(&r(EndKind::Victory, 1, 30, 0));
        let stressed = w.utility(&r(EndKind::Victory, 0, 0, 800));
        let wiped = w.utility(&r(EndKind::Defeat, 4, 100, 800));
        let ran = w.utility(&r(EndKind::Retreat, 0, 40, 0));
        // Healthy and calm beats everything.
        assert!(clean > hurt && clean > one_death && clean > stressed);
        // One death costs more than losing all the party's hp.
        assert!(one_death < hurt, "{one_death} {hurt}");
        // A defeat is worse than any survivable result, retreat included.
        assert!(wiped < one_death && wiped < ran && wiped < stressed);
        assert!(ran < clean && ran > wiped);
        // Less hp lost is better, less stress is better.
        assert!(
            w.utility(&r(EndKind::Victory, 0, 10, 0)) > w.utility(&r(EndKind::Victory, 0, 20, 0))
        );
        assert!(
            w.utility(&r(EndKind::Victory, 0, 0, 40)) > w.utility(&r(EndKind::Victory, 0, 0, 80))
        );
        // Placeholders keep the documented ordering.
        assert!(w.defeat > 4.0 * w.death + w.hp + w.stress);
        assert!(w.retreat < w.defeat && w.death > w.hp);
    }

    #[test]
    fn utility_handles_empty_denominators() {
        let w = Weights::default();
        let z = RolloutResult {
            end: EndKind::Victory,
            deaths: 0,
            hp_lost: 5,
            hp_max: 0,
            stress_gained: 5,
            heroes: 0,
            items_used: 0,
        };
        assert_eq!(w.utility(&z), 0.0);
    }

    fn sum(p: &[f64]) -> f64 {
        p.iter().sum()
    }

    /// Design 10 test 1: unrounded P sums to 1 (1e-9) for random inputs.
    #[test]
    fn probabilities_sum_to_one() {
        let mut rng = SplitMix(7);
        for case in 0..40 {
            let a = 1 + (case % 9);
            let n = 5 + (case * 7) % 60;
            let utils: Vec<Vec<f64>> = (0..a)
                .map(|_| {
                    (0..n)
                        .map(|_| (rng.next() % 1000) as f64 / 500.0 - 2.0)
                        .collect()
                })
                .collect();
            let s = best_probabilities(&utils, 0.01, 200, case as u64).expect("valid");
            assert!((sum(&s.p) - 1.0).abs() < 1e-9, "{case}: {}", sum(&s.p));
            assert!(s.p.iter().all(|p| (0.0..=1.0).contains(p)));
        }
    }

    /// Design 10 test 2: identical actions split evenly, a dominated action
    /// gets 0, duplicating an action splits its mass.
    #[test]
    fn ties_split_dominated_gets_zero_duplicates_do_not_double() {
        let n = 50;
        let same: Vec<Vec<f64>> = vec![vec![-1.0; n]; 4];
        let s = best_probabilities(&same, 0.01, 200, 1).unwrap();
        assert!(s.p.iter().all(|p| (p - 0.25).abs() < 1e-12), "{:?}", s.p);
        assert!(s.near_tie);

        let ramp: Vec<f64> = (0..n).map(|k| -1.0 - (k % 5) as f64 * 0.01).collect();
        let worse: Vec<f64> = ramp.iter().map(|v| v - 5.0).collect();
        let s = best_probabilities(&[ramp.clone(), worse.clone()], 0.01, 200, 1).unwrap();
        assert_eq!(s.p, vec![1.0, 0.0]);
        assert!(!s.near_tie);

        // Duplicating the leader: the pair shares what the leader had.
        let s = best_probabilities(&[ramp.clone(), ramp.clone(), worse], 0.01, 200, 1).unwrap();
        assert!((s.p[0] - 0.5).abs() < 1e-12 && (s.p[1] - 0.5).abs() < 1e-12);
        assert_eq!(s.p[2], 0.0);

        // Three equal best and one clearly worse: 1/3 each, 0 (design 4).
        let mut four = vec![vec![-1.0; n]; 3];
        four.push(vec![-9.0; n]);
        let s = best_probabilities(&four, 0.01, 200, 1).unwrap();
        let pct = largest_remainder(&s.p).unwrap();
        assert_eq!(pct, vec![34, 33, 33, 0]);
    }

    /// Within the indifference margin counts as a tie even when the means
    /// differ a little.
    #[test]
    fn margin_makes_near_equal_actions_share() {
        let n = 40;
        let a = vec![-1.000; n];
        let b = vec![-1.005; n];
        let c = vec![-1.050; n];
        let s = best_probabilities(&[a, b, c], 0.01, 100, 3).unwrap();
        assert!((s.p[0] - 0.5).abs() < 1e-12 && (s.p[1] - 0.5).abs() < 1e-12);
        assert_eq!(s.p[2], 0.0);
        assert!(!s.near_tie);
    }

    /// Design 10 test 3: determinism for the same seed.
    #[test]
    fn deterministic_for_one_seed() {
        let mut rng = SplitMix(11);
        let utils: Vec<Vec<f64>> = (0..5)
            .map(|_| (0..30).map(|_| (rng.next() % 100) as f64 / 100.0).collect())
            .collect();
        let a = best_probabilities(&utils, 0.01, 200, 9).unwrap();
        let b = best_probabilities(&utils, 0.01, 200, 9).unwrap();
        assert_eq!(a, b);
    }

    /// Design 10 test 4 (monotonicity): a noisy dominated action never
    /// overtakes a clearly better one, and flat noise lowers the leader's
    /// probability instead of showing false confidence.
    #[test]
    fn noise_flattens_but_never_reorders_clear_gaps() {
        let mut rng = SplitMix(5);
        let n = 100;
        let mut noise = |sd: f64| -> f64 { ((rng.next() % 2001) as f64 / 1000.0 - 1.0) * sd };
        let good: Vec<f64> = (0..n).map(|_| -0.5 + noise(0.3)).collect();
        let bad: Vec<f64> = (0..n).map(|_| -3.0 + noise(1.0)).collect();
        let s = best_probabilities(&[good, bad], 0.01, 200, 1).unwrap();
        assert!(s.p[0] > 0.99, "{:?}", s.p);

        // Two actions with a tiny true gap and large noise: not confident.
        let a: Vec<f64> = (0..n).map(|_| -1.00 + noise(2.0)).collect();
        let b: Vec<f64> = (0..n).map(|_| -1.02 + noise(2.0)).collect();
        let s = best_probabilities(&[a, b], 0.01, 200, 1).unwrap();
        assert!(s.p[0] < 0.99 && s.p[1] > 0.01, "{:?}", s.p);
    }

    #[test]
    fn invalid_inputs_give_no_estimate() {
        assert!(best_probabilities(&[], 0.01, 10, 1).is_none());
        assert!(best_probabilities(&[vec![]], 0.01, 10, 1).is_none());
        assert!(best_probabilities(&[vec![0.0, 0.0], vec![0.0]], 0.01, 10, 1).is_none());
        assert!(best_probabilities(&[vec![f64::NAN]], 0.01, 10, 1).is_none());
        assert!(best_probabilities(&[vec![0.0]], 0.01, 0, 1).is_none());
        let one = best_probabilities(&[vec![-2.0, -3.0]], 0.01, 10, 1).unwrap();
        assert_eq!(one.p, vec![1.0]);
    }

    /// Design 10 test 1, display side: shown integers always sum to 100.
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
        // A tiny nonzero share rounds to 0 (the HUD shows "<1%").
        let v = largest_remainder(&[0.999, 0.001]).unwrap();
        assert_eq!(v, vec![100, 0]);
        let mut rng = SplitMix(3);
        for _ in 0..500 {
            let k = 1 + (rng.next() % 12) as usize;
            let ps: Vec<f64> = (0..k).map(|_| (rng.next() % 1000) as f64 / 7.0).collect();
            if ps.iter().sum::<f64>() == 0.0 {
                continue;
            }
            let v = largest_remainder(&ps).unwrap();
            assert_eq!(v.iter().sum::<u32>(), 100, "{ps:?} -> {v:?}");
            assert!(v.iter().zip(&ps).all(|(n, p)| *p > 0.0 || *n == 0));
        }
        assert!(largest_remainder(&[]).is_none());
        assert!(largest_remainder(&[0.0, 0.0]).is_none());
        assert!(largest_remainder(&[f64::NAN]).is_none());
        assert!(largest_remainder(&[-0.1, 1.0]).is_none());
    }
}
