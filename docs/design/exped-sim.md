# Expedition simulator v0 and fight kernel (sprint 2 item A2)

Date: 2026-12-14. Status: implemented on `feature/exped-sim-v0`, pending review. Code: `crates/dd-plan/src/exped/{mod,sim,provision}.rs`, `crates/dd-plan/src/kernel.rs`, generator `crates/dd-train/src/kernel_gen.rs`. Design context: `docs/design/planner.md` 3.4 and 6.2, `docs/research/rules-batch1-*.md`.

Tags used below. **[wiki]** a number from a darkestdungeon.wiki.gg page as summarised in `docs/research/rules-batch1-*.md` (second-hand: read through a summarising fetch, never checked against the game or the install data). **[design]** our modelling choice, not a game rule. **[unverified]** a guess that is a named switch. Nothing in this item was measured in the game; the kernels used in tests are invented (`kernel::demo`) or come from `dd-sim`'s synthetic content.

## 1. What it is
A movement-free run: the caller gives a route of abstract steps (`Walk`, `Corridor`, `Fight`, `Camp`, plus unsupported kinds) and a party; the simulator tracks light, torches, food, firewood, per-hero HP and stress, and answers `Clear` (route done, at least one hero alive; deaths do not disqualify, planner open question Q1), `Retreat` (a kernel sample ended in a retreat) or `Wipe`. Fights are not simulated per turn: they are looked up in a kernel table (section 4).

Inputs that are `None`, mechanics that are not modelled and kernel keys that are missing give `Err(Na)`, never a default; each `Na` increments a per-mechanic counter (`NaCounters`). A batch estimate (`BatchSummary::clear_estimate`, Wilson 95 % from `dd_core::score::Estimate`) is withheld when any run was n/a.

## 2. Determinism
Every random draw uses a PCG32 stream derived from `(seed, step index, purpose)`; there is no shared stream. So (a) a run depends only on its spec and seed, `run_batch` gives the same vector at any thread count (std threads, contiguous chunks joined in order); (b) two supply plans on the same seed draw the same fight sample at the same step, which is what makes the paired comparison tight. Outcomes hold integers only, so equality is exact. Tests: `same_seed_is_bit_identical_at_1_and_4_threads` (1, 3, 4 threads), `generation_is_identical_at_1_and_4_threads` (kernel generator, rayon pools of 1 and 4).

## 3. Fidelity ledger
Source of truth: `exped::LEDGER` (one row per `Mechanic`, a test checks order and completeness; a second test runs one probe per `Unsupported` row and checks "n/a plus counter"). Summary:

| Mechanic | Fidelity | Source and what is not done |
|---|---|---|
| Required inputs (HP, max HP, stress, food, torches) | modelled | `None` returns n/a |
| Light loss: 1 per explored step, 6 per new-area step, 7 in Stygian/Bloodmoon | approximated | [wiki] numbers; what one "area" step is (room, hall tile) is [unverified], the route states the counts |
| Torch use, +25 light | approximated | [wiki] +25; cap 100 [unverified]; the rule "at the end of a walk step, after its light loss, use torches while light <= 50 and torches remain" is [design]; a zero torch gain or a threshold at or above the cap returns n/a |
| Light band effects on combat | approximated | band ranges [wiki] (Radiant 76-100, Dim 51-75, Shadowy 26-50, Dark 1-25, Black 0); effects enter only through the kernel key |
| Corridor hunger on re-entry (7.5/7.5/10/10/12.5 % by band; eat: 1 food per hero, +5 % HP; refuse: -20 % HP, +20 stress) | approximated | [wiki]; buffer of 2 corridors and food per living hero are [unverified]; refusal cannot kill by default [unverified] |
| Hunger on first entry of a corridor | unsupported | the wiki gives no chance; unbuffered first entry is n/a unless `HungerRules::first_entry_chance` is set |
| Camp meals (cost, heal, stress) | approximated | `dd_sim::camp` (rules.json `meals_table` rows); rounding and stress sign unverified there; an unaffordable tier falls back to the best affordable one [design]; firewood 1 per camp and light reset to 100 [wiki] |
| Night ambush after camp | approximated | 33 % [wiki]; the route names the ambush fight or says "prevented"; "unknown" is n/a |
| Camp skills | unsupported | [wiki] list only |
| Fights | approximated | kernel samples [design]; combat items, retreat and surprise are whatever the generator policy did |
| HP carry-over | approximated | three party-HP bands and a loss fraction applied to current HP [design] |
| Movement | approximated | steps instead of a map |
| Provisioning rules | approximated | dry-run torch count plus expected food plus margins [design]; no inventory capacity or stack sizes |
| Afflictions and virtues (the 100-stress resolve test) | unsupported | reaching 100 stress is n/a ([wiki] tables exist, A7a) |
| Curio, trap, obstacle, boss, Shambler ambush at light 0, voluntary retreat | unsupported | the step returns n/a (A7b-A7e) |

