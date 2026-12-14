//! The two headline numbers (sprint 2 A5, planner.md 6.2, hud-scoring 7):
//! **P(clear dungeon)** from expedition-simulator rollouts and
//! **P(clear game)** from campaign-simulator rollouts, each with a Wilson
//! 95 % interval from `dd_core::score::Estimate`.
//!
//! Rules:
//! - Only two states exist, [`dd_core::score::HeadlineValue::Unavailable`]
//!   and `Uncalibrated`; this module never makes a calibrated value (the type
//!   has none, and `docs/design/calibration.md` says how one would be earned).
//! - **n/a when any run is n/a** (an estimate that dropped the n/a runs would
//!   be a guess, rule 3) and when no simulation or no spec is given. The
//!   reason is mapped to [`Unavailable`]: an input that is `None` is
//!   `MissingInput`, a malformed input or an empty batch is
//!   `InvalidEstimate`, and a mechanic or kernel key the model cannot
//!   simulate is `NoSimulation` (the dd-core type has no finer class).
//! - "Clear dungeon" is goal met and party back, hero deaths do not
//!   disqualify (planner open question Q1); P(no death) is reported beside
//!   it. "Clear game" is the final quest done with its own clock reading
//!   inside the mode limits ([`crate::campaign`]).
//! - Reports carry the model version, the fight-kernel stamp and the limit
//!   source, so a logged number can be tied to what produced it, and the
//!   list of mechanics the campaign model omits.
//!
//! Text for the HUD goes through message keys ([`headline_text`]); the
//! English strings here are the default catalog entries, the keys still need
//! adding to the `dd-ui` Fluent catalogs when a HUD consumer is wired (not
//! done here).

use std::ops::Range;

use dd_core::score::{Estimate, Headline, HeadlineKind, HeadlineValue, Unavailable};

use crate::campaign::LimitSource;
use crate::campaign_sim::{
    CampaignNa, CampaignSim, CampaignSpec, GameEnd, GameRun, MODEL_VERSION, NaClass, TownPolicy,
    exped_reason_class, first_na, omitted_mechanics,
};
use crate::exped::sim::ExpedSim;
use crate::exped::{ExpedKind, ExpedSpec, Na, RunOutcome};
use crate::kernel::KernelStamp;

fn unavailable_of(class: NaClass) -> Unavailable {
    match class {
        NaClass::Missing => Unavailable::MissingInput,
        NaClass::Invalid => Unavailable::InvalidEstimate,
        NaClass::NoSimulation => Unavailable::NoSimulation,
    }
}

/// What produced a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimStamp {
    /// Model version ([`MODEL_VERSION`] for the campaign layer, the expedition
    /// simulator's own name for the dungeon headline).
    pub model: &'static str,
    /// Stamp of the fight kernel.
    pub kernel: KernelStamp,
}

pub use crate::exped::sim::EXPED_MODEL_VERSION;

// ---------------------------------------------------------------------------
// P(clear dungeon)

/// P(clear dungeon) and its companions.
#[derive(Debug, Clone, PartialEq)]
pub struct DungeonReport {
    /// The headline value (`Unavailable` or `Uncalibrated`).
    pub headline: Headline,
    /// What produced it (`None` when no simulation was given).
    pub stamp: Option<SimStamp>,
    /// Rollouts asked for.
    pub runs: u32,
    /// Rollouts that ended `Clear`.
    pub clear: u32,
    /// Rollouts that ended `Retreat`.
    pub retreat: u32,
    /// Rollouts that ended `Wipe`.
    pub wipe: u32,
    /// Rollouts that were n/a.
    pub na: u32,
    /// P(clear with no hero death), beside the headline (planner Q1);
    /// `None` when the headline is unavailable.
    pub p_no_death: Option<Estimate>,
    /// Mean hero deaths per rollout; `None` when the headline is
    /// unavailable.
    pub expected_deaths: Option<f64>,
    /// The first n/a in seed order, if any.
    pub first_na: Option<Na>,
}

