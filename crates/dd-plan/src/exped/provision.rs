//! Provisioning arithmetic for the expedition simulator (A2): how many
//! torches and how much food a route needs, prices and the wallet check, and
//! the paired-seed comparison of two supply plans with a Wilson-based
//! interval.
//!
//! Everything here is **[design]** arithmetic over sourced numbers; the
//! margins are named switches, not game rules. Firewood is not bought: the
//! quest grants it by length **[wiki, second-hand]**: Medium 1, Long 2 (the
//! page also lists 4 for the longest quests); the wiki text read does not
//! state it for Short, so it is `None` there (n/a), not 0.

use dd_core::score::Estimate;
use dd_sim::camp::{MealTable, meal_cost};

use super::{ExpedRules, Mechanic, Na, NaReason, Step, use_torches};
use crate::kernel::LightBand;

/// Quest length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    /// Short quest.
    Short,
    /// Medium quest.
    Medium,
    /// Long quest.
    Long,
}

/// Firewood a quest of this length grants [wiki, second-hand]. `None` for
/// Short: not stated in the sources read.
pub fn firewood_granted(length: Length) -> Option<u32> {
    match length {
        Length::Short => None,
        Length::Medium => Some(1),
        Length::Long => Some(2),
    }
}

/// Counts to buy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Provisions {
    /// Food items.
    pub food: u32,
    /// Torches.
    pub torches: u32,
}

/// Margins on top of the dry-run need [design, placeholders].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvisionRules {
    /// Torches added to the dry-run count.
    pub torch_margin: u32,
    /// Food added to the expected need [design]: the default 4 covers one
    /// more hunger check for a full party, which the expectation alone
    /// leaves out.
    pub food_margin: u32,
}

impl Default for ProvisionRules {
    fn default() -> Self {
        Self {
            torch_margin: 1,
            food_margin: 4,
        }
    }
}

fn na(why: NaReason) -> Na {
    Na {
        mechanic: Mechanic::Provisioning,
        why,
    }
}

/// Rule-based supplies for `route` with `party_size` living heroes at the
/// start: a dry run of the light economy (no fights change light) counts the
/// torches the shared torch policy would use, camp meals are summed from the
/// meal table, and corridor hunger is the expected number of checks at the
/// dry-run light band times the food per check, rounded up; then the margins.
///
/// Approximations (ledger row `Provisioning`): food for fewer than
/// `party_size` heroes after deaths is not budgeted; the hunger need is an
/// expectation, not a worst case; fights do not change light.
///
/// `Err` (n/a) when a corridor is a first entry and the hunger switch has no
/// first-entry chance, when a camp names a meal the table lacks, or the party
/// size is not 1 to 4.
pub fn rule_provisions(
    route: &[Step],
    party_size: u8,
    meals: &MealTable,
    rules: &ExpedRules,
    margins: &ProvisionRules,
) -> Result<Provisions, Na> {
    if party_size == 0 || party_size > 4 {
        return Err(na(NaReason::Invalid("party size")));
    }
    let l = &rules.light;
    let h = &rules.hunger;
    let mut light = l.start;
    let mut torches = 0u32;
    let mut food_meals = 0u32;
    let mut hunger_expect = 0.0f64;
    let mut buffer = h.buffer_corridors;
    for step in route {
        match step {
            Step::Walk {
                new_areas,
                explored_areas,
            } => {
                let loss = u32::from(*new_areas) * u32::from(l.new_area_loss)
                    + u32::from(*explored_areas) * u32::from(l.explored_loss);
                light = light.saturating_sub(loss.min(255) as u8);
                torches += use_torches(&mut light, None, l)?;
            }
            Step::Corridor { reentry } => {
                if buffer > 0 {
                    buffer -= 1;
                    continue;
                }
                let band = LightBand::from_level(light)
                    .ok_or_else(|| na(NaReason::Invalid("light above 100")))?;
                let p = if *reentry {
                    h.reentry_chance[band.index()]
                } else {
                    h.first_entry_chance.ok_or(Na {
                        mechanic: Mechanic::HungerFirstEntry,
                        why: NaReason::Unsupported,
                    })?
                };
                hunger_expect += f64::from(p) * f64::from(u32::from(party_size) * h.food_per_hero);
                // A check, if it happens, restarts the buffer; expectation
                // only: the buffer is left as it is (documented approximation).
            }
            Step::Camp { meal, .. } => {
                let row = meals
                    .row(meal)
                    .ok_or_else(|| na(NaReason::MissingInput("meal row")))?;
                food_meals += meal_cost(row, party_size, &rules.camp);
                light = l.camp_reset;
                buffer = h.buffer_corridors;
            }
            _ => {}
        }
    }
    Ok(Provisions {
        food: food_meals + hunger_expect.ceil() as u32 + margins.food_margin,
        torches: torches + margins.torch_margin,
    })
}

