//! Policy/value network (burn, `flex` backend) shared by training (dd-train)
//! and inference ([`ModelBrain`]). Feature `model`.
//!
//! Two separate tanh MLPs (policy and value), as the PPO implementation-details
//! checklist recommends for small problems (training-speedup 3.6). Weights are
//! initialised from our own seeded PCG stream, so a seed fixes the network
//! independent of burn's RNG.

use burn::module::{Module, Param};
use burn::nn::Linear;
use burn::store::ModuleRecord;
use burn::tensor::{Bool, Bytes, Device, Tensor, TensorData};
use dd_sim::{BattleState, Content, NUM_ACTIONS, ObsEncoder, Pcg32};

use crate::brain::{Brain, Decision};
use crate::features::{FeatureEncoder, OBS_DIM};

/// Logit given to illegal actions before the softmax (finite, so `0 * logit`
/// stays 0 in entropy terms; `exp` of it underflows to exactly 0).
pub const MASKED_LOGIT: f32 = -1.0e9;

/// Network shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetConfig {
    /// Observation width.
    pub obs_dim: usize,
    /// Hidden units per layer (two layers per MLP).
    pub hidden: usize,
    /// Action count.
    pub actions: usize,
}

impl Default for NetConfig {
    fn default() -> Self {
        NetConfig {
            obs_dim: OBS_DIM,
            hidden: 128,
            actions: NUM_ACTIONS,
        }
    }
}

/// Policy and value MLPs.
#[derive(Module, Debug)]
pub struct PolicyNet {
    pi1: Linear,
    pi2: Linear,
    pi_out: Linear,
    v1: Linear,
    v2: Linear,
    v_out: Linear,
}

fn linear(din: usize, dout: usize, gain: f32, rng: &mut Pcg32, device: &Device) -> Linear {
    // Uniform with std gain / sqrt(fan_in): bound = gain * sqrt(3 / fan_in).
    let bound = gain * (3.0 / din as f32).sqrt();
    let w: Vec<f32> = (0..din * dout)
        .map(|_| (rng.next_u32() as f32 / 4_294_967_296.0 * 2.0 - 1.0) * bound)
        .collect();
    Linear {
        weight: Param::from_data(TensorData::new(w, [din, dout]), device),
        bias: Some(Param::from_data(
            TensorData::new(vec![0.0f32; dout], [dout]),
            device,
        )),
    }
}

impl PolicyNet {
    /// A freshly initialised network; same `seed` and config give the same weights.
    pub fn new(cfg: NetConfig, seed: u64, device: &Device) -> Self {
        let mut rng = Pcg32::new(seed, 0x6e6e);
        let (d, h, a) = (cfg.obs_dim, cfg.hidden, cfg.actions);
        let g = 2f32.sqrt();
        PolicyNet {
            pi1: linear(d, h, g, &mut rng, device),
            pi2: linear(h, h, g, &mut rng, device),
            pi_out: linear(h, a, 0.01, &mut rng, device),
            v1: linear(d, h, g, &mut rng, device),
            v2: linear(h, h, g, &mut rng, device),
            v_out: linear(h, 1, 1.0, &mut rng, device),
        }
    }

    /// Shape read back from the weights.
    pub fn config(&self) -> NetConfig {
        let [d, h] = self.pi1.weight.val().dims();
        let [_, a] = self.pi_out.weight.val().dims();
        NetConfig {
            obs_dim: d,
            hidden: h,
            actions: a,
        }
    }

    /// Raw logits `[B, A]` and values `[B, 1]` for observations `[B, D]`.
    pub fn forward(&self, obs: Tensor<2>) -> (Tensor<2>, Tensor<2>) {
        let p = self.pi1.forward(obs.clone()).tanh();
        let p = self.pi2.forward(p).tanh();
        let logits = self.pi_out.forward(p);
        let v = self.v1.forward(obs).tanh();
        let v = self.v2.forward(v).tanh();
        (logits, self.v_out.forward(v))
    }

    /// All weights and biases, flattened in a fixed order (for comparisons;
    /// record bytes also carry random parameter ids).
    pub fn flat_weights(&self) -> Vec<f32> {
        let mut out = Vec::new();
        for l in [
            &self.pi1,
            &self.pi2,
            &self.pi_out,
            &self.v1,
            &self.v2,
            &self.v_out,
        ] {
            out.extend(
                l.weight
                    .val()
                    .into_data()
                    .try_to_vec::<f32>()
                    .unwrap_or_default(),
            );
            if let Some(b) = &l.bias {
                out.extend(b.val().into_data().try_to_vec::<f32>().unwrap_or_default());
            }
        }
        out
    }

    /// Serialises the weights (burn record, burnpack bytes).
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let bytes = self
            .clone()
            .into_record()
            .into_bytes()
            .map_err(|e| e.to_string())?;
        Ok(bytes.to_vec())
    }

    /// Loads weights saved by [`PolicyNet::to_bytes`] into a network of the
    /// same shape (shape mismatches are errors).
    pub fn load_bytes(self, bytes: &[u8]) -> Result<Self, String> {
        let rec = ModuleRecord::from_bytes(Bytes::from_bytes_vec(bytes.to_vec()))
            .map_err(|e| e.to_string())?;
        self.try_load_record(rec).map_err(|e| e.to_string())
    }
}

