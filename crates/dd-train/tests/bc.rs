//! Behaviour cloning + DAgger from a teacher.

mod common;

use common::{sim_env, sim_net, toy_net, toy_ppo};
use dd_train::{BcConfig, Dataset, ToyEnv, Trainer, dagger_round};

#[test]
fn bc_loss_decreases_and_student_matches_the_toy_teacher() {
    let mut t = Trainer::new(toy_net(), toy_ppo(), 3);
    let mut env = ToyEnv::new(4, 32);
    let mut data = Dataset::default();
    let cfg = BcConfig {
        rounds: 3,
        steps: 16,
        epochs: 20,
        minibatch: 64,
        lr: 3e-3,
        ..BcConfig::default()
    };
    let r0 = dagger_round(&mut t, &mut env, &mut data, &cfg).unwrap();
    assert_eq!(r0.beta, 1.0, "round 0 is pure behaviour cloning");
    assert!(r0.last_loss < r0.first_loss, "{r0:?}");
    let r1 = dagger_round(&mut t, &mut env, &mut data, &cfg).unwrap();
    assert!(r1.beta < 1.0, "DAgger rounds mix in the student");
    assert!(r1.samples > r0.samples, "dataset is aggregated");
    assert!(r1.agreement > 0.98, "{r1:?}");
}

#[test]
fn bc_on_the_simulator_reduces_cross_entropy_to_the_rule_brain() {
    let mut t = Trainer::new(sim_net(), toy_ppo(), 5);
    let mut env = sim_env(6, 16);
    let mut data = Dataset::default();
    let cfg = BcConfig {
        steps: 24,
        epochs: 8,
        minibatch: 64,
        lr: 3e-3,
        ..BcConfig::default()
    };
    let r0 = dagger_round(&mut t, &mut env, &mut data, &cfg).unwrap();
    assert!(r0.last_loss < r0.first_loss * 0.8, "{r0:?}");
    let r1 = dagger_round(&mut t, &mut env, &mut data, &cfg).unwrap();
    assert!(r1.last_loss.is_finite());
    assert_eq!(t.bc_round, 2);
}
