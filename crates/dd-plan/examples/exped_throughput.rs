//! Expedition simulator throughput (sprint 2 A2 acceptance 5): prints runs
//! per second per thread count. The number is **recorded, not asserted**
//! (planner.md 3.4 "thousands per second" is an unconfirmed goal).
//!
//! The kernel is the invented `kernel::demo` table and the route is a small
//! hand-built one, so the figure measures the run loop and the table lookup
//! only: a real route is longer and a real table is larger.
//!
//! `cargo run --release -p dd-plan --example exped_throughput [runs]`

use std::time::Instant;

use dd_plan::exped::sim::{BatchSummary, ExpedSim};
use dd_plan::exped::{AmbushSpec, ExpedRules, ExpedSpec, HeroSnap, Step, Supplies};
use dd_plan::kernel::demo::{self, CLASSES, ENCOUNTER};
use dd_sim::camp::{MealRow, MealTable};

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200_000);
    let kernel = demo::table();
    let meals = MealTable {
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
    };
    let fight = || Step::Fight {
        encounter: ENCOUNTER.into(),
        hallway: false,
    };
    let walk = || Step::Walk {
        new_areas: 6,
        explored_areas: 6,
    };
    let spec = ExpedSpec {
        party: CLASSES
            .iter()
            .map(|c| HeroSnap {
                class: (*c).into(),
                hp: Some(40),
                max_hp: Some(40),
                stress: Some(0),
            })
            .collect(),
        supplies: Supplies {
            food: Some(10),
            torches: Some(5),
            firewood: Some(1),
        },
        route: vec![
            walk(),
            Step::Corridor { reentry: true },
            fight(),
            walk(),
            fight(),
            Step::Camp {
                meal: "feast".into(),
                ambush: AmbushSpec::Prevented,
                skills: false,
            },
            walk(),
            fight(),
            walk(),
            fight(),
        ],
    };
    let sim = ExpedSim::new(&kernel, meals, ExpedRules::default());
    println!(
        "route: {} steps, kernel: {} keys, runs: {runs}",
        spec.route.len(),
        kernel.len()
    );
    for threads in [1usize, 2, 4] {
        let t = Instant::now();
        let r = sim.run_batch(&spec, 0..runs, threads);
        let secs = t.elapsed().as_secs_f64();
        let s = BatchSummary::from_results(&r);
        println!(
            "threads {threads}: {:.0} runs/s ({secs:.2} s), clear {}/{} na {}",
            runs as f64 / secs,
            s.clear,
            s.runs,
            s.na
        );
    }
}
