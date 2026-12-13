# `dd-brain` / `dd-train` design (v0)

Date: 2026-12-10. Status: v0 implemented (`crates/dd-brain`, `crates/dd-train`), checked for correctness only. **No performance numbers**: benchmarks B3/B4/B5/B7 (`docs/research/training-speedup.md` 5) are run by the user on their PC.
Inputs: ADR 0001 (2.3, 2.4, 4.4), `docs/research/language-verification.md` 5, `docs/research/training-speedup.md` 3.4-3.7, 3.13-3.14, `docs/design/dd-sim.md`.
Tags: **[design]** our choice; **[unverified]** not yet checked against the real game or on Windows.

## 1. Pieces
| Piece | Where | Notes |
|---|---|---|
| `Brain` trait | `dd_brain::brain` | `evaluate(&Content, &BattleState, mask) -> Decision { probs: [f32; 22], value }`. Callers use only `decide` (mask enforced, renormalized) or `ranked_actions` (maps to `dd_core::Action` via `dd_sim::to_core_action` and filters with `dd_core::enforce_legal` against `legal_core_actions`). CLAUDE.md rule 2. |
| `RuleBrain` | `dd_brain::rule` | Teacher and no-ML fallback. Scores each legal action from closed-form features: kill chance x threat, expected damage, stun chance (more if the target still acts this round), mark, DoT, heals by urgency (Death's Door first), stress heals scaled by party stress, guard on low allies, cure, move only when no skill is usable at the current rank, pass penalised by the actor's stress, retreat only when hopeless. Softmax (T = 0.25) gives probabilities; value = party HP fraction - enemy HP fraction (heuristic, uncalibrated). All weights hand-set [design]. |
| `FeatureEncoder` | `dd_brain::features` | Implements `dd_sim::ObsEncoder`; layout in section 2. `action_info` is shared by the rule Brain and the encoder. |
| `PolicyNet`, `ModelBrain` | `dd_brain::model` (feature `model`, burn `std,flex`) | Separate policy and value MLPs (2 x tanh hidden, default 128); own seeded init; weights as burn records (burnpack bytes). `ModelBrain` runs on the plain `flex` device. |
| P1b fused MLP | `dd_brain::fused` | Stub with a doc note: burn worked, so P1b is not written (ADR 2.4). |
| `dd-train` | lib + bin | Masked PPO, BC/DAgger, eval, checkpoints, process settings (section 4). |

Dependencies: `burn =0.22.1` (`default-features = false`). dd-brain `model` = `std,flex`; dd-train adds `autodiff,optim,rayon,simd`. The `cpu` (CubeCL/LLVM) backend is not used (ADR 1.1). `cargo tree -p dd-train -e normal,build` shows no `-sys`, `cc`, `cmake` or LLVM crates; `cargo tree -p dd-app` has no burn (dd-app uses dd-brain without `model`). `libc` (Unix) / `windows-sys` `Win32_System_Threading` (Windows) only for priority lowering.

## 2. Observation layout (`OBS_DIM` = 640 = 10 + 8 x 24 + `NUM_ACTIONS` (30) x 14, all f32)
- Global (10): round / max_rounds; acting hero one-hot (4); active heroes / 4; active monsters / 4; mean party stress / 200; torch level / 100 (0 when unknown); torch-unknown bit.
- Per slot, 8 slots (0-3 heroes, 4-7 monsters), 24 each: present, hero, corpse, rank one-hot (4), size 2, HP fraction, max HP / 100, stress / 200, Death's Door, stunned, marked, guarded, riposte, bleed total / 20, blight total / 20, acc, dodge, prot (with buffs), speed / 10, still acts this round, afflicted.
- Per action, `NUM_ACTIONS` (30) actions, 14 each (12 plus `is item` and the light-band gain of an item use) (zero when illegal): legal, hit chance, crit chance, expected damage / target max HP (cap 2), kill chance, stun chance, mark chance, expected DoT / max HP, expected heal / max HP (capped by missing HP), stress heal / 100, target HP fraction, targets / 4.
- Not encoded yet: class/monster identity (embedding planned), buffs other than the summed stats, skill ids, cooldowns, monster intent. [design]

## 3. Action space
The fixed actions of `dd_sim::action` (D-032; 22 combat actions, plus 8 item slots `22..30` since D-071/D-075, so the model heads and the observation width follow `NUM_ACTIONS` and old checkpoints do not load): `0..16` = skill entry x target index, `16..20` move to rank 1-4, `20` pass, `21` retreat. Masking happens twice: illegal logits are replaced by -1e9 before the softmax (`model::masked_logits`; `exp` underflows to exactly 0, no NaN in entropy terms), and host-side sampling/greedy only ever considers mask bits (`dd_train::policy`). The env also rejects illegal actions.

## 4. Training (`dd-train`)
- Stage 1, behaviour cloning + DAgger (`bc.rs`): round 0 rolls out the teacher (pure BC); later rounds follow the teacher with probability beta (0.5, halved per round) else the student; every visited state gets the teacher's masked distribution as label; dataset aggregated (cap 200k, oldest dropped); masked cross-entropy, Adam.
- Stage 2, masked PPO (`ppo.rs`): GAE (gamma 0.99, lambda 0.95), clip 0.2, 4 epochs, shuffled minibatches, per-minibatch advantage normalization, value loss x 0.5, entropy bonus 0.01, Adam eps 1e-5, burn per-tensor norm clipping 0.5, linear LR decay (floor 5%), kickstarting term = coefficient x cross-entropy to the rule Brain, coefficient x 0.99 per iteration. Fresh optimizer at PPO start.
- Envs: `VecEnv` trait over dd-sim's Rayon `BatchEnv` (`SimVecEnv`, synthetic content only in v0) and `ToyEnv` (2-step task with known optimum).
- Evaluation: student vs rule Brain, both greedy, on fresh envs with the same seed (common random numbers), first k episodes per env.
- Checkpoints: one `latest.ddck` = text header + network record + optimizer record (Adam moments survive); temp file + fsync + rename. Resume restores weights, optimizer, counters; envs restart with a seed derived from the resume point, so a resumed run is deterministic but not bit-identical to an uninterrupted one. The BC dataset is not checkpointed.
- Determinism: weights from our PCG, minibatch order and sampling from PCG streams keyed by (seed, iteration, BC round); same seed gives identical weights in tests (same thread count).
- Process: `--threads N` sizes the global Rayon pool (sim batches and flex kernels); `--nice` lowers priority (Linux `setpriority` nice 10 before threads start; Windows `BELOW_NORMAL_PRIORITY_CLASS`); `--pause-when-active` uses the `ActivityMonitor` trait, currently the `NeverActive` stub.
- CLI: `dd-train <train|bc|ppo|eval> [--out DIR] [--resume] [--seed N] [--threads N] [--nice] [--pause-when-active] [--envs N] [--steps N] [--iters N] [--bc-rounds N] [--hidden N] [--eval-every N] [--eval-episodes N]`; log in `DIR/log.txt`.

### 4.1 Offline validation harness (`dd-train validate`, sprint 2 item A8)
`crates/dd-train/src/validate.rs`: `dd-train validate --before FILE --after FILE [--seeds N] [--json]` replays the observed hero action in `dd-sim` over N seeds (default 512) from a before snapshot and reports every observed change the sim cannot produce under any seed (HP deltas, stress, newly applied statuses, rank changes, monster death or corpse, Death's Door, feasibility of an observed turn order). Each finding carries a rule id that maps to a fidelity-ledger row of `docs/design/dd-sim.md` section 11 (checked by a test). It reads only the two given files (a path with a `profile_0` component is refused; use copies of the spare slot `profile_1` only), writes nothing, and prints to stdout. The snapshot format is a small text format documented in the module; an adapter from `dd-save` and real-install content loading are not written yet, so today the CLI uses the synthetic content. The envelope is sampled, not exact; the report lists what it does not cover. Tests use synthetic fixtures only, including a deliberate mismatch pair. No real-play numbers exist yet.

## 5. Tests (all < 3 s each in debug)
Mask invariants (adversarial Brain, NaN/illegal mass, sampler, masked softmax with huge logits, every rollout action legal), feature/preview agreement, rule-Brain behaviours (kill shots on live monsters, heal at Death's Door, no pass with an attack available, beats random play), weights/record round trip and shape mismatch, GAE by hand, PPO reaches the toy optimum (greedy return >= 0.99, optimal-action probability >= 0.9; lr = 0 control stays below), BC loss decreases (toy and simulator) and DAgger aggregates, checkpoint round trip incl. optimizer state (next update identical; fresh optimizer differs), corrupt/mismatched checkpoints rejected, same-seed determinism (toy and simulator with kickstarting), eval on paired seeds.

## 6. Unverified / open
- Any speed (B3/B4/B5/B7); whether burn `flex` is fast enough or P1b is needed.
- Whether PPO beats the rule Brain on simulator fights (only the toy optimum is proven); hyper-parameters are textbook defaults.
- Real-install content and scenarios (synthetic set only); the rule Brain's weights against real fights.
- Windows: `--nice` and the whole dd-train build were not built on Windows here (CI `windows-latest` covers the build).
- Real activity detection for `--pause-when-active`; value heads are uncalibrated (HUD must say so).
- Follow-up m-E (re-review 2026-12-11): done with the item work (D-075): the global block has a torch level and an unknown bit; the layout change retrains checkpoints, which D-075 already requires. `real_compile` fights use an unknown torch, so the 161 is unaffected.

## 7. Requests to the dd-sim owners (not changed by this work)
1. `BatchEnv` overwrites the final observation on auto-reset, so PPO bootstraps truncated episodes with the value of the last observed state instead of the true final state. A `final_obs` row (or the pre-reset state) for done envs would remove the approximation.
2. `reset_slot` can leave an env with an empty mask after 64 episodes that end before any decision; `SimVecEnv::step` reports this as an error. A flag or report from `BatchEnv` would make it explicit.
3. `targets()` in `sim.rs` is private; `dd_brain::features` mirrors it. Exposing it (or a preview over all targets of area skills) would avoid drift.
