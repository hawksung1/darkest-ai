# Sprint 2 plan (pm): offline work in parallel while the live game is blocked

Date: 2026-12-13. Author: pm. Status: **proposal for CEO approval** (the CEO owns priorities; nothing here changes the roadmap text).
Goal (fixed by the user, D-057): the AI clears the game (Stygian, Bloodmoon if Stygian with all DLCs is not allowed; all story DLCs, Butcher's Circus excluded) fully automatically; every action reaches a click only through the badge-before-click gate with percents.
Cycle: test -> feedback -> planning selects -> dev builds. This file is the "planning selects" step.

## Status (docs-lead, 2026-12-14; the plan text below is pm's and unchanged)
| Item | Status | Evidence |
|---|---|---|
| A0 hero effects from save | done | PR #58 (D-078) |
| A1 core types, score | done | PR #60 (D-079), estimate fixes PR #69 |
| A2 expedition simulator v0, fight kernel | merged, v0 | PR #66 |
| A3 prep logic | partial: rule phase done | PR #64; acceptance (1) needs A2 rollout scoring wired |
| A4 town logic | rule phase done | PR #68; "done in town" is an explicit reversible `navigate` entry (no `Pending`); planner arm of the A5 A/B not wired |
| A5 campaign sim, headline | rule phase done | PR #67; uncalibrated, planner-town arm pending |
| A6 camp logic | rule phase done | PR #71; E-CAMP open |
| A7a affliction and virtue | merged, off by default | PR #65 (D-080); enable gate open |
| A8 validation harness | done (synthetic content only) | PR #61 |
| A9 `plan_live`, A10 router | merged pure modules, partial; wiring pending | PR #70 (D-082); built in `dd-plan`; wiring blockers listed in D-082 |
| A11, A12, A7b-A7j (except A7a) | A12 batch 1 merged (PR #59); others not started | - |
Feedback backlog: now exists as `docs/status/feedback-backlog.md` (FB-001..FB-013).

## 0. Baseline and caveats (read first)
- Baseline used: the `feature/dd-plan-s0` snapshot (dd-plan skeleton with `town/prep/dungeon/camp/campaign` stubs, `WorldView`, `decision.rs`, campaign clock predicates; dd-sim modules `camp.rs`, `obstacle.rs`, `surprise.rs`, `stall.rs`, `mode.rs`; dd-data `trinkets.rs`, `outofcombat.rs`, `modes.rs`; dd-save `views/walk.rs`; dd-app `walk.rs`, `walk_plan.rs`, `popup.rs`), plus `docs/design/planner.md`, `docs/design/dungeon-walk.md`, `docs/research/rules-coverage.md`, `docs/HANDOFF.md` (dated 2026-12-12, stale), `docs/company.md`. Item sizes use the rules-coverage scale (S < ~150 lines, M ~150-500, L ~500-1500, XL > 1500, rough).
- **Not found on this host: `docs/status/feedback-backlog.md`.** Feedback items were therefore not mapped one by one. The CEO or docs-lead should check each backlog row against the item table below; an unmapped row becomes a new item, not a silent drop. [unconfirmed gap]
- This plan was written without git or `gh` access (read/write file tools only), so the file is **not yet committed or in a PR**. See the report line.
- Rule: items that need game rules nobody has verified are marked **research first**; the research step is its own deliverable (a doc with sources or a data-install measurement) before engineering starts. No rule is invented here. Weights, budgets and thresholds below are placeholders (`PlanWeights`, data, not code).
- The game currently sits behind a tutorial popup that the AI may not close until the user-run slot-proof experiment (or the user closes it by hand). Everything in part A needs no live game.

## 1. Conflict-free ownership model
Rule (planner.md 8.2): one agent owns each file; shared files get one wiring commit first.
- **Wiring commit W0** (one agent, first, small): registers new module files in `crates/dd-plan/src/lib.rs`, creates empty `exped/mod.rs`, `exped/{light,curio,trap}.rs`, `kernel.rs` stubs, and `crates/dd-sim/src/{affliction,boss}.rs` stubs, and the matching `pub mod` lines. After W0, items edit only their own files.
- Hot files that **no item may edit** without going through the integrator: `crates/dd-sim/src/sim.rs`, `crates/dd-sim/src/content.rs` (combat hot files; only items A6/A7 own named hunks, serialized, see their rows), `crates/dd-app/src/main.rs`, `live.rs`, `crates/dd-ui/src/layout.rs`, `docs/decision-log.md`, `docs/HANDOFF.md` (docs-lead writes those after each batch).
- Each item below lists its zone; zones in the table do not overlap. Where two items need the same hot file they are marked "serial".

## 2. Part A: offline now

| ID | Item | Size | Owner (zone) | Model/effort | Depends on | Research first? |
|---|---|---|---|---|---|---|
| A0 | Merge the pending save-reading of hero effects PR (in progress) | S (merge) | eng-core: `crates/dd-save/src/views/roster.rs`, its `dd-app` consumer | sonnet/medium (already done) | none | no |
| A1 | Core types: `dd-core` `Screen`, `Observation.screen`, new `ActionKind`s with `is_irreversible`, `score.rs` (`rank_by_paired_utilities`); W0 wiring commit | M | eng-core: `crates/dd-core/src/{state,action,score,lib}.rs` (+ safety sign-off for `ActionKind` classes; `enforce_legal` semantics untouched) | sonnet/high (lead-level, safety adjacent; not Codex) | none | no |
| A2 | Expedition simulator v0 + fight kernel (movement-free: fights, provisions, light, hunger, camps as abstract steps; kernel tables from `dd-sim` rollouts) | XL | eng-sim for `crates/dd-plan/src/exped/{mod,sim,provision}.rs` and `kernel.rs`; eng-ai for the batch generator `crates/dd-train/src/kernel_gen.rs` | sonnet/high (design-heavy, single owner of `exped/mod.rs`) | W0; A1 for `score.rs` | no (uses only modelled rules; unsupported -> "n/a") |
| A3 | Prep logic in `dd-plan`: party composition (quest x party x order), provisions, trinkets/equipment, quest choice, as ranked tasks + click plans | L | eng-ai/eng-sim split by file: `crates/dd-plan/src/{prep,party,provision}.rs` | sonnet/medium | W0; A1; A2 for rollout scoring (rule phase can start without A2) | trinket combat effects and quest bracket rules: **research first** (A12) |
| A4 | Town logic: stress/disease treatment slots, upgrade ordering with heirlooms, recruit/dismiss, quirk handling | L | `crates/dd-plan/src/{town,economy,quirks}.rs` | sonnet/medium | W0; A1; A5 for rollout evaluation (rule phase first) | **research first**: building costs, treatment efficacy, quirk lock rules (A12) |
| A5 | Campaign simulator + the two headline numbers (P(clear dungeon), P(clear game)) + calibration plan | L | `crates/dd-plan/src/{campaign_sim,headline}.rs`, `docs/design/calibration.md` | sonnet/high (estimator design; opus/high review) | A2 (expedition kernel), A4 rule phase | boss progress and week counter fields: **research first** (A12) |
| A6 | Camp decision logic: meal tier, camp skills within the point budget, whether to camp | M | `crates/dd-plan/src/camp.rs` (uses existing `dd-sim/src/camp.rs` meal model read-only) | sonnet/medium | W0; A2 | class camping skills (not read by dd-data): **research first** (A12) |
| A7 | Rule gaps in the sim (each a separate sub-item, own files): see 2.2 | M-XL each | eng-sim (new files) | sonnet/medium; opus/high design review for A7a | W0 | per sub-item |
| A8 | Validation harness against saves (oracles) | M | eng-ai: `crates/dd-train/src/validate.rs` + `crates/dd-train/tests/validate_*.rs`; read-only use of `dd-save` | sonnet/medium | none (uses fixtures and staged spare-slot copies) | no |
| A9 | `plan_live`: save views + screen reading -> `WorldView` with provenance | M | eng-core: `crates/dd-app/src/plan_live.rs` (+ one `pub mod` line) | sonnet/medium (save access: security sign-off) | A1 | no |
| A10 | Router: dispatch on `Screen`, budgets, single `enforce_legal` exit | M | eng-ai: `crates/dd-brain/src/router.rs` (+ one `pub mod`) | sonnet/high (security sign-off) | A1 | no |
| A11 | Data loaders typed per directory (curios, loot, campaign, dungeons, upgrades) on top of `outofcombat.rs` | L | eng-core: `crates/dd-data/src/{curios,loot,campaign,dungeons}.rs` | sonnet/medium | schema measurement from the user's install (read-only `dd-data-check`, record in `docs/research/outofcombat-formats.md`) | yes, the install schema |
| A12 | Rules research batch: retry failed wiki pages (Torchlight, Traps, Dungeons, Stygian Difficulty, Combat), per-boss mechanics, light bands, camping class skills, treatment/building costs, quirk locks; each rule tagged [wiki]/[data]/[unverified] with source | M (docs) | researcher: `docs/research/*.md` only | sonnet/medium | none | this is the research |

### 2.1 Acceptance criteria (all testable offline; evidence QA must collect)
Common to every code item: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` green (paste the three exit codes); no game file or save in the repo; every unverified constant is a named switch or `PlanWeights` field with the tag [unverified] in its rustdoc; an input that is `None` yields "n/a" (never a default); no `dd-plan` dependency on `dd-brain`, `dd-save` or `dd-ui` (manifest test).

**A0.** (1) PR merged to `develop` with green CI on ubuntu and windows; (2) the roster view returns hero effects from the real fixture and `None` for absent fields (test names listed in the PR); (3) no read of `profile_0` (existing guard tests pass).

**A1.** (1) `ActionKind::ALL` contains every new kind and the name/parse round-trip test passes; (2) `is_irreversible` classifies each new kind with a test (`treat`, `provision` above cap, `dismiss_hero`, `sell_item`, `embark`, `enter_boss`, `abandon` irreversible); (3) `rank_by_paired_utilities` property tests: output sums to 100 after largest-remainder rounding, ties split equally, same input gives same output, monotone in utility (cmd: `cargo test -p dd-core score`); (4) `enforce_legal` rejects unknown kinds and params; (5) W0 commit leaves `cargo test --workspace` green.

**A2.** (1) Determinism: same seed gives bit-identical outcomes at 1 and 4 threads (test); (2) provisioning arithmetic: a hand-built case where too few torches/food loses a modelled expedition and the rule-provisioned one does not (paired seeds, Wilson 95 % interval of the difference excludes zero; report N); (3) every mechanic is listed in a per-module fidelity ledger as `modelled`/`approximated`/`unsupported` and an `unsupported` input returns "n/a" and increments a counter (test); (4) kernel table round trip: generate from `dd-sim` synthetic fights, look up, version-stamp mismatch is refused (test); (5) throughput measured with an example (`cargo run --release -p dd-plan --example exped_throughput`), the number is **recorded, not asserted** (planner.md 3.4 "thousands per second" is a goal, unconfirmed).

**A3.** (1) For 5 hand-built worlds (planner.md 9.7 style) the expedition-aware choice differs from a greedy rule and wins on paired seeds; (2) output is a `PlanDecision` with whole percents summing to exactly 100, next-click percent equals the sum over live tasks (property test); (3) a hero in treatment, over the level bracket or missing a required trinket class is never in a legal party (test); (4) provision counts for short/medium/long are produced for each fixture quest and total price is checked against the wallet (no purchase above wallet); (5) trinket effects used only if A12 sources them, else the decision states "n/a: trinket effects unknown" (test).

**A4.** (1) Treatment and upgrade tasks respect gold/heirloom/slot limits (property test over random wallets: never overspend); (2) the 5 whole-run behaviour cases of planner.md 9.7 for town (spend on Sanitarium slot vs upgrade; dismiss vs keep a hero with one bad quirk) pass; (3) rule phase percents carry the `source-plan-rule` label and the "uncalibrated" flag (test on the model output); (4) every irreversible task is flagged for ConfirmGate (test against A1 classification).

**A5.** (1) `P(clear dungeon)` = share of expedition-sim rollouts with goal met and party back, `P(clear game)` = share of campaign-sim rollouts finishing the final quest inside the mode clocks; both with Wilson 95 % interval (`cargo test -p dd-plan headline`); (2) invariants: P in [0,1], interval contains the point estimate, 10x more rollouts narrows the interval (test); (3) paired-seed A/B on the campaign `Plan` (rules-only town vs planner town): report deaths per N weeks, bosses killed, week slack with intervals; (4) the HUD text for both is "n/a: no simulation yet" until the sim version is stamped, and "uncalibrated" after (test on the model); (5) the calibration plan doc exists (2.3) and each step names its evidence.

**A6.** (1) Meal tier chosen by exhaustive search over the point budget and tiers (a few thousand combinations) is deterministic and within a measured time (record ms); (2) never exceeds 12 camp points (14 only when the data/source says so; else 12, unconfirmed); (3) food cost with dead heroes follows the `dd-sim` camp model (reuse tests); (4) a camp attempt in an entrance room or without firewood is not legal (test); (5) class skills used only if A12 or the A11 data supplies them.

**A8.** (1) A command `cargo run -p dd-train --example validate_saves -- <dir>` (or test with fixtures) reads a save set read-only and prints per-mechanic deltas: hero HP/stress after a logged fight vs the sim's predicted distribution, torch and inventory deltas between consecutive raid writes; (2) on the upstream fixtures the harness runs with 0 panics; (3) output redacts IDs (reuse `dd-save` redaction); (4) nothing is written to save or game folders (output path refused inside them, existing guard). Real-run numbers come from the user's spare-slot copies (staged, read-only) and are recorded in `docs/research/`, not committed raw.

**A9.** (1) `WorldView` built from the fixture saves has `None` for every field the saves do not hold (test lists them); (2) a save/screen disagreement yields `None` for that field with provenance noted (test); (3) no input API reachable from the file (CI grep guard passes).

**A10.** (1) A screen with no module returns "n/a" and no clickable (test); (2) one `enforce_legal` exit and no bypass test (the router test names the path); (3) combat behaviour unchanged: existing dd-brain/dd-app tests pass untouched.

**A11.** (1) Typed tables parse the repo's synthetic fixtures; garbled or truncated input yields per-file errors, no panic (fuzz-style test); (2) `dd-data-check` coverage counts printed; the user-PC run is recorded as a procedure result; (3) removal from `SKIP_DIRS` is its own first commit.

**A12.** (1) One doc per topic in `docs/research/` with a table: rule, value, tag, source (URL or data file name), date; (2) failed fetches listed with the alternative tried; (3) no copied text; (4) each item A3/A4/A5/A6 gets a "ready / still unverified" line.

### 2.2 A7: rule gaps from the rules-coverage backlog (each its own file, no shared hot-file edits except the serial rows)
| ID | Gap (rules-coverage backlog #) | Size | Zone | Research first? | Note |
|---|---|---|---|---|---|
| A7a | Affliction and virtue behaviour: act-outs, weights, onset (2) | L | new `crates/dd-sim/src/affliction.rs`, data in `crates/dd-data/src/traits.rs`; one **serial** hunk in `sim.rs` (turn start) after the others | **yes**: act-out rules and weights are only a wiki summary (rules-coverage 2.2); read `traits/` data and tag | highest value for fights; opus/high design review |
| A7b | Light economy: band semantics, torch item, camp reset, curio set 0/100 (4) | M | new `crates/dd-plan/src/exped/light.rs` | **yes**: band meanings unverified except hero crit (live measurement is B-item) | offline part: data-driven table plus switches |
| A7c | Curios and traps: catalog, item interactions, outcome distributions, disarm/scouting (5, 6) | XL | new `exped/{curio,trap}.rs` | **yes**: needs A11 typed tables and the trap page; outcomes unverified | until sourced, curio verdict returns "n/a"; do not guess |
| A7d | Obstacles and hunger wiring into `exped` (7, 8) | S | `exped/hazard.rs` (wires existing `dd-sim` `obstacle.rs` and `camp.rs`) | no (numbers exist as tagged switches) | cheap, first in A7 |
| A7e | Bosses: compile coverage of higher-level and final-dungeon tables, boss props/captures/shuffles/ranked summons (17, 19) | L | new `crates/dd-sim/src/boss.rs`; scenario tests in `crates/dd-sim/tests/boss_*.rs`; **serial** hunks in `content.rs` | **yes** per boss mechanic (data first, then wiki) | acceptance: strict compile count of the final-dungeon fights printed before/after |
| A7f | Hero level and bracket gating, entry stress (3) | M | `crates/dd-sim` `HeroSpec` field (serial, `content.rs`) + `dd-plan` bracket predicate | **yes** for level-to-resistance mapping | review M-7 open since 2026-12-10 |
| A7g | Quirk system caps and rolls (15) | M | `crates/dd-plan/src/quirks.rs` (shared with A4 only through a pub fn; A4 imports) | caps are [wiki]; locks need research | A4 owns the file; A7g folded into A4 unless the CEO splits |
| A7h | DLC mechanics: Crimson Curse and blood, Flagellant, Shieldbreaker, Farmstead, bloodlight (18) | XL | `crates/dd-sim/src/dlc/*.rs` (new directory) | **yes**, per DLC, from `dlc/**` data first | L-priority until A7a, A7e are done; Butcher's Circus excluded |
| A7i | Mode overlay: Stygian/Bloodmoon crit, stress, extra monsters, clocks (13) | M | `crates/dd-sim/src/mode.rs`, `crates/dd-data/src/modes.rs` | yes, read the mode files; limits are wiki text | feeds A5 clocks |
| A7j | Combat items (12) | M | owned by combat S1 (D-071), not this sprint | n/a | listed so nobody duplicates it |

Acceptance for every A7 sub-item: (1) the mechanic appears in the fidelity ledger as `modelled` or `approximated` (switch named) with its source tag; (2) a unit test that can fail (a hand case with the expected numbers from the cited source); (3) the strict-compile count or fixture coverage count before and after is printed in the PR; (4) unsupported input still returns "n/a".

### 2.3 Calibration plan for the two headline numbers (spec for A5)
What the numbers mean: P(clear dungeon) is the probability, under the current policies and **in the model**, that the current expedition meets its goal and the party returns (Q1 default: hero deaths do not disqualify; log P(no death) beside it). P(clear game) is the probability that the final quest is completed before the mode's week and death limits. Both are uncalibrated until checked against real play; the HUD must say so.
Offline steps (all doable now):
1. **Sampling error**: Wilson 95 % interval from the rollout count; rollout counts chosen so the half-width is below a target set by the CEO (default: 5 percentage points for P(clear dungeon), 10 for P(clear game); unconfirmed).
2. **Model uncertainty**: every unverified constant is sampled from a documented range (`PlanWeights` and rule switches); the report shows the spread of P across draws next to the sampling interval, so the badge can show a range instead of false precision.
3. **Fidelity oracles (A8)**: compare sim distributions to recorded real fights and expeditions from the spare slot; any mechanic outside tolerance blocks its use in headline claims (ledger flag).
4. **Sensitivity ranking**: rank the unverified rules by how much they move the headline; this orders the live experiments in part B (the most influential unknown is measured first).
5. **Reliability bins and Brier score** on real outcomes: starts when real expeditions exist; minimum sample per bin is a guess (30, unconfirmed) and is revised after the first data.
6. The "uncalibrated" badge is removed per scope only after step 5 passes; until then a progress proxy may be shown separately and labelled as a proxy (hud-scoring 6).

## 3. Part B: live-blocked (exactly what unblocks each)
| ID | Item | Blocked by | Unblocking measurement or experiment | Who runs it |
|---|---|---|---|---|
| B1 | Popup dismiss and slot identity (D-064/popup flow) | tutorial popup; AI may not close it | user-run slot-proof experiment (or the user closes the popup by hand) | user, then CEO records |
| B2 | Walk M1 control: which input moves the party (map click, adjacent, non-adjacent, `A`/`D`, `Tab`) | B1; live dungeon | dungeon-walk.md 6 M1: screenshot plus save diff per step | CEO via PC tools, spare slot `profile_1` |
| B3 | Walk M2 map transform (pixel centre of each area icon vs tile grid) | B1 | M2 on 3 maps at 1280x720; output formula with pixel residual; fills the helper click-point table and registry rects | CEO via PC tools |
| B4 | Walk M3 `knowledge` meanings (0/1/2/3), A7 map semantics | B1 | M3: record before/after entering rooms, hallways and a scout | CEO |
| B5 | Walk M4 save write timing while walking and in town/camp | B1 | M4 plus a town and camp timing run (not measured today) | CEO |
| B6 | Walk M5 map panel vs inventory panel probe | B1 | M5: frames of both panels; the probe is then built offline (eng-ui) | CEO supplies frames |
| B7 | Walk M6 interruptions, M7 walk-only slot identity | B1 | M6, M7 procedures in dungeon-walk.md | CEO |
| B8 | Town, prep (quest, party, provision), camp screen readers and anchors | need frames; clickables are `verified:false` | capture one frame per screen (hamlet, each building, quest select, party, provision, camp, popup kinds) at 1280x720 outside the repo, then eng-ui builds probes against synthetic copies; then a click-test per anchor on the spare slot | CEO captures, eng-ui builds, playtest-runner verifies |
| B9 | Light band semantics, trap and curio outcome facts, hand-clear costs, camp ambush rate | A7b/A7c unverifiable offline | read-only data measurement first (A11); where data is silent, an in-game observation log from the spare slot | CEO, researcher |
| B10 | Real calibration of the two headline numbers | needs real expeditions and campaigns | accumulate `advice.jsonl` outcomes; step 5 of 2.3 | CEO/qa-lead |
| B11 | Closed-loop auto-play of prep, town, camp, walk | all gates above; `act2.ps1` has no walk action; security review per new action | one reviewed change per action: record measurement, set registry rect, flip flag, wire helper, security review | eng-platform, security-reviewer |
| B12 | Install-schema check for `curios/`, `campaign/`, `dungeons/`, `loot/` (feeds A11) | needs the user's install (read-only) | `dd-data-check` on the install; result recorded in `docs/research/outofcombat-formats.md` (counts only) | user or CEO via PC tools |

## 4. Priority order (pm proposal; the CEO decides)
Ordering rule: unblock others first, then value per effort for the headline numbers, research in parallel from day 1.

Top 8 (start order; items 3-8 can run in parallel after item 2):
1. **A0** merge hero-effects save reading (finish what is in flight).
2. **A1** core types + `score.rs` + wiring commit W0 (blocks A2-A10).
3. **A2** expedition simulator + fight kernel (everything percent-based depends on it).
4. **A12** rules research batch (runs from day 1, in parallel with 1-3; unblocks "research first" rows).
5. **A3** prep logic (first user-visible planner milestone M1; rule phase starts before A2 ends).
6. **A5** campaign simulator + headline numbers + calibration doc (the user's two numbers).
7. **A7a** affliction and virtue behaviour (largest fight-accuracy gap; after its research step).
8. **A4** town logic (rule phase first).
Next: A8 validation harness (cheap, start anytime, high leverage for calibration step 3), A6 camp, A7d/A7i (small, quick), A9, A10, A11, then A7c, A7e, A7f, A7h.

Parallelism: at most 3 parallel hires without CEO approval (CLAUDE.md); a fan-out beyond that, and any opus review hire (A5 estimator, A7a design, A10/A1 safety), needs CEO approval. Suggested first wave of 3 hires: A1 (+W0), A12, A8 (all disjoint files). Second wave after W0: A2, A3, A4.

## 5. User decisions needed (target: none)
No investor decision blocks this sprint. Defaults chosen, to be recorded by the CEO unless the user objects:
1. "Clear dungeon" = goal met and party back, hero deaths do not disqualify (planner Q1); P(no death) is logged beside it.
2. Clear target = Stygian with all three story DLCs; fall back to Bloodmoon if the game does not allow that combination (D-057).
3. The planner lives in `dd-plan` (D-072 proposal amends D-053's location sentence; it needs the CEO's recorded decision, and the user's if the CEO treats it as a harness meaning change).
4. Fight-kernel tables are built at start-up from the install with `dd-sim` (no shipped data files) until size/time measurements say otherwise.
5. Real PC experiments of part B run under the existing D-052 consent (spare slot, user away); any new input action needs its own security review.
Only item the user must act on: the slot-proof run (or closing the tutorial popup by hand), which unblocks B1.

## 6. Open questions
- Where the week counter, hero-death counter and boss progress live in the save (blocks real clock readings in A5/A9; research first).
- Whether every backlog row (`docs/status/feedback-backlog.md`, FB-001..FB-013) maps to an item: FB-007..FB-009 map to A3/A4/A6/A10 wiring; FB-010..FB-013 to the popup/capture work (B1); mapping check by `pm` pending.
- Whether `exped` should use real combat rollouts for boss fights in v0 or only the kernel (default: kernel, bosses flagged "n/a" until A7e).
