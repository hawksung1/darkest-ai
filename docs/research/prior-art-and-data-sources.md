# Prior art and data sources for training DD-Advisor

Date: 2026-12-09. Scope: how comparable game AIs were trained, which Darkest Dungeon 1 (DD1) projects and data already exist, and whether gameplay video is worth mining. Simulator and RL speed-ups are covered in `docs/research/training-speedup.md` and are not repeated here.

Tags: **[confirmed]** read in the primary source (repo file, paper, README) this session; **[partial]** secondary source or a single unverified claim; **[inference]** our own reading. Web and repo content is paraphrased; no code was copied. Third-party repos were shallow-cloned to `/tmp/ext` (outside this repo) and only read, never run.

Constraints this document is measured against (design section 0, ADR 0001): local CPU, weak GPU, no API cost, one Rust exe, read-only towards the game folder, whole-game auto-play, fair play from the screen and saves.

---

## 1. How spire-advisor was trained

spire-advisor (github.com/YuuLuo/spire-advisor, MIT) contains **no training code**. Its README only calls the model a reinforcement-learning model and points to a separate repo, `YuuLuo/spirenet`, for checkpoints. The mod is C# (.NET 9) for Slay the Spire 2; the server is a Python/torch TCP server on localhost; the observation encoder sends only public information (no draw order, seeds or unrevealed rooms) [confirmed].

Training details are in `github.com/YuuLuo/spirenet` (README, `docs/TRAINING.md`, `host/FIDELITY.md`) [confirmed]:

| Aspect | What SpireNet did |
|---|---|
| Data source | **Simulator only**, no human logs, no live play. "SpireHost" is a .NET program that loads the game's own `sts2.dll` headless and deterministic; 128 registered patches replace rendering, clock, input, saves and telemetry, and a further set restores branches the game's own headless test mode skips (those changed RNG consumption). None of the patches is allowed to change game behaviour. Fidelity was checked against traces of 120 real runs and real-client logs. |
| Algorithm | Asynchronous PPO; GAE with separate λ for combat and out-of-combat decisions (λ 0.99, γ 1 in GAE, reward discount 0.9998 per decision); KL brakes (target_kl 0.03 hard stop). Later lines add **ExIt** (expert iteration): search workers fork the game at chosen decisions, score candidates over resampled hidden information, and write policy targets only where search beats the net by a margin. |
| Network | **Entity transformer**: every table row (card, creature, power, intent, relic, potion, map node, legal action) is a token built from a learned id embedding plus small MLPs over catalog features and symlog-scaled numbers; no positional encoding; layer norms conditioned on character/ascension. Presets 4M (d 224, 4 layers) and 19M (d 384, 8 layers). |
| Action head | A pointer head scores each legal action from its source, target and global tokens (masking by construction). |
| Aux heads | Value (scalar, later 51-bin HL-Gauss distributional), win probability, floors reached, HP lost. These feed the HUD's win-rate readout. |
| Reward | Dense and small: floor +0.01, elite +0.02, boss +0.1, win +1, death -0.1, plus an HP term; shaping terms fade to 0.25x in later lines. |
| Extra observation | A forecast of each enemy's next moves computed from public move patterns, plus turn summaries. |
| Curriculum | Every 20 minutes, the highest ascension with at least 200 recent games and at least 15% win rate becomes the anchor; games are sampled mostly at anchor+1/+2. |
| Growth | **Kickstart distillation**: a trained 4M teacher is distilled into a fresh 19M student (student reached teacher level in about 0.2B samples). Hard-case replay of lost seeds and mid-run snapshots. |
| Compute | 4x RTX 5090, about 180 CPU cores, about 300 GB RAM; 55-70k samples/s (4M) and about 32k samples/s (19M); 16-32 actor processes x 50-60 host processes. |
| Scale | 3-21 **billion** samples per released model (for example ironclad-4m 15.2B then 21.4B). The only wall-clock figure given is a nine-hour stop rule for one 4M stage. |
| Results | Ascension 10, greedy, 1,000 fixed seeds: Silent 85.4%, Defect 80.0%, Ironclad 74.1%, Fool 71.5%. Combat search added 2.6 points for one character and about 0 for another; out-of-combat search gave nothing and was switched off. |
| Evaluation | Fixed seed panels, one game per seed, Wilson intervals; 300 games is about ±2.3 points, 1,000 games about ±1.3 points; dev panels never used as training data; GPU greedy play is not bit-for-bit repeatable (100 of 1,000 games flipped between two runs). |

