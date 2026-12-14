//! Expedition simulator acceptance tests (sprint 2 A2): determinism across
//! thread counts, provisioning arithmetic on paired seeds, the fidelity
//! ledger and the n/a counters. The kernel is the invented `kernel::demo`
//! table, so the numbers say nothing about the game.

use dd_plan::exped::provision::{
    PairedDiff, ProvisionRules, Provisions, paired_difference, rule_provisions,
};
use dd_plan::exped::sim::{BatchSummary, ExpedSim, clear_flags};
use dd_plan::exped::{
    AmbushSpec, ExpedKind, ExpedRules, ExpedSpec, Fidelity, HeroSnap, LEDGER, Mechanic, Na,
    NaReason, RunOutcome, Step, Supplies,
};
use dd_plan::kernel::demo::{self, CLASSES, ENCOUNTER};
use dd_plan::kernel::{KernelTable, ModeKey};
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

fn party() -> Vec<HeroSnap> {
    CLASSES
        .iter()
        .map(|c| HeroSnap {
            class: (*c).into(),
            hp: Some(40),
            max_hp: Some(40),
            stress: Some(0),
        })
        .collect()
}

fn walk() -> Step {
    Step::Walk {
        new_areas: 6,
        explored_areas: 6,
    }
}

fn fight() -> Step {
    Step::Fight {
        encounter: ENCOUNTER.into(),
        hallway: false,
    }
}

fn camp() -> Step {
    Step::Camp {
        meal: "feast".into(),
        ambush: AmbushSpec::Prevented,
        skills: false,
    }
}

/// Two fights, a feast camp, two fights, with re-entry corridors.
fn route() -> Vec<Step> {
    vec![
        walk(),
        Step::Corridor { reentry: true },
        Step::Corridor { reentry: true },
        Step::Corridor { reentry: true },
        Step::Corridor { reentry: true },
        fight(),
        walk(),
        fight(),
        camp(),
        walk(),
        fight(),
        walk(),
        fight(),
    ]
}

fn spec_with(p: Provisions) -> ExpedSpec {
    ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(p.food),
            torches: Some(p.torches),
            firewood: Some(1),
        },
        route: route(),
    }
}

fn rule_supplies(sim_rules: &ExpedRules) -> Provisions {
    rule_provisions(&route(), 4, &meals(), sim_rules, &ProvisionRules::default()).unwrap()
}

fn ok(r: &Result<RunOutcome, Na>) -> &RunOutcome {
    r.as_ref().expect("run has an answer")
}

#[test]
fn same_seed_is_bit_identical_at_1_and_4_threads() {
    let kernel = demo::table();
    let rules = ExpedRules::default();
    let spec = spec_with(Provisions {
        food: 2,
        torches: 0,
    });
    let sim = ExpedSim::new(&kernel, meals(), rules);
    let one = sim.run_batch(&spec, 0..600, 1);
    let four = sim.run_batch(&spec, 0..600, 4);
    let three = sim.run_batch(&spec, 0..600, 3);
    assert_eq!(one.len(), 600);
    assert_eq!(one, four, "1 vs 4 threads");
    assert_eq!(one, three, "1 vs 3 threads");
    assert_eq!(one, sim.run_batch(&spec, 0..600, 1), "repeat");
    // The batch is not a constant: both outcomes occur.
    let s = BatchSummary::from_results(&one);
    assert!(s.clear > 0 && s.wipe > 0, "{s:?}");
    // A different seed range differs.
    assert_ne!(one, sim.run_batch(&spec, 600..1200, 4));
    // Empty and tiny batches.
    assert!(sim.run_batch(&spec, 5..5, 4).is_empty());
    assert_eq!(sim.run_batch(&spec, 7..8, 4).len(), 1);
}

