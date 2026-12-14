# DD-Advisor design document

An AI that watches Darkest Dungeon 1 (DD1), gives advice, and can also play it on its own.
Reference model: YuuLuo/spire-advisor (a mod for Slay the Spire 2 + a local AI server).

Everything in this document describes **planned** behavior; nothing is implemented yet.

## 0. Fixed decisions

### 0.1 Fixed by the user (not to be reversed)
| # | Decision | Meaning |
|---|---|---|
| U1 | Target: **DD1 installed through Steam, run unmodified on Windows** (developer PC: `F:\steam\steamapps\common\DarkestDungeon`) | Must work without modifying the game or installing mods. macOS/Linux and non-Steam editions are out of scope |
| U2 | Language: **the lightest, most optimized language** | Proposed as Rust in ADR 0001 |
| U3 | Auto-play scope is **the whole game** (town management, dungeons, combat). **Final goal: finish the game** | Includes expedition choice, hero management and long-term planning, not only combat |
| U4 | **Both advice mode and auto-play mode** | Same decision pipeline, only the output differs |
| U5 | **Other people must be able to install and use it** | Install guide in the README, automatic path detection, single-exe distribution |
| U6 | **Real-time decisions use local inference by default; no API calls.** LLM is optional and off by default (no API cost wanted) | Everything works without internet or an API key |
| U7 | The local training GPU is weak -> **CPU-first training, small models** | Structured features, small models, fast simulator |
| U8 | Play records must be collected by us or produced by self-play | Data priority: simulator self-play > user's own play logs > video extraction (low priority/optional). ADR 0001 4.7 |
| U9 | **One language for the whole project**: save parser, data parser, state reading, overlay, input, simulator, inference and training. No other runtime (e.g. Java) as a product dependency, not even as a dev-time comparison tool | ADR 0001 sections 1.1 and 2.3-2.4: training in that language is the main risk |
| U10 | **Working language is English**; i18n is deferred but set up from day one | All user-visible strings via message keys with an English default catalog; game entities identified by internal English IDs, never by displayed text (works with any game language, including Korean) |
| U11 | **Read-only toward game files**: the game, its install folder and saves are never written | Saves are read only from copies; backups go to the tool's own folder |
| U12 | **The UI works like spire-advisor's** (head update, direct user requirement) | On-screen ranked-action box with percentages, win-probability readout, in-game highlights, hotkeys. Section 11 |
| U13 | **Many graphics setups are supported**: windowed, borderless, fullscreen; resolutions and aspect ratios up to 4K (head update, direct user requirement) | Display-mode abstraction, support matrix with honest status, fallbacks, resolution-independent coordinates. Sections 11.3-11.5 |

### 0.2 Set by the ADR (proposed, awaiting head/user approval)
Summary of `docs/adr/0001-language-and-architecture.md`:
- Language: **Rust for everything** (runtime, parsers, simulator, training, inference, dev tools). Windows x64 only, single process (multi-threaded). Deliverable: `dd-advisor.exe` plus model weight files. Training runs as a separate Rust binary (`dd-train`) that is not shipped.
- Native code rule (ADR 1.1): the shipped exe has no bundled C/C++; large native runtimes/toolkits (ONNX Runtime, LibTorch, LLVM/MLIR, GLFW/OpenGL) are excluded. The burn `cpu` backend (vendors LLVM/MLIR) is only a dev-only exception candidate that needs user confirmation.
- ML: **burn** for both training and inference (same model code, no ONNX conversion). Shipped exe uses the pure-Rust `flex` CPU backend with no training features. RL (masked PPO) is written directly on burn; the Rust RL crates target older burn versions and are references only. Fallbacks in section 4.
- Saves: own **read-only DSON parser in stable Rust**. ddsavelib (Rust, nightly-only, no release since 2020) is a reference only. No Java tool and no parser in another language.
- Screen: Windows Graphics Capture (`windows-capture`; per-window capture needs Windows 10 1903+). Input: SendInput (`enigo` or the `windows` crate directly). Hotkeys: RegisterHotKey plus low-level hooks.
- Overlay: a plain Win32 layered window (transparent, click-through, topmost) through the `windows` crate is primary; a separate window is the fallback. `egui_overlay` is not used (bundles GLFW C + OpenGL).
- Decisions: rules + small burn models run on CPU inside the exe (no network calls). spire-advisor also runs on a local RL model (SpireNet), not an API [confirmed, README].
- LLM: optional, off by default. Supported mode: a local LLM server the user runs on `localhost`. The tool never stores an API key (ADR 4.5). Never on the required auto-play path.
- Training: Rust (`dd-train`), CPU-first, small models. Data priority: 1 self-play on the Rust combat simulator, 2 advice-mode logs of the user's own play, 3 video extraction (low priority/optional).
- i18n: message-key lookup with English default catalog from day one; game entities by internal IDs only; screen recognition must not read localized text (ADR 4.8).