**Lessons for DD-Advisor**
1. The strength comes from a **high-fidelity simulator plus billions of samples**, not from logs. We cannot match the compute (our budget is roughly 3-4 orders of magnitude smaller), so we must (a) keep the model small, (b) put search (rollouts) on top of a weaker policy, and (c) decompose the game into layers (see the DD rl-sim project in 3.1, which reached high combat success with 12M steps).
2. Copy the **shape** of SpireNet at small scale: entity tokens with id embeddings and data-file features, pointer head over legal actions, value + win-probability aux heads, dense small shaping that fades, fixed-seed evaluation panels with confidence intervals.
3. Entity tokens solve a problem DD will hit: in a fixed-width observation vector the width depends on the loaded data, so adding content breaks checkpoints (the rl-sim project hit exactly this, 3.1). Token sets do not have this problem.
4. Their fair-play rule (public state only) matches our design; see 4.4 for a DD case where this matters (the battle RNG can be predicted from saves).
5. Reusing the real game binary headless is **not possible for DD1** (a native C++ exe, not a managed DLL; we have no legal or practical equivalent of loading `sts2.dll`). Our simulator has to be a reimplementation validated against the real game.

## 2. Other Slay the Spire AIs

| Project | Method | Data / interface | Numbers | Take-away for us |
|---|---|---|---|---|
| **AlphaDefect** (arXiv 2611.31076, Chen, Yu, Komiyama, Nov 2026) [confirmed abstract] | PPO, one net per character, entity records with learned embeddings plus engine-computed consequences of public info; test-time search | not stated in abstract | 1.3-6.7B decisions per character; A10 win 62-77% greedy, 68-80% with search (uploaded human runs 11-20%). Removing entity identities -> zero wins; removing computed consequences -> -8.3 points | Same recipe as SpireNet. **Precomputed features** (threat forecasts, kill chances) are worth adding to the observation. Search adds a few points. |
| **bottled_ai** (github.com/xaved88/bottled_ai) [confirmed README] | Hand-written rules; combat = graph search over all plays of the hand with its own simulation, scoring about 40 values | CommunicationMod (external process talks to a game mod) | Best strategy (Watcher) 52% win | A good **rule Brain + one-turn exhaustive search** is a strong baseline. Unit tests without the game were "VERY useful". |
| **spirecomm** (ForgottenArbiter, MIT) [confirmed] | Python client + simple example AI | CommunicationMod | - | The mod/protocol pattern that spire-advisor and most StS bots copy. DD1 has no official equivalent (see 3.6). |
| **sts_lightspeed** (gamerpuppy, C++) [confirmed README of a fork] | Reimplemented simulator aiming at exact RNG, tree search | standalone | claims 1M random playouts in 5 s on 16 threads | Proof that a hand-written fast simulator of a card/turn game is feasible; combat-only coverage first. |
| **AscensionAI** (justinochan.github.io/AscensionAI, June 2026) [confirmed write-up] | Behaviour cloning from a heuristic, then masked PPO with a BC anchor loss and target-KL stop; 571K-param MLP, CPU inference < 5 ms | **Live modded game**, no headless simulator; 8 workers on a CPU-only cloud VM, about 90 games/hour, a 12-hour run costs a few dollars | 16,900+ PPO games; average floor about 15 (heuristic teacher 15.8), no recorded full win | **Live-game RL is too slow**: thousands of games never beat the teacher. The BC anchor stabilised training. 20-game evals have about 22% SE; use 100-200. |
| **"Slay the Spire" dev.to series** (dev.to/doronsinger, 12 parts) [confirmed part 3] | Imitation of human card picks (logistic regression, then a ~202k MLP) | 77M-run public community dataset (34,210 Silent runs, 358,870 card picks) plus own runs | Better offline accuracy (55.8%) gave **worse** in-game results than a simpler model; best learned list still lost to bottled_ai's hand list | **Imitating human logs copies human biases**; offline accuracy is a poor proxy for play strength. DD has no such public run dataset anyway. |
| **tomokinotes StS2 bot blog** (tomokinotes.pages.dev, parts 2-3) [confirmed] | Rule bot improved by an LLM coding loop | live game + a home-made boss simulator replaying enemy actions mined from 90 past fights | Threshold tuning: no effect. Changing in-turn play order: damage per fight 13.4 -> 7.1, median depth 7.5 -> 15.5. Sim: 0.2 s per fight vs minutes live; 8,000 paired fights in 25 min, p = 0.0001 where live A/B stayed at p ≈ 0.5 | **Paired seeds + a small simulator settle A/B questions live play cannot.** Trust only rankings from an imperfect simulator, not absolute rates. Measurement bugs (frozen games logged as wins) were a large share of the work. |
| **Epoch AI SpireClimb** (epoch.ai, Oct 2026) [confirmed] | Frontier LLMs through a visual computer-use harness | live game | StS1 A0 up to 98%, A20 at most 20%; StS2 A10 at most 35% | LLM agents now play well, but need paid frontier APIs: **out of scope** (no API cost). Not a training data source we can use. |

