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
fn a_diverging_copy_leaves_the_original_future_intact() {
    let (c, scs) = common::setup_no_retreat();
    let reward = DefaultReward::default();
    let mut diverged = 0;
    for seed in 0..10 {
        let (trace, actions) = common::random_episode_with_actions(&c, &scs[1], seed);
        if actions.len() < 2 {
            continue;
        }
        let k = actions.len() / 2;
        let mid = trace[k];
        // Play the copy with other actions to the end ...
        let mut copy = mid;
        let mut rng = Pcg32::new(seed + 1000, 3);
        while !copy.outcome.is_over() {
            let a = random_legal(dd_sim::mask(&c, &copy), &mut rng).unwrap();
            dd_sim::step(&c, &mut copy, a, &reward).unwrap();
        }
        diverged += usize::from(copy != *trace.last().unwrap());
        // ... then the original, from the same point with the recorded
        // actions, still reproduces the recorded trace state by state.
        let mut s = mid;
        for (i, &a) in actions[k..].iter().enumerate() {
            dd_sim::step(&c, &mut s, a, &reward).unwrap();
            assert_eq!(s, trace[k + i + 1], "seed {seed} step {i}");
        }
    }
    assert!(diverged > 0, "the copies really took a different path");
}

#[test]
fn new_mechanics_are_deterministic_and_actually_happen() {
    let (c, scs) = common::setup_mechanics();
    let (mut torch, mut horror, mut disease, mut summoned, mut linked) = (0, 0, 0, 0, 0);
    let mut guarded = 0;
    let lord = c.families.iter().position(|f| f == "syn_lord").unwrap() as u16;
    let fam = |s: &dd_sim::BattleState, m: usize| c.monsters[s.class[m] as usize].family;
    for sc in &scs {
        for seed in 0..40 {
            let a = common::random_episode(&c, sc, seed);
            let b = common::random_episode(&c, sc, seed);
            assert_eq!(a, b, "seed {seed}");
            for w in a.windows(2) {
                let (p, n) = (&w[0], &w[1]);
                torch += usize::from(p.torch != n.torch);
                horror += usize::from((0..4).any(|h| n.horror[h].iter().any(|d| d.rounds > 0)));
                // A max-HP drop only comes from a disease.
                disease += usize::from((0..4).any(|h| n.max_hp[h] < p.max_hp[h]));
                summoned += usize::from((4..8).any(|m| !p.occupied(m) && n.occupied(m)));
                // The last lord died and a unit linked to it vanished in the
                // same step (review test note: an area kill of two units
                // does not count).
                let lord_gone = (4..8).any(|m| p.active(m) && fam(p, m) == lord)
                    && !(4..8).any(|m| n.active(m) && fam(n, m) == lord);
                let link_gone = (4..8).any(|m| {
                    p.active(m)
                        && c.monsters[p.class[m] as usize].life_link == lord
                        && !n.occupied(m)
                });
                linked += usize::from(lord_gone && link_gone);
                guarded += usize::from(
                    (0..8).any(|u| n.guard_by[u] != dd_sim::state::NO_SLOT)
                        && (0..8).all(|u| p.guard_by[u] == dd_sim::state::NO_SLOT),
                );
            }
        }
    }
    for (name, n) in [
        ("torch change", torch),
        ("horror", horror),
        ("disease", disease),
        ("summon", summoned),
        ("life link", linked),
        ("guard", guarded),
    ] {
        assert!(n > 0, "{name} never happened in the random episodes");
    }
}

#[test]
fn new_mechanics_batch_is_identical_for_one_and_four_threads() {
    let run = |threads: usize| {
        let (c, scs) = common::setup_mechanics();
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
                77,
                32,
            );
            let mut policy = Pcg32::new(3, 3);
            for _ in 0..300 {
                let actions: Vec<u8> = b
                    .envs
                    .iter()
                    .map(|e| random_legal(e.mask, &mut policy).unwrap())
                    .collect();
                b.step(&actions).unwrap();
            }
            (
                b.envs.iter().map(|e| e.state).collect::<Vec<_>>(),
                b.obs.clone(),
            )
        })
    };
    assert_eq!(run(1), run(4));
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

#[test]
fn done_envs_keep_their_final_observation() {
    let (c, scs) = common::setup();
    let c = Arc::new(c);
    let mut b = BatchEnv::new(
        c.clone(),
        Arc::new(scs),
        BasicEncoder,
        DefaultReward::default(),
        9,
        8,
    );
    let dim = b.dim();
    let mut policy = Pcg32::new(5, 5);
    let mut checked = 0;
    for _ in 0..200 {
        let before: Vec<dd_sim::BattleState> = b.envs.iter().map(|e| e.state).collect();
        let actions: Vec<u8> = b
            .envs
            .iter()
            .map(|e| random_legal(e.mask, &mut policy).unwrap())
            .collect();
        b.step(&actions).unwrap();
        for (i, e) in b.envs.iter().enumerate() {
            if !e.done {
                continue;
            }
            // Replay the same transition on a copy and encode its end state.
            let mut s = before[i];
            dd_sim::step(&c, &mut s, actions[i], &DefaultReward::default()).unwrap();
            assert!(s.outcome.is_over());
            let mut want = vec![0.0; dim];
            dd_sim::ObsEncoder::encode(&BasicEncoder, &c, &s, &mut want);
            assert_eq!(&b.final_obs[i * dim..(i + 1) * dim], &want[..]);
            assert!(!e.stalled);
            checked += 1;
        }
    }
    assert!(checked > 0, "some episodes ended");
}

#[test]
fn envs_without_any_hero_decision_are_flagged_stalled() {
    let (c, _) = common::setup();
    // A round cap of 0 truncates every episode before the first decision.
    let mut sc = dd_sim::synthetic::scenarios().remove(0);
    sc.max_rounds = Some(0);
    let cs = dd_sim::compile(&c, &sc, true).unwrap();
    let b = BatchEnv::new(
        Arc::new(c),
        Arc::new(vec![cs]),
        BasicEncoder,
        DefaultReward::default(),
        1,
        3,
    );
    assert_eq!(b.stalled_envs().collect::<Vec<_>>(), [0, 1, 2]);
    assert!(b.envs.iter().all(|e| e.mask == 0));
}
