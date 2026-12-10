//! Checkpoint round-trip, resume equivalence and corruption handling.

mod common;

use std::collections::BTreeMap;

use common::{toy_net, toy_ppo};
use dd_train::checkpoint::{self, Checkpoint};
use dd_train::{ToyEnv, Trainer};

fn tmpdir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dd-train-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn round_trip_restores_weights_optimizer_and_counters() {
    let mut a = Trainer::new(toy_net(), toy_ppo(), 21);
    let mut env = ToyEnv::new(1, 16);
    for _ in 0..2 {
        let r = a.collect(&mut env).unwrap();
        a.update(&r);
    }
    let dir = tmpdir("rt");
    let path = dir.join("latest.ddck");
    let mut extra = BTreeMap::new();
    extra.insert("stage".to_string(), "ppo".to_string());
    checkpoint::save(&path, &a, &extra).unwrap();
    // No temp file left behind.
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");

    let ck = checkpoint::load(&path).unwrap();
    assert_eq!(ck.header["stage"], "ppo");
    let mut b = Trainer::new(toy_net(), toy_ppo(), 999);
    ck.restore(&mut b).unwrap();
    assert_eq!(b.iteration, 2);
    assert_eq!(b.seed, 21);
    assert_eq!(a.net.flat_weights(), b.net.flat_weights());

    // Same rollout, one more update on each: identical weights means the
    // optimizer state (Adam moments, step count) survived too.
    let r = a.collect(&mut env).unwrap();
    a.update(&r);
    b.update(&r);
    assert_eq!(a.net.flat_weights(), b.net.flat_weights());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fresh_optimizer_differs_from_restored_one() {
    // Guards the test above: without the optimizer state the next step differs.
    let mut a = Trainer::new(toy_net(), toy_ppo(), 22);
    let mut env = ToyEnv::new(2, 16);
    let r = a.collect(&mut env).unwrap();
    a.update(&r);
    let mut b = Trainer::new(toy_net(), toy_ppo(), 22);
    b.net = a.net.clone();
    b.iteration = a.iteration;
    let r = a.collect(&mut env).unwrap();
    a.update(&r);
    b.update(&r);
    assert_ne!(a.net.flat_weights(), b.net.flat_weights());
}

#[test]
fn corrupt_or_mismatched_checkpoints_are_errors() {
    let t = Trainer::new(toy_net(), toy_ppo(), 23);
    let bytes = checkpoint::encode(&t, &BTreeMap::new()).unwrap();
    assert!(Checkpoint::decode(&bytes).is_ok());
    assert!(Checkpoint::decode(&bytes[..bytes.len() - 3]).is_err());
    assert!(Checkpoint::decode(b"garbage").is_err());
    let mut extra = bytes.clone();
    extra.push(0);
    assert!(Checkpoint::decode(&extra).is_err());
    let ck = Checkpoint::decode(&bytes).unwrap();
    let mut other = Trainer::new(
        dd_brain::model::NetConfig {
            hidden: 16,
            ..toy_net()
        },
        toy_ppo(),
        1,
    );
    assert!(ck.restore(&mut other).is_err());
}