/// Unit prices. `None` = not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Prices {
    /// Gold per torch (the wiki lists 75 [wiki, second-hand]; pass it in,
    /// there is no default).
    pub torch: Option<u32>,
    /// Gold per food item (not sourced).
    pub food: Option<u32>,
}

/// Total price of `p`, `None` when a needed price is unknown.
pub fn cost(p: &Provisions, prices: &Prices) -> Option<u64> {
    let t = if p.torches == 0 {
        0
    } else {
        u64::from(p.torches) * u64::from(prices.torch?)
    };
    let f = if p.food == 0 {
        0
    } else {
        u64::from(p.food) * u64::from(prices.food?)
    };
    Some(t + f)
}

/// Whether `p` fits the wallet. `Err` (n/a) when the wallet or a price is
/// unknown: the caller must not buy.
pub fn fits_wallet(p: &Provisions, prices: &Prices, wallet: Option<u64>) -> Result<bool, Na> {
    let wallet = wallet.ok_or_else(|| na(NaReason::MissingInput("wallet")))?;
    let c = cost(p, prices).ok_or_else(|| na(NaReason::MissingInput("price")))?;
    Ok(c <= wallet)
}

/// Paired comparison of two plans on the same seeds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairedDiff {
    /// Seeds where both arms had an answer.
    pub n: u32,
    /// Successes of arm A.
    pub a_successes: u32,
    /// Successes of arm B.
    pub b_successes: u32,
    /// `p_a - p_b`.
    pub delta: f64,
    /// Lower end of the 95 % interval of `delta`.
    pub lo: f64,
    /// Upper end.
    pub hi: f64,
}

impl PairedDiff {
    /// The interval does not contain zero.
    pub fn excludes_zero(&self) -> bool {
        self.lo > 0.0 || self.hi < 0.0
    }
}