Premise changes: the existing Python skeleton (`src/dd_advisor/`) is only a schema draft; it is ported to Rust and the Python code is removed (U9; ADR section 6 follow-ups). The section 8 questions on "play environment", "auto-play scope", "save decoder approach" and "LLM on by default" are closed.

## 1. Goals / non-goals

**Goals**
- Advice mode: show the possible actions in the current state, ranked, with percentages and reasons, on every screen (combat, dungeon, town), as an on-screen HUD (section 11).
- Auto-play mode: the same decision maker sends input and plays on its own. Scope: the whole game (U3).
- Final goal: start a new campaign and **complete the final Darkest Dungeon expedition (finish the game)** without human intervention. Evaluation metrics: "Metrics for the clear goal" in the roadmap.
- Both modes share the "read state -> decide -> output" pipeline; only the last output stage differs.
- Other users can download the exe and run it without setup (automatic path detection).

**Non-goals**
- Modifying game files, the install folder or saves (read-only; saves are read only from copies, backups are copied into our folder).
- Injecting code/DLLs into the game process or reading its memory (approach C stays rejected).
- A learned model in the first auto-play release: **the first auto-play release uses the rule Brain**. Learned models (Track S, starting after Phase 1) replace it only after they beat it in the real game.
- macOS/Linux, non-Steam, console editions.
- Online/multiplayer features (DD1 is single-player; nothing online is affected).

## 2. Structure taken from spire-advisor

In spire-advisor a C# mod inside the game reads the state and sends it over local TCP to a Python server; the server returns ranked actions, which are shown in a HUD or turned into clicks. DD1 has no mod type that runs code inside the game [partial], so the "mod inside the game" is replaced by **an external program observing saves and the screen**, and server and client are merged into one process.

```
[DD1 (unmodified)]
   │ save files (read-only copies)    │ screen (capture)
   ▼                                  ▼
StateSource ──► Observation ──► legal actions ──► Brain (rules / burn model, optional LLM) ──► enforce_legal ──► RankedActions (+ value estimates)
                                                                                           ├ Overlay HUD (advice, section 11)
                                                                                           └ safety gate + ConfirmGate -> Actuator (auto-play, SendInput)
```

Process/thread layout and crates: ADR 0001 section 4.
Training runs in a separate Rust binary (`dd-train`) that reuses the same model, simulator and legal-action code; there is no external-language Brain server (U9).

## 3. Core risk: how to read the state

Details and source levels: `docs/phase0-recon.md`, `docs/research/save-inspection.md`, `docs/research/orak-dd1-state.md`. Summary:

