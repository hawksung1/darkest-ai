//! Masked PPO with GAE, entropy bonus and a decaying kickstarting term toward
//! the teacher (rule Brain). Follows the PPO implementation-details checklist
//! (training-speedup 3.14): per-minibatch advantage normalization, Adam eps
//! 1e-5, gradient clipping 0.5, shuffled minibatches, linear LR decay,
//! separate policy/value nets, small init of the policy output.

use burn::grad_clipping::GradientClippingConfig;
use burn::module::Module as _;
use burn::optim::{AdamConfig, GradientsParams, ModuleOptimizer};
use burn::tensor::activation::log_softmax;
use burn::tensor::{Device, Int, Tensor, TensorData};
use dd_brain::model::{NetConfig, PolicyNet, mask_tensor, masked_logits};
use dd_sim::rng::splitmix64;
use dd_sim::{NUM_ACTIONS, Pcg32};

use crate::env::VecEnv;
use crate::policy::{forward, sample};

/// PPO hyper-parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PpoConfig {
    /// Discount.
    pub gamma: f32,
    /// GAE lambda.
    pub lambda: f32,
    /// Ratio clip.
    pub clip: f32,
    /// Initial learning rate.
    pub lr: f64,
    /// Decay the learning rate linearly to 0 over `total_iters`.
    pub lr_decay: bool,
    /// Planned number of PPO iterations (for the LR schedule).
    pub total_iters: u64,
    /// Steps per env per iteration.
    pub steps: usize,
    /// Epochs over each rollout.
    pub epochs: usize,
    /// Minibatch size (samples).
    pub minibatch: usize,
    /// Entropy bonus coefficient.
    pub ent_coef: f32,
    /// Value loss coefficient.
    pub vf_coef: f32,
    /// Initial kickstarting coefficient (cross-entropy to the teacher).
    pub ks_coef: f32,
    /// Kickstarting coefficient multiplier per iteration.
    pub ks_decay: f32,
    /// Gradient clipping norm (per parameter tensor, burn's `Norm` clipping).
    pub max_grad_norm: f32,
}

impl Default for PpoConfig {
    fn default() -> Self {
        PpoConfig {
            gamma: 0.99,
            lambda: 0.95,
            clip: 0.2,
            lr: 3e-4,
            lr_decay: true,
            total_iters: 1000,
            steps: 64,
            epochs: 4,
            minibatch: 256,
            ent_coef: 0.01,
            vf_coef: 0.5,
            ks_coef: 1.0,
            ks_decay: 0.99,
            max_grad_norm: 0.5,
        }
    }
}

/// Data of one rollout (`t` steps x `n` envs, step-major).
#[derive(Debug, Clone, Default)]
pub struct Rollout {
    /// Envs.
    pub n: usize,
    /// Steps.
    pub t: usize,
    /// Observation width.
    pub dim: usize,
    /// Observations `t*n x dim`.
    pub obs: Vec<f32>,
    /// Masks `t*n`.
    pub masks: Vec<u32>,
    /// Actions `t*n`.
    pub actions: Vec<u8>,
    /// Log-probability of the taken action at collection time.
    pub logp: Vec<f32>,
    /// Value estimates.
    pub values: Vec<f32>,
    /// Rewards.
    pub rewards: Vec<f32>,
    /// Episode ended after this step.
    pub dones: Vec<bool>,
    /// The ended episode was truncated.
    pub truncs: Vec<bool>,
    /// Teacher probabilities `t*n x 22` (empty when kickstarting is off).
    pub teacher: Vec<f32>,
    /// Value of the observation after the last step, per env.
    pub last_values: Vec<f32>,
    /// Episodes finished and won during the rollout.
    pub episodes: u32,
    /// Wins among them.
    pub wins: u32,
}

/// Losses and statistics of one update.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UpdateStats {
    /// Clipped surrogate loss.
    pub pg_loss: f32,
    /// Value loss.
    pub v_loss: f32,
    /// Mean policy entropy (masked).
    pub entropy: f32,
    /// Cross-entropy to the teacher.
    pub ks_loss: f32,
    /// Approximate KL(old || new).
    pub approx_kl: f32,
    /// Learning rate used.
    pub lr: f64,
    /// Kickstarting coefficient used.
    pub ks_coef: f32,
}

