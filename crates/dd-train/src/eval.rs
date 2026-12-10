//! Evaluation with common random numbers: the student (greedy) and the
//! teacher (rule Brain, greedy) play fresh envs built with the same seed, so
//! they meet the same scenarios and random streams (training-speedup 3.13).

use burn::tensor::Device;
use dd_brain::model::PolicyNet;
use dd_sim::NUM_ACTIONS;

use crate::env::VecEnv;
use crate::policy::{forward, greedy};

/// Who acts.
#[derive(Debug, Clone, Copy)]
pub enum Agent<'a> {
    /// The network, greedy over the masked distribution.
    Net(&'a PolicyNet, &'a Device),
    /// The env's teacher (the rule Brain for the simulator), greedy.
    Teacher,
}

/// Evaluation result.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EvalStats {
    /// Episodes counted.
    pub episodes: u32,
    /// Wins.
    pub wins: u32,
    /// Mean undiscounted episode return.
    pub mean_return: f32,
}

impl EvalStats {
    /// Win rate.
    pub fn win_rate(&self) -> f32 {
        if self.episodes == 0 {
            0.0
        } else {
            self.wins as f32 / self.episodes as f32
        }
    }
}

/// Plays until every env has finished `per_env` episodes (or `max_steps`
/// batch steps pass) and scores the first `per_env` episodes of each env.
pub fn evaluate<E: VecEnv + ?Sized>(
    env: &mut E,
    agent: Agent<'_>,
    per_env: u32,
    max_steps: usize,
) -> Result<EvalStats, String> {
    let n = env.num_envs();
    let mut finished = vec![0u32; n];
    let mut ret = vec![0.0f32; n];
    let mut stats = EvalStats::default();
    let mut total_return = 0.0f32;
    let mut teacher = vec![0.0f32; n * NUM_ACTIONS];
    let mut probs = vec![0.0f32; NUM_ACTIONS];
    for _ in 0..max_steps {
        if finished.iter().all(|&f| f >= per_env) {
            break;
        }
        let masks: Vec<u32> = (0..n).map(|i| env.mask(i)).collect();
        let actions: Vec<u8> = match agent {
            Agent::Net(net, dev) => {
                let out = forward(net, dev, env.obs(), &masks);
                (0..n)
                    .map(|i| {
                        for (a, p) in probs.iter_mut().enumerate() {
                            *p = out.prob(i, a);
                        }
                        greedy(&probs, masks[i])
                    })
                    .collect()
            }
            Agent::Teacher => {
                env.teacher_probs(&mut teacher);
                (0..n)
                    .map(|i| greedy(&teacher[i * NUM_ACTIONS..(i + 1) * NUM_ACTIONS], masks[i]))
                    .collect()
            }
        };
        env.step(&actions)?;
        for i in 0..n {
            ret[i] += env.reward(i);
            if env.done(i) {
                if finished[i] < per_env {
                    stats.episodes += 1;
                    stats.wins += u32::from(env.won(i));
                    total_return += ret[i];
                }
                finished[i] += 1;
                ret[i] = 0.0;
            }
        }
    }
    stats.mean_return = if stats.episodes > 0 {
        total_return / stats.episodes as f32
    } else {
        0.0
    };
    Ok(stats)
}