/// P(clear dungeon): the share of expedition-sim rollouts of `spec` on
/// `seeds` that end with the goal met and the party back. `sim` or `spec`
/// `None` is "no simulation" / "missing input" (never a number).
pub fn clear_dungeon(
    sim: Option<(&ExpedSim<'_>, &KernelStamp)>,
    spec: Option<&ExpedSpec>,
    seeds: Range<u64>,
    threads: usize,
) -> DungeonReport {
    let kind = HeadlineKind::ClearDungeon;
    let empty = |why: Unavailable, stamp: Option<SimStamp>| DungeonReport {
        headline: Headline::unavailable(kind, why),
        stamp,
        runs: 0,
        clear: 0,
        retreat: 0,
        wipe: 0,
        na: 0,
        p_no_death: None,
        expected_deaths: None,
        first_na: None,
    };
    let Some((sim, kernel)) = sim else {
        return empty(Unavailable::NoSimulation, None);
    };
    let stamp = SimStamp {
        model: EXPED_MODEL_VERSION,
        kernel: kernel.clone(),
    };
    let Some(spec) = spec else {
        return empty(Unavailable::MissingInput, Some(stamp));
    };
    let rs = sim.run_batch(spec, seeds, threads);
    dungeon_report_from(&rs, stamp)
}

/// Builds the report from finished rollouts (exposed so a caller that
/// already ran the batch can reuse the arithmetic).
pub fn dungeon_report_from(rs: &[Result<RunOutcome, Na>], stamp: SimStamp) -> DungeonReport {
    let kind = HeadlineKind::ClearDungeon;
    let mut rep = DungeonReport {
        headline: Headline::unavailable(kind, Unavailable::InvalidEstimate),
        stamp: Some(stamp),
        runs: rs.len() as u32,
        clear: 0,
        retreat: 0,
        wipe: 0,
        na: 0,
        p_no_death: None,
        expected_deaths: None,
        first_na: None,
    };
    let (mut clear_no_death, mut deaths) = (0u32, 0u64);
    for r in rs {
        match r {
            Ok(o) => {
                match o.kind {
                    ExpedKind::Clear => {
                        rep.clear += 1;
                        if o.deaths == 0 {
                            clear_no_death += 1;
                        }
                    }
                    ExpedKind::Retreat => rep.retreat += 1,
                    ExpedKind::Wipe => rep.wipe += 1,
                }
                deaths += u64::from(o.deaths);
            }
            Err(n) => {
                rep.na += 1;
                rep.first_na.get_or_insert(*n);
            }
        }
    }
    if let Some(n) = rep.first_na {
        rep.headline = Headline::unavailable(kind, unavailable_of(exped_reason_class(n.why)));
        return rep;
    }
    rep.headline = Headline::uncalibrated_from_counts(kind, rep.clear, rep.runs);
    if rep.headline.estimate().is_some() {
        rep.p_no_death = Estimate::from_counts(clear_no_death, rep.runs);
        rep.expected_deaths = Some(deaths as f64 / f64::from(rep.runs));
    }
    rep
}

// ---------------------------------------------------------------------------
// P(clear game)

/// P(clear game) and its companions.
#[derive(Debug, Clone, PartialEq)]
pub struct GameReport {
    /// The headline value (`Unavailable` or `Uncalibrated`).
    pub headline: Headline,
    /// What produced it (`None` when no simulation was given).
    pub stamp: Option<SimStamp>,
    /// Id of the town policy.
    pub policy: Option<String>,
    /// Where the mode limits came from; `WikiUnverified` means second-hand
    /// numbers (Stygian 86 / 12, Bloodmoon 100 / 16).
    pub limit_source: Option<LimitSource>,
    /// Mechanics the campaign model omits (it never answers n/a for them).
    pub omitted: Vec<&'static str>,
    /// Rollouts asked for.
    pub runs: u32,
    /// Rollouts that cleared the game.
    pub cleared: u32,
    /// Rollouts that failed on the week limit.
    pub failed_week: u32,
    /// Rollouts that failed on the death limit.
    pub failed_deaths: u32,
    /// Rollouts that were n/a.
    pub na: u32,
    /// The first n/a in seed order, if any.
    pub first_na: Option<CampaignNa>,
}

/// P(clear game): the share of campaign-sim rollouts of `spec` under
/// `policy` on `seeds` that finish the final quest inside the mode limits.
/// `sim` or `spec` `None` is "no simulation" / "missing input".
pub fn clear_game(
    sim: Option<&CampaignSim<'_, '_>>,
    spec: Option<&CampaignSpec>,
    policy: &dyn TownPolicy,
    seeds: Range<u64>,
    threads: usize,
) -> GameReport {
    let kind = HeadlineKind::ClearGame;
    let mut rep = GameReport {
        headline: Headline::unavailable(kind, Unavailable::NoSimulation),
        stamp: None,
        policy: None,
        limit_source: spec.map(|s| s.limits.source),
        omitted: omitted_mechanics(),
        runs: 0,
        cleared: 0,
        failed_week: 0,
        failed_deaths: 0,
        na: 0,
        first_na: None,
    };
    let Some(sim) = sim else {
        return rep;
    };
    rep.stamp = Some(SimStamp {
        model: MODEL_VERSION,
        kernel: sim.kernel_stamp().clone(),
    });
    rep.policy = Some(policy.id().to_owned());
    let Some(spec) = spec else {
        rep.headline = Headline::unavailable(kind, Unavailable::MissingInput);
        return rep;
    };
    let rs = sim.run_batch(spec, policy, seeds, threads);
    game_report_fill(&mut rep, &rs);
    rep
}

fn game_report_fill(rep: &mut GameReport, rs: &[Result<GameRun, CampaignNa>]) {
    use crate::campaign::FailReason;
    let kind = HeadlineKind::ClearGame;
    rep.runs = rs.len() as u32;
    for r in rs {
        match r {
            Ok(g) => match g.end {
                GameEnd::Cleared => rep.cleared += 1,
                GameEnd::Failed(FailReason::WeekLimit) => rep.failed_week += 1,
                GameEnd::Failed(FailReason::DeathLimit) => rep.failed_deaths += 1,
            },
            Err(_) => rep.na += 1,
        }
    }
    rep.first_na = first_na(rs);
    rep.headline = match rep.first_na {
        Some(n) => Headline::unavailable(kind, unavailable_of(n.class())),
        None => Headline::uncalibrated_from_counts(kind, rep.cleared, rep.runs),
    };
}

// ---------------------------------------------------------------------------
// HUD text (message keys with English defaults)

/// A message key with its English default text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlineText {
    /// Message key (to be added to the dd-ui catalogs when wired).
    pub key: &'static str,
    /// English default text.
    pub english: String,
}