#[test]
fn rule_provisioning_beats_too_few_torches_or_food_on_paired_seeds() {
    const N: u64 = 400;
    let kernel = demo::table();
    let rules = ExpedRules::default();
    let sim = ExpedSim::new(&kernel, meals(), rules.clone());
    let rule = rule_supplies(&rules);
    assert_eq!(rule.torches, 5, "4 dry-run torches + margin 1");
    assert_eq!(rule.food, 13, "feast 8 + ceil(0.6) hunger + margin 4");

    let run = |p: Provisions| {
        let r = sim.run_batch(&spec_with(p), 0..N, 2);
        assert!(r.iter().all(Result::is_ok), "no n/a in this case");
        r
    };
    let a = run(rule);
    let no_torch = run(Provisions { torches: 0, ..rule });
    let no_food = run(Provisions { food: 0, ..rule });

    let sa = BatchSummary::from_results(&a);
    let st = BatchSummary::from_results(&no_torch);
    let sf = BatchSummary::from_results(&no_food);
    eprintln!("N={N} rule={sa:?}\n no_torch={st:?}\n no_food={sf:?}");
    assert!(
        sa.clear >= (N as u32) * 95 / 100,
        "the rule-provisioned party clears: {sa:?}"
    );
    let est = sa.clear_estimate().unwrap();
    assert_eq!(est.rollouts(), N as u32);

    for (name, b) in [("no torches", &no_torch), ("no food", &no_food)] {
        let d: PairedDiff = paired_difference(&clear_flags(&a), &clear_flags(b)).unwrap();
        eprintln!("{name}: {d:?}");
        assert_eq!(d.n, N as u32, "paired seeds, no n/a");
        assert!(d.delta > 0.0, "{name}: rule arm is better");
        assert!(
            d.excludes_zero() && d.lo > 0.0,
            "{name}: Wilson-based 95% interval of the difference excludes zero: {d:?}"
        );
    }
    // Paired seeds: the same seed uses the same fight sample at the same
    // step, so the rule arm never does worse on a seed than the no-torch arm
    // by chance of the dice alone.
    let flags_a = clear_flags(&a);
    let flags_t = clear_flags(&no_torch);
    let rule_loses_alone = flags_a
        .iter()
        .zip(&flags_t)
        .filter(|(x, y)| **x == Some(false) && **y == Some(true))
        .count();
    assert_eq!(rule_loses_alone, 0, "no seed where only the rule arm loses");
}

#[test]
fn light_arithmetic_by_mode() {
    let kernel = demo::table();
    let route = vec![Step::Walk {
        new_areas: 2,
        explored_areas: 3,
    }];
    let spec = ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(0),
            torches: Some(0),
            firewood: None,
        },
        route,
    };
    let base = ExpedSim::new(&kernel, meals(), ExpedRules::for_mode(ModeKey::Base));
    let styg = ExpedSim::new(&kernel, meals(), ExpedRules::for_mode(ModeKey::Stygian));
    assert_eq!(ok(&base.run(&spec, 1)).light, 100 - (2 * 6 + 3));
    assert_eq!(ok(&styg.run(&spec, 1)).light, 100 - (2 * 7 + 3));
    assert_eq!(ok(&base.run(&spec, 1)).kind, ExpedKind::Clear);
}

fn walk_only_spec(steps: &[(u16, u16)], torches: u32) -> ExpedSpec {
    ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(0),
            torches: Some(torches),
            firewood: None,
        },
        route: steps
            .iter()
            .map(|&(n, e)| Step::Walk {
                new_areas: n,
                explored_areas: e,
            })
            .collect(),
    }
}

#[test]
fn torches_are_used_after_the_light_loss_and_counted() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    // 100 -42 = 58 (above 50: none); 58 -42 = 16: two torches 16 -> 41 -> 66.
    let o = *ok(&sim.run(&walk_only_spec(&[(6, 6), (6, 6)], 5), 1));
    assert_eq!((o.light, o.torches), (66, 3));
    // Stock of one: 16 -> 41 and no more.
    let o = *ok(&sim.run(&walk_only_spec(&[(6, 6), (6, 6)], 1), 1));
    assert_eq!((o.light, o.torches), (41, 0));
    // No torches: the light just falls.
    let o = *ok(&sim.run(&walk_only_spec(&[(6, 6), (6, 6)], 0), 1));
    assert_eq!((o.light, o.torches), (16, 0));
}