## 4. Fight kernel
`KernelTable`: `KernelKey { encounter, party, light band, party HP band, mode } -> Vec<FightSample>`; a sample is one whole fight (result, rounds, per hero HP loss in thousandths of max HP, stress change, died). A missing key is n/a: there is no nearby-key fallback. Dead heroes change the party label, so the generator can add every order-preserving sub-party (`all_subsets`).

Version stamp: `KernelStamp { format, content_id, policy_id }` is written first; `KernelTable::from_bytes(bytes, &expected)` refuses any difference (`StampMismatch`), a wrong magic or format, a bad checksum (FNV-1a 64) and truncated input (errors, never panics). The byte format is hand-written little-endian (no third-party crate; `dd-plan` keeps its three-dependency rule). Open question 3 of planner.md (ship files or build at start-up) is not decided here; the table can do either.

Generator (`dd-train` `kernel_gen`): for each key it compiles the `dd-sim` scenario with the band's representative torch level (middle of the band [design]), sets each hero's HP to the HP band's fraction (1.0, 0.67, 0.33 [design]) and plays N fights with the caller's policy, seeds from `(base seed, key index, sample index)`.

## 5. Evidence (all synthetic; reproduce with the commands)
- `ExpedSpec` is for the start of an expedition only (starting light 100 and a fresh hunger buffer are rule values, not read values); a mid-expedition planner (A5) needs `Option` fields for current light and buffer first.
- `cargo test -p dd-plan`: unit and integration tests (ledger, kernel round trip, stamp refusal, damaged bytes, light/hunger/camp arithmetic, n/a probes, paired provisioning).
- `cargo test -p dd-train --test kernel_gen`: generation from `dd-sim` synthetic fights, round trip, stamp refusal, thread independence, expedition run on the generated table.
- Provisioning arithmetic (demo kernel, N = 400 paired seeds, hand-built route of 4 fights, 1 camp, 4 re-entry corridors): rule provisions (5 torches, 13 food) clear 400/400; with 0 torches 144/400 (difference +0.64, Newcombe-Wilson 95 % interval 0.59 to 0.69); with 0 food 225/400 (+0.44, 0.39 to 0.49). The intervals use `dd_core::score::Estimate::ci95` for each arm combined with the paired correlation (Newcombe method 10, `provision::paired_difference`). These numbers come from invented kernel values and say nothing about the game; they show only that the arithmetic and the paired test behave.
- Throughput (`cargo run --release -p dd-plan --example exped_throughput`), recorded, not asserted: about 750 000 runs per second in total (not per thread) on the 2-vCPU sandbox for a 10-step route over the demo table (225 keys); thread scaling was not visible on that host (the 1-, 2- and 4-thread lines were equal, so the host was probably not giving two free cores). The "thousands per second" goal of planner.md 3.4 is thereby not contradicted, but a real route is longer and a real table larger, so this is an upper bound, not a prediction.
- Margin sensitivity: the provisioning test's "rule provisions clear at least 95 %" check needs a food margin of 3 or more (the dry run counts expected hunger checks only); the interval criterion (rule plan beats the 0-torch and 0-food plans with an interval that excludes zero) still holds at margin 0.

## 6. Unverified or open
- Every [wiki] number above (second-hand); the real values are in the install's `rules.json` and `curios/`, `traps/` data (A11, user-PC measurement).
- The meaning of one "area" step for light, the hunger buffer, hunger on first entry, camp cost rounding, whether starvation kills.
- Kernel quality: the demo kernel is invented; a kernel from real content needs the install data and a stated policy id; the kernel is valid only for that policy and `dd-sim` build (stamp).
- Hero-count and rank effects: the key holds the class order, not equipment, level or quirks; two parties with the same classes share a key.
- `Retreat` is produced only by kernel samples; the planner's own retreat decision (`dungeon` module) is not modelled.
