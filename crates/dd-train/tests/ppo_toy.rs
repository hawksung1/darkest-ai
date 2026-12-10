//! PPO learns a task whose optimum is known, and never acts illegally.

mod common;

use common::{toy_net, toy_ppo};
use dd_train::policy::forward;
use dd_train::{Agent, PpoConfig, ToyEnv, Trainer, VecEnv, evaluate};

/// Trains for `iters` iterations; returns (greedy return, mean probability of
/// the optimal action over fresh states).
fn train(lr: f64, iters: usize) -> (f32, f32) {
    let cfg = PpoConfig { lr, ..toy_ppo() };
    let mut t = Trainer::new(toy_net(), cfg, 1);
    let mut env = ToyEnv::new(11, 32);
    for _ in 0..iters {
        let r = t.collect(&mut env).expect("legal rollout");
        // Every recorded action was legal under its mask.
        for (a, m) in r.actions.iter().zip(&r.masks) {
            assert!(m & (1 << a) != 0, "illegal action {a} under mask {m:#x}");
        }
        t.update(&r);
    }
    let policy = t.policy();
    let mut eval_env = ToyEnv::new(999, 64);
    let greedy = evaluate(&mut eval_env, Agent::Net(&policy, &t.plain), 1, 10).unwrap();
    // Probability of the optimal action, over both phases.
    let mut probe = ToyEnv::new(1234, 64);
    let mut p_opt = 0.0;
    let mut count = 0.0;
    for _ in 0..2 {
        let masks: Vec<u32> = (0..64).map(|i| probe.mask(i)).collect();
        let out = forward(&policy, &t.plain, probe.obs(), &masks);
        let best: Vec<u8> = (0..64).map(|i| probe.optimal(i)).collect();
        for (i, &a) in best.iter().enumerate() {
            p_opt += out.prob(i, a as usize);
            count += 1.0;
        }
        probe.step(&best).unwrap();
    }
    (greedy.mean_return, p_opt / count)
}

#[test]
fn ppo_learns_the_toy_optimum() {
    let (ret, p) = train(3e-3, 30);
    assert!(ret >= 0.99, "greedy return {ret}");
    assert!(p >= 0.9, "probability of the optimal action {p}");
    // Control: the same run without learning stays far from the optimum.
    let (ret0, p0) = train(0.0, 30);
    assert!(
        ret0 < 0.8 && p0 < 0.5,
        "untrained control: return {ret0}, p {p0}"
    );
}

#[test]
fn random_play_is_far_from_optimal() {
    // Sanity check of the task: an untrained net is not already optimal.
    let t = Trainer::new(toy_net(), toy_ppo(), 2);
    let policy = t.policy();
    let mut env = ToyEnv::new(5, 64);
    let s = evaluate(&mut env, Agent::Net(&policy, &t.plain), 1, 10).unwrap();
    assert!(s.mean_return < 0.8, "{}", s.mean_return);
    let mut env = ToyEnv::new(5, 64);
    let teacher = evaluate(&mut env, Agent::Teacher, 1, 10).unwrap();
    assert!((teacher.mean_return - 1.0).abs() < 1e-6);
    assert_eq!(env.num_envs(), 64);
}