#[test]
fn light_exactly_on_the_threshold_uses_a_torch() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    // 100 - 50 = 50: at the threshold, so one torch (50 -> 75).
    let o = *ok(&sim.run(&walk_only_spec(&[(0, 50)], 3), 1));
    assert_eq!((o.light, o.torches), (75, 2));
    // 100 - 49 = 51: above the threshold, none.
    let o = *ok(&sim.run(&walk_only_spec(&[(0, 49)], 3), 1));
    assert_eq!((o.light, o.torches), (51, 3));
}

#[test]
fn a_torch_policy_that_cannot_settle_is_na_in_runs_and_dry_runs() {
    let kernel = demo::table();
    let mut rules = ExpedRules::default();
    rules.light.torch_gain = 0;
    let sim = ExpedSim::new(&kernel, meals(), rules.clone());
    let e = sim
        .run(&walk_only_spec(&[(6, 6), (6, 6)], 5), 1)
        .unwrap_err();
    assert_eq!(e.mechanic, Mechanic::TorchUse);
    assert_eq!(sim.counters().get(Mechanic::TorchUse), 1);
    let route = walk_only_spec(&[(6, 6), (6, 6)], 0).route;
    let m = ProvisionRules::default();
    let e = rule_provisions(&route, 4, &meals(), &rules, &m).unwrap_err();
    assert_eq!(e.mechanic, Mechanic::TorchUse);
}

#[test]
fn hunger_eat_and_refuse() {
    let kernel = demo::table();
    let mut rules = ExpedRules::default();
    rules.hunger.reentry_chance = [1.0; 5];
    rules.hunger.buffer_corridors = 0;
    let sim = ExpedSim::new(&kernel, meals(), rules.clone());
    let spec = |food| ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(food),
            torches: Some(0),
            firewood: None,
        },
        route: vec![Step::Corridor { reentry: true }],
    };
    // Hurt heroes eat: 4 food, +5% of 40 HP = 2 HP each.
    let mut s = spec(9);
    for h in &mut s.party {
        h.hp = Some(30);
    }
    let o = *ok(&sim.run(&s, 1));
    assert_eq!((o.food, o.hunger_refusals, o.hp_sum), (5, 0, 4 * 32));
    // Not enough food: refuse, -20% (8 HP) and +20 stress each.
    let o = *ok(&sim.run(&spec(3), 1));
    assert_eq!((o.food, o.hunger_refusals), (3, 1));
    assert_eq!((o.hp_sum, o.stress_sum), (4 * 32, 4 * 20));
    // The buffer blocks the next corridor.
    rules.hunger.buffer_corridors = 1;
    let sim = ExpedSim::new(&kernel, meals(), rules);
    let mut s = spec(3);
    s.route = vec![Step::Corridor { reentry: true }; 3];
    // Buffer 1 at start skips the first; the second refuses and re-arms the
    // buffer; the third is skipped.
    assert_eq!(ok(&sim.run(&s, 1)).hunger_refusals, 1);
}

#[test]
fn refusal_kills_only_when_the_switch_says_so() {
    let kernel = demo::table();
    let mut rules = ExpedRules::default();
    rules.hunger.reentry_chance = [1.0; 5];
    rules.hunger.buffer_corridors = 0;
    let weak = |route: Vec<Step>| ExpedSpec {
        party: party()
            .into_iter()
            .map(|mut h| {
                h.hp = Some(3);
                h
            })
            .collect(),
        supplies: Supplies {
            food: Some(0),
            torches: Some(0),
            firewood: None,
        },
        route,
    };
    let sim = ExpedSim::new(&kernel, meals(), rules.clone());
    let o = *ok(&sim.run(&weak(vec![Step::Corridor { reentry: true }]), 1));
    assert_eq!(o.deaths, 0, "default: HP stays at least 1 [unverified]");
    assert_eq!((o.hunger_refusals, o.hp_sum), (1, 4));
    rules.hunger.refusal_can_kill = true;
    let sim = ExpedSim::new(&kernel, meals(), rules);
    let route = vec![Step::Corridor { reentry: true }, fight()];
    let o = *ok(&sim.run(&weak(route), 1));
    assert_eq!((o.kind, o.deaths, o.steps_done), (ExpedKind::Wipe, 4, 1));
}

