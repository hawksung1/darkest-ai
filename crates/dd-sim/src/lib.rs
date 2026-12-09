//! Deterministic, data-driven combat simulator for self-play (placeholder).
//! Design targets (zero allocation per step, bit-mask legality, per-env named
//! PRNG, Rayon over env chunks) are in `docs/research/training-speedup.md` 3.1;
//! the toy benchmark in `docs/research/language-verification.md` shows them.

use dd_core::{Observation, Phase};

/// Placeholder: the observation a fresh combat would start from.
pub fn empty_combat() -> Observation {
    Observation::empty(Phase::Combat)
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_combat_reads_nothing() {
        let obs = super::empty_combat();
        assert!(obs.heroes.is_empty() && obs.torch.is_none());
    }
}