## 3. Darkest Dungeon 1 prior art

A GitHub search (2026-12-09) for DD simulators, bots, parsers and save tools found far more than Phase 0 knew about. The most important ones first.

### 3.1 bluefireF5ran/darkest-dungeon-rl-sim (Python, 2026) - the closest prior art
github.com/bluefireF5ran/darkest-dungeon-rl-sim. **No license file** (all rights reserved by default): read for ideas only, copy nothing. Read at commit `01281387` [confirmed from repo docs; numbers are the author's own measurements].

- **What it is:** a combat simulator driven by the installed game's data files (18 hero classes, 246 enemy variants, 2,529 buffs, 1,809 effects, all `rules.json` constants), Gymnasium envs for single fights and full expeditions (8-18 fights with HP/stress/Death's Door carried over), a campaign/week simulator, and a live "bridge" that reads saves, advises, draws an overlay and (opt-in) sends input.
- **Layered method:** combat = RL (MaskablePPO, sb3-contrib); expedition (route, curios, camping, retreat) = algorithms priced in gold; town/campaign = an expert's rules interviewed from one player. Same split our design arrived at.
- **Training cost:** 12M steps, 12 envs, batch 256, linear LR decay, about 2-3 h on one desktop at about 1,400-1,500 env steps/s (Python). Observation is a flat vector of about 1,650 floats; action space `Discrete(39)` = skill slot x target rank, move, pass, retreat, abandon.
- **Results:** combat success (completed, no retreat, no death) 97.4% / 94.6% / 84.1% for short/medium/long expeditions on a fixed panel of 446 party compositions x 3 lengths x 4 seeds (5,352 episodes). Campaign sim: deaths per 60 weeks 66 -> 31, but "23 of the 35" came from fixing the simulator, 12 from better decisions; still about 4x the expert's deaths and a third of the bosses.
- **Live transfer is the weak point:** 84% agreement with a human who saw the advice, but only about 47% on an offline replay of 101 recorded combat decisions.
- **Lessons they recorded (all directly relevant):**
  1. **Fidelity beats compute**: eval noise (about 3 points) exceeded training gains; simulator fixes moved real-game results, longer training did not.
  2. One seed is not evidence; replicate on two seeds; pair runs by scenario.
  3. The training-time "best checkpoint" was worse than the final weights.
  4. A threat-forecast observation was the one feature demonstrably used.
  5. Zero-shot transfer to unseen hero classes failed after five attempts: new classes need data.
  6. A flat observation whose width depends on loaded data silently broke checkpoints when DLC monsters were added.
  7. Actions the policy ranks first may have **no on-screen control** (retreat button absent, provision from inventory): the actuator must fall through to the next legal action instead of stalling.
  8. Potential-based reward shaping (HP, stress, Death's Door, afflictions) keeps the optimal policy unchanged.
  9. "Oracles": per-mechanic checks of the simulator against the running game (hit chance, damage, monster brain choices).
- **Things we should not copy:** they decompiled `Darkest.exe` with Ghidra to read hard-coded rules; we do not decompile (legal grey area, and ADR 0001 says data files + wiki + observation). They also read the battle RNG state from the save to predict every roll (see 4.4).

### 3.2 jjong0/dd-overlay (Rust + Tauri + React, Korean, 2026)
github.com/jjong0/dd-overlay, **no license file** (reference only) [confirmed README]. A save-watching overlay for DD1 with a DSON parser ported from robojumper's spec, a combat calculator (hit %, damage range, kill chance, status chance per skill x target, and the reverse for enemy skills), a **rollout advisor** (all skill/target/move options, 20,000 simulations in total, at least 500 per candidate, common random numbers across candidates, a simple follow-up policy for later turns) and town advice. Metrics shown: win %, death %, Death's Door %, expected HP loss and stress. It states that the game saves at round start (`before_turn_save` true) and **right after each action** (false) [partial: their observation, matches what E3 is testing]. It does not model guard, riposte, stealth, summons, items or afflicted behaviour and shows a low-accuracy warning when they occur.
**Value:** same stack and nearly the same product as ours; a ready comparison point for our rollout advisor and HUD metrics. Its save-timing claim gives E3 a hypothesis to confirm.

### 3.3 BigOrange-001/DD-Steward (Rust, 2026)
github.com/BigOrange-001/DD-Steward [confirmed README]. A Rust rules simulator (combat, exploration, town, campaign weeks) loading values from the user's install via `DD_GAME_DIR`, with a heuristic policy; describes itself as an uncalibrated prototype; 2 commits; license not shown. **Value:** low today; watch it.

### 3.4 FengJPC/DD1-Copilot (TypeScript + C++, MIT, 2026)
github.com/FengJPC/DD1-Copilot [confirmed README]. An MCP bridge letting LLM agents play DD1. State comes from a modified "Blindest Dungeon" bridge DLL deployed into the game's `win64` folder (read-only snapshots taken on the game's main thread), a debug log tail, and optional save decoding; commands go through a named pipe and each step waits for evidence before counting as done. **Value:** shows an in-process state channel works; its "never treat queued as success, stop when uncertain" rule matches our safety design.