#[test]
fn camp_resets_light_spends_firewood_and_skips_without_it() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    let spec = |firewood| ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(8),
            torches: Some(0),
            firewood,
        },
        route: vec![
            Step::Walk {
                new_areas: 9,
                explored_areas: 0,
            },
            camp(),
        ],
    };
    let o = *ok(&sim.run(&spec(Some(1)), 1));
    assert_eq!((o.light, o.food, o.firewood), (100, 0, Some(0)));
    let o = *ok(&sim.run(&spec(Some(0)), 1));
    assert_eq!((o.light, o.food, o.camps_skipped), (100 - 54, 8, 1));
    // Firewood not read: n/a.
    assert_eq!(
        sim.run(&spec(None), 1),
        Err(Na {
            mechanic: Mechanic::SpecInput,
            why: NaReason::MissingInput("supplies.firewood")
        })
    );
}

/// One spec per `Unsupported` ledger row that must come back n/a.
fn probe(m: Mechanic) -> Option<ExpedSpec> {
    let base = |route: Vec<Step>| ExpedSpec {
        party: party(),
        supplies: Supplies {
            food: Some(10),
            torches: Some(0),
            firewood: Some(1),
        },
        route,
    };
    Some(match m {
        Mechanic::HungerFirstEntry => base(vec![Step::Corridor { reentry: false }; 3]),
        Mechanic::CampSkills => base(vec![Step::Camp {
            meal: "feast".into(),
            ambush: AmbushSpec::Prevented,
            skills: true,
        }]),
        Mechanic::Afflictions => {
            let mut s = base(vec![]);
            s.party[0].stress = Some(100);
            s
        }
        Mechanic::Curio => base(vec![Step::Curio]),
        Mechanic::Trap => base(vec![Step::Trap]),
        Mechanic::Obstacle => base(vec![Step::Obstacle]),
        Mechanic::Boss => base(vec![Step::Boss]),
        Mechanic::VoluntaryRetreat => base(vec![Step::VoluntaryRetreat]),
        Mechanic::ShamblerAmbush => base(vec![
            Step::Walk {
                new_areas: 20,
                explored_areas: 0,
            },
            Step::Fight {
                encounter: ENCOUNTER.into(),
                hallway: true,
            },
        ]),
        _ => return None,
    })
}

#[test]
fn every_unsupported_ledger_row_returns_na_and_counts() {
    let kernel = demo::table();
    let mut seen = 0;
    for e in LEDGER
        .iter()
        .filter(|e| e.fidelity == Fidelity::Unsupported)
    {
        let spec =
            probe(e.mechanic).unwrap_or_else(|| panic!("no probe for {}", e.mechanic.name()));
        let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
        let got = sim.run(&spec, 7);
        let na = got.expect_err(e.mechanic.name());
        assert_eq!(na.mechanic, e.mechanic, "{na}");
        assert_eq!(sim.counters().get(e.mechanic), 1, "{}", e.mechanic.name());
        assert_eq!(sim.counters().total(), 1);
        // A second run counts again.
        let _ = sim.run(&spec, 8);
        assert_eq!(sim.counters().get(e.mechanic), 2);
        seen += 1;
    }
    assert!(
        seen >= 9,
        "the ledger lists the unsupported mechanics: {seen}"
    );
    // A probe only exists for unsupported rows.
    for e in LEDGER
        .iter()
        .filter(|e| e.fidelity != Fidelity::Unsupported)
    {
        assert!(probe(e.mechanic).is_none(), "{}", e.mechanic.name());
    }
}

