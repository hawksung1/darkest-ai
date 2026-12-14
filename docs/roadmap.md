# Roadmap

Premises: `docs/design.md` section 0 (fixed decisions), `docs/adr/0001-language-and-architecture.md` (proposed, awaiting approval).
Auto-play covers the whole game and the final goal is finishing it, so the phases build up as "observe -> advise -> safety -> combat auto-play -> dungeon auto-play -> town auto-play -> unattended campaign -> clear". Real-time decisions use local inference (no API calls) by default. Simulator self-play is the core parallel track; the LLM is an optional track.
Each phase starts only after the previous phase meets its completion criteria (parallel tracks and the distribution track are exceptions).
Everything below is planned; nothing is implemented yet.

**Test-slot rule (Phases 3-7):** every auto-play development run and every completion test runs on a **spare or new save slot**, never on the user's real campaign. DD1 has permadeath and autosave.

## Status (docs-lead, 2026-12-14, after PR #71; mirrors `docs/roadmap-status.json`, plan text below belongs to `pm`)
| Item | Status | Note |
|---|---|---|
| M1 Advice HUD in a real fight | in progress | advice mode merged (PR #8, #12 ...); live agreement 7/10, click-to-advice 3-12 s; HUD scoring phase 1 merged (#46); live run 2026-12-14 stuck on a first-start popup (FB-010) |
| M2 Trained combat model beats rule Brain | not started | B3/B4 benchmarks not run |
| M3 Combat auto-play on a spare slot | not started | helper scopes only (D-061..D-067, D-073, D-076); no Actuator; D-081: start by automatic or F10, `feature/f10-start` pending security review |
| P0 Reconnaissance | in progress | E7 and E-ITEM open; E3/E4 partial; E5/E6 open |
| P1 Foundation | in progress | out-of-combat loaders merged (#49); Windows unverified |
| P2 Observation and advice HUD | in progress | popup handling, HUD scoring, ko catalog merged |
| P3 Safety and combat auto-play | in progress | item use (#51), supplies (#54), hero effects from save (#58); safety gate needs re-review |
| P4 Dungeon auto-play | in progress | walk v0 closed end to end (#48), measurements M1-M7 pending |
| P5-P7 | in progress (rule phases only, no click) | `dd-plan` rule phases merged: prep #64 (A3 partial), expedition sim #66, campaign sim #67, town #68 (A4), camp #71 (A6), router/plan_live #70 (A9/A10 partial); all advice-only and unwired; P6/P7 not started |
| S Simulator track | in progress | trinkets/hero level, mode overlays, supplies; affliction (#65, off by default); validation harness (#61), rules batch-1 research (#59) |
| D Distribution track | in progress | README and release zip (#39) |

## Phase 0 - Reconnaissance and decisions
Web research results are in `docs/phase0-recon.md` and `docs/research/`. Items that need the game are user-PC experiments.
- [x] DD1 data file structure (web summary of the official modding guide; install folder listed read-only in `docs/research/game-install-inventory.md`)
- [x] Save format/decoder research (DSON spec, DarkestDungeonSaveEditor, ddsavelib)
- [x] Language/architecture ADR 0001 drafted (Rust for everything incl. training via burn); revised after independent QA review (`docs/research/adr-0001-review.md`); **awaiting user approval**
- [x] Follow-up research: R1 Orak's DD1 state extraction (save reading via the Java decoder, gamepad input; `docs/research/orak-dd1-state.md`); R2 `.darkest` format (no formal spec; parser written from observed format); R3 ddsavelib (reference only, own parser). `docs/phase0-recon.md` still needs the R3 update (ADR follow-up 9)
- [x] (user PC) E1 install folder listing. Open part: localization string tables (ADR follow-up 14)
- [x] (user PC) E2 `persist.*` decoding: all 15 town-save files parse; field names are plain text (`docs/research/save-inspection.md`)
- [ ] (user PC, **in progress**) E3 save write timing during a dungeon and a battle, and E4 what is restored after quitting mid-battle. Run by an experiment runner on a **fresh save slot** per `docs/research/save-experiment-guide.md`; results go to `docs/research/save-timing-experiment.md`
- [ ] (user PC) E5a capture + overlay + overlay-excluded-from-capture, windowed and borderless (design 11.5 T1, T2, T11)
- [ ] (user PC) E5b exclusive fullscreen: is DD1's fullscreen exclusive, does WGC capture work, is the overlay shown, does the game leave fullscreen (T3, T10)
- [ ] (user PC) E5c resolutions up to 4K: recognition and capture cost (T4, T5)
- [ ] (user PC) E5d aspect ratios 4:3, 16:10, 21:9: how DD1 lays out its UI (stretch / letterbox / extended) (T6-T8)
- [ ] (user PC) E5e DPI scaling 100-200%: is DD1 DPI aware, alignment of highlights (T4, T5)
- [ ] (user PC) E5f multi-monitor and mixed DPI: overlay placement, virtual-desktop input coordinates (T9, T10)
- [ ] (user PC) E5g optional "make borderless" helper: does restyling the running game window work and is it safe (only if the user wants the helper)
- [ ] (user PC) E6 SendInput reception (foreground/background, normal rights), both emergency-stop keys and the HUD hotkeys work while DD1 has focus and are not used by DD1, low-level hooks see injected input as injected
- **Deliverable:** state-reading approach fixed. A (saves) for persistent state; B (screen type + UI positions) is required; **battle values: saves only vs saves plus screen recognition decided after E3/E4**. Graphics support matrix (design 11.3) filled with experiment results.

## Phase 1 - Foundation (Rust switch, reading)
- [ ] Harness switch: cargo test/clippy/fmt, Windows CI, replace the Java-based save-inspection procedure (ADR follow-ups 1, 2)
- [ ] Cargo workspace skeleton; port the Python draft schema to `dd-core` and delete the Python code (ADR follow-ups 3, 4); dependency audit against the native-code rule (ADR 1.1)
- [ ] (in progress 2026-12-10: Fluent catalogs in `dd-ui` with English source + Korean stub, fallback per key, tests that catalogs parse and every key used exists; no check yet that forbids hard-coded strings elsewhere) i18n scaffolding: message-key lookup + English default catalog; check that forbids hard-coded user-visible strings (ADR 4.8)
- [ ] (in progress 2026-12-10: correctness part done in `dd-brain`/`dd-train`, see `docs/design/dd-brain.md`: burn 0.22.1 `flex` trains a masked-PPO MLP to the optimum of a toy env, checkpoints round-trip; speed B3/B4/B7 not measured, to run on the user's PC; P1b not written, stub only) **Rust ML PoC (top risk)**: small MLP CPU training on burn `flex`, masked PPO written directly on a toy env, Rayon parallel env throughput, `flex` inference latency, `burn-rl` check, a value head with a calibration check (ADR follow-up 7). Includes benchmark B3 of `docs/research/training-speedup.md`: burn `flex` vs a hand-written fused MLP (2x128, 2x256, batched); if hand-written is several times faster, the policy net uses the P1b path for speed. **Failure -> P1b (hand-written Rust MLP/PPO without burn) first; if that also fails, the user picks P2 or P3 (ADR 2.4)**
- [ ] Config file, Steam/install/save path detection + manual override (ADR follow-up 6)
- [ ] `dd-save`: read-only DSON parser (verified against the spec + ported ddsavelib reference, no Java; **acceptance test = values shown in the game**), torn-copy detection and retry, save copy management, backup on start
- [ ] `dd-data`: `.darkest` data parser (heroes/monsters/skills/dungeons), keyed by internal IDs
- [ ] Log format (observations/decisions/inputs + the user's inferred action in advice mode). Source of rank-2 training data
- **Completion criteria:** on the developer PC the exe finds the paths and prints roster/town state read from the saves to the console. Zero writes to the game folder are confirmed

## Phase 2 - Observation (screen) and advice MVP with the HUD
(2026-12-12: the Brain is modular by phase, D-053 accepted: router + combat/dungeon/prep/town/campaign modules; advice mode MVP in PR #8, D-052/D-055/D-056.)
- [ ] Capture PoC -> `dd-vision`: `DisplaySetup` detection (display mode, resolution, aspect ratio, DPI, monitor) and per-setup choice of capture/overlay/input method (design 11.3)
- [ ] Resolution-independent layout: normalized anchors per aspect ratio and UI scale, first-run calibration, multi-scale recognition (design 11.4); automated tests on synthetic setups and rescaled screenshots (design 11.5)
- [ ] Screen-type classification; combat screen recognition (ally/enemy ranks, HP, stress, turn, usable skills) as far as needed after E3/E4
- [ ] Legal-action generation (combat)
- [ ] Rule Brain: combat skill choice + retreat decision. Written against `dd-core` types so the same code runs inside `dd-sim` (baseline and imitation teacher for Track S)
- [ ] (in progress 2026-12-10: v0 renderer done in `dd-ui`, see `docs/design/dd-hud.md`: `HudModel`, normalized-anchor layout, tiny-skia/fontdue software raster with golden images at 720p/1080p/2560x1080/4K, Fluent catalogs (en + ko stub), Win32 click-through layered overlay that follows a window, `dd-hud-demo`; Windows behaviour unverified until the user runs the demo; no companion window, hotkeys or real anchors yet) HUD (design 11): ranked-action box (top N, default 8; "n/a" percentages while only the rule Brain exists), always-visible readout (win probability / value / predicted HP / latency, "n/a" or "uncalibrated" until Track S provides value heads), **combat highlights** (skill, target, move), status line. Overlay = Win32 layered click-through window; **companion HUD window** and **save-only advice** fallbacks
- [ ] HUD hotkeys (design 11.6) and settings menu from tray/hotkey
- [ ] Advice-mode play-log collection (after user consent, local only)
- **Completion criteria:** in one real fight, screen-type recognition is correct, advice is reasonable, highlights land on the right elements in at least one windowed and one borderless setup, and unreadable values show as `None`. Save-only advice works with capture turned off

## Phase 3 - Safety devices and combat auto-play
Safety comes first (design section 7). The first half of this phase injects no input.
- [ ] Emergency stop (`Pause/Break` + a laptop key), checked before every input event; **release of all held keys/buttons on stop, error or panic**
- [ ] User-intervention detection with low-level hooks that ignore injected input (injected flag + own `dwExtraInfo` tag)
- [ ] Foreground/screen check, rate limit, stop on result mismatch
- [ ] **ConfirmGate** (generic, deny-list of action kinds, default "confirmation required", unknown kinds denied). Combat deny-list: retreat from battle, any action the classifier cannot type
- [ ] Single-step mode, continuous mode
- [ ] Actuator (SendInput) using the same normalized anchors as the highlights; enabled only in display setups whose matrix row passed its experiment
- [ ] Safety tests: mock-Actuator automated tests for every device, including "stop between mouse down and up leaves nothing held", "own input does not trigger user-intervention pause", "real user input does", "deny-listed action waits for confirm"; plus manual checks on the user's PC
- **Completion criteria (on a spare save slot):** 10 fights finished without human input (win or retreat); the emergency stop halts within one input event every time and leaves no key or button held; user input pauses auto-play every time

## Phase 4 - Dungeon auto-play
- [ ] Dungeon map/hallway/room recognition, path choice; **room/hallway highlights** on the map
- [ ] Torch, provision/item use (item highlights), traps, curio interactions
- [ ] Camping skill choice, retreat decision (expedition level)
- [ ] Rewards screen / loot handling
- [ ] ConfirmGate deny-list additions: abandoning/retreating from an expedition, risky curio interactions, discarding loot, entering a boss room
- [ ] Expedition-scope readout (complete / retreat / wipe) once Track S provides it
- **Completion criteria (on a spare save slot):** one short expedition from entry to return to town completed or retreated without human input (confirm-key presses for deny-listed actions allowed)

## Phase 5 - Town management and embark automation
- [ ] Town screen (per building) recognition, legal-action generation (gold/heirloom/slot limits); **town-action highlights**
- [ ] Recruit/dismiss heroes, stress relief, diseases/quirks, skill/equipment upgrades
- [ ] Building upgrade priority, town events
- [ ] Embark: quest choice, party composition/order, trinkets, provision purchase
- [ ] ConfirmGate deny-list additions: dismissing a hero, selling trinkets, spending above a threshold, permanent upgrades, permanent dialog choices
- **Completion criteria (on a spare save slot):** town -> expedition -> town repeated for 3 weeks in a row without human intervention (confirm-key presses for irreversible actions allowed)

## Phase 6 - Unattended campaign
- [ ] Campaign (long-term) Brain: week planning, roster development per level band, boss order
- [ ] Long-run stability: recovery from recognition failures, unexpected popups, game restart detection, window/resolution changes (design 11.5 T11)
- [ ] Evaluation harness: aggregate the metrics below from logs automatically
- [ ] ConfirmGate deny-list addition: entering the final dungeon
- **Completion criteria (on a spare save slot):** a new campaign progresses until every region boss has been killed at least once

## Phase 7 - Clear attempt
- [ ] Roster/equipment planning for the final Darkest Dungeon expeditions
- [ ] Final dungeon expedition auto-play
- [ ] DLC content in the sim and the Brains: Crimson Court (Courtyard, the Crimson Curse/blood economy, Flagellant, new bosses and Fanatic), Shieldbreaker (her shield/snake mechanics), Color of Madness (Farmstead waves, Millennium of Combat) (D-057; work items in `docs/design/dd-sim.md` 11)
- **Completion criteria (D-057, decided 2026-12-12):** game cleared from a new campaign on a spare save slot in the **hardest mode, Stygian** (`modes/new_game_plus`: week 86 limit, at most 12 hero deaths, save deleted on failure) with **all story DLCs enabled** (Crimson Court, Shieldbreaker, Color of Madness; Butcher's Circus PvP not needed). If the new-game screen does not allow Stygian with all DLCs, the target is Bloodmoon (week 100, 16 deaths) [mode facts: darkestdungeon.wiki.gg Game Modes; which combination the game allows is unverified]. No intervention other than confirm-key presses.
- **Beat human-level play (D-057):** over the same mode, DLC set and seeds where possible, the AI must be better than human reference runs on the clear metrics below: clear rate >= the human reference, weeks to clear and hero deaths below the human median, expedition success rate above it. Human references: the user's own runs and published community Stygian/Bloodmoon run statistics (to be collected and cited before the comparison; no numbers are assumed here).

## Core parallel track S - Simulator and self-play (starts inside Phase 1, as soon as `dd-data` parses heroes, monsters, skills, effects and monster brains)
Training data priority: 1 simulator self-play, 2 advice-mode logs (the user's play), 3 video extraction (low priority/optional). Training is CPU-first, small models, all in Rust (ADR 0001 2.3, 4.7).
Speed plan, benchmarks B1-B8 and wall-clock estimates: `docs/research/training-speedup.md`. Prior art (spire-advisor/SpireNet recipe, existing DD1 simulators and bots), data sources and the video verdict (third-party video: no; own-session recordings: yes): `docs/research/prior-art-and-data-sources.md`. The simulator and its validation, not compute, are the critical path, so the track starts early and training is gated on benchmarks. Throughput targets below are planning targets, revised after the PoC.
- [x] `dd-sim` design doc (done 2026-12-10: `docs/design/dd-sim.md`) (scope, monster desire rules, validation method, outcome labels for value heads, per-fight episodes and truncation, RNG streams) (ADR follow-up 11)
- [ ] (in progress 2026-12-10: core implemented and tested on synthetic and fixture content; B2 and same-seed/thread-count determinism covered by tests; B1 not measured; not yet run on the real install) `dd-sim` v0: combat rules from the game data files (base-game heroes, first dungeon's monsters), fixed-size per-fight state, rank bit masks, zero allocation per step, Rayon batch runs, named portable PRNG per env with separate streams per purpose; mechanics it cannot model are flagged and their fights excluded (no guessing). **Acceptance:** B1 at least 200k steps/s per core with a random legal policy; B2 zero allocations per step; B6 bit-identical replays for the same seed across runs and thread counts
- [ ] (in progress 2026-12-10: mask and action encoding in `dd-sim`; `dd_brain::FeatureEncoder` with per-action consequence features shared by rule Brain and trainer) Shared `dd-core` pieces used identically by sim, rule Brain, trainer and exe: legal-action mask (same code as `enforce_legal`), fixed action encoding, feature extractor with per-action consequence features (hit chance, expected damage, kill chance)
- [ ] Validate against real game logs (advice-mode logs and save-timing runs): mechanic-level checks (hit, crit, damage, effects, monster skill/target frequencies) and replay tests from logged pre-fight states. Criterion: no mechanic outside its tolerance and logged outcomes inside the simulated distributions (B8). Training results count as evidence only for mechanics that passed
- [ ] (in progress 2026-12-10: `RuleBrain` runs in the sim; BC + DAgger implemented and tested; B5 not measured) Rule-Brain bootstrap: the rule Brain runs in the sim; behavior cloning + DAgger relabeling from it (B5: BC start reaches 90% of the rule Brain's win rate at least 2x faster than from scratch)
- [ ] (in progress 2026-12-10: v0 masked PPO + GAE + entropy + decaying kickstarting, paired-seed eval vs the rule Brain, atomic checkpoints, `--threads/--nice/--pause-when-active`; synthetic scenarios only; not yet shown to beat the rule Brain) `dd-train` (Rust/burn, CPU; P1b hand-written path if the PoC requires it or is much faster): masked PPO on per-fight episodes with a decaying teacher (kickstarting) term, start-state sampling, curriculum with hard-fight mining, potential-based shaping; policy head + **value heads** for fight, then expedition, then campaign scope (design 11.2); weights loaded by the shipped exe (no ONNX). **Acceptance:** B4 at least 10k trained steps/s on an 8-core CPU; the combat model beats the rule Brain in the sim on a fixed held-out fight set, compared on paired seeds
- [ ] Value-head calibration against real-game outcomes; the HUD's "uncalibrated" badge is removed per scope only after the check passes
- [ ] Compare with the rule Brain in the real game, then replace it (combat first). Optional test-time search (chance-aware rollouts with value-head leaves) within the latency budget (B7)
- [ ] Combat-outcome surrogate (distribution of win/retreat/wipe, HP and stress lost, deaths), checked against full-sim fights; expedition layer trained or searched over the surrogate, with periodic full-sim checks (feeds Phase 4)
- [ ] Town/embark/campaign: rules + search over a coarse model first; learned models only where rules clearly lose (feeds Phases 5-6)
- [ ] (Optional, low priority) search-based training (few-simulation, chance-aware) only if PPO plateaus; offline RL from user logs; video extraction only if 1 and 2 prove insufficient, after a terms/copyright review

## Optional track L - LLM (off by default, only when needed)
- [ ] Supported mode: a local LLM server the user runs on `localhost` (no key, no TLS). The tool never stores an API key; a remote API mode is not planned (ADR 4.5)
- [ ] Observation -> prompt conversion, response parsing, combination with `enforce_legal`
- [ ] Time limit, fallback to the local Brain on failure
- [ ] Uses: advice explanations, experiments on town/long-term planning. Never on the required auto-play path

## Distribution track D (from Phase 1 on)
- [ ] Keep the README install guide in step with the implementation (remove a "planned" mark only after the feature exists)
- [ ] Release build (exe, zip if needed), versioning, changelog
- [ ] Check path detection and startup on another PC (install path other than the developer PC's)
- [ ] Setup screen: display-mode detection, borderless recommendation with in-game steps, first-run layout calibration (design 11.3-11.4)
- [ ] Collect user reports for graphics setups the team cannot test (design 11.5) and update the support matrix

## Metrics for the clear goal
Aggregated from logs automatically (Phase 6 evaluation harness).

| Metric | Definition | Purpose |
|---|---|---|
| Clear / weeks taken | whether the final expedition was completed, and the week number then (Stygian limit week 86) | final goal |
| Versus human | clear rate, weeks, deaths, expedition success vs human reference runs in the same mode and DLC set | "beat human-level" (D-057) |
| Progress | bosses killed, highest dungeon level | intermediate metric before a clear |
| Expedition success rate | successes / all expeditions (retreat and wipe counted separately) | dungeon/combat quality |
| Hero death rate | deaths per expedition, deaths by level | risk management quality |
| Stress management | average stress at expedition end, afflictions/virtues | combat/camping/town quality |
| Economy | gold/heirloom income and spending per week, building upgrade progress | town management quality |
| Interventions | human interventions per hour (emergency stop, manual input; confirm-key presses counted separately) | autonomy |
| Recognition accuracy | screen-type/value recognition error rate (manual sample review), per display setup | observation quality |
| Illegal-action attempt rate | share of Brain proposals removed by `enforce_legal` | Brain quality |
| Safety stops | number and cause of safety stops | stability |
| Calibration | reliability/Brier score of fight and expedition win probabilities on real outcomes | trust in HUD numbers |
| Cost/latency | average decision latency (CPU), memory use | practical usability |
| Simulator fidelity | difference between simulator and real-game outcome distributions in the same situations | trust in self-play |
| Training throughput | simulator steps/s per core and trained steps/s per machine (benchmarks B1, B4 in `docs/research/training-speedup.md`) | training speed |
