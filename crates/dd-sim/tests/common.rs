//! Helpers shared by the integration tests (included with `mod common;`).
#![allow(dead_code)]

use dd_sim::{
    BattleState, CompiledScenario, Content, DefaultReward, Pcg32, Seed, compile, mask,
    random_legal, step, synthetic,
};

pub fn setup() -> (Content, Vec<CompiledScenario>) {
    let c = synthetic::content();
    let sc = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).expect("synthetic scenario compiles"))
        .collect();
    (c, sc)
}

/// Same as [`setup`] with the retreat action disabled (deeper fights).
pub fn setup_no_retreat() -> (Content, Vec<CompiledScenario>) {
    let (mut c, sc) = setup();
    c.rules.allow_retreat = false;
    (c, sc)
}

/// Plays one episode with a random legal policy; returns every state seen.
pub fn random_episode(c: &Content, sc: &CompiledScenario, seed: u64) -> Vec<BattleState> {
    let mut s = sc.spawn(c, Seed::single(seed));
    let mut policy = Pcg32::new(seed, 99);
    let reward = DefaultReward::default();
    let mut trace = vec![s];
    while !s.outcome.is_over() {
        let a = random_legal(mask(c, &s), &mut policy).expect("non-empty mask");
        step(c, &mut s, a, &reward).expect("legal action");
        trace.push(s);
    }
    trace
}
