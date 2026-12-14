# Research index

One row per file in `docs/research/`. Status: `planned`, `in progress`, `done`. Procedure: `.claude/skills/docs-upkeep`.

| File | Date | Purpose | Status |
|---|---|---|---|
| [adr-0001-review.md](adr-0001-review.md) | 2026-12-09 | Independent QA review of ADR 0001, design, roadmap, README | done |
| [game-install-inventory.md](game-install-inventory.md) | 2026-12-09 | Read-only inventory of the DD1 install folder (written in Korean; to be translated) | done |
| [orak-dd1-state.md](orak-dd1-state.md) | 2026-12-09 | How the Orak benchmark extracts DD1 state (code read, not run) | done |
| [r1-r3-followup.md](r1-r3-followup.md) | 2026-12-09 | Follow-up on Orak, .darkest format docs, and related questions R1-R3 (written in Korean; to be translated) | done |
| [save-experiment-guide.md](save-experiment-guide.md) | 2026-12-09 | Beginner guide for save-timing experiments E3/E4 (user PC) | done (experiment results pending) |
| [save-inspection.md](save-inspection.md) | 2026-12-09 | Read-only save inspection (E2) and game info (E1 supplement) | done |
| [training-speedup.md](training-speedup.md) | 2026-12-09 | Ways to cut RL training wall-clock time under the fixed design decisions | in progress |
| [prior-art-and-data-sources.md](prior-art-and-data-sources.md) | 2026-12-09 | Prior art and available data sources for DD1 AI and training data | done |
| [language-verification.md](language-verification.md) | 2026-12-10 | Language/ecosystem verification for ADR 0001: crate checks, published benchmarks, alternatives, reuse inventory | done |
| [darkest-format.md](darkest-format.md) | 2026-12-10 | `.darkest`/JSON format assumptions behind `dd-data`, with sources and open checks | done (unverified against real files) |
| [save-timing-experiment.md](save-timing-experiment.md) | 2026-12-11 | Save timing during battle (E3/E4 partial), UI positions and input reliability (E5/E6 first data); data in `data/save-timing-events.csv` | done (partial: forced quit not run) |
| [advice-mode-playtest.md](advice-mode-playtest.md) | 2026-12-12 | Live play-test of advice mode on a spare slot: agreement, latency, overlay, bugs | partial (latest build not run live) |
| [memory-reading.md](memory-reading.md) | 2026-12-12 | Read-only memory reader: rules, offset-free locator, fallback order, install/AV notes, measurements | tool built, not yet run live |
| [modular-ai-architecture.md](modular-ai-architecture.md) | 2026-12-12 | One policy vs phase modules for the Brain: published evidence (NetHack, Dota, StarCraft, Slay the Spire, Pokémon, DD1 prior art), trade-offs, recommended `dd-brain` module layout and build order (D-053) | done |
| [rules-coverage.md](rules-coverage.md) | 2026-12-13 | Matrix of every DD1 rule family vs dd-sim / advisor coverage with sources, Stygian priority and a 20-item backlog | done (several wiki pages failed to fetch; see section 1) |

Related design doc (not research): [`../design/dd-sim.md`](../design/dd-sim.md) (2026-12-10) - `dd-sim` v0 design and fidelity ledger; it uses `training-speedup.md`, `prior-art-and-data-sources.md` and `darkest-format.md`.
Related design doc (not research): [`../design/dd-hud.md`](../design/dd-hud.md) (2026-12-10) - HUD/overlay v0 (window strategy, normalized layout, software raster, i18n, hotkeys proposal, ConfirmGate interfaces); it uses `language-verification.md`.
Related design doc (not research): [`../design/dd-brain.md`](../design/dd-brain.md) (2026-12-10) - `dd-brain`/`dd-train` v0 (Brain trait, rule Brain, observation layout, masked PPO, BC/DAgger, checkpoints); it uses `training-speedup.md` and `language-verification.md`.
| [trinket-format.md](trinket-format.md) | 2026-12-13 | Measured `trinkets/` file format (schema only) and what dd-data/dd-sim read | done (format measured; effects unverified) |
| [dungeon-walk-measurements.md](dungeon-walk-measurements.md) | 2026-12-13 | Read-only live procedure M2-M5 for dungeon walking (map transform, knowledge, save timing, panel probe) | procedure only, not run |
| [outofcombat-formats.md](outofcombat-formats.md) | 2026-12-13 | What `dd-data` reads from curios, traps, dungeons, campaign, loot, upgrades, inventory (generic tables; schemas unmeasured) | done (format unverified) |
| [supply-effect-records.md](supply-effect-records.md) | 2026-12-13 | Record keys of the combat supplies' `effect:` records (relayed, format only, not run on the install) and what dd-sim does with them | done (format relayed; semantics unverified) |
| [popup-first-start.md](popup-first-start.md) | 2026-12-13 | Popup already up when the advisor starts: why the gate stays closed, the `process_save` anchor (D-076, as built), unverified memory slot-string candidate (section 8) | done (E7 open; candidate unverified) |
| [live-run-checklist.md](live-run-checklist.md) | 2026-12-12 | Checklist for a live run on a spare slot | done |
| [rules-batch1-campaign-clocks.md](rules-batch1-campaign-clocks.md) | 2026-12-13 | Rules batch 1, part 1: Stygian/Bloodmoon week and death limits, final Darkest Dungeon quests, where clocks sit in the save | sourced; second-hand via WebFetch summaries |
| [rules-batch1-afflictions-light-food.md](rules-batch1-afflictions-light-food.md) | 2026-12-13 | Rules batch 1, part 2: stress/affliction and virtue tables, light bands, hunger and food | sourced; second-hand via WebFetch summaries |
| [rules-batch1-curios-town-camp.md](rules-batch1-curios-town-camp.md) | 2026-12-14 | Rules batch 1, part 3: curios, traps, obstacles, town buildings, camp skills and meals | sourced; second-hand via WebFetch summaries |
| [dd1-economy-progression.md](dd1-economy-progression.md) | 2026-12-14 | DD1 meta-loop: expedition yield, hamlet upgrade tables and order, hero level and boss progress, party priors; 28 numbered bot decision rules (tagged) and the in-game measurements still needed | done (many numbers wiki-only; experiments E-LOOT, E-ROOM, E-UPG etc. pending) |

Related design docs added 2026-12-13 (not research): [`../design/hud-scoring.md`](../design/hud-scoring.md) (D-068 HUD percent and utility), [`../design/planner.md`](../design/planner.md) (D-072 out-of-combat planner), [`../design/dungeon-walk.md`](../design/dungeon-walk.md) (D-074), [`../design/startup-slot-binding.md`](../design/startup-slot-binding.md) (D-069, proposed).
| [install-data-economy-schema.md](install-data-economy-schema.md) | 2026-12-15 | Economy data (curios, traps, obstacles, loot, upgrades, quests, provisions): what the install and the saves give, key names confirmed vs guessed, the `dd-data-check --econ` census, live-reader experiments | done (install key names unknown; save layouts confirmed on fixtures) |
