//! Microbenchmark for the user's PC (training-speedup.md B1/B2): steps per
//! second of the synthetic fights with a uniformly random legal policy, single
//! env loop and a Rayon batch. Not run by the agents; numbers belong to the
//! machine that runs it.
//!
//! `cargo run --release -p dd-sim --example sim_throughput -- [steps] [envs]`

use std::sync::Arc;
use std::time::Instant;

use dd_sim::{
    BasicEncoder, BatchEnv, DefaultReward, Pcg32, Seed, compile, mask, random_legal, step,
    synthetic,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let steps: usize = args
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(2_000_000);
    let envs: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(1024);
    let c = synthetic::content();
    let scs: Vec<_> = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).expect("compiles"))
        .collect();
    let reward = DefaultReward::default();

    // Single env, one thread.
    let mut policy = Pcg32::new(1, 1);
    let mut episode = 0u32;
    let mut s = scs[0].spawn(&c, Seed::single(0));
    let t = Instant::now();
    for _ in 0..steps {
        if s.outcome.is_over() {
            episode += 1;
            let sc = &scs[episode as usize % scs.len()];
            s = sc.spawn(
                &c,
                Seed {
                    run: 0,
                    env: 0,
                    episode,
                },
            );
        }
        let a = random_legal(mask(&c, &s), &mut policy).expect("legal action");
        step(&c, &mut s, a, &reward).expect("legal");
    }
    let dt = t.elapsed().as_secs_f64();
    println!(
        "single env: {steps} steps, {episode} episodes, {:.0} steps/s",
        steps as f64 / dt
    );

    // Batch with observation encoding, all Rayon threads.
    let mut b = BatchEnv::new(Arc::new(c), Arc::new(scs), BasicEncoder, reward, 0, envs);
    let mut actions = vec![0u8; envs];
    let iters = (steps / envs).max(1);
    let t = Instant::now();
    for _ in 0..iters {
        for (a, e) in actions.iter_mut().zip(&b.envs) {
            *a = random_legal(e.mask, &mut policy).expect("legal action");
        }
        b.step(&actions).expect("legal");
    }
    let dt = t.elapsed().as_secs_f64();
    println!(
        "batch: {envs} envs x {iters} steps on {} threads, {:.0} env-steps/s (incl. encoding)",
        rayon::current_num_threads(),
        (iters * envs) as f64 / dt
    );
}
