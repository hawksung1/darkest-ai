//! Stage 1: behaviour cloning from the teacher, then DAgger.
//!
//! Round 0 rolls out the teacher itself (plain behaviour cloning). Later rounds
//! roll out a mixture: each step follows the teacher with probability `beta`
//! (decaying by `beta_decay` per round) and the student otherwise; every
//! visited state is labelled with the teacher's distribution and added to an
//! aggregated dataset (Ross et al. DAgger). The student minimizes the masked
//! cross-entropy to the labels.

use dd_sim::NUM_ACTIONS;

use crate::env::VecEnv;
use crate::policy::{forward, greedy, sample, unit};
use crate::ppo::Trainer;

/// Behaviour-cloning / DAgger settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BcConfig {
    /// DAgger rounds (round 0 is pure behaviour cloning).
    pub rounds: u64,
    /// Env steps collected per round (per env).
    pub steps: usize,
    /// Initial probability of following the teacher in DAgger rounds.
    pub beta: f32,
    /// Multiplier of `beta` per round.
    pub beta_decay: f32,
    /// Training epochs over the dataset per round.
    pub epochs: usize,
    /// Minibatch size.
    pub minibatch: usize,
    /// Learning rate.
    pub lr: f64,
    /// Maximum dataset size (oldest samples dropped first).
    pub max_samples: usize,
}

impl Default for BcConfig {
    fn default() -> Self {
        BcConfig {
            rounds: 5,
            steps: 64,
            beta: 0.5,
            beta_decay: 0.5,
            epochs: 4,
            minibatch: 256,
            lr: 1e-3,
            max_samples: 200_000,
        }
    }
}

/// Aggregated (state, teacher label) dataset.
#[derive(Debug, Clone, Default)]
pub struct Dataset {
    /// Observation width.
    pub dim: usize,
    /// Observations.
    pub obs: Vec<f32>,
    /// Masks.
    pub masks: Vec<u32>,
    /// Teacher distributions, `len x 22`.
    pub labels: Vec<f32>,
}

impl Dataset {
    /// Number of samples.
    pub fn len(&self) -> usize {
        self.masks.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.masks.is_empty()
    }

    fn trim(&mut self, max: usize) {
        if self.len() > max {
            let drop = self.len() - max;
            self.obs.drain(..drop * self.dim);
            self.masks.drain(..drop);
            self.labels.drain(..drop * NUM_ACTIONS);
        }
    }
}

/// Result of one DAgger round.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BcRound {
    /// Round index.
    pub round: u64,
    /// Teacher-following probability used.
    pub beta: f32,
    /// Dataset size after aggregation.
    pub samples: usize,
    /// Mean cross-entropy over the first epoch.
    pub first_loss: f32,
    /// Mean cross-entropy over the last epoch.
    pub last_loss: f32,
    /// Fraction of dataset states where the student's greedy action equals
    /// the teacher's greedy action (after training).
    pub agreement: f32,
}

/// Runs one DAgger round (collect, aggregate, train) and advances
/// `trainer.bc_round`.
pub fn dagger_round<E: VecEnv + ?Sized>(
    trainer: &mut Trainer,
    env: &mut E,
    data: &mut Dataset,
    cfg: &BcConfig,
) -> Result<BcRound, String> {
    let round = trainer.bc_round;
    let beta = if round == 0 {
        1.0
    } else {
        cfg.beta * cfg.beta_decay.powi((round - 1).min(i32::MAX as u64) as i32)
    };
    let n = env.num_envs();
    data.dim = env.obs_dim();
    let mut rng = trainer.rng(10);
    let net = trainer.policy();
    let mut teacher = vec![0.0f32; n * NUM_ACTIONS];
    let mut probs = vec![0.0f32; NUM_ACTIONS];
    for _ in 0..cfg.steps {
        let masks: Vec<u32> = (0..n).map(|i| env.mask(i)).collect();
        env.teacher_probs(&mut teacher);
        let student = if beta < 1.0 {
            Some(forward(&net, &trainer.plain, env.obs(), &masks))
        } else {
            None
        };
        data.obs.extend_from_slice(env.obs());
        data.masks.extend_from_slice(&masks);
        data.labels.extend_from_slice(&teacher);
        let mut actions = Vec::with_capacity(n);
        for i in 0..n {
            let row = &teacher[i * NUM_ACTIONS..(i + 1) * NUM_ACTIONS];
            let follow_teacher = unit(&mut rng) < f64::from(beta);
            let a = match (&student, follow_teacher) {
                (Some(out), false) => {
                    for (a, p) in probs.iter_mut().enumerate() {
                        *p = out.prob(i, a);
                    }
                    sample(&probs, masks[i], &mut rng)
                }
                _ => greedy(row, masks[i]),
            };
            actions.push(a);
        }
        env.step(&actions)?;
    }
    data.trim(cfg.max_samples);

    let total = data.len();
    let mb = cfg.minibatch.clamp(1, total.max(1));
    let mut idx: Vec<usize> = (0..total).collect();
    let (mut first, mut last) = (0.0f32, 0.0f32);
    let mut obs = Vec::new();
    let mut masks = Vec::new();
    let mut labels = Vec::new();
    for epoch in 0..cfg.epochs.max(1) {
        for k in (1..idx.len()).rev() {
            let j = rng.below(k as u32 + 1) as usize;
            idx.swap(k, j);
        }
        let (mut sum, mut cnt) = (0.0f32, 0.0f32);
        for chunk in idx.chunks(mb) {
            obs.clear();
            masks.clear();
            labels.clear();
            for &j in chunk {
                obs.extend_from_slice(&data.obs[j * data.dim..(j + 1) * data.dim]);
                masks.push(data.masks[j]);
                labels.extend_from_slice(&data.labels[j * NUM_ACTIONS..(j + 1) * NUM_ACTIONS]);
            }
            sum += trainer.bc_step(&obs, &masks, &labels, cfg.lr);
            cnt += 1.0;
        }
        let mean = sum / cnt.max(1.0);
        if epoch == 0 {
            first = mean;
        }
        last = mean;
    }
    let agreement = agreement(trainer, data);
    trainer.bc_round += 1;
    Ok(BcRound {
        round,
        beta,
        samples: total,
        first_loss: first,
        last_loss: last,
        agreement,
    })
}

/// Fraction of dataset samples where student and teacher greedy actions agree.
pub fn agreement(trainer: &Trainer, data: &Dataset) -> f32 {
    if data.is_empty() {
        return 0.0;
    }
    let net = trainer.policy();
    let mut same = 0usize;
    let chunk = 1024;
    let mut start = 0;
    let mut probs = vec![0.0f32; NUM_ACTIONS];
    while start < data.len() {
        let end = (start + chunk).min(data.len());
        let out = forward(
            &net,
            &trainer.plain,
            &data.obs[start * data.dim..end * data.dim],
            &data.masks[start..end],
        );
        for (r, j) in (start..end).enumerate() {
            for (a, p) in probs.iter_mut().enumerate() {
                *p = out.prob(r, a);
            }
            let s = greedy(&probs, data.masks[j]);
            let t = greedy(
                &data.labels[j * NUM_ACTIONS..(j + 1) * NUM_ACTIONS],
                data.masks[j],
            );
            same += usize::from(s == t);
        }
        start = end;
    }
    same as f32 / data.len() as f32
}
