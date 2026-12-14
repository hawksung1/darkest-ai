# Calibration plan for the two headline numbers (sprint 2 item A5)

Date: 2026-12-14. Status: **plan only**. Nothing in this document has been run against real play. Code: `crates/dd-plan/src/campaign_sim.rs` (campaign simulator, A/B), `crates/dd-plan/src/headline.rs` (the two numbers), `dd_core::score` (`Estimate`, `Headline`, `HeadlineValue`). Design context: `docs/design/planner.md` 6.2 and 9, `docs/design/hud-scoring.md` 6 and 7, `docs/status/sprint-2.md` 2.3 and B10, `docs/design/exped-sim.md`.

Tags: **[design]** our choice; **[unverified]** a guess that is a named switch or a threshold to revise after the first data; **[wiki]** a second-hand number from `docs/research/rules-batch1-*.md` (read through a summarising fetch, never checked against the game).

## 1. The two numbers and what "in the model" means

| Headline | Definition | Produced by |
|---|---|---|
| **P(clear dungeon)** | Share of expedition-simulator rollouts from the current spec that end with the quest goal met and the party back (`ExpedKind::Clear`). Hero deaths do not disqualify (planner open question Q1); P(clear with no death) and the mean number of deaths are reported beside it. | `headline::clear_dungeon` |
| **P(clear game)** | Share of campaign-simulator rollouts from the current state, under one town policy, that finish the last required stage with a completion clock inside the mode limits (Stygian week 86 / 12 deaths, Bloodmoon 100 / 16 [wiki]). | `headline::clear_game` |

Both are probabilities **inside the model**, under the policies the simulator runs, from the state given. Today:
- Each is `Unavailable` (no simulation, an input not read, or an unusable estimate) or `Uncalibrated`; `dd_core::score::HeadlineValue` has no calibrated variant, so no code path can claim one (`Headline::is_calibrated` is always false).
- The value is n/a when any rollout is n/a: an estimate that dropped n/a rollouts would be a guess (CLAUDE.md rule 3). The cause is kept (`first_na`) and mapped to `Unavailable::{MissingInput, InvalidEstimate, NoSimulation}`; the dd-core enum has no separate "unsupported mechanic" class, so that case reads `NoSimulation` (see section 7, proposal).
- HUD text goes through message keys with English defaults (`headline_text`): "n/a: no simulation yet" with no simulation, "... (uncalibrated, 95% interval a-b%, N rollouts)" with one. The keys (`plan-headline-*`) still need adding to the `dd-ui` catalogs when a HUD consumer is wired; that is outside A5.
- Every report carries the model version (`campaign-sim-v0`, `exped-sim-v0`), the fight-kernel stamp (content id and policy id), the town policy id and the limit source, so a logged number can be tied to what produced it.

Inputs with no confirmed save field are `Option` and `None` is n/a: the week counter, the hero-death counter and the boss/quest progress (experiment E-CLK, `docs/research/rules-batch1-campaign-clocks.md` section 3), hero HP and stress, supplies. Nothing is defaulted.

## 2. What the campaign model leaves out (read before trusting any value)

`campaign_sim::LEDGER` is the source of truth; a test checks it. Six mechanics are **omitted** without an n/a (the first three below, then three optimistic shortcuts: free idle weeks and repeated treatment visits, treated heroes sent the same week, and heroes rerunning Darkest Dungeon stages with no 'Never Again' restriction or stress reset; all three bias the clear rate upward), so a P(clear game) from this model is a statement about a simplified world:
- **Economy**: no gold, heirlooms, prices or upgrades; supplies and recruits are free (bias: optimistic).
- **Hero growth**: no levels, equipment, trinkets, quirks or diseases (bias: unknown).
- **The final fight**: the Heart's instant kills at 2/3 and 1/3 HP [wiki] are not modelled (bias: optimistic). A stage flagged `boss` without a boss step, or a ladder whose last stage is not marked final, is `Unsupported` (the flag alone would be a guess). A real boss step is `Unsupported` in the expedition simulator, so a ladder with real boss steps is n/a until A7b-A7e.
The rest is approximated and tagged (dead heroes drawn uniformly from the party, survivors get the mean stress, HP full at each embark, one week per expedition [unverified], the stage list supplied by the caller because prerequisites are unknown). Until the omitted rows are modelled, calibration (section 4, steps 4-6) cannot succeed for P(clear game); that is a finding, not a failure of the plan.

