//! Portable, seedable random numbers (design doc section 3).
//!
//! PCG32 (XSH-RR, 64-bit state, 32-bit output) is the generator behind
//! `rand_pcg::Pcg32`. It is written here so its output can never change with a
//! dependency update; the reference output for seed 42 / stream 54 from the
//! PCG paper's demo program is checked in a test.

/// One PCG32 stream. `Copy`, so a cloned battle state continues the same
/// random future.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

const MULT: u64 = 6_364_136_223_846_793_005;

impl Pcg32 {
    /// Seeds like the reference `pcg32_srandom_r(initstate, initseq)`.
    pub fn new(initstate: u64, initseq: u64) -> Self {
        let mut rng = Pcg32 {
            state: 0,
            inc: (initseq << 1) | 1,
        };
        rng.next_u32();
        rng.state = rng.state.wrapping_add(initstate);
        rng.next_u32();
        rng
    }

    /// Next 32 random bits.
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(MULT).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    /// Uniform integer in `0..n` with exactly one draw (multiply-shift; the
    /// bias is below `n / 2^32`, accepted by design). `n == 0` returns 0 and
    /// still draws, so consumption never depends on values.
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        ((u64::from(self.next_u32()) * u64::from(n)) >> 32) as u32
    }

    /// Inclusive integer range `lo..=hi` with one draw (`hi < lo` gives `lo`).
    #[inline]
    pub fn range_i32(&mut self, lo: i32, hi: i32) -> i32 {
        let span = (hi - lo).max(0) as u32 + 1;
        lo + self.below(span) as i32
    }

    /// `true` with probability `p` (clamped to `[0, 1]`), one draw.
    #[inline]
    pub fn chance(&mut self, p: f32) -> bool {
        let x = self.next_u32();
        if p >= 1.0 {
            return true;
        }
        if p <= 0.0 {
            return false;
        }
        f64::from(x) < f64::from(p) * 4_294_967_296.0
    }
}

/// SplitMix64 finalizer, used to derive stream seeds.
#[inline]
pub fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Where a battle's randomness comes from: run seed, env index, episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seed {
    /// Seed of the whole run.
    pub run: u64,
    /// Index of the env in a batch.
    pub env: u32,
    /// Episode counter of that env.
    pub episode: u32,
}

impl Seed {
    /// A seed for a single env and episode 0.
    pub fn single(run: u64) -> Self {
        Seed {
            run,
            env: 0,
            episode: 0,
        }
    }
}

/// Stream purposes; the value is also mixed into the PCG stream id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Purpose {
    /// Initiative rolls.
    Init = 1,
    /// Monster skill and target choice.
    Brain = 2,
    /// Every other roll (hit, crit, damage, effects, stress, retreat).
    Combat = 3,
}

/// The three named streams of one env (design doc section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Streams {
    /// Initiative.
    pub init: Pcg32,
    /// Monster brain.
    pub brain: Pcg32,
    /// Combat rolls.
    pub combat: Pcg32,
}

impl Streams {
    /// Derives the three streams from a seed.
    pub fn from_seed(seed: Seed) -> Self {
        let make = |p: Purpose| {
            let key = splitmix64(
                seed.run
                    ^ splitmix64((u64::from(seed.env) << 32) | u64::from(seed.episode))
                    ^ splitmix64(p as u64),
            );
            let stream = (u64::from(seed.env) << 2) | p as u64;
            Pcg32::new(key, stream)
        };
        Streams {
            init: make(Purpose::Init),
            brain: make(Purpose::Brain),
            combat: make(Purpose::Combat),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pcg32_reference_output() {
        // pcg32-demo, seed 42, sequence 54: first six 32-bit outputs.
        let mut r = Pcg32::new(42, 54);
        let got: Vec<u32> = (0..6).map(|_| r.next_u32()).collect();
        assert_eq!(
            got,
            [
                0xa15c_02b7,
                0x7b47_f409,
                0xba1d_3330,
                0x83d2_f293,
                0xbfa4_784b,
                0xcbed_606e
            ]
        );
    }

    #[test]
    fn ranges_and_chances_stay_in_bounds() {
        let mut r = Pcg32::new(1, 2);
        for _ in 0..10_000 {
            let v = r.range_i32(3, 7);
            assert!((3..=7).contains(&v));
            assert!(r.below(5) < 5);
        }
        assert!(r.chance(1.0) && !r.chance(0.0));
        assert_eq!(r.range_i32(4, 2), 4);
        let hits = (0..20_000).filter(|_| r.chance(0.25)).count();
        assert!((4_500..5_500).contains(&hits), "{hits}");
    }

    #[test]
    fn streams_differ_by_purpose_env_and_episode() {
        let a = Streams::from_seed(Seed::single(7));
        assert_ne!(a.init, a.brain);
        assert_ne!(a.brain, a.combat);
        let b = Streams::from_seed(Seed {
            run: 7,
            env: 1,
            episode: 0,
        });
        let c = Streams::from_seed(Seed {
            run: 7,
            env: 0,
            episode: 1,
        });
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, Streams::from_seed(Seed::single(7)));
    }
}