### 3.5 Vicorin/Blindest-Dungeon (C++, MIT, 2026)
github.com/Vicorin/Blindest-Dungeon [confirmed README and source layout]. A complete screen-reader accessibility mod: a proxy `version.dll` next to `Darkest.exe` does **DLL injection and live memory reading** with per-build offsets (it recognises the Steam, DRM-free and GOG exe builds by PE timestamp/size). Covers base game and all DLCs, all 12 game languages. Antivirus often flags it. **Value:** proves complete game state (combat, town, map, dialogs) can be read in-process; the offsets are build-specific and need maintenance.

### 3.6 InuiDame/Darkest-Dungeon-DLL-Mod-Loader (C++, MIT, 2026)
github.com/InuiDame/Darkest-Dungeon-DLL-Mod-Loader [confirmed README/docs]. A `dbghelp.dll` proxy that loads native mod DLLs, a core with an event hub (battle created/destroyed, attacks, monster deaths, trinket triggers, map knowledge events, etc.), main-thread scheduling and a Lua 5.4 layer. **This contradicts design section 2's "DD1 has no mod type that runs code inside the game [partial]"**: a community code-mod layer now exists. It does not fit our current rules (it writes a DLL into the game folder; antivirus friction; build-specific), so it is an **option for the head/user**, not an adoption.

### 3.7 kgleken/DarkestDungeonBot (Python, MIT, 2020-2021) and Orak
github.com/kgleken/DarkestDungeonBot [confirmed README]: a rule bot using robojumper's save decoder plus the x360ce gamepad emulator; apprentice-level dungeons, 10 classes, no bosses, no town; demo video linked (see section 6). Orak's DD1 module (krafton-ai/Orak, MIT) uses the same file names (`Battle.py`, `SaveFileReader.py`) and the same save + x360ce approach, so it **appears to derive from this bot** [inference]. Details of Orak's state reading are in `docs/research/orak-dd1-state.md`.

Orak results for DD (arXiv 2506.03610, ICLR 2026) [confirmed]: task = finish the **first (tutorial) expedition**; score from fights cleared, survivors and stress. Zero-shot GPT-4o 93.4, Gemini-2.5-pro 93.7, novice human 90.3; Llama-3.2-1B 0.0 -> 93.4 after fine-tuning on about 300 filtered expert (GPT-4o/o3-mini) trajectories per game; fine-tuning on low-score or mixed data **dropped** Llama-3.2-3B from 87.2 to 40.0. The released dataset link in the README is a placeholder.
**Value:** a smoke test only (the task is saturated by a novice human). The data-quality result is the useful lesson: never train on unfiltered play.

### 3.8 Other DD1 projects found

| Project | What | License | Value |
|---|---|---|---|
| robojumper/DarkestDungeonSaveEditor | DSON decoder/encoder, `docs/dson.md`, Rust `ddsavelib`; **81 real save files** under `src/test/resources` (several `persist.raid.json`) | MIT | Parser spec (known) and a **free fixture corpus** for `dd-save` tests |
| Reinisch/Darkest-Dungeon-Unity | Unity C# port claiming near-identical estate, combat, all heroes/monsters, effects, dungeon generation, curios; no assets; last commit 2021 | GPL-3.0 | Reference for how someone else read the data files into rules (e.g. `MonsterBrain`, `BattleSolver`); read only, GPL code must not enter our codebase |
| metabrain/darkest-dungeon-toolbox | Kotlin parser for the game's config files (2018) | GPL-3.0 | Second opinion on `.darkest` parsing; read only |
| eraether/DarkestDungeonParser | Java `.darkest` modifier (2016) | - | Low |
| kasper573/darkestdungeon, CanOguzz combat sim | Clones / partial sims | - | Low |
| yhw032/darkest-dungeon-mcp, Soushi888/darkest-dungeon-advisor, ArnaudRinquin/darkest-companion | Save-reading MCP server, town advisor, curio/provision helper | various | Low; curio/provision tables may help cross-check |
| zendevio/hamlet-editor, Zickea/DDSaveManager, nikarh/darkest-vita-savefile-parser | Rust save tools | various | Low; Rust DSON comparisons |