## 3. What can be done offline now (steps 1 to 4)

**Step 1, sampling error.** The Wilson 95 % interval comes from the rollout count only (`Estimate::from_counts`). Half-width targets (default, unconfirmed, the CEO sets them): 5 percentage points for P(clear dungeon), 10 for P(clear game). Worst case (p = 0.5) needs about 385 rollouts for 5 points and about 97 for 10; the tests check that ten times the rollouts narrow the interval. Evidence: the report's `runs` and the interval. Sampling error says nothing about model error.

**Step 2, model uncertainty.** Every unverified constant (light and hunger switches, kernel policy, town placeholders, `fail_on_reaching`, weeks per expedition, the limits themselves) is sampled from a documented range, the headline is recomputed per draw, and the spread across draws is reported next to the sampling interval, so the HUD can show a range instead of false precision. Not built (the ranges must be written first, one per switch, with their sources); it is the first follow-up item (section 6).

**Step 3, fidelity oracles (A8, `dd-train validate`).** Compare the simulator's distributions with recorded real fights and expeditions from the spare slot: HP and stress change per fight against the kernel, torch and food use per step against consecutive raid writes. A mechanic whose model is outside tolerance is flagged in the ledger and blocks its use in a headline claim. Tolerances are set after the first comparison, not before.

**Step 4, sensitivity ranking.** Re-run the headline with each unverified switch moved over its range (one at a time, then pairs for the top few); rank by the change in the headline. The ranking orders the live experiments of part B: the most influential unknown is measured first (the likely top candidates are the week-advance rule, the reach-vs-exceed boundary and the death attribution, but that is a guess until run).

## 4. What needs real play (steps 5 and 6)

**Step 5a, P(clear dungeon): reliability bins and Brier score on real expeditions.**
- Data: at each embark in a spare slot (rule 1: spare slot only, never `profile_0`), log the predicted P(clear dungeon), the interval, the model version, the kernel stamp, the policy id and the spec fingerprint; at return, log the outcome (goal met, party back, deaths). Prediction must be written **before** the outcome is read (no peeking). Logs stay local under `logs/` and are never committed or uploaded. This extends `advice.jsonl` (B10); the field names are a design task for the logging owner, not decided here.
- Metrics: reliability table (predicted P in bins, observed share per bin with its Wilson interval), Brier score, and the Brier score of the trivial predictor (always the overall observed rate) for comparison.
- Minimum sample: 30 expeditions per bin is the placeholder from sprint-2 2.3 [unverified]; with 5 bins that is 150 real expeditions per kernel stamp. Revise after the first data. Expeditions are not identical (different quests, parties), so also stratify by dungeon and length when the counts allow, and report strata too small to judge as "insufficient", not as passing.
- Pass rule (placeholder [unverified]): in every bin with the minimum sample, the predicted mean lies inside the observed Wilson interval, and the Brier score beats the trivial predictor. The rule is fixed in this document **before** looking at the data and changed only by a recorded decision.
- A change of the model version, kernel stamp or policy id starts a new count (old logs are kept as history, not pooled), because the number is then a different estimator.

**Step 5b, P(clear game): few outcomes, so calibrate by parts.** A real campaign yields one outcome after 26 or more weeks (the fastest known Stygian finish is about 26 weeks [community, research 1.11]); reliability bins on the final outcome would need on the order of hundreds of campaigns and are not realistic. Plan instead:
1. Calibrate the parts that repeat: P(clear dungeon) per stage type (step 5a), deaths per N weeks, weeks per expedition, stress carried, roster refill rate. Each is logged per real week/expedition and compared with the simulator's distribution under the same inputs.
2. Check the composition on checkpoints: from a real campaign, log P(clear game) at each week with its stamp; when the campaign ends, label every checkpoint with the final outcome. Checkpoints in one campaign are strongly correlated, so the effective sample size is the number of **campaigns**, not weeks; the report must state it.
3. Decide a minimum number of finished campaigns only after the first few exist; any number now would be invented. Until then the honest state is "composed from calibrated parts, final outcome unchecked".

**Step 6, removing the badge.** The "uncalibrated" badge is removed per scope (dungeon, game) only after the pass rule of its step passes on real data and the omitted mechanics of section 2 that affect that scope are modelled or shown (by sensitivity, step 4) not to move the number. Removal needs a new `HeadlineValue` variant in `dd-core` (the type deliberately has none today); that is a code change with its own review and a recorded decision, not part of A5. Until then a progress proxy (bosses killed, roster levels, week slack) may be shown separately and labelled as a proxy, never under the headline label (hud-scoring 6).

