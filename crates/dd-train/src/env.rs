//! Vectorised environments the trainer drives: the dd-sim Rayon batch
//! ([`SimVecEnv`]) and a tiny synthetic env with a known optimum ([`ToyEnv`])
//! for correctness tests. The action space is always the fixed `NUM_ACTIONS` actions (dd-sim).

use std::sync::Arc;

use dd_brain::{Brain, FeatureEncoder, RuleBrain};
use dd_sim::{BatchEnv, CompiledScenario, Content, DefaultReward, NUM_ACTIONS, Outcome, Pcg32};
use rayon::prelude::*;

/// Many envs stepped together. After [`VecEnv::step`], an env whose episode
/// ended has already been reset; its observation row is the new episode's first.
pub trait VecEnv {
    /// Number of envs.
    fn num_envs(&self) -> usize;
    /// Observation width.
    fn obs_dim(&self) -> usize;
    /// Observations, `num_envs x obs_dim`, row-major.
    fn obs(&self) -> &[f32];
    /// Legality mask of env `i` (bit `a` = action `a`).
    fn mask(&self, i: usize) -> u32;
    /// Steps every env. Illegal actions are an error.
    fn step(&mut self, actions: &[u8]) -> Result<(), String>;
    /// Reward of env `i`'s last step.
    fn reward(&self, i: usize) -> f32;
    /// Env `i`'s last step ended an episode.
    fn done(&self, i: usize) -> bool;
    /// The ended episode was cut by a step cap (not a true terminal).
    fn truncated(&self, i: usize) -> bool;
    /// The ended episode was a win.
    fn won(&self, i: usize) -> bool;
    /// Teacher action distribution for every env (`num_envs x NUM_ACTIONS`), masked.
    fn teacher_probs(&self, out: &mut [f32]);
}

/// The dd-sim batch with the [`FeatureEncoder`] observation and the rule
/// Brain as teacher.
#[derive(Debug)]
pub struct SimVecEnv {
    /// The batch.
    pub batch: BatchEnv<FeatureEncoder, DefaultReward>,
    /// Teacher.
    pub teacher: RuleBrain,
}

impl SimVecEnv {
    /// `n` envs over `scenarios`, seeded with `run_seed`.
    pub fn new(
        content: Arc<Content>,
        scenarios: Arc<Vec<CompiledScenario>>,
        run_seed: u64,
        n: usize,
    ) -> Self {
        SimVecEnv {
            batch: BatchEnv::new(
                content,
                scenarios,
                FeatureEncoder,
                DefaultReward::default(),
                run_seed,
                n,
            ),
            teacher: RuleBrain::default(),
        }
    }
}

impl VecEnv for SimVecEnv {
    fn num_envs(&self) -> usize {
        self.batch.envs.len()
    }
    fn obs_dim(&self) -> usize {
        self.batch.dim()
    }
    fn obs(&self) -> &[f32] {
        &self.batch.obs
    }
    fn mask(&self, i: usize) -> u32 {
        self.batch.envs[i].mask
    }
    fn step(&mut self, actions: &[u8]) -> Result<(), String> {
        if let Some(i) = (0..self.num_envs()).find(|&i| self.mask(i) == 0) {
            return Err(format!(
                "env {i} has no legal action (scenario ends before any decision)"
            ));
        }
        self.batch.step(actions).map_err(|e| format!("{e:?}"))
    }
    fn reward(&self, i: usize) -> f32 {
        self.batch.envs[i].reward
    }
    fn done(&self, i: usize) -> bool {
        self.batch.envs[i].done
    }
    fn truncated(&self, i: usize) -> bool {
        self.batch.envs[i].truncated
    }
    fn won(&self, i: usize) -> bool {
        self.batch.envs[i].done && self.batch.envs[i].outcome == Outcome::Victory
    }
    fn teacher_probs(&self, out: &mut [f32]) {
        let c = &*self.batch.content;
        let t = &self.teacher;
        out.par_chunks_mut(NUM_ACTIONS)
            .zip(self.batch.envs.par_iter())
            .for_each(|(row, slot)| {
                let d = t.evaluate(c, &slot.state, slot.mask).masked(slot.mask);
                row.copy_from_slice(&d.probs);
            });
    }
}