## 4. Machine-readable rules and game-side channels

### 4.1 Rule sources, in order of authority
1. **The user's game install** (`.darkest`, `*.json` incl. `shared/rules.json`, `raid/ai/*.monster_brains.json`, effects, buffs, DLC folders). Already the plan; rl-sim and dd-overlay both confirm everything numeric loads from here. Ship no game data; read it at run time.
2. **darkestdungeon.wiki.gg** for mechanics hard-coded in the exe (hidden +5 accuracy, consecutive-miss bonus, crit = 1.5x max damage, PROT cap 80%, initiative SPD + 1d8 with tie rules, heal crits, Death's Door, stress thresholds). License **CC BY-NC-SA 4.0** [confirmed footer]: derive numbers and cite; do not paste text. rl-sim's precedence rule fits us: game files > wiki > anything else.
3. **Steam community data-mining guide** (id 1095670238, already in Phase 0; partly incomplete) and the official modding guide (id 819597757).

### 4.2 The Win32 debug channel (new, needs a user-PC check)
rl-sim reports that `Darkest.exe` still emits debug strings through `OutputDebugStringA` (initiative order and rolls, monster "desire" choices, action queue, crits, stress values, affliction checks) when launched with flags such as `-enabledebugmonsterbrainoutput` and `-enabledebugqueueoutput`, and that any process can read them via the standard `DBWIN_BUFFER` shared section with no injection [partial: one project's claim, with a probe tool]. If true, this is the best **free fidelity oracle** for `dd-sim` (per-roll ground truth during the user's own play) and possibly a faster turn signal than the save. It must be verified on the user's PC before any design relies on it.

### 4.3 Launch options worth testing
Reported by rl-sim [partial]: `-randomseed <n>` (fixed seed for reproducible tests) and `-full_as_borderless 1` (borderless mode, which DD1 does not offer in its menu). Both bear on E5 (display modes) and on reproducible test runs. Set via Steam launch options; nothing is written to the game folder.

### 4.4 Fair play: the battle RNG is readable
rl-sim states that the battle RNG is a minstd generator whose turn-start state is in the save, so every roll can be known before the hero acts, and built a "fate" mode around it [partial]. They measured only about 1 point of simulated success from it. **Recommendation: do not use RNG prediction in advice or auto-play by default** (spire-advisor's public-information rule; it would make the HUD's percentages meaningless). Using it **offline to validate the simulator** is fine. Final call belongs to the user via the head.

## 5. General training methods for turn-based and roguelike games

| Method | Evidence | Fit for DD-Advisor | Verdict |
|---|---|---|---|
| Masked PPO on a fast simulator | SpireNet, AlphaDefect, rl-sim; Huang & Ontañón 2020 (arXiv 2006.14171): masking invalid actions is theoretically sound and matters more as the invalid share grows | Combat has a small action set (about 40) with heavy masking; rl-sim reached high success with 12M steps on a desktop | **Adopt** (already planned) |
| Behaviour cloning from a rule teacher, then RL with a BC anchor / kickstart | AscensionAI (BC anchor stabilised PPO), SpireNet (kickstart 4M -> 19M) | Our rule Brain is the teacher; cheap warm start | **Adopt** |
| Search on top of a policy (rollouts, MCTS with chance nodes, ExIt) | SpireNet +0-2.6 points, AlphaDefect +3-8 points; dd-overlay rollouts; bottled_ai one-turn exhaustive search | DD fights are short and mostly observable; rollouts in a Rust sim are cheap at decision time; ExIt turns search into training targets | **Adopt** rollouts at decision time; ExIt later |
| AlphaZero / MuZero / EfficientZero | Learned-model or full self-play search needs large compute; DD has chance nodes everywhere (hit, crit, initiative, enemy brain) | We have the real rules, so learning a dynamics model (MuZero) brings nothing; full AlphaZero training is heavier than PPO + rollouts | **Reject** for now |
| Offline RL from human logs | Metamon (arXiv 2504.04395): reconstructed first-person trajectories from a decade of public Pokémon Showdown replays, imitation then offline RL then self-play fine-tuning, reached top 10% of players | Works when a **large public log corpus** exists. DD has none (no replay sharing); our own logs will be thousands of decisions, not millions | **Reject** as a main track; use own logs for calibration and evaluation |
| Imitation of human play | doron series: better imitation accuracy, worse play; Orak: low-quality data halved the score | Same risk with any video or unfiltered log | **Use only filtered, outcome-labelled data** |
| LLM-generated trajectories | Orak fine-tuned on frontier-model trajectories | Needs API spend or a strong local model; DD rules are better served by the simulator | **Reject** for training; optional track L stays as is |
| Reward shaping | SpireNet small dense terms that fade; rl-sim potential-based shaping | Fits expedition-level outcomes (HP, stress, Death's Door) | **Adopt** potential-based shaping |
| Curriculum | SpireNet ascension curriculum; rl-sim expedition lengths | DD: fight -> expedition length -> dungeon level -> bosses -> campaign | **Adopt** |
| Layered decomposition (RL in combat, rules/pricing elsewhere) | rl-sim; bottled_ai; NetHack Challenge 2021 where symbolic bots beat neural ones [partial, from memory of the NeurIPS 2021 report] | Campaign horizon is too long for RL at our compute | **Adopt** |
| Benchmarks (Orak, BALROG arXiv 2411.13543, SpireClimb) | LLM-agent benchmarks | Not training sources; Orak DD is a saturated smoke test | **Reference only** |

## 6. YouTube / video assessment

### 6.1 Terms and legality
- YouTube's Terms of Service do not allow downloading or reproducing content except through features YouTube provides or with permission from YouTube and the rights holder, and do not allow automated access (scrapers/bots) [paraphrased from youtube.com/terms; the page could not be re-fetched this session]. Frame-sampling downloaded videos to build a dataset is therefore outside the terms unless the creator agrees. Videos are also the creators' copyright.
- Reading a page's public metadata (title, length) is fine. This workspace's proxy blocks YouTube entirely, so lengths below come from titles and index sites, and caption availability could **not** be verified.

### 6.2 Feasibility of extracting state from DD1 video
What the screen shows during combat: hero portraits and HP/stress bars, enemy HP bars, the acting hero, the skill bar, the skill-name banner when a skill is used, damage numbers, buff icons. What it does not show without hovering: exact enemy HP, resistances, buff values, initiative order, hero skill levels, trinkets, quirks. So:
- **Labels** (which skill on which target) can be recovered from the skill-name banner and the hit target, roughly.
- **State** is lossy: exact numbers need hover tooltips the player rarely opens; stress and HP bars give approximations.
- **Variance:** different resolutions, UI scale, languages (Korean videos show Korean text), mods (many popular runs are modded), compression, overlays/webcams.
- **Quality:** most videos are first playthroughs or commentary; speedruns use exploits (for example scardyboost) and are not normal play. Orak's result (low-quality data halves the score) applies.
- **Effort:** a usable pipeline (screen-type classifier, HUD template matching, digit OCR, turn segmentation, label alignment, QA) is weeks of work. The same weeks spent on `dd-sim` fidelity give unlimited, exact, legal data.

### 6.3 Verdict
**Do not mine third-party video for training data.** Keep "video extraction" in the roadmap only in a changed form:
1. **Record the user's own sessions** (screen capture + save snapshots + our decision log, with consent). This is legal, gives exact labels from saves for every frame, and directly trains/tests the Phase 2 recogniser across the user's real display setups. This is the valuable version of the video idea.
2. **Expert commentary as text knowledge** (optional, low cost): where creators provide captions, a human may watch and paraphrase strategy rules (town priorities, boss preparation) into the rule Brain and town heuristics with attribution. No downloading, no bulk transcription.
3. Third-party frame mining only with a creator's written permission, and only if steps 1-2 prove insufficient.

Minimal pipeline for step 1 (own recordings only):
1. Recorder runs beside the game: capture frames at 2-4 fps (Windows Graphics Capture) plus every save write and our decision log, all with timestamps.
2. Align each frame to the nearest preceding save state; frames between two saves inherit the earlier state and are marked "stale".
3. Screen-type classifier (combat, dungeon map, corridor, town building, dialog) from a few fixed HUD anchor regions.
4. Template matching on fixed HUD elements (portraits, skill icons, rank slots, digit glyphs) at normalised anchors; compare to the save values to measure recognition accuracy per display setup.
5. Store as a local dataset for recogniser tests and for the "user's inferred action" log; never upload.

### 6.4 Candidate videos (for human reference viewing, not for download)
Lengths marked "-" could not be checked (YouTube blocked from this workspace). Captions: not verified for any video; English and Korean talking videos usually have YouTube auto-captions, no-commentary videos have none of value.

| URL | Title (short) | Lang | Length | Why useful |
|---|---|---|---|---|
| https://www.youtube.com/watch?v=XcX_klvC1zk | kgleken DarkestDungeonBot demo (linked from the repo README) | EN | - | Shows a save + gamepad bot acting in the live game; pacing and failure modes |
| https://www.youtube.com/watch?v=DgWzT4rqnTQ | "I Created a Bot that Plays Darkest Dungeon! (GitHub project)" | EN | - | Another bot demo; compare approaches |
| https://www.youtube.com/watch?v=Wt9DCLgj0tw | "An A.I. assists me with my runs" | EN | - | Advisor UX reference |
| https://www.youtube.com/watch?v=-7BziCK2Qso | "A.I. assisted run" | EN | - | Advisor UX reference |
| https://www.youtube.com/watch?v=M-dQ1WxyTIQ | RebelDragon95, Summer Games Done Quick 2023 | EN | run 34:29 | Expert explains decisions live; menu/navigation paths |
| https://www.youtube.com/watch?v=DDDDSNh-4o0 | Any% MC, former world record | EN | 1:10:43 (run) | Fastest full-game route; uses tricks |
| https://www.youtube.com/watch?v=YGD6UXHM_kI | Any% MC | EN | 1:30:40 (run) | Same, different runner |
| https://www.youtube.com/watch?v=Z7_2PJdapRw / https://www.youtube.com/watch?v=2ujelacOHkQ / https://www.youtube.com/watch?v=cY8nvqWsZpE | Siren% 44:37, Necromancer% 23:56, Prophet% 47:20 | EN | as titled | Boss-specific routes and party choices |
| https://www.youtube.com/watch?v=JUMoyA1FjIE / https://www.youtube.com/watch?v=6CKsAzkYzI0 | Speedrun tricks tutorial, Scardyboost tutorial | EN | - | Lists exploits to **exclude** from normal-play assumptions |
| https://www.youtube.com/watch?v=95gs3jQ532Y (playlist about 13 videos, about 13 h) | LeoPhD "FOCUSED - Stygian Darkest Dungeon Part 1" | EN | 1:01:13 | Full Stygian campaign with commentary and timestamps |
| https://www.youtube.com/watch?v=VQXWdWQKMUk | LeoPhD "Surviving 12 Weeks in ... Bloodmoon" | EN | about 1:14+ | Bloodmoon week-by-week planning, no-death goal |
| https://www.youtube.com/playlist?list=PLMLtgXzfVY8CXivWLPTRev2Fw45eG0av8 | "Darkest Dungeon Stygian Difficulty (Completed)" | - | playlist | Complete campaign; town decisions over time |
| https://www.youtube.com/playlist?list=PLQWnHloPSfq5EnsiTMdIP7FnvD9HwLmkA | "Challenge Run - No Light, All Bosses, Stygian" | EN | playlist | Hard-mode combat under darkness |
| https://www.youtube.com/watch?v=iQ7-_uoHlKs | "[No Commentary] Week 70 - Stage Coach Completed" | none | - | Clean UI, late campaign; no talking |
| https://www.youtube.com/watch?v=WZ6l-XZ4Fp0 | "Darkest Dungeon Gameplay (No Commentary)" | none | - | Clean UI frames |
| https://www.youtube.com/playlist?list=PLvqxe4XbcSiE-Pn2X6m7yM4HkmxttFvY0 | "Darkest Dungeon Bloodmoon [TWITCH VOD]" | EN | long VODs | Unedited full sessions |
| https://www.youtube.com/watch?v=Vshnlzx2gfk / https://www.youtube.com/watch?v=WtMX_EVBtbg | 혈월 공략 TMI Season 2 Week 20 / Week 13 | KO | - | Korean Bloodmoon series with reasoning (Korean UI); useful to the user directly |
| https://www.youtube.com/watch?v=bFzGOBWxuKI | 혈월 14~15주차 꼼수 | KO | - | Korean expert tips |
| https://www.youtube.com/watch?v=1ZLOoQqlm8A / https://www.youtube.com/watch?v=y7xmhmyaRkI | 초반 영지 공략 / 초보자 팁 | KO | - | Town priorities for the rule-based town layer |

Excluded: modded or Cheat Engine runs (for example https://www.youtube.com/watch?v=9NZGyt_1OXs), DD2 videos.

## 7. Adopt / reject summary

**Adopt**
- SpireNet's shape at small scale: entity tokens, pointer head over legal actions, value + win-probability aux heads, fading dense reward, fixed seed panels with confidence intervals, curriculum, kickstart from the rule Brain.
- rl-sim's layering (RL for combat, priced algorithms for expedition, rules for town) and its fidelity discipline: per-mechanic oracles against the real game, two seeds per claim, paired evaluation, potential-based shaping, "fidelity before compute".
- Decision-time rollouts with common random numbers (dd-overlay, bottled_ai); ExIt later.
- Rule sources: install files > wiki.gg (CC BY-NC-SA, paraphrase) > guides; robojumper's 81 save files as parser fixtures.
- User-PC checks for the debug channel and the `-randomseed` / `-full_as_borderless` launch options.
- Own-session recording (frames + saves) as the only video data.

**Reject (for now)**
- Human-log imitation as a main data source (no corpus; biased; Orak's low-quality result).
- Third-party YouTube frame mining.
- LLM-generated trajectories, MuZero/EfficientZero, full AlphaZero.
- RNG prediction in advice/auto-play (fair play); allowed only for offline simulator validation.
- Decompiling the game exe.
- Copying code from unlicensed (rl-sim, dd-overlay) or GPL (Unity port, toolbox) repos.

**Open for the head/user**
- In-process state (Blindest Dungeon / DLL Mod Loader route) as a fallback if E3/E4 show saves are too late or incomplete for combat. It conflicts with "no writes to the game folder" and brings antivirus friction and per-build offsets.
- Design section 2's statement that DD1 cannot run code mods is outdated and should be corrected.

## 8. Use these first (ranked)

1. **Game install data + wiki.gg mechanics pages** - the rules themselves; nothing else replaces them.
2. **bluefireF5ran/darkest-dungeon-rl-sim docs** (`docs/REPORT.md`, `docs/GROUND_TRUTH_LOOP.md`, `docs/WIKI_MECHANICS.md`, `docs/findings/`, `env/CLAUDE.md`) - a full list of DD-specific fidelity gaps, observation/action pitfalls and measured training recipes; read before writing the `dd-sim` design doc (ADR follow-up 11). Ideas only, no code.
3. **SpireNet `docs/TRAINING.md` + README** - the training recipe and evaluation discipline to scale down.
4. **Own-play recorder (saves + decisions, later frames)** with robojumper's spec and test saves - the only real-game data source; feeds oracles, calibration and the recogniser.
5. **Debug channel + `-randomseed`** (after a user-PC probe) - per-roll ground truth for simulator oracles at zero cost.
6. **jjong0/dd-overlay** - Rust comparison for the combat calculator, rollout advisor and the save-timing hypothesis for E3.
7. **Blindest Dungeon / DLL Mod Loader** - only if saves turn out insufficient.
8. **Orak DD task** - a smoke test, not a benchmark.

## 9. Sources
- github.com/YuuLuo/spire-advisor (README); github.com/YuuLuo/spirenet (README, docs/TRAINING.md, host/FIDELITY.md, first part only)
- arxiv.org/abs/2611.31076 (AlphaDefect); arxiv.org/abs/2506.03610 (Orak); arxiv.org/abs/2504.04395 (Metamon); arxiv.org/abs/2006.14171 (invalid action masking); arxiv.org/abs/2411.13543 (BALROG)
- github.com/xaved88/bottled_ai; github.com/ForgottenArbiter/spirecomm; sts_lightspeed fork README (gh.r-mj.com/JonJac/sts_lightspeed)
- justinochan.github.io/AscensionAI/AscensionAI_Technical_Writeup.pdf; dev.to/doronsinger/part-3-good-models-finish-last-2n6a; tomokinotes.pages.dev/en/blog/sts2-bot-02-tuning-levers/ and sts2-bot-03-boss-simulator/; epoch.ai/publications/ai-systems-are-improving-rapidly-at-slay-the-spire-and-its-sequel
- GitHub repos named in section 3 (cloned read-only at their default-branch heads on 2026-12-09)
- darkestdungeon.wiki.gg/wiki/Combat_Mechanics_(Darkest_Dungeon); letsplayindex.com pages for LeoPhD videos; YouTube search results for video titles
