//! P1b fallback (ADR 0001 section 2.4): a hand-written fused MLP behind the
//! same [`crate::Brain`] trait. **Stub.** burn 0.22.1 (`flex`) built and
//! trained the v0 network in this crate's tests, so P1b is not needed yet.
//! Write it only if the ML PoC on the user's PC shows burn is too slow
//! (benchmarks B3/B7 in `docs/research/training-speedup.md`) or unworkable.
//! Plan: row-major f32 weights, `matrixmultiply` kernel, fused forward/backward
//! with Adam, numerical gradient check, same burnpack-free byte format as a
//! plain `[f32]` dump plus shape header.