/// Label key of a headline kind.
pub fn kind_key(kind: HeadlineKind) -> &'static str {
    match kind {
        HeadlineKind::ClearDungeon => "plan-headline-clear-dungeon",
        HeadlineKind::ClearGame => "plan-headline-clear-game",
    }
}

/// The text a HUD shows for a headline: "n/a: no simulation yet" when there
/// is no simulation, another "n/a: ..." for the other reasons, and the
/// percent with its interval and the word "uncalibrated" for an estimate.
/// The percent is rounded to the nearest whole percent, the interval is
/// widened outward to whole percents so it still contains the point.
pub fn headline_text(h: &Headline) -> HeadlineText {
    match &h.value {
        HeadlineValue::Unavailable(Unavailable::NoSimulation) => HeadlineText {
            key: "plan-headline-na-no-simulation",
            english: "n/a: no simulation yet".to_owned(),
        },
        HeadlineValue::Unavailable(Unavailable::MissingInput) => HeadlineText {
            key: "plan-headline-na-missing-input",
            english: "n/a: an input was not read".to_owned(),
        },
        HeadlineValue::Unavailable(Unavailable::InvalidEstimate) => HeadlineText {
            key: "plan-headline-na-invalid",
            english: "n/a: no valid estimate".to_owned(),
        },
        HeadlineValue::Uncalibrated(e) => {
            let (lo, hi) = e.ci95();
            HeadlineText {
                key: "plan-headline-uncalibrated",
                english: format!(
                    "{:.0}% (uncalibrated, 95% interval {:.0}-{:.0}%, {} rollouts)",
                    e.p() * 100.0,
                    (lo * 100.0).floor(),
                    (hi * 100.0).ceil(),
                    e.rollouts()
                ),
            }
        }
        // `HeadlineValue` is non-exhaustive: an unknown future state is
        // shown as n/a, never as a number.
        _ => HeadlineText {
            key: "plan-headline-na-invalid",
            english: "n/a: no valid estimate".to_owned(),
        },
    }
}

/// The note that must travel with a P(clear game) text: the model is
/// partial, so the number is about the model, not the game.
pub fn game_partial_note(rep: &GameReport) -> HeadlineText {
    HeadlineText {
        key: "plan-headline-clear-game-partial",
        english: format!(
            "partial model: economy/hero growth/Heart not modelled (omitted: {})",
            rep.omitted.join(", ")
        ),
    }
}

