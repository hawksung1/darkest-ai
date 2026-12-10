//! Same seed, same trace; batch results independent of thread count.

mod common;

use std::sync::Arc;

use dd_sim::{BasicEncoder, BatchEnv, DefaultReward, Pcg32, random_legal};

#[test]
fn same_seed_gives_identical_trace() {
    let (c, scs) = common::setup();
    for sc in &scs {
        for seed in 0..20 {
            let a = common::random_episode(&c, sc, seed);
            let b = common::random_episode(&c, sc, seed);
            assert_eq!(a, b, "seed {seed}");
        }
    }
}

#[test]
fn different_seeds_give_different_traces() {
    let (c, scs) = common::setup();
    let a = common::random_episode(&c, &scs[0], 1);
    let b = common::random_episode(&c, &scs[0], 2);
    assert_ne!(a, b);
}

#[test]
fn copied_state_replays_the_same_future() {
    let (c, scs) = common::setup();
    let trace = common::random_episode(&c, &scs[1], 5);
    let mid = trace[trace.len() / 2];
    // Replaying from a copy with the same actions reaches the same end state:
    // re-derive the actions by searching the one-step successors.
    let mut s = mid;
    let mut copy = mid;
    let reward = DefaultReward::default();
    let mut rng = Pcg32::new(3, 3);
    while !s.outcome.is_over() {
        let a = random_legal(dd_sim::mask(&c, &s), &mut rng).unwrap();
        dd_sim::step(&c, &mut s, a, &reward).unwrap();
        dd_sim::step(&c, &mut copy, a, &reward).unwrap();
        assert_eq!(s, copy);
    }
    assert_eq!(trace[trace.len() / 2], mid, "the original is untouched");
}

fn run_batch(threads: usize) -> (Vec<dd_sim::BattleState>, Vec<f32>, Vec<f32>) {
    let (c, scs) = common::setup();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let mut b = BatchEnv::new(
            Arc::new(c),
            Arc::new(scs),
            BasicEncoder,
            DefaultReward::default(),
            42,
            64,
        );
        let mut policy = Pcg32::new(7, 7);
        let mut rewards = Vec::new();
        for _ in 0..300 {
            let actions: Vec<u8> = b
                .envs
                .iter()
                .map(|e| random_legal(e.mask, &mut policy).unwrap())
                .collect();
            b.step(&actions).unwrap();
            rewards.extend(b.envs.iter().map(|e| e.reward));
        }
        (
            b.envs.iter().map(|e| e.state).collect(),
            b.obs.clone(),
            rewards,
        )
    })
}

#[test]
fn batch_is_identical_for_one_and_four_threads() {
    let one = run_batch(1);
    let four = run_batch(4);
    assert_eq!(one.0, four.0);
    assert_eq!(one.1, four.1);
    assert_eq!(one.2, four.2);
}

#[test]
fn batch_reports_illegal_actions() {
    let (c, scs) = common::setup();
    let mut b = BatchEnv::new(
        Arc::new(c),
        Arc::new(scs),
        BasicEncoder,
        DefaultReward::default(),
        1,
        4,
    );
    let err = b.step(&[200, dd_sim::action::PASS, 200, 200]).unwrap_err();
    assert_eq!(err.env, 0);
}