/// Two-step synthetic task with a known optimum, for trainer tests.
///
/// Step 0: observation one-hot of a context `k` (0..4). Legal: actions
/// 0, 2, 4, 6 and 21; the right one is `2k`; no reward yet. Action 1 is
/// illegal (a policy that ignored the mask would pick it). Step 1: observation
/// says whether step 0 was right; legal 0 and 3. Action 0 pays 1 if step 0 was
/// right (else 0), action 3 always pays 0.3. Optimal return 1.0; uniform
/// random play about 0.25. The teacher is the optimal policy.
#[derive(Debug, Clone)]
pub struct ToyEnv {
    n: usize,
    rng: Vec<Pcg32>,
    ctx: Vec<u8>,
    phase: Vec<u8>,
    right: Vec<bool>,
    obs: Vec<f32>,
    reward: Vec<f32>,
    done: Vec<bool>,
}

/// Observation width of [`ToyEnv`].
pub const TOY_DIM: usize = 6;
const TOY_MASK0: u32 = 1 | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 21);
const TOY_MASK1: u32 = 1 | (1 << 3);

impl ToyEnv {
    /// `n` envs seeded from `seed`.
    pub fn new(seed: u64, n: usize) -> Self {
        let mut e = ToyEnv {
            n,
            rng: (0..n as u64).map(|i| Pcg32::new(seed, i * 2 + 1)).collect(),
            ctx: vec![0; n],
            phase: vec![0; n],
            right: vec![false; n],
            obs: vec![0.0; n * TOY_DIM],
            reward: vec![0.0; n],
            done: vec![false; n],
        };
        for i in 0..n {
            e.reset(i);
        }
        e
    }

    fn reset(&mut self, i: usize) {
        self.ctx[i] = self.rng[i].below(4) as u8;
        self.phase[i] = 0;
        self.right[i] = false;
        self.write_obs(i);
    }

    fn write_obs(&mut self, i: usize) {
        let o = &mut self.obs[i * TOY_DIM..(i + 1) * TOY_DIM];
        o.fill(0.0);
        if self.phase[i] == 0 {
            o[self.ctx[i] as usize] = 1.0;
        } else {
            o[4] = 1.0;
            o[5] = if self.right[i] { 1.0 } else { 0.0 };
        }
    }

    /// The optimal action of env `i`.
    pub fn optimal(&self, i: usize) -> u8 {
        if self.phase[i] == 0 {
            self.ctx[i] * 2
        } else if self.right[i] {
            0
        } else {
            3
        }
    }
}

impl VecEnv for ToyEnv {
    fn num_envs(&self) -> usize {
        self.n
    }
    fn obs_dim(&self) -> usize {
        TOY_DIM
    }
    fn obs(&self) -> &[f32] {
        &self.obs
    }
    fn mask(&self, i: usize) -> u32 {
        if self.phase[i] == 0 {
            TOY_MASK0
        } else {
            TOY_MASK1
        }
    }
    fn step(&mut self, actions: &[u8]) -> Result<(), String> {
        assert_eq!(actions.len(), self.n);
        if let Some(i) = (0..self.n).find(|&i| self.mask(i) & (1u32 << actions[i]) == 0) {
            return Err(format!("illegal action {} in env {i}", actions[i]));
        }
        for (i, &a) in actions.iter().enumerate() {
            if self.phase[i] == 0 {
                self.right[i] = a == self.ctx[i] * 2;
                self.phase[i] = 1;
                self.reward[i] = 0.0;
                self.done[i] = false;
                self.write_obs(i);
            } else {
                self.reward[i] = match (a, self.right[i]) {
                    (0, true) => 1.0,
                    (0, false) => 0.0,
                    _ => 0.3,
                };
                self.done[i] = true;
                self.reset(i);
            }
        }
        Ok(())
    }
    fn reward(&self, i: usize) -> f32 {
        self.reward[i]
    }
    fn done(&self, i: usize) -> bool {
        self.done[i]
    }
    fn truncated(&self, _i: usize) -> bool {
        false
    }
    fn won(&self, i: usize) -> bool {
        self.done[i] && self.reward[i] >= 1.0
    }
    fn teacher_probs(&self, out: &mut [f32]) {
        out.fill(0.0);
        for i in 0..self.n {
            out[i * NUM_ACTIONS + self.optimal(i) as usize] = 1.0;
        }
    }
}