## 5. Town A/B on the campaign plan (A5 acceptance 3)

The comparison "rules-only town vs planner town" is `campaign_sim::compare`: both arms run the same seeds (the expedition dice depend only on the seed and the week, so a policy difference is not noise from different dice), a pair with an n/a arm is counted (`dropped_na`) and makes the whole report `incomplete` with no metric (an estimate that dropped n/a seeds would be a guess, same as the headline), and the report carries the model version, kernel stamp, limit source and omitted list. A complete report gives, each with a 95 % interval:
- P(clear game) of both arms and the paired difference (Newcombe interval over the Wilson intervals, `exped::provision::paired_difference`);
- hero deaths per N weeks: the per-campaign rate with a paired mean-difference interval (normal approximation; `None` below 30 pairs), plus the pooled rate (total deaths over total weeks) as a point value;
- bosses killed per campaign (paired mean difference);
- week slack (playable weeks left after the completion week: with `fail_on_reaching` the limit week is not playable, so a completion in the last playable week has slack 0), over the seeds where **both** arms cleared; when one arm never clears there is no slack to compare and the report says `None`.

**Status (2026-12-14): the planner arm now exists (`town_ab::PlannerTown`) and was run once on synthetic content: `docs/research/planner-ab-001.md` (saturated, no difference, uncalibrated). The paragraph below is the earlier plan, kept for its method.** (Earlier text: the planner arm is pending A4.) `town.rs` is a stub that answers `NotImplemented` for complete inputs, so there is no planner town to run. What exists is the machinery and the baseline `RulesOnlyTown` (treat the most stressed heroes, recruit the first missing class, send heroes under a stress cap); its numbers are placeholders [unverified]. The tests exercise `compare` on two baseline variants (more vs less treatment, recruiting vs none) on the demo kernel; those numbers are invented and say nothing about the game. When A4 lands: implement `TownPolicy` for the planner town; extend `CampaignSpec` with the economy A4 needs (gold, prices, slots), which also removes the "economy" omission for both arms; run `compare` with the real kernel and report the four metrics; the planner town is adopted only if the paired interval on the difference excludes zero in the right direction (D-053 gate, planner.md section 9 item 8).

## 6. Follow-ups, in order

1. Write the parameter ranges for step 2 (one per unverified switch, with its source) and add the draw loop.
2. Run experiment E-CLK (`docs/research/rules-batch1-campaign-clocks.md` section 3) so week, deaths and boss progress can be read; until then `CampaignSpec` inputs come from the caller.
3. A7b-A7e (light, curios, traps, bosses) so a real ladder is not n/a.
4. A4 planner town and its economy; then the A/B of section 5.
5. Logging fields for step 5a (B10); the minimum sample and pass rule revised after the first 30 expeditions.
6. Sensitivity ranking (step 4) once the ranges exist.

## 7. Unverified and open

- The limits are second-hand [wiki]; reaching vs exceeding a limit and the Bloodmoon end condition are guesses (research 1.3, 1.4). Both are switches (`Limits::fail_on_reaching`, `LimitSource::WikiUnverified` shown in the report).
- Whether the Heart's forced deaths count towards the death limit before it dies (research 1.10) and whether a week advances per expedition regardless of its length are unknown; the model uses one week per expedition and the stage's `weeks` field.
- The save fields for week, deaths and boss progress (E-CLK).
- Every kernel in tests is invented (`kernel::demo`); no headline value was produced from real content, so no number in this repository is a statement about the game.
- Finding for `dd-core` (not changed here): `Estimate::from_counts` at p = 0 or p = 1 can return an interval bound that misses the point estimate by about 1e-16 (float error in the Wilson formula); the tests allow a 1e-12 tolerance. A clamp to include `p` would make "the interval contains the point estimate" exact.
- Proposal for `dd-core` (needs a decision and its own review): an `Unavailable::Unsupported` variant, so "a mechanic the model cannot simulate" is not reported as "no simulation".
- Thresholds in section 4 (30 per bin, the pass rule, 5/10-point half-widths) are guesses until the first data.

## 8. Reproduce

```
cargo test -p dd-plan campaign_sim     # simulator, ledger, A/B, n/a probes
cargo test -p dd-plan headline         # the two numbers, invariants, HUD text
```