/// GAE advantages and returns. A truncated episode bootstraps with the value
/// of its last observed state (the true final state is not kept by the batch
/// API after its auto-reset; documented approximation).
pub fn gae(r: &Rollout, gamma: f32, lambda: f32) -> (Vec<f32>, Vec<f32>) {
    let (n, t) = (r.n, r.t);
    let mut adv = vec![0.0f32; n * t];
    for i in 0..n {
        let mut acc = 0.0f32;
        for k in (0..t).rev() {
            let j = k * n + i;
            let v = r.values[j];
            let delta;
            if r.dones[j] {
                let boot = if r.truncs[j] { gamma * v } else { 0.0 };
                delta = r.rewards[j] + boot - v;
                acc = delta;
            } else {
                let next = if k + 1 < t {
                    r.values[j + n]
                } else {
                    r.last_values[i]
                };
                delta = r.rewards[j] + gamma * next - v;
                acc = delta + gamma * lambda * acc;
            }
            adv[j] = acc;
        }
    }
    let ret = adv.iter().zip(&r.values).map(|(a, v)| a + v).collect();
    (adv, ret)
}

/// Policy, optimizer and counters. The network lives on the autodiff flex
/// device; rollouts use a plain copy (`valid()`).
pub struct Trainer {
    /// Network (autodiff device).
    pub net: PolicyNet,
    /// Adam.
    pub optim: ModuleOptimizer,
    /// Autodiff device.
    pub device: Device,
    /// Plain device for rollouts.
    pub plain: Device,
    /// PPO settings.
    pub cfg: PpoConfig,
    /// Run seed.
    pub seed: u64,
    /// PPO iterations done.
    pub iteration: u64,
    /// Behaviour-cloning rounds done.
    pub bc_round: u64,
}

impl std::fmt::Debug for Trainer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trainer")
            .field("net", &self.net.config())
            .field("cfg", &self.cfg)
            .field("seed", &self.seed)
            .field("iteration", &self.iteration)
            .field("bc_round", &self.bc_round)
            .finish_non_exhaustive()
    }
}

impl Trainer {
    /// A new trainer with a seeded network.
    pub fn new(net_cfg: NetConfig, cfg: PpoConfig, seed: u64) -> Self {
        let device = Device::flex().autodiff();
        device.seed(seed);
        let net = PolicyNet::new(net_cfg, seed, &device);
        Trainer {
            net,
            optim: Self::make_optim(&cfg),
            device,
            plain: Device::flex(),
            cfg,
            seed,
            iteration: 0,
            bc_round: 0,
        }
    }

    /// A fresh Adam optimizer for `cfg`.
    pub fn make_optim(cfg: &PpoConfig) -> ModuleOptimizer {
        AdamConfig::new()
            .with_epsilon(1e-5)
            .with_grad_clipping(Some(GradientClippingConfig::Norm(cfg.max_grad_norm)))
            .init()
    }

    /// Plain (no autodiff) copy of the network for rollouts and evaluation.
    pub fn policy(&self) -> PolicyNet {
        self.net.valid()
    }

    /// Learning rate for the current iteration.
    pub fn lr(&self) -> f64 {
        if !self.cfg.lr_decay || self.cfg.total_iters == 0 {
            return self.cfg.lr;
        }
        let frac = 1.0 - self.iteration as f64 / self.cfg.total_iters as f64;
        self.cfg.lr * frac.max(0.05)
    }

    /// Kickstarting coefficient for the current iteration.
    pub fn ks_coef(&self) -> f32 {
        self.cfg.ks_coef
            * self
                .cfg
                .ks_decay
                .powi(self.iteration.min(i32::MAX as u64) as i32)
    }

    /// Random stream for iteration-specific choices (deterministic on resume).
    pub fn rng(&self, purpose: u64) -> Pcg32 {
        Pcg32::new(
            splitmix64(self.seed ^ splitmix64(self.iteration ^ (self.bc_round << 32))),
            purpose,
        )
    }

    /// Collects `cfg.steps` steps from every env with the current policy.
    pub fn collect<E: VecEnv + ?Sized>(&self, env: &mut E) -> Result<Rollout, String> {
        let (n, dim, t) = (env.num_envs(), env.obs_dim(), self.cfg.steps);
        let net = self.policy();
        let mut rng = self.rng(1);
        let want_teacher = self.ks_coef() > 1e-6;
        let mut r = Rollout {
            n,
            t,
            dim,
            ..Rollout::default()
        };
        let mut teacher = vec![0.0f32; n * NUM_ACTIONS];
        let mut probs = vec![0.0f32; NUM_ACTIONS];
        for _ in 0..t {
            let masks: Vec<u32> = (0..n).map(|i| env.mask(i)).collect();
            let out = forward(&net, &self.plain, env.obs(), &masks);
            r.obs.extend_from_slice(env.obs());
            if want_teacher {
                env.teacher_probs(&mut teacher);
                r.teacher.extend_from_slice(&teacher);
            }
            let mut actions = Vec::with_capacity(n);
            for (i, &m) in masks.iter().enumerate() {
                for (a, p) in probs.iter_mut().enumerate() {
                    *p = out.prob(i, a);
                }
                let a = sample(&probs, m, &mut rng);
                actions.push(a);
                r.logp.push(out.logp[i * NUM_ACTIONS + a as usize]);
            }
            env.step(&actions)?;
            for i in 0..n {
                r.rewards.push(env.reward(i));
                r.dones.push(env.done(i));
                r.truncs.push(env.truncated(i));
                if env.done(i) {
                    r.episodes += 1;
                    r.wins += u32::from(env.won(i));
                }
            }
            r.values.extend_from_slice(&out.value);
            r.masks.extend_from_slice(&masks);
            r.actions.extend_from_slice(&actions);
        }
        let masks: Vec<u32> = (0..n).map(|i| env.mask(i)).collect();
        r.last_values = forward(&net, &self.plain, env.obs(), &masks).value;
        Ok(r)
    }