/// Bool tensor `[B, A]`, `true` where the action is legal.
pub fn mask_tensor(masks: &[u32], actions: usize, device: &Device) -> Tensor<2, Bool> {
    let data: Vec<bool> = masks
        .iter()
        .flat_map(|&m| (0..actions).map(move |a| m & (1 << a) != 0))
        .collect();
    Tensor::<2, Bool>::from_data(TensorData::new(data, [masks.len(), actions]), device)
}

/// Illegal logits replaced by [`MASKED_LOGIT`] (applied before any softmax).
pub fn masked_logits(logits: Tensor<2>, legal: Tensor<2, Bool>) -> Tensor<2> {
    logits.mask_fill(legal.bool_not(), MASKED_LOGIT)
}

/// Brain backed by a [`PolicyNet`] on the plain (no autodiff) flex device.
#[derive(Debug)]
pub struct ModelBrain {
    net: PolicyNet,
    device: Device,
}

impl ModelBrain {
    /// Wraps a network; it is moved to a plain flex device for inference.
    pub fn new(net: PolicyNet) -> Self {
        let device = Device::flex();
        ModelBrain {
            net: net.valid().to_device(&device),
            device,
        }
    }

    /// Loads weights from bytes into a network of shape `cfg`.
    pub fn from_bytes(cfg: NetConfig, bytes: &[u8]) -> Result<Self, String> {
        let device = Device::flex();
        let net = PolicyNet::new(cfg, 0, &device).load_bytes(bytes)?;
        Ok(ModelBrain { net, device })
    }
}

impl Brain for ModelBrain {
    fn name(&self) -> &'static str {
        "model"
    }

    fn evaluate(&self, c: &Content, s: &BattleState, mask: u32) -> Decision {
        let mut obs = vec![0.0f32; OBS_DIM];
        FeatureEncoder.encode(c, s, &mut obs);
        let x = Tensor::<2>::from_data(TensorData::new(obs, [1, OBS_DIM]), &self.device);
        let (logits, value) = self.net.forward(x);
        let legal = mask_tensor(&[mask], NUM_ACTIONS, &self.device);
        let probs = burn::tensor::activation::softmax(masked_logits(logits, legal), 1);
        let probs: Vec<f32> = probs.into_data().try_to_vec().unwrap_or_default();
        let value: Vec<f32> = value.into_data().try_to_vec().unwrap_or_default();
        let mut d = Decision {
            probs: [0.0; NUM_ACTIONS],
            value: value.first().copied().unwrap_or(0.0),
        };
        for (p, q) in d.probs.iter_mut().zip(probs) {
            *p = q;
        }
        d.masked(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::decide;
    use crate::testutil::{play_states, setup};

    fn small() -> NetConfig {
        NetConfig {
            hidden: 16,
            ..NetConfig::default()
        }
    }

    #[test]
    fn same_seed_same_weights_and_bytes_round_trip() {
        let dev = Device::flex();
        let a = PolicyNet::new(small(), 7, &dev);
        let b = PolicyNet::new(small(), 7, &dev);
        let c = PolicyNet::new(small(), 8, &dev);
        assert_eq!(a.flat_weights(), b.flat_weights());
        assert_ne!(a.flat_weights(), c.flat_weights());
        let ba = a.to_bytes().unwrap();
        let loaded = PolicyNet::new(small(), 99, &dev).load_bytes(&ba).unwrap();
        let x = Tensor::<2>::ones([2, OBS_DIM], &dev);
        let (la, _) = a.forward(x.clone());
        let (ll, _) = loaded.forward(x);
        assert_eq!(
            la.into_data().try_to_vec::<f32>().unwrap(),
            ll.into_data().try_to_vec::<f32>().unwrap()
        );
        assert_eq!(loaded.config(), small());
        assert_eq!(loaded.flat_weights(), a.flat_weights());
    }

    #[test]
    fn wrong_shape_is_an_error() {
        let dev = Device::flex();
        let bytes = PolicyNet::new(small(), 1, &dev).to_bytes().unwrap();
        let other = NetConfig {
            hidden: 8,
            ..small()
        };
        assert!(PolicyNet::new(other, 1, &dev).load_bytes(&bytes).is_err());
    }

    #[test]
    fn masking_gives_zero_probability_even_for_huge_logits() {
        let dev = Device::flex();
        let logits =
            Tensor::<2>::from_data(TensorData::new(vec![1e6f32, 0.0, -3.0, 50.0], [1, 4]), &dev);
        let legal = mask_tensor(&[0b0110], 4, &dev);
        let p = burn::tensor::activation::softmax(masked_logits(logits, legal), 1);
        let p: Vec<f32> = p.into_data().try_to_vec().unwrap();
        assert_eq!(p[0], 0.0);
        assert_eq!(p[3], 0.0);
        assert!((p[1] + p[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn model_brain_only_proposes_legal_actions() {
        let (c, sc) = setup();
        let brain = ModelBrain::new(PolicyNet::new(small(), 3, &Device::flex()));
        for s in play_states(&c, &sc, 2) {
            let m = dd_sim::mask(&c, &s);
            let d = decide(&brain, &c, &s);
            assert!((d.probs.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            for (a, &p) in d.probs.iter().enumerate() {
                if m & (1 << a) == 0 {
                    assert_eq!(p, 0.0);
                }
            }
        }
    }
}