#[test]
fn unread_inputs_and_kernel_gaps_are_na_not_defaults() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    let good = spec_with(Provisions {
        food: 10,
        torches: 5,
    });
    assert!(sim.run(&good, 1).is_ok());
    assert_eq!(sim.counters().total(), 0);

    let mut cases: Vec<(&str, ExpedSpec)> = Vec::new();
    let mut s = good.clone();
    s.party[1].hp = None;
    cases.push(("hero.hp", s));
    let mut s = good.clone();
    s.party[2].max_hp = None;
    cases.push(("hero.max_hp", s));
    let mut s = good.clone();
    s.party[3].stress = None;
    cases.push(("hero.stress", s));
    let mut s = good.clone();
    s.supplies.food = None;
    cases.push(("supplies.food", s));
    let mut s = good.clone();
    s.supplies.torches = None;
    cases.push(("supplies.torches", s));
    for (name, s) in &cases {
        let e = sim.run(s, 1).unwrap_err();
        assert_eq!(e.mechanic, Mechanic::SpecInput, "{name}");
        assert_eq!(e.why, NaReason::MissingInput(name), "{name}");
    }
    assert_eq!(sim.counters().get(Mechanic::SpecInput), cases.len() as u64);

    // A fight the kernel does not hold: no nearby-key fallback.
    let mut s = good.clone();
    s.route = vec![Step::Fight {
        encounter: "not_in_table".into(),
        hallway: false,
    }];
    let e = sim.run(&s, 1).unwrap_err();
    assert_eq!(
        (e.mechanic, e.why),
        (Mechanic::FightKernel, NaReason::KernelMiss)
    );
    // Another mode's key is not the base key either.
    let styg = ExpedSim::new(&kernel, meals(), ExpedRules::for_mode(ModeKey::Stygian));
    let e = styg.run(&good, 1).unwrap_err();
    assert_eq!(e.why, NaReason::KernelMiss);
    // Camp with an unknown meal row.
    let mut s = good;
    s.route = vec![Step::Camp {
        meal: "banquet".into(),
        ambush: AmbushSpec::Prevented,
        skills: false,
    }];
    assert_eq!(sim.run(&s, 1).unwrap_err().mechanic, Mechanic::CampMeal);
    // An unknown camp ambush.
    s.route = vec![Step::Camp {
        meal: "feast".into(),
        ambush: AmbushSpec::Unknown,
        skills: false,
    }];
    assert_eq!(sim.run(&s, 1).unwrap_err().mechanic, Mechanic::CampAmbush);
}

#[test]
fn batch_estimate_is_withheld_when_any_run_is_na() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    let mut s = spec_with(Provisions {
        food: 10,
        torches: 5,
    });
    let r = sim.run_batch(&s, 0..50, 2);
    let sum = BatchSummary::from_results(&r);
    assert_eq!((sum.runs, sum.na), (50, 0));
    let e = sum.clear_estimate().unwrap();
    let (lo, hi) = e.ci95();
    assert!(lo <= e.p() && e.p() <= hi);
    s.route.insert(0, Step::Curio);
    let r = sim.run_batch(&s, 0..50, 2);
    let sum = BatchSummary::from_results(&r);
    assert_eq!(sum.na, 50);
    assert!(sum.clear_estimate().is_none());
    assert_eq!(sim.counters().get(Mechanic::Curio), 50);
}

#[test]
fn one_na_run_in_a_batch_withholds_the_estimate() {
    let kernel = demo::table();
    let sim = ExpedSim::new(&kernel, meals(), ExpedRules::default());
    let s = spec_with(Provisions {
        food: 10,
        torches: 5,
    });
    let mut rs = sim.run_batch(&s, 0..9, 1);
    let mut bad = s.clone();
    bad.route.insert(0, Step::Curio);
    rs.push(sim.run(&bad, 9));
    let sum = BatchSummary::from_results(&rs);
    assert_eq!((sum.runs, sum.na), (10, 1));
    assert!(sum.clear + sum.retreat + sum.wipe == 9);
    assert!(sum.clear_estimate().is_none());
    // Without the n/a run the same nine give an estimate.
    let sum = BatchSummary::from_results(&rs[..9]);
    assert!(sum.clear_estimate().is_some());
}

#[test]
fn kernel_table_in_bytes_gives_the_same_runs() {
    let kernel = demo::table();
    let bytes = kernel.to_bytes().unwrap();
    let back = KernelTable::from_bytes(&bytes, kernel.stamp()).unwrap();
    let spec = spec_with(Provisions {
        food: 2,
        torches: 1,
    });
    let a = ExpedSim::new(&kernel, meals(), ExpedRules::default()).run_batch(&spec, 0..100, 1);
    let b = ExpedSim::new(&back, meals(), ExpedRules::default()).run_batch(&spec, 0..100, 1);
    assert_eq!(a, b);
}