/// Newcombe's paired-difference interval (method 10): the Wilson intervals of
/// the two success rates (from `dd_core::score::Estimate`, not re-derived
/// here) combined with the correlation of the paired outcomes. Seeds where
/// either arm is `None` (n/a) are dropped and `n` says how many remain; the
/// caller should treat a smaller `n` than it passed as a warning. `None` when
/// the slices differ in length or no seed has two answers.
pub fn paired_difference(a: &[Option<bool>], b: &[Option<bool>]) -> Option<PairedDiff> {
    if a.len() != b.len() {
        return None;
    }
    let (mut n11, mut n10, mut n01, mut n00) = (0u32, 0u32, 0u32, 0u32);
    for (x, y) in a.iter().zip(b) {
        match (x, y) {
            (Some(true), Some(true)) => n11 += 1,
            (Some(true), Some(false)) => n10 += 1,
            (Some(false), Some(true)) => n01 += 1,
            (Some(false), Some(false)) => n00 += 1,
            _ => {}
        }
    }
    let n = n11 + n10 + n01 + n00;
    let ea = Estimate::from_counts(n11 + n10, n)?;
    let eb = Estimate::from_counts(n11 + n01, n)?;
    let (p1, p2) = (ea.p(), eb.p());
    let ((l1, u1), (l2, u2)) = (ea.ci95(), eb.ci95());
    let f = |x: u32| f64::from(x);
    let denom =
        ((f(n11) + f(n10)) * (f(n01) + f(n00)) * (f(n11) + f(n01)) * (f(n10) + f(n00))).sqrt();
    let phi = if denom > 0.0 {
        (f(n11) * f(n00) - f(n10) * f(n01)) / denom
    } else {
        0.0
    };
    let delta = p1 - p2;
    let lo = delta
        - ((p1 - l1).powi(2) + (u2 - p2).powi(2) - 2.0 * phi * (p1 - l1) * (u2 - p2))
            .max(0.0)
            .sqrt();
    let hi = delta
        + ((u1 - p1).powi(2) + (p2 - l2).powi(2) - 2.0 * phi * (u1 - p1) * (p2 - l2))
            .max(0.0)
            .sqrt();
    Some(PairedDiff {
        n,
        a_successes: n11 + n10,
        b_successes: n11 + n01,
        delta,
        lo: lo.max(-1.0),
        hi: hi.min(1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exped::{AmbushSpec, Fidelity, ledger_entry};
    use dd_sim::camp::MealRow;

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

    fn flags(v: &[u8]) -> Vec<Option<bool>> {
        v.iter()
            .map(|&x| match x {
                2 => None,
                x => Some(x == 1),
            })
            .collect()
    }

    #[test]
    fn provisioning_row_is_approximated_in_the_ledger() {
        assert_eq!(
            ledger_entry(Mechanic::Provisioning).fidelity,
            Fidelity::Approximated
        );
    }

    #[test]
    fn firewood_short_is_unknown_not_zero() {
        assert_eq!(firewood_granted(Length::Short), None);
        assert_eq!(firewood_granted(Length::Medium), Some(1));
        assert_eq!(firewood_granted(Length::Long), Some(2));
    }

    #[test]
    fn torch_count_from_dry_run() {
        // Start 100; walk -42 -> 58 (above 50: none); walk -42 -> 16: two
        // torches (16->41->66); walk -42 -> 24: two torches (24->49->74).
        let walk = Step::Walk {
            new_areas: 6,
            explored_areas: 6,
        };
        let route = vec![walk.clone(), walk.clone(), walk];
        let p = rule_provisions(
            &route,
            4,
            &meals(),
            &ExpedRules::default(),
            &ProvisionRules {
                torch_margin: 0,
                food_margin: 0,
            },
        )
        .unwrap();
        assert_eq!(p.torches, 4);
        assert_eq!(p.food, 0);
    }

    #[test]
    fn camp_adds_meal_food_and_resets_light() {
        let walk = Step::Walk {
            new_areas: 6,
            explored_areas: 6,
        };
        let camp = Step::Camp {
            meal: "feast".into(),
            ambush: AmbushSpec::Prevented,
            skills: false,
        };
        // walk (58), walk (16 -> 2 torches), camp (light 100), walk (58).
        let route = vec![walk.clone(), walk.clone(), camp, walk];
        let p = rule_provisions(
            &route,
            4,
            &meals(),
            &ExpedRules::default(),
            &ProvisionRules {
                torch_margin: 0,
                food_margin: 0,
            },
        )
        .unwrap();
        assert_eq!(p.torches, 2);
        assert_eq!(p.food, 8, "feast for four heroes");
    }

    #[test]
    fn unknown_inputs_are_na() {
        let rules = ExpedRules::default();
        let m = ProvisionRules::default();
        // First-entry corridor after the buffer, no first-entry chance.
        let route = vec![Step::Corridor { reentry: false }; 3];
        let e = rule_provisions(&route, 4, &meals(), &rules, &m).unwrap_err();
        assert_eq!(e.mechanic, Mechanic::HungerFirstEntry);
        let camp = vec![Step::Camp {
            meal: "unknown_meal".into(),
            ambush: AmbushSpec::Prevented,
            skills: false,
        }];
        assert!(rule_provisions(&camp, 4, &meals(), &rules, &m).is_err());
        assert!(rule_provisions(&[], 0, &meals(), &rules, &m).is_err());
    }

    #[test]
    fn price_and_wallet() {
        let p = Provisions {
            food: 4,
            torches: 3,
        };
        let prices = Prices {
            torch: Some(75),
            food: Some(10),
        };
        assert_eq!(cost(&p, &prices), Some(3 * 75 + 40));
        assert_eq!(fits_wallet(&p, &prices, Some(265)), Ok(true));
        assert_eq!(fits_wallet(&p, &prices, Some(264)), Ok(false));
        assert!(fits_wallet(&p, &prices, None).is_err());
        let no_food_price = Prices {
            food: None,
            ..prices
        };
        assert_eq!(cost(&p, &no_food_price), None);
        assert!(fits_wallet(&p, &no_food_price, Some(10_000)).is_err());
        // A zero count needs no price.
        let torches_only = Provisions {
            food: 0,
            torches: 2,
        };
        assert_eq!(cost(&torches_only, &no_food_price), Some(150));
    }

    #[test]
    fn newcombe_matches_a_known_value() {
        // Newcombe (1998) paired example: a=12 (both), b=9 (A only),
        // c=2 (B only), d=4 (neither); method 10 gives about 0.0315 to
        // 0.4521 for the difference 7/27. The sign of the correlation term
        // matters: the wrong sign gives a visibly different interval.
        let mut a = Vec::new();
        let mut b = Vec::new();
        for (n, x, y) in [
            (12, true, true),
            (9, true, false),
            (2, false, true),
            (4, false, false),
        ] {
            for _ in 0..n {
                a.push(Some(x));
                b.push(Some(y));
            }
        }
        let d = paired_difference(&a, &b).unwrap();
        assert_eq!((d.n, d.a_successes, d.b_successes), (27, 21, 14));
        assert!((d.delta - 7.0 / 27.0).abs() < 1e-12);
        assert!((d.lo - 0.0315).abs() < 2e-3, "lo {}", d.lo);
        assert!((d.hi - 0.4521).abs() < 2e-3, "hi {}", d.hi);
    }

    #[test]
    fn paired_difference_properties() {
        // Identical arms: delta 0, interval contains 0.
        let a = flags(&[1, 0, 1, 1, 0, 1, 0, 0, 1, 1]);
        let d = paired_difference(&a, &a).unwrap();
        assert_eq!(d.delta, 0.0);
        assert!(!d.excludes_zero());
        // 100 wins vs 100 losses: excludes zero, swapping negates.
        let win = vec![Some(true); 100];
        let lose = vec![Some(false); 100];
        let d = paired_difference(&win, &lose).unwrap();
        assert!((d.delta - 1.0).abs() < 1e-12);
        assert!(d.excludes_zero() && d.lo > 0.9);
        let r = paired_difference(&lose, &win).unwrap();
        assert!((r.delta + d.delta).abs() < 1e-12);
        assert!(r.excludes_zero() && r.hi < -0.9);
        // n/a seeds are dropped and counted.
        let d = paired_difference(&flags(&[1, 2, 0]), &flags(&[0, 1, 2])).unwrap();
        assert_eq!(d.n, 1);
        // Mismatched lengths and empty input have no answer.
        assert!(paired_difference(&win, &lose[..5]).is_none());
        assert!(paired_difference(&[], &[]).is_none());
        // One discordant seed in five cannot separate the arms.
        let d = paired_difference(&flags(&[1, 0, 0, 0, 0]), &flags(&[0, 0, 0, 0, 0])).unwrap();
        assert!(!d.excludes_zero());
        assert!(d.lo <= d.delta && d.delta <= d.hi);
    }
}
