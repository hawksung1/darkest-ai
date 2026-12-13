//! Batched policy evaluation and masked sampling on the host.

use burn::tensor::activation::log_softmax;
use burn::tensor::{Device, Tensor, TensorData};
use dd_brain::model::{PolicyNet, mask_tensor, masked_logits};
use dd_sim::{NUM_ACTIONS, Pcg32};

/// Output of one batched forward pass.
#[derive(Debug, Clone, Default)]
pub struct PolicyOut {
    /// Masked log-probabilities, `n x NUM_ACTIONS`.
    pub logp: Vec<f32>,
    /// Value estimates, `n`.
    pub value: Vec<f32>,
}

impl PolicyOut {
    /// Probability of action `a` in row `i`.
    pub fn prob(&self, i: usize, a: usize) -> f32 {
        self.logp[i * NUM_ACTIONS + a].exp()
    }
}

/// Forward pass of `net` (plain, no autodiff) over `obs` (`n x dim`) with
/// legality `masks`; the mask is applied to the logits before the softmax.
pub fn forward(net: &PolicyNet, device: &Device, obs: &[f32], masks: &[u32]) -> PolicyOut {
    let n = masks.len();
    if n == 0 {
        return PolicyOut::default();
    }
    let dim = obs.len() / n;
    let x = Tensor::<2>::from_data(TensorData::new(obs.to_vec(), [n, dim]), device);
    let (logits, value) = net.forward(x);
    let legal = mask_tensor(masks, NUM_ACTIONS, device);
    let logp = log_softmax(masked_logits(logits, legal), 1);
    PolicyOut {
        logp: logp.into_data().try_to_vec().expect("f32 log-probs"),
        value: value.into_data().try_to_vec().expect("f32 values"),
    }
}

/// Uniform float in `[0, 1)` from one draw.
pub fn unit(rng: &mut Pcg32) -> f64 {
    f64::from(rng.next_u32()) / 4_294_967_296.0
}

/// Samples a legal action from `probs` (`NUM_ACTIONS` entries). Only legal entries are
/// ever considered; with no usable mass the choice is uniform over the mask.
/// Panics on an empty mask.
pub fn sample(probs: &[f32], mask: u32, rng: &mut Pcg32) -> u8 {
    assert!(mask != 0, "sampling with an empty legality mask");
    let w = |a: usize| {
        let p = probs[a];
        if mask & (1 << a) != 0 && p.is_finite() && p > 0.0 {
            f64::from(p)
        } else {
            0.0
        }
    };
    let total: f64 = (0..NUM_ACTIONS).map(w).sum();
    let u = unit(rng);
    if total > 0.0 {
        let mut acc = 0.0;
        let mut last = None;
        for a in 0..NUM_ACTIONS {
            let x = w(a);
            if x > 0.0 {
                acc += x / total;
                last = Some(a as u8);
                if u < acc {
                    return a as u8;
                }
            }
        }
        if let Some(a) = last {
            return a;
        }
    }
    let legal: Vec<u8> = (0..NUM_ACTIONS as u8)
        .filter(|a| mask & (1 << a) != 0)
        .collect();
    legal[((u * legal.len() as f64) as usize).min(legal.len() - 1)]
}

/// Most probable legal action (lowest index on ties). Panics on an empty mask.
pub fn greedy(probs: &[f32], mask: u32) -> u8 {
    let mut best: Option<(u8, f32)> = None;
    for a in 0..NUM_ACTIONS as u8 {
        if mask & (1 << a) == 0 {
            continue;
        }
        let p = if probs[a as usize].is_finite() {
            probs[a as usize]
        } else {
            f32::NEG_INFINITY
        };
        if best.is_none_or(|(_, q)| p > q) {
            best = Some((a, p));
        }
    }
    best.expect("greedy with an empty legality mask").0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_never_returns_illegal_actions() {
        let mut rng = Pcg32::new(1, 2);
        let mut probs = [0.0f32; NUM_ACTIONS];
        probs[1] = 1.0; // all mass on an illegal action
        probs[5] = f32::NAN;
        let mask = (1 << 3) | (1 << 7) | (1 << 5);
        for _ in 0..1000 {
            let a = sample(&probs, mask, &mut rng);
            assert!(mask & (1 << a) != 0);
        }
        probs[7] = 0.5;
        for _ in 0..100 {
            assert_eq!(sample(&probs, mask, &mut rng), 7);
        }
        assert_eq!(greedy(&probs, mask), 7);
        assert_eq!(greedy(&[0.0; NUM_ACTIONS], 1 << 9), 9);
    }

    #[test]
    fn sample_follows_probabilities() {
        let mut rng = Pcg32::new(3, 4);
        let mut probs = [0.0f32; NUM_ACTIONS];
        probs[0] = 0.25;
        probs[2] = 0.75;
        let n = 20_000;
        let hits = (0..n)
            .filter(|_| sample(&probs, 0b101, &mut rng) == 2)
            .count();
        let f = hits as f64 / n as f64;
        assert!((f - 0.75).abs() < 0.02, "{f}");
    }
}