    /// One PPO update over a rollout; advances the iteration counter.
    pub fn update(&mut self, r: &Rollout) -> UpdateStats {
        let (adv, ret) = gae(r, self.cfg.gamma, self.cfg.lambda);
        let total = r.n * r.t;
        let mb = self.cfg.minibatch.clamp(1, total.max(1));
        let lr = self.lr();
        let ks = self.ks_coef();
        let use_teacher = ks > 1e-6 && r.teacher.len() == total * NUM_ACTIONS;
        let mut rng = self.rng(2);
        let mut idx: Vec<usize> = (0..total).collect();
        let mut stats = UpdateStats {
            lr,
            ks_coef: if use_teacher { ks } else { 0.0 },
            ..UpdateStats::default()
        };
        let mut batches = 0.0f32;
        for _ in 0..self.cfg.epochs {
            // Fisher-Yates with our own stream.
            for k in (1..idx.len()).rev() {
                let j = rng.below(k as u32 + 1) as usize;
                idx.swap(k, j);
            }
            for chunk in idx.chunks(mb) {
                let s = self.minibatch_step(r, chunk, &adv, &ret, use_teacher, ks, lr);
                stats.pg_loss += s.pg_loss;
                stats.v_loss += s.v_loss;
                stats.entropy += s.entropy;
                stats.ks_loss += s.ks_loss;
                stats.approx_kl += s.approx_kl;
                batches += 1.0;
            }
        }
        if batches > 0.0 {
            stats.pg_loss /= batches;
            stats.v_loss /= batches;
            stats.entropy /= batches;
            stats.ks_loss /= batches;
            stats.approx_kl /= batches;
        }
        self.iteration += 1;
        stats
    }

    #[allow(clippy::too_many_arguments)]
    fn minibatch_step(
        &mut self,
        r: &Rollout,
        idx: &[usize],
        adv: &[f32],
        ret: &[f32],
        use_teacher: bool,
        ks: f32,
        lr: f64,
    ) -> UpdateStats {
        let m = idx.len();
        let dev = &self.device;
        let mut obs = Vec::with_capacity(m * r.dim);
        let mut masks = Vec::with_capacity(m);
        let mut acts = Vec::with_capacity(m);
        let mut old = Vec::with_capacity(m);
        let mut a = Vec::with_capacity(m);
        let mut rt = Vec::with_capacity(m);
        let mut teach = Vec::with_capacity(if use_teacher { m * NUM_ACTIONS } else { 0 });
        for &j in idx {
            obs.extend_from_slice(&r.obs[j * r.dim..(j + 1) * r.dim]);
            masks.push(r.masks[j]);
            acts.push(i64::from(r.actions[j]));
            old.push(r.logp[j]);
            a.push(adv[j]);
            rt.push(ret[j]);
            if use_teacher {
                teach.extend_from_slice(&r.teacher[j * NUM_ACTIONS..(j + 1) * NUM_ACTIONS]);
            }
        }
        // Per-minibatch advantage normalization.
        let mean = a.iter().sum::<f32>() / m as f32;
        let var = a.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / m as f32;
        let sd = var.sqrt() + 1e-8;
        for x in &mut a {
            *x = (*x - mean) / sd;
        }
        let x = Tensor::<2>::from_data(TensorData::new(obs, [m, r.dim]), dev);
        let legal = mask_tensor(&masks, NUM_ACTIONS, dev);
        let act = Tensor::<2, Int>::from_data(TensorData::new(acts, [m, 1]), dev);
        let old = Tensor::<1>::from_data(TensorData::new(old, [m]), dev);
        let adv = Tensor::<1>::from_data(TensorData::new(a, [m]), dev);
        let ret = Tensor::<1>::from_data(TensorData::new(rt, [m]), dev);

        let (logits, value) = self.net.forward(x);
        let logp_all = log_softmax(masked_logits(logits, legal), 1);
        let logp = logp_all.clone().gather(1, act).reshape([m]);
        let ratio = (logp.clone() - old.clone()).exp();
        let s1 = ratio.clone() * adv.clone();
        let s2 = ratio.clamp(1.0 - self.cfg.clip, 1.0 + self.cfg.clip) * adv;
        let pg = s1.min_pair(s2).mean().neg();
        let v = value.reshape([m]);
        let v_loss = (v - ret).powf_scalar(2.0).mean().mul_scalar(0.5);
        let probs = logp_all.clone().exp();
        let entropy = (probs * logp_all.clone()).sum_dim(1).mean().neg();
        let mut loss = pg.clone() + v_loss.clone().mul_scalar(self.cfg.vf_coef)
            - entropy.clone().mul_scalar(self.cfg.ent_coef);
        let mut ks_val = 0.0;
        if use_teacher {
            let t = Tensor::<2>::from_data(TensorData::new(teach, [m, NUM_ACTIONS]), dev);
            let ce = (t * logp_all).sum_dim(1).mean().neg();
            ks_val = scalar(ce.clone());
            loss = loss + ce.mul_scalar(ks);
        }
        let kl = scalar((old - logp).mean().detach());
        let stats = UpdateStats {
            pg_loss: scalar(pg),
            v_loss: scalar(v_loss),
            entropy: scalar(entropy),
            ks_loss: ks_val,
            approx_kl: kl,
            lr,
            ks_coef: ks,
        };
        let grads = GradientsParams::from_grads(loss.backward(), &self.net);
        self.net = self.optim.step(lr, self.net.clone(), grads);
        stats
    }

