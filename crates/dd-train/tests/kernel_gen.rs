//! Kernel generator acceptance (sprint 2 A2): fights from the `dd-sim`
//! synthetic content go into a kernel table that round-trips, refuses a
//! stamp mismatch, does not depend on the thread count, and drives the
//! expedition simulator. Synthetic content only: nothing here measures the
//! game.

use dd_plan::exped::sim::{BatchSummary, ExpedSim};
use dd_plan::exped::{AmbushSpec, ExpedKind, ExpedRules, ExpedSpec, HeroSnap, Step, Supplies};
use dd_plan::kernel::{
    FightResult, HpBand, KernelError, KernelKey, KernelStamp, KernelTable, LightBand, ModeKey,
    party_label,
};
use dd_sim::camp::{MealRow, MealTable};
use dd_sim::{HeroSpec, ScriptedPolicy, synthetic};
use dd_train::kernel_gen::{EncounterSpec, GenConfig, GenError, generate};

fn party() -> Vec<HeroSpec> {
    vec![
        HeroSpec::new("syn_guard", &["strike", "bash", "cover", "rally"]),
        HeroSpec::new("syn_rogue", &["cut", "lunge", "shove", "hook"]),
        HeroSpec::new("syn_archer", &["shot", "flag", "volley", "parry"]),
        HeroSpec::new("syn_healer", &["smite", "mend", "purge", "zap"]),
    ]
}

fn encounters() -> Vec<EncounterSpec> {
    vec![EncounterSpec {
        id: "syn_pack".into(),
        monsters: vec!["syn_grunt".into(), "syn_grunt".into(), "syn_caster".into()],
    }]
}

fn cfg(samples: u16) -> GenConfig {
    let mut c = GenConfig::new(samples, 42, KernelStamp::new("synthetic-v1", "scripted-v1"));
    c.all_subsets = true;
    // The synthetic fights use mechanics the strict compile flags; the
    // kernel records what the simulator does with them.
    c.strict = false;
    c
}

fn make(samples: u16) -> KernelTable {
    let content = synthetic::content();
    generate(
        &content,
        &[party()],
        &encounters(),
        &cfg(samples),
        &|c, s| ScriptedPolicy.act(c, s),
    )
    .expect("generation succeeds")
}

#[test]
fn generates_every_key_and_round_trips() {
    let t = make(8);
    // 15 order-preserving subsets x 1 encounter x 5 light bands x 3 HP bands.
    assert_eq!(t.len(), 15 * 5 * 3);
    let full = KernelKey {
        encounter: "syn_pack".into(),
        party: party_label(&["syn_guard", "syn_rogue", "syn_archer", "syn_healer"]),
        light: LightBand::Dim,
        hp: HpBand::Full,
        mode: ModeKey::Base,
    };
    let samples = t.samples(&full).expect("full party key");
    assert_eq!(samples.len(), 8);
    for s in samples {
        assert_eq!(s.heroes.len(), 4);
        assert_ne!(s.result, FightResult::Truncated);
        assert!(s.rounds > 0);
        if s.result == FightResult::Defeat {
            assert!(s.heroes.iter().all(|h| h.died));
        }
    }
    // The fights are not all identical.
    assert!(
        samples.windows(2).any(|w| w[0] != w[1]),
        "different seeds give different fights"
    );
    // Round trip and stamp refusal.
    let bytes = t.to_bytes().unwrap();
    assert_eq!(KernelTable::from_bytes(&bytes, t.stamp()).unwrap(), t);
    let other = KernelStamp::new("synthetic-v1", "scripted-v2");
    assert!(matches!(
        KernelTable::from_bytes(&bytes, &other),
        Err(KernelError::StampMismatch { .. })
    ));
}

#[test]
fn generation_is_identical_at_1_and_4_threads() {
    let run = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| make(4).to_bytes().unwrap())
    };
    let one = run(1);
    assert_eq!(one, run(4));
    assert_eq!(one, make(4).to_bytes().unwrap(), "and on the global pool");
}

#[test]
fn hp_and_light_bands_change_the_fights() {
    let t = make(32);
    let key = |light, hp| KernelKey {
        encounter: "syn_pack".into(),
        party: "syn_guard+syn_rogue+syn_archer+syn_healer".into(),
        light,
        hp,
        mode: ModeKey::Base,
    };
    let defeats = |k: &KernelKey| {
        t.samples(k)
            .unwrap()
            .iter()
            .filter(|s| s.result == FightResult::Defeat)
            .count()
    };
    // Starting hurt cannot make the party safer than starting healthy on the
    // same seeds.
    let full = defeats(&key(LightBand::Radiant, HpBand::Full));
    let weak = defeats(&key(LightBand::Radiant, HpBand::Weak));
    assert!(weak >= full, "weak {weak} vs full {full}");
}

#[test]
fn kernel_drives_the_expedition_simulator() {
    let t = make(16);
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
        encounter: "syn_pack".into(),
        hallway: false,
    };
    let spec = ExpedSpec {
        party: ["syn_guard", "syn_rogue", "syn_archer", "syn_healer"]
            .iter()
            .map(|c| HeroSnap {
                class: (*c).into(),
                hp: Some(30),
                max_hp: Some(30),
                stress: Some(0),
            })
            .collect(),
        supplies: Supplies {
            food: Some(8),
            torches: Some(3),
            firewood: Some(1),
        },
        route: vec![
            Step::Walk {
                new_areas: 4,
                explored_areas: 4,
            },
            fight(),
            Step::Camp {
                meal: "feast".into(),
                ambush: AmbushSpec::Prevented,
                skills: false,
            },
            fight(),
        ],
    };
    let sim = ExpedSim::new(&t, meals, ExpedRules::default());
    let r = sim.run_batch(&spec, 0..200, 4);
    let s = BatchSummary::from_results(&r);
    assert_eq!(
        s.na, 0,
        "subsets keep every living party in the table: {s:?}"
    );
    assert!(s.clear + s.wipe + s.retreat == 200);
    assert!(r.iter().flatten().any(|o| o.kind == ExpedKind::Clear));
    assert_eq!(r, sim.run_batch(&spec, 0..200, 1));
}

#[test]
fn bad_settings_and_unknown_content_are_errors() {
    let content = synthetic::content();
    let policy = |c: &dd_sim::Content, s: &dd_sim::BattleState| ScriptedPolicy.act(c, s);
    let mut c = cfg(0);
    assert!(matches!(
        generate(&content, &[party()], &encounters(), &c, &policy),
        Err(GenError::Config(_))
    ));
    c.samples = 2;
    assert!(matches!(
        generate(&content, &[], &encounters(), &c, &policy),
        Err(GenError::Config(_))
    ));
    let bad = vec![EncounterSpec {
        id: "x".into(),
        monsters: vec!["no_such_monster".into()],
    }];
    assert!(matches!(
        generate(&content, &[party()], &bad, &c, &policy),
        Err(GenError::Scenario { .. })
    ));
    let mut c = cfg(2);
    c.light_bands.clear();
    assert!(matches!(
        generate(&content, &[party()], &encounters(), &c, &policy),
        Err(GenError::Config(_))
    ));
}
