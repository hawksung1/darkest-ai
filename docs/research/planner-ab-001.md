# planner-ab-001: planner town (A4) vs rules-only town, paired seeds

Date: 2026-12-14. Branch `feature/planner-ab`. **Every number below is SYNTHETIC and UNCALIBRATED.** The fight kernel is the `dd-sim` simulator on invented content (`syn_*` classes and monsters), every town number is a placeholder, and nothing was read from the game, a save or a spare slot. None of it is a win rate of Darkest Dungeon. The headline stays `Uncalibrated` (the type has no calibrated state; plan in `docs/design/calibration.md`).

## 1. Reproduce

```
cargo run --release -p dd-train -- planner-ab --seeds 1000     # text report (~3 min, 4 cores)
cargo run --release -p dd-train -- planner-ab --seeds 300 --json
cargo test -p dd-plan town_ab && cargo test -p dd-train planner_ab
```
The whole study is computed at 1 thread, recomputed at 3 and 4, and the three results must be bit-equal, else exit code 3. Run for this note: `deterministic at threads [1, 3, 4]: yes` (1000 seeds per cell). `--out FILE` writes the report there and refuses any path with a component named `profile_0` (shared guard `validate::refuses_path`, same as `dd-train validate`). No other path is touched. The `validate` harness itself checks one combat step of `dd-sim` against two snapshots; it does not feed the campaign layer, so it is not run here (the kernel under the A/B is produced by `kernel_gen` from the same synthetic content that harness uses).

## 2. What was compared

- **Arm A, planner town**: `dd_plan::town_ab::PlannerTown`. Each town visit it asks `town::plan` (A4, rule phase, placeholder weights `TownWeights::placeholder`) what to press next, applies the top entry, and asks again until the top entry is "done in town". Legal list = `town::legal_actions` (new, the tasks `plan` can generate plus the done action). Treat, upgrade, recruit and dismiss are all applied.
- **Arm B, rules-only town**: `GoldRulesTown`: treats the most stressed heroes (stress above 0) while a slot is free and the wallet covers the price, never upgrades, recruits the first missing class. Same recruit supply and party choice (`RulesOnlyTown::choose_party`, stress cap 75) as A, so only the town module differs.
- **Wallet** (`EconomyRules`, both arms, [unverified]): price 1400 and relief 45 are the second-hand wiki Abbey tier-0 Veteran row (`economy::wiki`); 2 slots, the 3000-gold relief upgrade (relief 56, from the wiki tier-0 level-1 row), hero worth 1.0, upgrade worth 1.0, recruit worth 1.0, start gold and weekly income are invented. Cases: scarce 1500 + 600/week, moderate 3000 + 1400, rich 6000 + 3000. The wallet lives in the policies' per-run `TownState`; the campaign simulator never reads it, so the campaign ledger row `economy` stays **Omitted**.
- **Campaigns** (invented): `short-lit` 4 stages, `marathon-camp` 80 stages, `marathon-nocamp` 80 stages, `grim-dark` 12 stages with no torches; party 4, 1 week per stage, Stygian wiki limits 86 weeks / 12 deaths (second-hand, `LimitSource::WikiUnverified`), `fail_on_reaching` on. Seeds 0..1000 per cell, both arms on the same seeds (expedition dice depend only on seed and week). Deaths per 10 weeks; "bosses killed" is not available (a boss step is unsupported in the expedition simulator, so no synthetic ladder can have one).
- Estimator: clear rate difference with Newcombe's paired interval (`paired_difference`), deaths and week slack as paired means with a normal 95 % interval, the headline per arm from `headline::clear_game` (Wilson).

## 3. Results (1000 paired seeds per cell)

| scenario / wallet | clear A / B | diff (Newcombe 95 %) | deaths per 10 wk diff | n/a campaigns A / B |
|---|---|---|---|---|
| short-lit, any wallet | 1000 / 1000 | +0.0 pp [-0.4, +0.4] | 0.000 | 0 / 0 |
| marathon-camp, any wallet | 1000 / 1000 | +0.0 pp [-0.4, +0.4] | 0.000 | 0 / 0 |
| marathon-nocamp, moderate and rich | 1000 / 1000 | +0.0 pp [-0.4, +0.4] | 0.000 | 0 / 0 |
| marathon-nocamp, **scarce** | no metric | INCOMPLETE (598 of 1000 seeds n/a in a pair) | no metric | 372 / 408 |
| grim-dark, any wallet | 1000 / 1000 | +0.0 pp [-0.4, +0.4] | 0.000 | 0 / 0 |

