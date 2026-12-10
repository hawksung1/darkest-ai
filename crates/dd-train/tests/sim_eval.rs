//! Evaluation against the rule Brain on common seeds.

mod common;

use common::{sim_env, sim_net, toy_ppo};
use dd_train::{Agent, Trainer, evaluate};

#[test]
fn eval_counts_the_same_number_of_episodes_for_both_agents() {
    let t = Trainer::new(sim_net(), toy_ppo(), 9);
    let policy = t.policy();
    let mut env = sim_env(77, 8);
    let net = evaluate(&mut env, Agent::Net(&policy, &t.plain), 2, 2000).unwrap();
    let mut env = sim_env(77, 8);
    let rule = evaluate(&mut env, Agent::Teacher, 2, 2000).unwrap();
    assert_eq!(net.episodes, 16);
    assert_eq!(rule.episodes, 16);
    assert!((0.0..=1.0).contains(&rule.win_rate()));
    // Same seed, same agent: same result.
    let mut env = sim_env(77, 8);
    assert_eq!(evaluate(&mut env, Agent::Teacher, 2, 2000).unwrap(), rule);
}
