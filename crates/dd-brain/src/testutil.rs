//! Test helpers: synthetic content and states reached by scripted play.

use dd_sim::{
    BattleState, CompiledScenario, Content, DefaultReward, ScriptedPolicy, Seed, compile, step,
    synthetic,
};

/// Synthetic content and its compiled scenarios.
pub fn setup() -> (Content, Vec<CompiledScenario>) {
    let c = synthetic::content();
    let sc = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).expect("synthetic scenario compiles"))
        .collect();
    (c, sc)
}

/// Decision states (a hero is acting) from `episodes` scripted episodes over
/// all scenarios.
pub fn play_states(c: &Content, sc: &[CompiledScenario], episodes: u64) -> Vec<BattleState> {
    let reward = DefaultReward::default();
    let mut out = Vec::new();
    for e in 0..episodes {
        let scen = &sc[e as usize % sc.len()];
        let mut s = scen.spawn(c, Seed::single(e + 1));
        while !s.outcome.is_over() {
            out.push(s);
            let a = ScriptedPolicy.act(c, &s).expect("hero acting");
            step(c, &mut s, a, &reward).expect("legal");
        }
    }
    out
}