/// The text of a P(clear game) report: the headline text followed by the
/// partial-model note, so the percent never appears without it.
pub fn game_text(rep: &GameReport) -> HeadlineText {
    let h = headline_text(&rep.headline);
    let note = game_partial_note(rep);
    HeadlineText {
        key: kind_key(HeadlineKind::ClearGame),
        english: format!("{}; {}", h.english, note.english),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{Clock, Limits, Mode};
    use crate::campaign_sim::{HeroSlot, RulesOnlyTown, Stage, TownRules};
    use crate::exped::{AmbushSpec, ExpedRules, HeroSnap, Step, Supplies};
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

    fn route() -> Vec<Step> {
        let fight = || Step::Fight {
            encounter: ENCOUNTER.into(),
            hallway: false,
        };
        vec![
            Step::Walk {
                new_areas: 6,
                explored_areas: 6,
            },
            fight(),
            Step::Walk {
                new_areas: 6,
                explored_areas: 2,
            },
            fight(),
            Step::Camp {
                meal: "feast".into(),
                ambush: AmbushSpec::Prevented,
                skills: false,
            },
            Step::Walk {
                new_areas: 6,
                explored_areas: 2,
            },
            fight(),
        ]
    }

    fn supplies(torches: u32) -> Supplies {
        Supplies {
            food: Some(14),
            torches: Some(torches),
            firewood: Some(1),
        }
    }

    fn exped_spec(torches: u32) -> ExpedSpec {
        ExpedSpec {
            party: CLASSES
                .iter()
                .map(|c| HeroSnap {
                    class: (*c).into(),
                    hp: Some(40),
                    max_hp: Some(40),
                    stress: Some(0),
                })
                .collect(),
            supplies: supplies(torches),
            route: route(),
        }
    }

    fn campaign_spec(torches: u32) -> CampaignSpec {
        CampaignSpec {
            limits: Limits::wiki_unverified(Mode::Stygian),
            clock: Clock {
                week: Some(1),
                hero_deaths: Some(0),
            },
            roster: Some(
                CLASSES
                    .iter()
                    .map(|c| HeroSlot {
                        class: (*c).into(),
                        max_hp: Some(40),
                        stress: Some(0),
                    })
                    .collect(),
            ),
            done_stages: Some(0),
            ladder: (0..3)
                .map(|i| Stage {
                    id: format!("s{i}"),
                    route: route(),
                    supplies: supplies(torches),
                    party_size: 4,
                    weeks: 1,
                    boss: false,
                    is_final: i == 2,
                })
                .collect(),
        }
    }

    fn town() -> RulesOnlyTown {
        RulesOnlyTown {
            rules: TownRules::placeholder(CLASSES.iter().map(|c| (*c).to_owned()).collect(), 40),
        }
    }

    fn est(h: &Headline) -> Estimate {
        *h.estimate().expect("an estimate")
    }

    #[test]
    fn no_simulation_or_no_spec_is_na_and_the_text_says_so() {
        let d = clear_dungeon(None, None, 0..10, 1);
        assert_eq!(
            d.headline.value,
            HeadlineValue::Unavailable(Unavailable::NoSimulation)
        );
        assert!(d.stamp.is_none());
        let t = headline_text(&d.headline);
        assert_eq!(t.key, "plan-headline-na-no-simulation");
        assert_eq!(t.english, "n/a: no simulation yet");

        let p = town();
        let g = clear_game(None, Some(&campaign_spec(4)), &p, 0..10, 1);
        assert_eq!(
            g.headline.value,
            HeadlineValue::Unavailable(Unavailable::NoSimulation)
        );
        assert_eq!(headline_text(&g.headline).english, "n/a: no simulation yet");
        assert!(g.stamp.is_none());
        assert_eq!(
            g.omitted,
            [
                "economy",
                "hero_growth",
                "final_fight",
                "town_time",
                "same_week_dispatch",
                "dungeon_rerun"
            ]
        );
        assert!(
            game_text(&g)
                .english
                .contains("partial model: economy/hero growth/Heart not modelled")
        );

        // A simulation without a spec: missing input, not a number.
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let d = clear_dungeon(Some((&exped, kernel.stamp())), None, 0..10, 1);
        assert_eq!(
            d.headline.value,
            HeadlineValue::Unavailable(Unavailable::MissingInput)
        );
        assert!(d.stamp.is_some());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        let g = clear_game(Some(&sim), None, &p, 0..10, 1);
        assert_eq!(
            g.headline.value,
            HeadlineValue::Unavailable(Unavailable::MissingInput)
        );
        assert_eq!(
            headline_text(&g.headline).english,
            "n/a: an input was not read"
        );
        // An empty seed range is an invalid estimate, not 0 % or 100 %.
        let g = clear_game(Some(&sim), Some(&campaign_spec(4)), &p, 5..5, 1);
        assert_eq!(
            g.headline.value,
            HeadlineValue::Unavailable(Unavailable::InvalidEstimate)
        );
    }

    #[test]
    fn any_na_run_makes_the_headline_na_with_a_mapped_reason() {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        let p = town();

        // An unread supply: missing input.
        let mut e = exped_spec(4);
        e.supplies.food = None;
        let d = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..50, 2);
        assert_eq!(d.na, 50);
        assert_eq!(
            d.headline.value,
            HeadlineValue::Unavailable(Unavailable::MissingInput)
        );
        assert!(d.p_no_death.is_none() && d.expected_deaths.is_none());
        assert!(d.first_na.is_some());

        // An unsupported step: no simulation for it.
        let mut e = exped_spec(4);
        e.route.push(Step::Boss);
        let d = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..20, 1);
        assert_eq!(
            d.headline.value,
            HeadlineValue::Unavailable(Unavailable::NoSimulation)
        );

        // Campaign: an unread clock and an unsupported final-quest boss.
        let mut c = campaign_spec(4);
        c.clock.week = None;
        let g = clear_game(Some(&sim), Some(&c), &p, 0..20, 2);
        assert_eq!(g.na, 20);
        assert_eq!(
            g.headline.value,
            HeadlineValue::Unavailable(Unavailable::MissingInput)
        );
        let mut c = campaign_spec(4);
        c.ladder[2].route.push(Step::Boss);
        let g = clear_game(Some(&sim), Some(&c), &p, 0..20, 2);
        assert_eq!(
            g.headline.value,
            HeadlineValue::Unavailable(Unavailable::NoSimulation),
            "a ladder whose boss the model cannot simulate has no number"
        );
        assert!(g.first_na.is_some());

        // One n/a run among many still withholds the number: mix a
        // kernel-missing party into the roster for some seeds only is not
        // possible per seed, so check the arithmetic on a hand-built batch.
        let ok = RunOutcome {
            kind: ExpedKind::Clear,
            deaths: 0,
            steps_done: 1,
            light: 50,
            food: 1,
            torches: 1,
            firewood: None,
            hp_sum: 10,
            stress_sum: 0,
            hunger_refusals: 0,
            camps_skipped: 0,
        };
        let mut rs: Vec<Result<RunOutcome, Na>> = vec![Ok(ok); 99];
        rs.push(Err(Na {
            mechanic: crate::exped::Mechanic::Curio,
            why: crate::exped::NaReason::Unsupported,
        }));
        let st = SimStamp {
            model: EXPED_MODEL_VERSION,
            kernel: kernel.stamp().clone(),
        };
        let rep = dungeon_report_from(&rs, st);
        assert_eq!((rep.clear, rep.na), (99, 1));
        assert_eq!(
            rep.headline.value,
            HeadlineValue::Unavailable(Unavailable::NoSimulation)
        );
    }

    #[test]
    fn clear_dungeon_counts_and_is_never_calibrated() {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        // Few torches: the demo kernel makes the dark deadly, so the share
        // is strictly inside (0, 1).
        let e = exped_spec(0);
        let d = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..400, 2);
        assert_eq!(d.runs, 400);
        assert_eq!(d.clear + d.retreat + d.wipe, 400);
        assert_eq!(d.na, 0);
        let h = est(&d.headline);
        assert_eq!(h.rollouts(), 400);
        assert!((h.p() - f64::from(d.clear) / 400.0).abs() < 1e-12);
        assert!(!d.headline.is_calibrated());
        assert!(matches!(d.headline.value, HeadlineValue::Uncalibrated(_)));
        let nd = d.p_no_death.unwrap();
        assert!(nd.p() <= h.p(), "no-death clears are a subset of clears");
        assert!(d.expected_deaths.unwrap() >= 0.0);
        assert_eq!(d.stamp.as_ref().unwrap().kernel, *kernel.stamp());
        assert_eq!(d.stamp.as_ref().unwrap().model, EXPED_MODEL_VERSION);
        let t = headline_text(&d.headline);
        assert_eq!(t.key, "plan-headline-uncalibrated");
        assert!(t.english.contains("uncalibrated"), "{}", t.english);
        // Same seeds, same answer at any thread count.
        let d4 = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..400, 4);
        assert_eq!(d, d4);
    }

    /// The invariants of the acceptance list: P in [0,1], the interval
    /// contains the point estimate and lies in [0,1], ten times the
    /// rollouts narrows it.
    #[test]
    fn invariants_hold_and_ten_times_the_rollouts_narrow_the_interval() {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        let p = town();

        for (name, dungeon_torches, campaign_torches) in
            [("dark", 0u32, 0u32), ("lit", 5, 5), ("mixed", 1, 2)]
        {
            let e = exped_spec(dungeon_torches);
            let c = campaign_spec(campaign_torches);
            let small_d = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..100, 2);
            let big_d = clear_dungeon(Some((&exped, kernel.stamp())), Some(&e), 0..1000, 2);
            let small_g = clear_game(Some(&sim), Some(&c), &p, 0..100, 2);
            let big_g = clear_game(Some(&sim), Some(&c), &p, 0..1000, 2);
            for (what, small, big) in [
                ("dungeon", &small_d.headline, &big_d.headline),
                ("game", &small_g.headline, &big_g.headline),
            ] {
                let (s, b) = (est(small), est(big));
                for e in [s, b] {
                    let (lo, hi) = e.ci95();
                    assert!((0.0..=1.0).contains(&e.p()), "{name} {what}");
                    // A tolerance for float error at p = 0 or 1 (the Wilson bound
                    // there can miss the point by about 1e-16).
                    assert!(0.0 <= lo && hi <= 1.0);
                    assert!(
                        lo <= e.p() + 1e-12 && e.p() <= hi + 1e-12,
                        "{lo} {} {hi}",
                        e.p()
                    );
                }
                let (sl, sh) = s.ci95();
                let (bl, bh) = b.ci95();
                assert!(
                    bh - bl < sh - sl,
                    "{name} {what}: 10x rollouts narrow the interval: {} vs {}",
                    bh - bl,
                    sh - sl
                );
            }
        }
    }

    #[test]
    fn clear_game_report_has_counts_stamp_and_limit_source() {
        let kernel = demo::table();
        let exped = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let sim = CampaignSim::new(&exped, kernel.stamp().clone());
        let p = town();
        let c = campaign_spec(0);
        let g = clear_game(Some(&sim), Some(&c), &p, 0..300, 3);
        assert_eq!(g.runs, 300);
        assert_eq!(g.na, 0);
        assert_eq!(g.cleared + g.failed_week + g.failed_deaths, 300);
        assert_eq!(g.limit_source, Some(LimitSource::WikiUnverified));
        assert_eq!(g.policy.as_deref(), Some("rules-only-town-v0"));
        assert_eq!(g.stamp.as_ref().unwrap().model, MODEL_VERSION);
        assert!(!g.omitted.is_empty());
        assert!((est(&g.headline).p() - f64::from(g.cleared) / 300.0).abs() < 1e-12);
        assert!(!g.headline.is_calibrated());
        // Deterministic across thread counts.
        assert_eq!(g, clear_game(Some(&sim), Some(&c), &p, 0..300, 1));
    }

    #[test]
    fn headline_text_rounds_so_the_interval_contains_the_point() {
        for (s, n) in [(0, 10), (10, 10), (3, 7), (37, 100), (1, 1000), (999, 1000)] {
            let h = Headline::uncalibrated_from_counts(HeadlineKind::ClearGame, s, n);
            let t = headline_text(&h).english;
            let head = t.split(" (").next().unwrap().to_owned();
            let ci = t.split("interval ").nth(1).unwrap().to_owned();
            let nums: Vec<f64> = format!("{head} {ci}")
                .split(|ch: char| !ch.is_ascii_digit())
                .filter(|x| !x.is_empty())
                .map(|x| x.parse().unwrap())
                .collect();
            let (pt, lo, hi) = (nums[0], nums[1], nums[2]);
            assert!(lo <= pt && pt <= hi, "{t}");
            assert!(t.contains("uncalibrated"));
        }
        let bad = Headline::uncalibrated_from_counts(HeadlineKind::ClearGame, 5, 0);
        assert_eq!(headline_text(&bad).key, "plan-headline-na-invalid");
        assert_ne!(
            kind_key(HeadlineKind::ClearDungeon),
            kind_key(HeadlineKind::ClearGame)
        );
    }
}