    /// One supervised step toward teacher distributions (behaviour cloning):
    /// minimizes the masked cross-entropy. Returns the loss before the step.
    pub fn bc_step(&mut self, obs: &[f32], masks: &[u32], teacher: &[f32], lr: f64) -> f32 {
        let m = masks.len();
        let dim = obs.len() / m.max(1);
        let dev = &self.device;
        let x = Tensor::<2>::from_data(TensorData::new(obs.to_vec(), [m, dim]), dev);
        let legal = mask_tensor(masks, NUM_ACTIONS, dev);
        let t = Tensor::<2>::from_data(TensorData::new(teacher.to_vec(), [m, NUM_ACTIONS]), dev);
        let (logits, _) = self.net.forward(x);
        let logp = log_softmax(masked_logits(logits, legal), 1);
        let ce = (t * logp).sum_dim(1).mean().neg();
        let val = scalar(ce.clone());
        let grads = GradientsParams::from_grads(ce.backward(), &self.net);
        self.net = self.optim.step(lr, self.net.clone(), grads);
        val
    }
}

/// First element of a tensor as f32.
pub fn scalar<const D: usize>(t: Tensor<D>) -> f32 {
    t.into_data()
        .try_to_vec::<f32>()
        .map(|v| v[0])
        .unwrap_or(f32::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rollout(
        rewards: &[f32],
        dones: &[bool],
        truncs: &[bool],
        values: &[f32],
        last: f32,
    ) -> Rollout {
        Rollout {
            n: 1,
            t: rewards.len(),
            rewards: rewards.to_vec(),
            dones: dones.to_vec(),
            truncs: truncs.to_vec(),
            values: values.to_vec(),
            last_values: vec![last],
            ..Rollout::default()
        }
    }

    #[test]
    fn gae_matches_hand_computation() {
        // Two steps, no terminal: delta1 = 1 + 0.5*2 - 1 = 1; delta0 = 0 + 0.5*1 - 0.5 = 0.
        let r = rollout(
            &[0.0, 1.0],
            &[false, false],
            &[false, false],
            &[0.5, 1.0],
            2.0,
        );
        let (adv, ret) = gae(&r, 0.5, 0.5);
        assert!((adv[1] - 1.0).abs() < 1e-6);
        assert!((adv[0] - (0.0 + 0.25 * 1.0)).abs() < 1e-6);
        assert!((ret[1] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn gae_stops_at_terminal_and_bootstraps_truncation() {
        let r = rollout(
            &[1.0, 5.0],
            &[true, false],
            &[false, false],
            &[0.2, 0.0],
            0.0,
        );
        let (adv, _) = gae(&r, 0.9, 0.9);
        assert!(
            (adv[0] - 0.8).abs() < 1e-6,
            "terminal ignores the next episode"
        );
        let r = rollout(&[1.0], &[true], &[true], &[0.5], 9.0);
        let (adv, _) = gae(&r, 0.9, 0.9);
        assert!((adv[0] - (1.0 + 0.45 - 0.5)).abs() < 1e-6);
    }
}
