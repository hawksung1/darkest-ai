//! Batched stepping over many envs with Rayon (design 9).
//!
//! Each env only touches its own state and its own row of the shared
//! buffers, so results do not depend on the number of threads.

use std::sync::Arc;

use rayon::prelude::*;

use crate::action::{self, ActionError};
use crate::content::Content;
use crate::env::step;
use crate::obs::ObsEncoder;
use crate::reward::RewardFn;
use crate::rng::Seed;
use crate::scenario::CompiledScenario;
use crate::state::{BattleState, Outcome};

/// Per-env bookkeeping (one entry per env).
#[derive(Debug, Clone, Copy)]
pub struct EnvSlot {
    /// Battle state.
    pub state: BattleState,
    /// Episode counter.
    pub episode: u32,
    /// Legal-action mask of the current state.
    pub mask: u32,
    /// Reward of the last step.
    pub reward: f32,
    /// Last step ended an episode (the state was then reset).
    pub done: bool,
    /// The ended episode was truncated.
    pub truncated: bool,
    /// Outcome of the ended episode (or `Ongoing`).
    pub outcome: Outcome,
    /// The last reset found no episode with a hero decision in 64 tries: the
    /// env has an empty mask and every step on it fails with
    /// `ActionError::NotHeroTurn` until the next reset.
    pub stalled: bool,
}

/// An illegal action in a batch step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchError {
    /// Lowest env index with an error.
    pub env: usize,
    /// The error.
    pub error: ActionError,
}

/// Many envs stepped together.
#[derive(Debug)]
pub struct BatchEnv<E: ObsEncoder, R: RewardFn> {
    /// Content shared by all envs.
    pub content: Arc<Content>,
    /// Scenarios; env `i`, episode `k` plays scenario `(i + k) % len`.
    pub scenarios: Arc<Vec<CompiledScenario>>,
    /// Observation encoder.
    pub encoder: E,
    /// Reward function.
    pub reward: R,
    /// Run seed.
    pub run_seed: u64,
    /// Per-env data.
    pub envs: Vec<EnvSlot>,
    /// Observations, `envs.len() x encoder.dim()`, row-major.
    pub obs: Vec<f32>,
    /// Same shape as `obs`: for an env whose last step ended an episode
    /// (`done`), the observation of the final state before the auto-reset
    /// (for value bootstrapping of truncated episodes). Rows of envs that
    /// are not `done` hold stale data.
    pub final_obs: Vec<f32>,
}

fn reset_slot<E: ObsEncoder>(
    c: &Content,
    scenarios: &[CompiledScenario],
    enc: &E,
    run_seed: u64,
    index: usize,
    slot: &mut EnvSlot,
    obs: &mut [f32],
) {
    // Skip episodes that end before any hero decision (no action possible),
    // at most 64 times; after that the env keeps an empty mask and is
    // flagged `stalled`.
    for _ in 0..64 {
        let sc = &scenarios[(index + slot.episode as usize) % scenarios.len()];
        slot.state = sc.spawn(
            c,
            Seed {
                run: run_seed,
                env: index as u32,
                episode: slot.episode,
            },
        );
        if !slot.state.outcome.is_over() {
            break;
        }
        slot.episode = slot.episode.wrapping_add(1);
    }
    slot.mask = action::mask(c, &slot.state);
    slot.stalled = slot.mask == 0;
    enc.encode(c, &slot.state, obs);
}

impl<E: ObsEncoder, R: RewardFn> BatchEnv<E, R> {
    /// Creates and resets `n` envs.
    pub fn new(
        content: Arc<Content>,
        scenarios: Arc<Vec<CompiledScenario>>,
        encoder: E,
        reward: R,
        run_seed: u64,
        n: usize,
    ) -> Self {
        assert!(!scenarios.is_empty(), "at least one scenario");
        let dim = encoder.dim();
        let blank = scenarios[0].template;
        let mut b = BatchEnv {
            content,
            scenarios,
            encoder,
            reward,
            run_seed,
            envs: vec![
                EnvSlot {
                    state: blank,
                    episode: 0,
                    mask: 0,
                    reward: 0.0,
                    done: false,
                    truncated: false,
                    outcome: Outcome::Ongoing,
                    stalled: false,
                };
                n
            ],
            obs: vec![0.0; n * dim],
            final_obs: vec![0.0; n * dim],
        };
        b.reset_all();
        b
    }

    /// Observation width.
    pub fn dim(&self) -> usize {
        self.encoder.dim()
    }

    /// Resets every env to its current episode counter.
    pub fn reset_all(&mut self) {
        let dim = self.encoder.dim();
        let (c, sc, enc, seed) = (
            &*self.content,
            &self.scenarios[..],
            &self.encoder,
            self.run_seed,
        );
        self.envs
            .par_iter_mut()
            .zip(self.obs.par_chunks_mut(dim))
            .enumerate()
            .for_each(|(i, (slot, obs))| reset_slot(c, sc, enc, seed, i, slot, obs));
    }

    /// Envs whose last reset left them without a hero decision
    /// ([`EnvSlot::stalled`]).
    pub fn stalled_envs(&self) -> impl Iterator<Item = usize> + '_ {
        self.envs
            .iter()
            .enumerate()
            .filter(|(_, e)| e.stalled)
            .map(|(i, _)| i)
    }

    /// Steps every env with its action; finished envs auto-reset (their
    /// `obs` row then holds the first observation of the next episode and
    /// their `final_obs` row the last observation of the ended one). On
    /// illegal actions the other envs still step and the lowest failing
    /// index is returned.
    pub fn step(&mut self, actions: &[u8]) -> Result<(), BatchError> {
        assert_eq!(actions.len(), self.envs.len());
        let dim = self.encoder.dim();
        let (c, sc, enc, rew, seed) = (
            &*self.content,
            &self.scenarios[..],
            &self.encoder,
            &self.reward,
            self.run_seed,
        );
        let err = self
            .envs
            .par_iter_mut()
            .zip(self.obs.par_chunks_mut(dim))
            .zip(self.final_obs.par_chunks_mut(dim))
            .zip(actions.par_iter())
            .enumerate()
            .filter_map(|(i, (((slot, obs), fin), &a))| {
                match step(c, &mut slot.state, a, rew) {
                    Err(e) => {
                        slot.reward = 0.0;
                        slot.done = false;
                        return Some(BatchError { env: i, error: e });
                    }
                    Ok(r) => {
                        slot.reward = r.reward;
                        slot.done = r.done;
                        slot.truncated = r.truncated;
                        slot.outcome = r.outcome;
                    }
                }
                if slot.done {
                    enc.encode(c, &slot.state, fin);
                    slot.episode = slot.episode.wrapping_add(1);
                    reset_slot(c, sc, enc, seed, i, slot, obs);
                } else {
                    slot.mask = action::mask(c, &slot.state);
                    enc.encode(c, &slot.state, obs);
                }
                None
            })
            .min_by_key(|e| e.env);
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
