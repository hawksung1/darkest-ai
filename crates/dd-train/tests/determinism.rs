//! Same seed, same result; different seed, different result.

mod common;

use common::{sim_env, sim_net, toy_net, toy_ppo};
use dd_train::{PpoConfig, ToyEnv, Trainer};

fn toy_run(seed: u64) -> Vec<f32> {
    let mut t = Trainer::new(toy_net(), toy_ppo(), seed);
    let mut env = ToyEnv::new(seed, 16);
    for _ in 0..3 {
        let r = t.collect(&mut env).unwrap();
        t.update(&r);
    }
    t.net.flat_weights()
}

#[test]
fn toy_training_is_deterministic_per_seed() {
    assert_eq!(toy_run(7), toy_run(7));
    assert_ne!(toy_run(7), toy_run(8));
}

#[test]
fn sim_training_with_kickstarting_is_deterministic_per_seed() {
    let run = |seed: u64| {
        let cfg = PpoConfig {
            steps: 8,
            minibatch: 32,
            epochs: 2,
            ks_coef: 1.0,
            ..PpoConfig::default()
        };
        let mut t = Trainer::new(sim_net(), cfg, seed);
        let mut env = sim_env(seed, 8);
        let mut ks = Vec::new();
        for _ in 0..2 {
            let r = t.collect(&mut env).unwrap();
            assert_eq!(r.teacher.len(), r.n * r.t * dd_sim::NUM_ACTIONS);
            for (a, m) in r.actions.iter().zip(&r.masks) {
                assert!(m & (1 << a) != 0);
            }
            let s = t.update(&r);
            assert!(s.ks_loss.is_finite() && s.pg_loss.is_finite() && s.v_loss.is_finite());
            ks.push(s.ks_coef);
        }
        assert!(ks[1] < ks[0], "kickstarting weight decays: {ks:?}");
        t.net.flat_weights()
    };
    assert_eq!(run(3), run(3));
}