**Confirmed**
- Saves are binary (DSON) files with a `.json` extension. A public spec exists (`docs/dson.md` in robojumper's repository).
- **All 15 `persist.*.json` files of a town save parse fully** against that spec with our own reading of it (a throwaway analysis, not project code). **Field names are stored in plain text** in the data block, so no name file is needed for field names; a name list (buildable from install data) is needed only for some hashed *values* (e.g. upgrade tree IDs).
- Heroes in `persist.roster.json` are nested DSON files. Hero class, quirks, skills, buffs, monster class, dungeon and quest IDs are plain English IDs -> save data is game-language independent. Only free-text fields (hero names, estate name) are in the player's language.
- Battle and dungeon state live in `persist.raid.json` and `persist.map.json`, which exist only while in a dungeon (Orak reads exactly these: `inbattle`, round, turn, initiative, enemies with `monster_class`, HP, buffs, party order, torchlight, inventory) [confirmed from Orak's code and samples].
- Orak waits a fixed time after each action before reading the save, because **the save lags the screen**, and treats turn order from the save as not always reliable. Orak acts through a **simulated gamepad** (x360ce).
- ddsavelib 0.1.1 is nightly-only, unreleased since 2020-07, without license metadata (upstream MIT) -> reason for our own parser (ADR 0001).
- Data modding uses text data files such as `*.info.darkest`. Skills have launch/target ranks, dmg, move and effect fields, which feed the legal-action filter.
- DD1 mods are data/asset level, so a spire-advisor-style in-game code mod seems impossible [partial].

**Unverified (user-PC experiments)**
- **When the game writes `persist.raid.json`/`persist.roster.json` during a dungeon and a battle, and what is restored after quitting mid-battle** (E3/E4).
- Exact meaning of some fields (e.g. `roster.status` values).
- Whether DD1 accepts SendInput, and whether capture and overlay work in windowed/borderless/fullscreen modes and across resolutions, aspect ratios, DPI and monitors (E5a-E5g, E6; section 11.3).

**Save-timing experiment (in progress).** The E3/E4 experiment is being run by an experiment runner on a **fresh save slot** (not the user's real campaign), following `docs/research/save-experiment-guide.md`. Its results will appear in `docs/research/save-timing-experiment.md`. **The approach for battle state (saves only vs saves plus screen recognition) is decided after those results**, not before.

| Approach | Pros | Cons / realism |
|---|---|---|
| A. Read save files | Exact, safe, spec exists, now shown to parse fully | Write timing during battle unknown; the save lags the screen. Realistic for town/persistent state |
| B. Screen capture + vision (templates / small model / digit OCR) | Does not touch the game; works on every screen. **Auto-play must know "which screen is this" and where UI elements are, so B is effectively required** | Resolution/layout dependence, misrecognition |
| C. Process memory / DLL injection | Possibly real-time | No official path, unstable, breaks on updates. Non-goal |

**Decision (direction fixed, details after the experiment):** the reading method is hidden behind the StateSource interface.
- A (saves + static data files) reads persistent state: town, roster, upgrades, expedition progress, and the dungeon/battle files whenever they are fresh.
- B is **required, not optional**, now that auto-play covers the whole game: at least the current screen type (town buildings, embark, dungeon map, hallway/room, combat, camping, rewards, popups) and the positions of clickable UI elements come from the screen. The HUD highlights (section 11) need the same positions.
- Battle values: saves only, or saves plus screen, decided from the save-timing experiment (above).
- If the two sources disagree, the value is `None` and auto-play stops (no guessing, CLAUDE.md rule 3). A save older than the last observed screen change is treated as stale.
- C is not used.

Save decoder: **own read-only Rust parser** (ADR 0001). No Java tool and no parser in another language, not even for dev-time comparison (U9); verification uses the spec, a ported ddsavelib reference in tests, and **values visible in the game as the acceptance test**.

## 4. Decision maker (Brain)

| Approach | Pros | Cons |
|---|---|---|
| Rules/heuristics | Fast, explainable, can start now | Low ceiling |
| Learned model (burn, local CPU) | Highest auto-play ceiling for combat, no API cost, gives probabilities and value estimates for the HUD | Needs a simulator; DD1 has no official simulator |
| LLM agent (optional) | Context understanding, explanation text, experiments for town/long-term planning. Research has used DD1 as an LLM-agent benchmark task (Orak) | Local LLM install burden, slow, can break rules -> off the default path |

**Choice:** start with a rule Brain, then train a small combat model by self-play on the Rust simulator, then replace expedition and town decisions (rules -> learned model) in that order. Default configuration is fully local inference (U6). LLM is optional, only for advice explanations and experiments. Training and inference are both Rust/burn (U9).

**Fallbacks if Rust training proves impractical in the PoC** (same wording as ADR 2.4 and the roadmap):
1. **P1b, first fallback**: a small MLP and PPO hand-written in Rust without burn. It stays within every user decision; the design team may switch to it and informs the user.
2. If P1b also fails, **the user chooses** between P2 (Python allowed for training only, which breaks U9) and P3 (rules + simulator search, no learned model). Neither is adopted now.
3. **Vision fallback**: if the small screen-recognition CNN cannot be trained, screen recognition uses template matching plus color and layout rules.

Training data priority (full comparison table in ADR 0001 4.7):
1. Simulator self-play (RL): unlimited data, CPU parallel. Simulator fidelity is the ceiling, so comparison with real logs is mandatory.
2. User's own play (advice-mode logs): real distribution, for imitation learning and simulator validation. Local storage, collected after consent.
3. Video extraction (YouTube etc.): high implementation cost and terms/copyright checks, so low priority/optional.

Decision layers differ, and because auto-play covers the whole game, all are in scope:
1. Combat: skill choice, target, position moves, stress management, corpses/torchlight
2. Dungeon: room/hallway movement, torch, item/provision use, traps/curios, camping skills, when to retreat
3. Embark: dungeon/quest choice, party composition and order, trinkets, provision amounts
4. Town: recruiting/dismissing heroes, stress relief (abbey/tavern), diseases/quirks (sanitarium), skill/equipment upgrades, building upgrade priority, town events
5. Campaign (long term): week planning, roster development per level band, boss order, when to enter the final dungeon

Each layer has its own Brain with the same interface (`rank(obs, legal) -> RankedActions`, including per-action probabilities and value estimates where available). Layer 5 produces a high-level plan that layers 1-4 take as constraints.

## 5. Output

- Advice: on by default. The HUD (section 11): top-N actions with percentages, win-probability/value readout, highlights on the game screen; or a separate window.
- Auto-play: off by default. Toggled by hotkey. Single-step mode (one action per confirm key press) and continuous mode.
- Input only through OS-level clicks/keys (SendInput). Game files and memory are never touched.

## 6. Legal-action filter

Every Brain output must belong to "the list of actions possible now". Rules such as allowed skill positions and target ranges are read from the game data files. Town and dungeon actions are enumerated the same way as "actions possible on this screen" (e.g. upgrades without enough gold, or recruiting without a free slot, are excluded). If an LLM proposes an impossible action, the filter removes it. Probabilities shown in the HUD are over legal actions only.

## 7. Auto-play safety

Auto-play covers the whole game, and DD1 has **permadeath and autosave**, so mistakes are hard to undo. Safety comes before the Actuator (CLAUDE.md rule 6), and every safety device below exists **from the first phase that injects input** (roadmap Phase 3).

| Device | Content |
|---|---|
| Emergency stop | One global hotkey stops input at once. The act thread checks the stop flag before every input event. Works while waiting for an LLM. Primary key `Pause/Break`, plus a second key that laptops have (proposed `Ctrl+Shift+Backspace`); both also recognized in the low-level keyboard hook as a backup |
| Release held input | On stop, error or panic, the Actuator sends release events for every key and mouse button it still holds (a click is move + down + up; stopping in between must not leave a button held) |
| User-intervention detection | Any user mouse/keyboard input pauses auto-play at once. Detected with low-level hooks that **ignore injected input** (`LLKHF_INJECTED`/`LLMHF_INJECTED`, plus our own `dwExtraInfo` tag), so the tool's own input neither triggers nor masks the check. `GetLastInputInfo` is not used |
| Single-step mode | The user presses a confirm key for every action |
| Foreground/screen check | Before every input: is the game window in the foreground, is the recognized screen the expected one? Otherwise stop |
| Result check | If the next observation differs from the expected result, stop instead of retrying (including N recognition failures in a row) |
| Rate limit | Maximum inputs per second, minimum gap between inputs |
| **Auto tiers (D-083)** | Tier 1, always on in Auto mode: combat `skill`/`move`/`pass` in combat (`ActionKind::auto_eligible`). Tier 2, **only when the user turns on the off-by-default setting** `auto-run reversible actions` (`KindPolicy::with_reversible_auto`), in Auto mode on the spare slot: dungeon walking that states `room = regular` (never into the boss room; `enter_boss` always confirms; the screen reader must also say the final room is not adjacent), panel and building switches (`navigate` to a listed building, the roster, or the dungeon map/inventory panel, never the shared (640,672) pixel and never without a live sub-screen; the preparation stage changes `party` and `provision` are NOT in the tier, round-2 review N1: the proceed button may share Embark's pixel, M-ACT-12, so they confirm like `prep`), `choose_quest`, `set_party`, `equip` (`Action::reversible_auto_eligible`). Everything that spends, consumes, removes or commits (embark, provision, camp and its skills, meals, curios, traps, obstacles, retreat, abandon, dismiss, recruit, upgrade, purchase, selling, every popup choice, item use) **always needs the hardware confirm**; `camp` is excluded on purpose |
| **ConfirmGate (irreversible actions)** | Generic gate in `dd-act`: each action is classified by kind; deny-listed kinds need the user's confirm key. **Default: confirmation required.** Deny-list grows per phase: dismissing a hero, selling/discarding items or trinkets, large spending, permanent upgrades, entering a boss or final dungeon, retreating/abandoning an expedition, risky curio interactions, permanent dialog choices. Unknown kinds are treated as deny-listed |
| Spare save slot for testing | Auto-play development and completion tests run on a spare or new save slot, never on the user's real campaign. The README tells users to try auto-play on a spare slot first |
| Resource limits | Per-session cap on gold/heirloom spending |
| Save backup | Timestamped backup of the save folder into our data folder at auto-play start and after every expedition (never written to the game folder). Restore is manual, with game and Steam closed (Steam Cloud may overwrite a restored file) |
| Logging | Every observation/decision/input is logged for replay and evaluation |
| Not run as admin | The tool is run with normal rights; the game too (UIPI blocks input to elevated windows) |

Interface status (2026-12-11, `docs/design/dd-hud.md` 8): the gate, stop, gesture path, typed kinds/legality, test-slot guard, held-input watchdog and sealed preconditions above exist as interfaces in `dd_ui::control` with an input backend that refuses everything; Confirm accepts only hardware gestures from the low-level hook (injected input never confirms), and the test-slot rule is verified from the game's own writes. Not built yet: the hook/hotkey service thread, screen recognition, user-intervention detection, result check, rate limit, spending caps, save backup, logging, a real backend. D-050 stays proposed pending an independent re-review.

## 8. Decisions still needed from the user

- Approval of ADR 0001 (Rust only, burn for ML).
- Confirm the U9 reading in ADR 0001 section 1.1: OS APIs count as OS use; **the shipped exe has no bundled C/C++**; large native runtimes/toolkits (ONNX Runtime, LibTorch, LLVM/MLIR, GLFW/OpenGL) are excluded; and whether the burn `cpu` backend (vendored LLVM/MLIR) may be used in the dev-only `dd-train` if the PoC shows it is much faster (default: no, `flex` only).
- If both burn and P1b fail in the PoC: choose P2 (training-only Python exception) or P3 (rules + simulator search).
- Optional LLM: local `localhost` server only (proposed), or none. A remote API mode with a key is not planned.
- Consent to collecting advice-mode logs as training data (local storage only).
- Whether the user can run experiments E1-E6 on their PC (`docs/phase0-recon.md`), especially the E5/E6 overlay/input PoC items, including the stop keys.
- DLC ownership (Crimson Court, Shieldbreaker, Color of Madness) and whether the clear goal includes DLC content. (The inspected save lists all three DLCs in `persist.game` [confirmed]; whether to include them is still the user's choice.)
- Difficulty mode for the clear goal (Radiant / Darkest / Stygian). Stygian has week and death limits, so the goal difficulty differs a lot [partial: general game knowledge, unsourced here].
- Which graphics setups the user can test (monitors, resolutions, aspect ratios, DPI; matrix in section 11.5), and mods in use (game UI language matters less now: recognition must not depend on displayed text).
- Whether to build the optional "make borderless" helper that restyles the running game window (section 11.3; nothing written to disk).
- How far "irreversible actions" may run without human confirmation in auto-play (default: confirmation required).
- HUD hotkeys: confirm the proposed keys in section 11.6.

## 9. Approach comparison summary

| | Rules | Learned model (local) | LLM (optional) |
|---|---|---|---|
| Time to start | fast | slow (simulator first) | fast |
| Auto-play ceiling | low | high (combat first) | medium |
| Explainability | high | low | high |
| Run cost | none | none (CPU inference) | local LLM install |
| Probabilities/value for the HUD | none (or simulator rollouts) | yes (policy + value heads) | not reliable |
| Fitting layers | combat basics, safety rules, early town | combat -> expedition | advice explanations, experiments |

Recommendation: rules -> Rust combat simulator -> self-play combat model -> extend to expedition/town. LLM stays off the default path.

## 10. i18n and game-language independence

- Every user-visible string in the tool (including the HUD) goes through a message-key lookup; English is the default catalog built into the exe; locale files can be added later without code changes.
- Game entities (hero classes, skills, monsters, items, quirks, trinkets, dungeons, buildings) are identified by the game's internal English IDs from data files and saves, never by displayed text. Display names, when shown, are looked up by ID from the game's own localization files (`localization\*.loc2`, 12 languages [confirmed]; format [unverified], check in E1).
- Screen recognition must not depend on reading localized text; it uses layout, icons, colors, digits and save data. Logs and training data store IDs only, so data is reusable across game languages.
- Advice text is built from message keys + parameters so it can be localized later (optional LLM explanations excepted and labeled).

## 11. UI / HUD requirements (planned)

Direct user requirement (via head, 2026-12-09): the UI works like spire-advisor's. A v0 renderer and overlay window exist (`crates/dd-ui`, design `docs/design/dd-hud.md`); recognition, calibration, companion window and hotkeys are still planned.

### 11.1 HUD elements
1. **Ranked-action box.** An on-screen box listing the **top-N ranked legal actions**, each with a **percentage**. Default N = 8 (spire-advisor shows the top 8 [per head's description]); configurable. Each row: action (in words built from message keys and internal IDs: skill, target rank, move, room, item, town action), percentage, short reason. The percentage is the policy probability after the legal-action mask, so the rows sum to at most 100%; the box labels it as "policy %", not as a chance to win. With the rule Brain (no probabilities) the box shows no percentage: either rank order only, or its normalized heuristic score as a plain number labeled "rule score" (what v0 does, `docs/design/dd-hud.md` 5), or a simulator-rollout estimate when that is available, labeled as such.
2. **Always-visible readout.** A small panel, always on screen while the HUD is on, showing:
   - **overall win probability** for the current scope (11.2),
   - **value estimate** (the value head's expected return, shown as a number with its scope; a hand-made heuristic, such as the rule Brain's HP balance, is labeled "heuristic", never "value"),
   - where meaningful (in combat), **predicted HP after the fight** per hero (expected HP at fight end, given a win),
   - **inference latency** of the last decision (ms),
   - a calibration badge: **"uncalibrated"** whenever the estimate has not passed the calibration check (11.2).
3. **In-game highlights.** Markers drawn over the game screen at the position of the recommended element: skill button, target (hero rank 1-4 or enemy rank 1-4), move destination, dungeon room/hallway on the map, inventory item, or town building/action. Highlights are anchored to screen positions from the layout map (11.4), follow the game window, and disappear when the screen changes or the recognition is unsure (unknown position -> no highlight, never a guessed one).
4. **Status line.** Mode (advice / single-step / auto-play / stopped) and the reason for the last safety stop.

### 11.2 What "win probability" means in DD1
DD1 has no single "win" like a Slay the Spire run, so the HUD shows the scope next to every number.

| Scope | Definition | Outcomes | Shown when |
|---|---|---|---|
| **Fight** | Probability that the current battle ends in **victory** (all enemies dead or fled) under the current policy. Companion number: probability that no hero dies in this fight (being at Death's Door is not a death) | victory / retreat / party wiped; plus "any hero death" | in combat |
| **Expedition** | Probability distribution over how the current expedition ends under the current policy | **complete** (quest goal met and party returns) / **retreat** (party returns without completing) / **wipe**; plus expected hero deaths | in the dungeon (and on the embark screen for the chosen party and quest) |
| **Campaign clear** | Probability of finishing the game (final Darkest Dungeon expedition completed) in the chosen difficulty mode from the current estate state | clear / not clear (within mode limits, e.g. Stygian week and death limits) | town screens; marked uncalibrated until there is real evidence, which will likely be for a long time; a progress proxy (bosses killed, roster levels) is shown next to it |

- **Model requirement.** The policy network has a **value head per scope** (fight first, expedition next, campaign last), trained on simulator outcomes with the definitions above as labels, and updated with real-game outcomes from logs. Before a value head exists for a scope, the readout shows "n/a" (or a rollout estimate from the simulator, labeled as such).
- **Calibration.** A scope's estimate counts as calibrated only after it is checked against real-game outcomes from logs (e.g. reliability bins and Brier score on held-out real fights/expeditions; the sample-size threshold is set in the `dd-sim`/`dd-train` design). Simulator-only agreement is not enough, because simulator fidelity is the ceiling. Until then the HUD shows the "uncalibrated" badge next to the number.
- Probabilities never drive safety: the ConfirmGate and safety stops apply regardless of how high the win probability is.

### 11.3 Graphics setups: display-mode abstraction and support matrix
Direct user requirement (via head, 2026-12-09): the tool must support many graphics setups (windowed, borderless windowed, fullscreen; resolutions and aspect ratios up to 4K). "Windowed only" is not the answer. What follows is the plan and an honest status; almost every cell still needs an experiment on real hardware.

**Key principle: what depends on graphics settings and what does not.**
- **State read from saves does not depend on graphics settings at all** (display mode, resolution, aspect ratio, DPI, monitor). So **advice from save state works in every graphics setup**, shown in the companion HUD window if the overlay cannot be drawn. Its coverage is whatever the saves contain: town, roster, embark and expedition state always; battle state only as far as the save-timing experiment shows the saves are fresh enough (section 3).
- **Only three things need capture, overlay and coordinates**: (1) the in-game highlights, (2) screen-type recognition and any screen-only values, (3) auto-play input. These degrade per display mode as in the matrix below; advice never disappears because of them.

**Display-mode abstraction.** `dd-vision` exposes a `DisplaySetup` detected at start and on every window/monitor change: game window handle, client rectangle in physical pixels, monitor (handle, resolution, DPI scale, position in the virtual desktop), detected mode (windowed / borderless / exclusive fullscreen / unknown), aspect-ratio class (4:3, 16:9, 16:10, 21:9, other) and the game's UI scale if the game has one [unverified whether DD1 has a UI-scale option]. For each setup it picks a **capture method**, an **overlay method** and an **input method** from the matrix, and reports which features are available (save advice / screen recognition / highlights / auto-play). Mode detection heuristic [inferred]: window style without caption and client rect equal to the monitor rect -> borderless or fullscreen; exclusive fullscreen is distinguished by the experiment results below (e.g. whether desktop composition still shows our topmost window).

**Support matrix by display mode** (status: confirmed / unconfirmed / needs experiment; nothing is confirmed for DD1 yet):

| Display mode | Capture method (in order of preference) | Overlay method | Input method | Status | Fallback |
|---|---|---|---|---|---|
| Windowed | WGC per-window (`CreateForWindow`, Windows 10 1903+) [API confirmed]; DXGI desktop duplication cropped to the window | Win32 layered click-through topmost window aligned to the client rect | SendInput, coordinates mapped from client rect to virtual-desktop absolute | API facts confirmed; **with DD1: needs experiment** (E5a, E6) | companion HUD window |
| Borderless windowed | same as windowed | same as windowed | same as windowed | **needs experiment** (E5a, E6); expected to behave like windowed [inferred] | companion HUD window |
| Exclusive fullscreen | WGC per-window or per-monitor, then DXGI duplication | layered topmost window; **whether it is shown over DD1's fullscreen is unconfirmed**. Many Windows 10/11 games in "fullscreen" actually run with fullscreen optimizations and accept overlays, true exclusive mode may hide them or drop the game out of fullscreen [inferred] | SendInput; coordinate mapping when the game changes the display resolution **unconfirmed** | **unconfirmed; needs experiment** (E5b). Whether DD1's "fullscreen" is exclusive at all is unconfirmed | (1) companion HUD window on a second monitor, or side-by-side on one monitor (no highlights); (2) save-only advice without any capture; (3) borderless recommendation with the setup helper below |

**Other axes** (apply to every display mode above):

| Axis | Values to support | Plan | Status |
|---|---|---|---|
| Resolution | from 1280x720 (or the game's minimum) up to 3840x2160 (4K) and above | normalized anchors (11.4); recognition multi-scale; HUD drawn at the monitor's DPI so text stays readable at 4K | **needs experiment** (E5c); capture cost at 4K (frame size) to be measured; downscale before recognition |
| Aspect ratio | 4:3, 16:9, 16:10, 21:9 (and others reported by users) | one anchor set per aspect-ratio class and UI scale; how DD1 lays out its UI at non-16:9 (stretch, letterbox/pillarbox, or extended view) is **unconfirmed** | **needs experiment** (E5d) |
| DPI scaling | 100%, 125%, 150%, 175%, 200% | the tool is per-monitor DPI aware (v2); all coordinates in physical pixels; whether DD1 itself is DPI aware (affects its client-rect size) is **unconfirmed** | **needs experiment** (E5e) |
| Multi-monitor | game on primary or secondary monitor; mixed DPI between monitors; negative virtual-desktop coordinates | overlay placed on the game's monitor; companion window allowed on another monitor; SendInput absolute coordinates use the virtual desktop (`MOUSEEVENTF_VIRTUALDESK`) | **needs experiment** (E5f) |
| Window moved/resized while running | any | `DisplaySetup` re-detected on window events; highlights and auto-play pause until the layout check passes again | **needs experiment** (E5a) |

**Fallbacks and helpers.**
- **Companion HUD window**: a normal window with the ranked-action box and the readouts (no in-game highlights). Placed on a second monitor, or side-by-side with a windowed game on one monitor. Always available, in every display mode.
- **Save-only advice**: if no capture method works, the tool still advises from save state in the companion window, clearly marked "no screen recognition: highlights and auto-play off".
- **Borderless recommendation with a one-click helper in setup**: the setup screen detects the current mode and, if it is not windowed/borderless, shows the exact in-game steps to switch (wording from the i18n catalog; the game's own option names are [unverified]). The tool does **not** edit the game's settings files (read-only rule, U11). An optional "make borderless" button that restyles the running game window through Win32 (remove caption/border, fit to monitor; nothing written to disk, undone when the tool exits) is a proposal only: it changes another program's window, so it needs an experiment (E5g) and user confirmation before it is built.
- Auto-play is enabled only in setups whose row has passed its experiment; other setups get advice only.

**Overlay rules in every setup.**
- **Click-through and cursor-neutral.** The overlay window is layered, transparent to input, topmost and non-activating (ADR 4.3). It never takes focus, never moves, hides, clips or captures the real cursor, and never intercepts clicks meant for the game. Settings open from the tray icon or hotkey as a normal window, not inside the click-through overlay.
- **Excluded from our own capture**, so highlights do not confuse recognition (ADR 4.3, verify in E5a).

### 11.4 Resolution-independent coordinates and recognition
- **UI element position map.** At least: hero ranks 1-4 and enemy ranks 1-4 (combat), skill buttons, move/pass buttons, the dungeon map and its rooms/hallways, inventory slots, town buildings and their main buttons, popups. The Actuator uses the same map, so highlights and clicks point at the same place.
- **Normalized anchors.** Positions are stored as normalized coordinates (0..1) relative to a reference frame inside the game client area, **one anchor set per aspect-ratio class and per game UI scale**, never as pixels. The reference frame accounts for letterbox/pillarbox bars if the game uses them (E5d). Pixel coordinates are computed at run time from the current `DisplaySetup`.
- **First-run calibration.** On first run, and whenever the resolution, aspect ratio, DPI or monitor changes, the tool finds a few fixed anchor elements (e.g. frame corners, fixed HUD parts of the game) to fit scale and offset, and checks the fit against more elements. Results are cached per setup in the tool's config folder. If the check fails, highlights and auto-play stay off (advice from saves continues) until recalibration passes.
- **Multi-scale recognition, never pixel-exact.** Classifiers and the template fallback (ADR 2.4) work on a normalized, downscaled image and search over a range of scales around the calibrated one; matches use tolerant similarity thresholds, not exact pixels. Recognition must give the same result at 720p and 4K for the same game state (a test requirement, 11.5).
- **DPI.** Everything is computed in the game window's physical pixels; the tool is per-monitor DPI aware.

### 11.5 Test matrix (graphics setups)
Automated tests (no game needed): coordinate mapping and anchor math for every row below with synthetic `DisplaySetup`s; recognition on recorded screenshots rescaled to each resolution/aspect; overlay placement math for multi-monitor and negative coordinates.

Manual tests on real hardware (experiments E5a-E5g in the roadmap; setups the user cannot test stay "unconfirmed" and the README asks for reports):

| # | Display mode | Resolution / aspect | DPI | Monitors | Checks |
|---|---|---|---|---|---|
| T1 | windowed | 1280x720, 16:9 | 100% | 1 | capture, overlay shown and click-through, overlay excluded from capture, SendInput, highlight alignment |
| T2 | borderless | 1920x1080, 16:9 | 100% | 1 | same as T1 |
| T3 | (exclusive) fullscreen | 1920x1080, 16:9 | 100% | 1 | does capture work, is the overlay shown, does the game leave fullscreen, input coordinates |
| T4 | borderless | 2560x1440, 16:9 | 125% / 150% | 1 | DPI handling, HUD readability, alignment |
| T5 | borderless or fullscreen | 3840x2160 (4K), 16:9 | 150% / 200% | 1 | capture cost, recognition at 4K, alignment |
| T6 | borderless | 1920x1200, 16:10 | 100% | 1 | game layout at 16:10, anchor set |
| T7 | windowed | 1024x768 or 1600x1200, 4:3 | 100% | 1 | game layout at 4:3, anchor set |
| T8 | borderless | 3440x1440 or 2560x1080, 21:9 | 100% | 1 | game layout at 21:9 (stretch/pillarbox/extended), anchor set |
| T9 | borderless | any | mixed (e.g. 100% + 150%) | 2, game on secondary | overlay on the right monitor, input with virtual-desktop coordinates |
| T10 | fullscreen | any | any | 2 | companion window on the other monitor while the game is fullscreen |
| T11 | any | change resolution / move window while running | any | any | pause, recalibration, resume |

### 11.6 Hotkeys (proposed, configurable; D-039 pending user)
spire-advisor uses F9/F10/F11 [per head's description]. We choose our own set that avoids F-keys the game might use and avoids the emergency-stop keys. Updated 2026-12-10 after the HUD QA review (M-8, `docs/reviews/2026-12-10-hud-review.md` 3); details and sources in `docs/design/dd-hud.md` 6.

| Action | Proposed key |
|---|---|
| HUD on/off | `Ctrl+Shift+H` |
| Assist mode cycle: Advice -> Single step -> Auto-play -> Advice (never skips single step; entering auto-play needs Confirm) | `Ctrl+Shift+A` |
| Confirm (ConfirmGate / single-step confirm; the only key that ever causes input) | `Ctrl+Shift+Enter` |
| Settings menu | `Ctrl+Shift+K` (also from the tray icon) |
| Move overlay panel | `Ctrl+Shift+P` |
| **Emergency stop** | `Pause/Break` with any modifiers held, `Ctrl+Break`, or `Ctrl+Shift+Backspace` (laptops) |

Rules: `Ctrl+Shift+S` and `Ctrl+Shift+O` are not used (AMD Software defaults: save instant replay, performance overlay); there is no "run the top action once" key, so no single mistyped chord can act; all non-stop keys are registered only while DD1 is the foreground window, so they never swallow the chord in other apps; emergency stop keys are always registered, never reassignable to another action and always work, even while the HUD is off; if any stop or Confirm chord fails to register, single step and auto-play stay disabled and the HUD says why; turning auto-play on always starts in single-step mode unless the user changed that in settings; all key labels and menu text go through the i18n catalog. E6 checks the set against DD1 and common overlay/recorder defaults (AMD, NVIDIA, Xbox Game Bar, Steam, Discord, OBS) on the user's PC.