Week slack was identical in both arms in every complete cell (short-lit 81, marathon 5, grim-dark 73 weeks). Headlines are `100% (uncalibrated, 95% interval 99-100%)` for both arms wherever the cell is complete, and `n/a` for the INCOMPLETE cell.

**Reading.** On this synthetic kernel the A/B is **saturated**: the invented fights never kill a hero (0 deaths in all complete cells), stress never reaches the send cap, so both arms clear every campaign and the planner town shows **no measurable difference** from the rules-only town (the interval is the Wilson floor for 1000 pairs, about +-0.4 pp). This is not evidence that the planner town is as good as the baseline in the game, and not evidence that it is better. What the runs do show, as behaviour (counters, not outcomes):

- The planner spends differently: where treatments are not needed it treats almost nothing (marathon-camp: 116 treatments over 1000 campaigns against 34 000 for the baseline at the scarce wallet) and spends 3000 gold once per campaign on the relief upgrade (its placeholder worth 1.0 against 3000 gold at weight 0.05 to 0.3 outweighs the cost). With a cheap-to-treat situation (marathon-nocamp, moderate and rich) it treats about as much as the baseline (78 336 vs 81 000) and skips low-value treatments.
- In the only cell where stress reaches the level at which the expedition simulator reports `Afflictions: Unsupported`, both arms hit n/a campaigns (planner 372, rules 408 of 1000). Strict mode did its job: those seeds give no number, and `compare` withholds every metric of the cell instead of dropping them. The planner arm has fewer n/a campaigns there; with no clear-rate it cannot be read as "better", and the n/a boundary is a limit of the model, not of a hero.
- **Wallet effect** (rules-only paying vs the simulator's free rules-only): identical outcomes in every complete cell (no difference at the +-0.4 pp floor), so the omitted economy did not change the baseline result here either. Again saturation, not a finding about the game.

The planner town is **not** adopted or rejected by this note: the D-053 gate (paired interval excluding zero in the right direction) is not met, and cannot be met by a kernel that never separates the arms. To make the A/B informative the kernel must produce deaths and stress that pushes heroes past the send cap (a kernel from real content, or synthetic content tuned for it, plus afflictions in the expedition simulator, A7a), and the wallet needs a loot-based income.

## 4. Fidelity ledger of what was run

Campaign ledger (15 rows): Modelled 0, Approximated 9, Omitted 6 (`economy`, `hero_growth`, `final_fight`, `town_time`, `same_week_dispatch`, `dungeon_rerun`; Omitted = absent without an n/a, so the result is about the model only). Expedition ledger (20 rows): Modelled 1, Approximated 10, Unsupported 9 (n/a when needed; the cell above that hit `Afflictions` is one). Both are printed in full by the command. The synthetic wallet is an extra approximation owned by the two policies (`town_ab`), tagged [unverified]. Counters: per-cell campaign and expedition n/a totals are in the report (`n/a answers`); all complete cells have 0.

## 5. Unverified (named)

Wallet numbers other than the wiki Abbey price and relief rows; slot count 2; upgrade price and worth; hero and recruit worth; the utility weights (`TownWeights::placeholder`); that the planner applies one step at a time in the order of its top entry; wiki limits 86/12; weeks per expedition 1; the synthetic kernel (invented content, scripted policy, `strict=false` compile as in the kernel tests, so unsupported synthetic mechanics are recorded by the simulator, not rejected). Nothing here was run against the game.

## 6. Code changes behind it

`town.rs`: `legal_actions`. `campaign_sim.rs`: `TownState` (per-run state handed to `TownPolicy::visit`, never read by the simulator; the trait gained that parameter), `recruit_missing` extracted. `town_ab.rs` (new): `EconomyRules`, `GoldRulesTown`, `PlannerTown`, tallies. `dd-train`: `planner_ab.rs`, `planner-ab` subcommand, `validate::refuses_path`.
