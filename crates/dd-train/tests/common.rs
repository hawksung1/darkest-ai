//! Shared helpers for dd-train integration tests.
#![allow(dead_code)]

use std::sync::Arc;

use dd_brain::OBS_DIM;
use dd_brain::model::NetConfig;
use dd_sim::{NUM_ACTIONS, compile, synthetic};
use dd_train::env::TOY_DIM;
use dd_train::{PpoConfig, SimVecEnv};

pub fn toy_net() -> NetConfig {
    NetConfig {
        obs_dim: TOY_DIM,
        hidden: 32,
        actions: NUM_ACTIONS,
    }
}

pub fn sim_net() -> NetConfig {
    NetConfig {
        obs_dim: OBS_DIM,
        hidden: 32,
        actions: NUM_ACTIONS,
    }
}

pub fn toy_ppo() -> PpoConfig {
    PpoConfig {
        lr: 3e-3,
        total_iters: 80,
        steps: 16,
        epochs: 4,
        minibatch: 64,
        ent_coef: 0.01,
        ks_coef: 0.0,
        ..PpoConfig::default()
    }
}

pub fn sim_env(seed: u64, n: usize) -> SimVecEnv {
    let c = synthetic::content();
    let sc: Vec<_> = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).expect("compiles"))
        .collect();
    SimVecEnv::new(Arc::new(c), Arc::new(sc), seed, n)
}
