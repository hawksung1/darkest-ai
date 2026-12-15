# Out-of-combat planner design: town, prep, dungeon walk, camp, campaign (v0 proposal)

Date: 2026-12-13. Status: **design; S0 type skeleton of `dd-plan` exists (see "Status" below), no planning logic**. Trigger: user instruction of 2026-12-13: the AI must clear Darkest Dungeon 1 on its own (hardest difficulty, all story DLCs, Butcher's Circus excluded; D-057), so it must also play town, expedition preparation, dungeon walking (map, rooms, corridors, curios, traps, obstacles, light), popups and camping, not only combat. Proposed as D-072 in `docs/decision-log.md`.
Reads and builds on: `docs/research/rules-coverage.md` (backlog items 4, 5, 6, 9, 10, 11, 14, 15), `docs/design.md` (sections 3, 4, 6, 7, 11), `docs/design/dd-hud.md`, `docs/design/hud-scoring.md` (D-068, D-070, D-071), `docs/research/modular-ai-architecture.md` (D-053), `docs/design/dd-sim.md`.
Tags: **[user]** stated by the user; **[verified]** checked in the repo on this date (code or doc read, nothing run on the user's PC); **[design]** our proposal, needs review; **[unverified]** unknown, to be measured or looked up. Every weight, size and budget is a placeholder. Nothing here was run on the user's PC, and no game file is in the repo.

## 1. Summary of the proposal
1. **New crate `dd-plan`** holds the out-of-combat world model, the expedition and campaign simulators, and the five planner modules (`town`, `prep`, `dungeon`, `camp`, `campaign`). `dd-sim` stays the combat simulator, `dd-brain` keeps the combat Brain and the deterministic `router`. Reasons in section 2.
2. One shared world schema (`WorldView`, stable internal IDs, `Option` fields) and one scoring function: the percent on every ranked action and every click comes from the same paired-rollout bootstrap as combat (`hud-scoring.md` section 4), so advice mode and auto-play show identical numbers (D-070).
3. Expedition and campaign outcomes are estimated by **two-fidelity simulation**: fights inside an expedition are drawn from a *fight kernel* (outcome tables produced offline by `dd-sim` rollouts), not re-simulated turn by turn; the campaign is a weekly loop over expedition kernels. Definitions of the two headline probabilities are in section 6.
4. Screen reading must grow: a screen taxonomy, town and prep screen probes, the dungeon map, and popup kinds (section 7). Until a screen has a verified anchor set and a percent, the actuator has nothing it may click there (fail closed, D-070).
5. Delivery S0..S5 follows D-053 numbering (section 8); the work splits into tracks with disjoint files so separate agents can build in parallel (section 8.2).

## 2. Where it lives: new crate `dd-plan` (recommended)
Options: (A) put it in `dd-sim` as a dungeon/town layer; (B) new crate `dd-plan`; (C) submodules of `dd-brain` (what `modular-ai-architecture.md` 4.1 said "first").

| Criterion | A: `dd-sim` | B: `dd-plan` (recommended) | C: `dd-brain` only |
|---|---|---|---|
| State shape | `dd-sim` is a `Copy`, fixed-size, zero-allocation battle state, "bit-identical, memcpy-clonable" [verified dd-sim 1, 2]. Roster, map graph, inventory, week clock are variable-size and heap-based | Free to use `Vec`/maps and its own determinism contract (same seed, same result), without touching the combat hot path | Same freedom, but mixes models with the policy code |
| Fidelity policy | Strict: unmodelled mechanics make a scenario *unsupported* [verified D-031]. Town/curio/camp rules are mostly unmodelled at first, so strict mode would reject almost everything | Own fidelity ledger per module and its own strictness switches; the combat strictness stays untouched | Same as B |
| File conflicts | `sim.rs` 1451 lines and `content.rs` 2301 lines [verified] are the hot files of the combat work (S1, items D-071, affliction act-outs); a second team there means merge pain | Disjoint files; combat and planner proceed in parallel | `dd-brain` also holds the combat model/trainer interface; planner work would collide with S1 |
| Dependencies | `dd-sim` depends on `dd-core` + `dd-data` [verified]; fine | `dd-plan` -> `dd-core`, `dd-data`, `dd-sim` (as the fight oracle); no new third-party crates (graph search written in-house, ADR 0001 1.1 reuse check not needed) | `dd-brain` -> `dd-sim`, `dd-core` |
| Build/test cost | Every planner change recompiles and retests the sim | Only `dd-plan` and dependents | Same as B for tests, worse for train binaries (`dd-train` depends on `dd-brain`) |
| Reuse of combat | Direct | Through a narrow trait (below), so a learned combat policy can be swapped in without `dd-plan` knowing | Direct |

**Dependency direction** [design]:
```
dd-core  <-  dd-data  <-  dd-sim  <-  dd-plan  <-  dd-brain (router + combat)  <-  dd-app
                 ^                                                 ^
              dd-save (views only, no dd-plan dependency)       dd-ui (clickables, anchors, HUD)
```
- `dd-plan` does **not** depend on `dd-save`. It consumes a `WorldView` made of plain types; `dd-app` (new file `plan_live.rs`) converts save views and screen readings into `WorldView`. This keeps the read-only save code out of the planner and lets tests build worlds synthetically (as `dd-sim/src/synthetic.rs` does for fights) without any save.
- `dd-plan` does **not** depend on `dd-brain`. The combat policy used inside fight-kernel generation and in decision-time rollouts enters through a trait defined in `dd-plan`: `FightPolicy` (`fn choose(&self, &BattleState) -> Action`), implemented by `dd-brain` (rule Brain, later the MLP). `dd-plan` ships a trivial default (first legal action) only for tests.
- The `router` stays in `dd-brain` (D-053: deterministic, owns the single `enforce_legal` exit). It gains a dependency on `dd-plan` and calls its modules.
- This **amends D-053's location sentence** ("submodules of dd-brain first, crates only if compile times demand it"): the *models* (world, simulators, planner modules) go to `dd-plan` from the start, because they are not Brain code and have different state, fidelity and ownership. Module names, the router, the value currency and the S0..S5 order of D-053 are unchanged. Camping, which D-053 folds into `dungeon`, is split into its own module `camp` because it has its own screens, action kinds and sub-simulation (section 5.4); it is still called from the dungeon phase.
- A **pure shared function** `rank_by_paired_utilities` (bootstrap of `hud-scoring.md` 4: per-rollout utilities in, `P(a)` out, sums to 1, largest-remainder rounding helper) goes into `dd-core` (new file `score.rs`, no dependencies). Combat (`dd-app/advice.rs`), the planner and the HUD all call it, so there is one implementation of "percent".

## 3. Architecture inside `dd-plan` [design]

### 3.1 World schema
`WorldView` (read-only snapshot, every field `Option` when not read, rule 3): `calendar` (week, mode, hero-death count, limits), `wallet` (gold, heirloom kinds), `roster` (heroes: guid, class, level/resolve, HP, stress, quirks, diseases, trinkets, combat and camping skills, weapon/armour rank, status such as in treatment), `town` (purchased upgrades, building slot occupancy, recruits on offer, trinket stock, quests on offer), `stash` (trinkets, items), `raid` (dungeon, quest id, length, difficulty, goals and their progress, party guids, inventory, torch, position), `map` (rooms, hallways, doors, tiles with decoded kind/knowledge/content/trap), `camp` (phase, skill points), `screen` (taxonomy value of section 7.1, popup kind, confidence), `provenance` per field (save / screen / memory / data, timestamp, state version). Fields come from different sources at different ages; the planner never merges a disagreement silently: disagreement or staleness gives `None` for the contested field and the module answers "n/a" for decisions that need it (design.md 3).

### 3.2 Module contract
Same shape as D-053 `Module::rank`, extended for click flow:
`rank(&mut self, ctx: &Context, world: &WorldView, legal: &[LegalAction]) -> ModuleOutput`.
`ModuleOutput` = ranked actions with `P` (sum 1), a `ScopedValue` (scope expedition or campaign, estimate, calibrated flag), `source` (`Rule`/`Search`/`Sim`/`Model`), reason keys (i18n), per-term utilities for the log, latency.

**Plans and click sequences.** Most out-of-combat intents take several clicks (open a building, pick a hero, pick a slot, confirm). The planner therefore ranks **tasks** (e.g. "hero G to Abbey prayer slot 2"), each compiled to a short **click plan** (`ClickPlan`: ordered clickable ids with preconditions on the recognized screen). The percent of the *next click* is the sum of `P` over all tasks whose next click it is (same rule as step A in `hud-scoring.md` 4 step 7: actions sharing a clickable add up). Each later click gets its number from the renormalized tasks that are still alive on the new screen. The click plan is data, checked by `enforce_legal`; a click whose screen precondition is false is not sent.

### 3.3 New and changed `dd-core` types [design]
- `Phase` stays `Town | Dungeon | Combat` (kept for existing code) and gains a separate `Screen` enum (section 7.1); `Observation` gets `screen: Option<Screen>`. Touching `Observation` is a breaking change for `dd-brain`, `dd-sim` and `dd-app` tests: it is **S0 task T0-a** done once, before parallel work starts.
- New `ActionKind`s (the enum is `#[non_exhaustive]` and `is_irreversible` is exhaustive on purpose [verified `crates/dd-core/src/action.rs`], so each must be classified when added):

| New kind | Meaning | Irreversible (ConfirmGate floor) |
|---|---|---|
| `navigate` | open or leave a screen, select a tab or building (pure UI) | no |
| `choose_quest` | pick a quest on the embark map | no (until `embark`) |
| `set_party` | put a hero in a party slot or rank | no |
| `equip` | equip or unequip a trinket | no |
| `provision` | buy or sell supplies on the provisioning screen | yes once the money is spent (floor: confirm above a per-session cap, `design.md` 7 resource limits) |
| `meal` | choose the camp meal tier | yes (conservative: consumes food; D-079) |
| `end_camp` | finish camping | yes (unused camp points are lost; D-079) |
| `treat` | start a building treatment (Abbey, Tavern, Sanitarium) | yes (spends gold, uses the slot) |

  Existing kinds reused: `walk`, `interact`, `use_item`, `camp`, `camp_skill`, `abandon`, `retreat`, `discard_item`, `enter_boss`, `embark`, `recruit`, `dismiss_hero`, `spend`, `upgrade`, `sell_item`, `dialog_choice` (popups).
- `Action.params` conventions per kind are listed in section 5 and become the schema test of S0.

### 3.4 Two-fidelity simulation (what makes the percents computable)
| Level | What it simulates | Built from | Speed target |
|---|---|---|---|
| **Fight kernel** | An encounter's outcome for a party: per hero HP lost fraction, stress gained, death/Death's Door flags, afflictions/virtues triggered, rounds, items consumed, loot | Offline: `dd-train`-side batch of `dd-sim` rollouts over (encounter id, party features, light band, mode) with the current combat policy; stored as tables (format and shipping question: section 10) | microseconds per lookup |
| **Expedition sim** (`dd_plan::exped`) | A run through a dungeon map: movement and light cost, torch/food/firewood use, traps, obstacles, curios, encounters (fight kernel), camps, retreat decisions, boss; carry-over of HP, stress, quirks, diseases | Dungeon data (`dungeons/*.mash`, curios, traps, loot) through `dd-data`, rules from `rules.json` | thousands of rollouts per second per core [unverified] |
| **Campaign sim** (`dd_plan::campaign`) | A week loop: town actions, roster change, quest choice, an expedition drawn from an *expedition kernel* (outcome distribution per quest type, dungeon, party strength band), boss progress, clocks (week, hero deaths) | Town and economy data, expedition-sim outputs | thousands of campaigns per second [unverified] |

Combat inside an expedition is therefore not re-simulated per turn; a rare "important" fight (boss, low-HP party) may fall back to real `dd-sim` rollouts through `FightPolicy` (anytime, budgeted). **Fidelity ledger per module**, same style as `dd-sim.md` 11: every mechanic is `modelled`, `approximated` (named switch), or `unsupported` (the decision that depends on it returns "n/a" and is counted), never silently guessed.

## 4. Inputs: what comes from where
Sources: **save** (read-only views of `dd-save`; a spare slot only, rule 1), **data** (install files through `dd-data`), **screen** (`dd-app/screen.rs` probes), **memory** (read-only reader of D-059, spare slots, same fallback order). Known timing from the save experiment [verified `docs/research/save-timing-experiment.md`, tutorial run only]: saves are written in clusters at room and doorway boundaries and battle starts and ends, **not per hallway step**, and not while a popup is open; camping and town screens are **not measured**. So position inside a hallway and anything between boundaries must come from screen or memory, or be marked unknown.

| Input | Save | Data | Screen | Memory | Notes |
|---|---|---|---|---|---|
| Roster: class, HP, stress, quirks, diseases, trinkets, skills, weapon/armour rank, status | `persist.roster` `RosterView`/`HeroView` [verified] | class tables, quirk/trait tables [verified dd-data], trinkets (not loaded yet) | hero portraits and HP/stress bars on the party and hero screens | maybe | Resolve level and exact stress thresholds: `resolve_xp` exists [verified]; level mapping [unverified] |
| Wallet, stash trinkets | `persist.estate` `EstateView` (`gold()`, `trinket_ids()`) [verified] | prices (`campaign/`, not loaded) | gold/heirloom counters | maybe | |
| Purchased upgrades | `persist.upgrades` `UpgradesView` (`is_purchased`) [verified; tree ids are hashed values, name list needed] | upgrade tree, costs (`campaign/town`, not loaded) | building screens show costs | | |
| Calendar: week, hero deaths, mode | `persist.game` [verified file exists; week/death-count field names unverified], `campaign_log` [file seen, content unverified] | mode files (`modes/new_game_plus`) [verified loader reads only the HP modifier] | calendar widget in town [unverified] | | Needed for Stygian clocks (D-057: week 86, 12 deaths) |
| Quests on offer, building slots in use, recruits on offer, trinket stock, town events | `persist.quest`, `persist.town`, `persist.town_event` [files seen in docs, contents unverified] | quest generation tables, event tables | the visible lists (this is the reliable path until the save fields are decoded) | | Town screens write timing unmeasured |
| Dungeon, quest id/length/difficulty, goals | `persist.raid` `RaidView` (`dungeon`, `quest_id`, `length`, `goal_ids`) [verified] | quest goal tables | quest banner | | |
| Torch level | `raid.torchlight()` [verified], lags | `rules.json` `darkness.range_table` [verified read, band meanings unverified] | torch widget probe (to build) | likely best live source [unverified] | Combat already reads a start torch from save |
| Inventory (food, torches, shovels, keys, holy water ...) | `raid.inventory()` [verified] | item tables | inventory slot probes (slots 5-16 `verified: false` in the registry) | | Slot count 16 [unverified] |
| Map: rooms, hallways, doors, tiles, party position | `persist.map` `MapView` (layout static part and dynamic `areas`; `kind`/`knowledge`/`content`/`trap` numbers **undocumented**) [verified]; raid `in_area`, `area_tile`, `last_room_id`, `in_doorway` [verified] | `dungeons/<d>/*.mash.darkest` (not loaded: `SKIP_DIRS`) | minimap/map panel probe (to build); room icons | likely for live position [unverified] | Decoding the map numbers is T0-d, the first blocker of the dungeon module |
| Curio and trap definitions, outcomes, item interaction table | none | `curios/`, traps, loot (not loaded) | the curio popup | | Wiki page for traps failed to fetch (rules-coverage 1) |
| Camp state: phase, skill points, camping skills of heroes | `raid.camp()` (`phase`, `camping_skill_points`) [verified], `HeroView::camping_skills()` [verified] | class camping skills (not read by `dd-data`), `rules.json` `meals_table` [verified parsed] | camp screen | | |
| Current screen and popup kind | none (the save has no UI state) | | **screen only** (section 7) | | |

**Rule for disagreement:** the screen type is the gate (design.md 3): if the screen is unrecognized or disagrees with the save's phase, the router returns no advice and the actuator has nothing to click.

## 5. Modules: state, action space, clickables, ranking
All clickable positions below are **names to be measured** on the 1280x720 16:9 client; they enter `dd-ui` `clickables` with `verified: false` and are never drawn or clicked until a play-test confirms them (existing rule, dd-hud 5.1). Registry additions live in a new directory `crates/dd-ui/src/clickables/` split per screen group (section 8.2). The existing registry has combat, dungeon inventory/trinkets/map panel and a popup close/continue set [verified `clickables.rs`; PR #42 adds more].

### 5.1 `town` (S4)
- **Screens:** hamlet overview; Abbey, Tavern, Sanitarium, Blacksmith, Guild, Nomad Wagon, Stage Coach, Survivalist (camping skills), Graveyard, hero detail (skills, equipment, trinkets, quirks, dismiss), heirloom exchange, town event popups. DLC adds district buildings [unverified list] (rules-coverage 2.7).
- **Action space:** `navigate{screen}`; `treat{building, hero, activity, slot}` (stress and disease relief, quirk removal/lock); `upgrade{building, node}` (building upgrades with heirlooms); `spend{kind: weapon|armour|skill, hero, level}`; `recruit{offer_index}`; `dismiss_hero{hero}`; `equip`; `sell_item`; `set_party` is owned by `prep`.
- **Clickables:** hamlet building hotspots (10-12), building screen slot buttons and hero pickers, upgrade tree nodes, buy/confirm/close buttons, roster list rows and scroll, trinket stash grid, recruit cards. All `verified: false` today; none exist in the registry except what PR #42 adds for popups.
- **State needed:** roster, wallet, upgrades, building slots, recruits, trinket stock (save partly; screen lists for the rest), calendar, `campaign` plan (risk profile, target level band).
- **Ranking:** utility scoring over data-driven costs and effects (value of stress relief per hero given their next expedition, quirk value, upgrade value), gold/heirloom allocation as a small knapsack with priority classes, then **percent by the campaign sim** (section 6.2): rollouts of the next N weeks from the state after each candidate task. Rules first (S4a), rollout evaluation second (S4b). Backlog items 14, 15.

### 5.2 `prep` (embark) (S2)
- **Screens:** quest selection (embark map), party selection and formation, trinket equip, provisioning shop, embark confirm.
- **Action space:** `choose_quest{quest_id}`; `set_party{hero, slot}` (rank order matters); `equip{hero, trinket}`; `provision{item, count}`; `embark`.
- **Clickables:** quest cards on the map, roster cards, 4 party slots, rank-swap, trinket slots (2 per hero), shop item +/- buttons, total/gold readout (read, not click), embark button; back.
- **State needed:** quests on offer, roster with statuses, estate trinkets, wallet, inventory, mode.
- **Ranking:** enumerate (quest x party x order) after filtering (level bracket per quest, heroes in treatment, rank-usable skills); score each by **expedition-sim rollouts against the dungeon's monster pool** using the fight kernel (section 3.4), plus rule terms (stress, quirks, diseases); provisions by rules (food and torches by expedition length and quest type, firewood, shovel/key/holy water by the dungeon's curio tables) validated by the expedition sim (under-provisioning is the common loss mode, rules-coverage 4 item 11). Percent via the paired-rollout bootstrap; one decision is one *plan* (quest+party+provisions) whose clicks are ranked by the sum rule of 3.2.

### 5.3 `dungeon` (S3)
- **Screens:** dungeon map panel, hallway (tiles with curios, traps, obstacles, doors), room, doorway; curio, loot, trap, obstacle, level-up, quirk and result popups (popup detection and dismiss are PR #42 [verified in progress]; decisions inside popups belong here).
- **Action space:** `walk{target: room_id | hallway_dir}`; `interact{object, with: hand|item}` (curio, door, trap disarm, obstacle: shovel or by hand); `use_item{item, target}` (torch, food, antivenom, holy water, shovel, key, herbs, bandages) [D-071 puts combat item use in `combat`; out-of-combat uses are here]; `move` (formation swap, if allowed out of combat [unverified]); `camp`; `retreat`/`abandon`; `enter_boss`; `discard_item`; `dialog_choice`.
- **Clickables:** map-panel room icons, hallway forward/back, curio and obstacle objects in the hallway view, door, torch widget (read only), inventory slots 1-16 (existing, slots 5-16 unverified), party hero portraits (for item targets), retreat/abandon button (unverified), popup buttons.
- **State needed:** the full `map` + `raid` rows of section 4, party HP/stress/quirks/buffs, light band semantics (unverified), curio/trap tables, quest goals.
- **Ranking:** (a) **map graph search** with a cost model per tile and room (expected fight cost from the fight kernel, trap expected damage, torch loss per step, scouting information value); the goal is the quest objective (cleanse, explore a share, gather, activate, boss) with a retreat option; (b) **curio verdicts** from data tables (use item X / by hand / skip) by expected utility; (c) **retreat** decision from the expedition value `V_exp` (rollouts of the rest of the run: continue vs retreat vs camp). The percent of `walk` and `interact` is the bootstrap over expedition-sim rollouts that start with that action (paired seeds, hud-scoring 4). Backlog items 4, 5, 6, 10, 11.

### 5.4 `camp` (S3, with `dungeon`)
- **Screens:** the "make camp" prompt, camp screen (meal selection, skill bar, heroes), night ambush (a fight, then `combat`), camp end.
- **Action space:** `camp` (on the dungeon screen), `meal{tier: none|half|full|feast}`, `camp_skill{hero, skill, target}`, `end_camp`.
- **Clickables:** meal tier buttons, camp skill icons (up to 4 + shared), target heroes, skill-point readout (read), continue/end button.
- **State needed:** food count and firewood, camp points (12 or 14), per hero HP/stress/afflictions, camp skills (hero `.info` camp skills not yet read by `dd-data`), the dead-hero meal discount, the night-ambush chance, dungeon level and position.
- **Ranking:** whether to camp at all is a `dungeon` decision (value of camping now vs later vs never); inside the camp, a small exhaustive search (skills x targets within the point budget x meal tier, a few thousand combinations) scored by the expedition sim; then the same percent procedure. Backlog items 8, 9.

### 5.5 `campaign` (S4)
- **Not a screen:** it produces a `Plan` that constrains `town` and `prep`, never a click: target level band per week, roster size per band, boss order (incl. Darkest Dungeon timing), risk profile, a budget split of gold/heirlooms. `Plan` is data (rules and weights), logged with each decision.
- **State needed:** calendar and clocks, roster summary, boss flags (from quests completed; where stored is unverified), mode limits.
- **Ranking:** rule planner (behaviour-tree/utility) first; evaluated by the campaign sim A/B on paired seeds; learned only if that shows a gain (D-053). Its **output also feeds the campaign headline** (section 6.2).

### 5.6 Popups and navigation clicks
Popup detection and the "100 %" dismiss for single-legal-action popups are PR #42 [verified in progress]: a decision with exactly one legal action shows 100 %. Popups with real choices (curio: use item or not, quirk replacement, town event options) are routed to the owning module through the screen taxonomy. Pure navigation (open a building, back) is ranked as part of the task it serves (3.2); a navigation click with no live task behind it has no percent and is not clicked.

## 6. Percents and the two headline probabilities

### 6.1 Action percent
Unchanged meaning (D-068): P(this is the button to press now), sum over legal actions = 100 %, ranked by a utility that judges the whole expedition/campaign. For each module decision:
1. Candidate set `A` = legal tasks (after `enforce_legal`), capped by a candidate generator (e.g. top 40 parties) with the rest summed into "other".
2. For `k = 1..N` paired seeds, run the module's sim from the state after taking `a`, with the downstream policy fixed (combat via kernel, other modules via their rule policy), and record a utility `U_k(a)`.
3. `P(a)` by the shared bootstrap (`dd_core::score`, section 2). Same seeds in advice and auto-play modes, so numbers are identical.
4. Utility by scope: `dungeon`/`camp`/`prep`: `U = O - D - H - S - X + Lt` with the terms of hud-scoring 5 (outcome, deaths, HP, stress, afflictions, heart attacks) evaluated at the end of the **expedition**, plus resource cost `X` (supplies used), plus loot value `Lt` (gold/heirloom, trinkets) [design, weights are data in `PlanWeights`, placeholders]. `town`/`campaign`: `U` = campaign-sim value after the next `W` weeks (surviving heroes' strength, roster slots, resources, progress towards the final quest, clock slack).
5. **Before a module's sim exists** (rule phase): the percent is still computed by the same bootstrap, with the "rollouts" replaced by sampling the *uncertain parameters* of the rule model (unverified constants drawn from documented ranges). Such rows carry the source label `source-plan-rule` and the "uncalibrated" badge and are never mixed with sim-based rows in one decision. Where even that is impossible (an input is `None`), the decision is "n/a" and there is nothing to click.
6. **Single-option and forced decisions** show 100 % (existing convention).

### 6.2 Headline probabilities (answers hud-scoring open question 8 and "what is win")
| Headline | Definition [design] | Estimator | Until built |
|---|---|---|---|
| **P(clear expedition)** | Probability that the current expedition ends with the **quest goal met and the party back in the hamlet** (retreating after the goal is still a clear), under the current policies, from the current state. Outcomes tracked: `clear`, `retreat` (returned without the goal), `wipe` (all heroes dead). Companion log fields: P(clear with no hero death), expected deaths | Share of expedition-sim rollouts from the current state; Wilson 95 % interval like today's estimator [verified `WinEstimate::ci95`] | "n/a: no expedition simulation yet" |
| **P(clear campaign)** | Probability that the **final Darkest Dungeon quest is completed (Heart of Darkness defeated) before the mode's limits** from the current estate: Stygian week 86 and 12 hero deaths, Bloodmoon week 100 and 16 [D-057; numbers from the wiki, unverified in data] | Share of campaign-sim rollouts from the current state, fixed `Plan`; Wilson interval | "n/a: no campaign simulation yet" |

- Both stay **uncalibrated** until checked against real outcomes (design 11.2); a progress proxy (bosses killed, roster levels, week slack) may be shown separately, labelled as a proxy, never under the headline label (hud-scoring 6).
- The fight win estimate stays out of both headlines (hud-scoring 7).
- Whether "clear dungeon" should instead require no hero death is open question Q1 (section 10).

## 7. Screen reader additions (`dd-app/screen.rs`, `dd-ui`)
Today the reader knows `Combat`, `DungeonExplore`, `Unknown` (and `dd-ui` also names `Popup`, `Town`) with fixed-pixel probes for HP bars, the acting hero and the selected skill; no ML, no OCR [verified `screen.rs`, `clickables.rs`; PR #42 adds popup reading]. Recognition must not depend on localized text (design 10): layout, colours, icons and digits only.

### 7.1 Screen taxonomy (replaces `Context` and `ScreenContext` after S0)
`Screen = MainMenu | Hamlet | Building(kind) | HeroDetail | QuestSelect | PartySelect | Provision | DungeonMap | Hallway | Room | Doorway | Combat | CampPrompt | Camp | Popup(kind) | Loading | Unknown`. `Popup(kind)`: `Tip | Curio | Loot | Trap | LevelUp | Quirk | HeartAttack | Affliction | Result | TownEvent | Confirm | Other` [kinds unverified, to be listed from play]. `dd-core::Screen` is the type; `dd-ui::ScreenContext` becomes a view of it (kept as an alias during migration).

### 7.2 Probes to build (each: method, owner file, verification)
| Probe | Method | Verification |
|---|---|---|
| Screen type classifier | A small decision list over a few dozen fixed pixel probes per screen (frame borders, building art, tab colours, button shapes), then template matching on icons only where probes fail; confidence and reason logged; `Unknown` is the default | golden screenshots captured in play-tests, kept **outside** the repo; repo has synthetic image tests (`screen.rs` pattern [verified]) |
| Hamlet building hotspots | fixed anchors on the hamlet scene (camera is static [unverified]) | click or hover test on spare slot, then `verified: true` |
| Building screens: slot occupancy, hero rows, costs | digit reading by template (digits only, no text OCR) on gold/heirloom counters and slot costs; occupancy by icon/colour | compared against `persist.estate` and `persist.upgrades` after each action (ground truth) |
| Quest select | card positions fixed; quest length/difficulty from icon counts; quest identity from the save (`persist.quest`) when decoded, else unknown | compared against the save after embark (`raid.quest_id`) |
| Provision screen | item rows, count digits, total cost; compared against `raid.inventory()` after embark | same |
| Dungeon map panel | room icons and doors drawn as grid; party marker; unexplored/explored/hidden states by colour; fog | compare with `persist.map` rooms and `raid.in_area`/`last_room_id` at every save write (disagreement is logged, as in D-056) |
| Hallway view | tile objects (curio, trap, obstacle, door) by icon and position in the hallway strip; party progress along the hallway | compare with `map` tiles at doorway boundaries |
| Torch/light widget | arc fill or numeric digits | against `raid.torchlight()` |
| Camp screen | meal buttons, skill icons, points digits | against `raid.camp()` |
| Popup kinds | per kind: frame shape, button set, icon (PR #42 covers close/continue) | per kind a play-test sample |

**Memory source (D-059):** the reader can in principle provide live position, torch and gold without the save lag, but offsets are found by value scan against the save [verified `dd-memscan`]; that works only for values the save also holds. The planner takes `WorldView` fields with provenance and does not care which source filled them; **no module depends on memory being available** (automatic fallback, D-059).

## 8. Delivery plan S0..S5
Numbering follows D-053 (S0 router/schema, S1 combat, S2 prep, S3 dungeon (+camp), S4 town/campaign, S5 learned upgrades). Sizes use the rules-coverage scale: S under ~150 lines, M ~150-500, L ~500-1500, XL over 1500 (code plus tests, [unverified] rough). **Exit gates** are measured, not narrative.

| Stage | Content | Size | Exit gate |
|---|---|---|---|
| **S0** foundations | See tracks T0-a..T0-g below | L in total (7 small tracks) | `dd-plan` compiles with stub modules returning "n/a"; router passes `enforce_legal` single-exit test; `Screen`/`WorldView`/new `ActionKind`s exist with schema tests; map numbers decoded or explicitly open; data loaders typed for the dirs now in `SKIP_DIRS` |
| **S1** combat (D-053, outside this doc) | decision-time rollouts, the value currency (hud-scoring phase 1), item use (D-071), trinkets/affliction items from rules-coverage; **fight-kernel generator** (T1-k, new: offline batch over `dd-sim`) | XL (others own it) | paired-seed gain over the rule Brain (D-053); kernel tables exist for the level-1 dungeons |
| **S2** prep | `prep` module rules + expedition-sim v0 (movement-free: fights + provisions arithmetic) + screens QuestSelect/PartySelect/Provision probes + clickables | L | Advice on the embark screen with percents (rule or sim source labelled); agreement with the user's choices logged; `provision` ConfirmGate floor test |
| **S3** dungeon + camp | map decode, `exped` sim with torch/hunger/curios/traps/obstacles/camp, `dungeon` and `camp` modules, DungeonMap/Hallway/Camp probes, popup choices | XL | Paired-seed expedition success vs a rules-only baseline on the simulated level-1 dungeons; **first expedition played end-to-end in advice mode on a spare slot** with a badge before every click |
| **S4** town + campaign | `town` rules then rollouts, `campaign` planner and campaign sim, building probes | XL | Campaign A/B (deaths per N weeks, bosses killed, week slack) on paired seeds vs a rules-only town; **a full week loop played in a spare slot** |
| **S5** learned upgrades | expedition value net, distilled party scorer, ExIt combat, learned town weights, only where S1-S4 evals justify | L each | each replacement beats the rule/search version it replaces on paired seeds (D-053 gate) |

**Milestones** (user-visible, [design]): M1 after S2: the AI picks quest, party and supplies in a spare slot. M2 after S3: the AI plays one expedition from embark to return. M3 after S4: the AI runs a whole week loop repeatedly. M4 (S4 + S1 + DLC content): the AI plays a Stygian campaign start to finish in simulation first; real-game clear is a measured result, not a milestone promise.

### 8.1 S0 tracks (details)
| Track | Work | Size | Files (exclusive) |
|---|---|---|---|
| T0-a | `dd-core`: `Screen`, `Observation.screen`, new `ActionKind`s + `is_irreversible` classification + tests; `score.rs` (`rank_by_paired_utilities`) | M | `crates/dd-core/src/{state,action,score,lib}.rs` |
| T0-b | `dd-plan` skeleton: `Cargo.toml`, `WorldView`, `Module`, `ModuleOutput`, `ClickPlan`, `FightPolicy`, `PlanWeights`, five stub modules, workspace member, CI check that `dd-plan` has no `dd-brain`/`dd-save`/`dd-ui` dependency | M | `crates/dd-plan/**`, root `Cargo.toml` |
| T0-c | `dd-brain` `router` (dispatch on `Screen`, budgets, fallbacks, single `enforce_legal` exit), wrapping the current combat Brain | M | `crates/dd-brain/src/router.rs` (+ one `pub mod` line in `lib.rs`) |
| T0-d | `dd-save` map decode: meanings of `kind`/`knowledge`/`content`/`trap`, room/hallway/door/tile graph, `MapView` typed accessors; **needs saves from the user's spare slot** (user PC step, `dd1-save-inspection` skill) | L | `crates/dd-save/src/views/map.rs` (+ docs in `docs/research/`) |
| T0-e | `dd-data` loaders for `curios/`, `trinkets/`, `loot/`, `campaign/`, `dungeons/` (typed tables, per-file errors, `dd-data-check` coverage); first a module-stub commit removing the dirs from `SKIP_DIRS` | L (3 sub-tracks, below) | `crates/dd-data/src/{curios,trinkets,loot,campaign,dungeons}.rs`; one pre-commit by T0-e0 touches `lib.rs`/`loader.rs` |
| T0-f | `dd-app/plan_live.rs`: save views + screen reading -> `WorldView` with provenance; no behavioural hook yet | M | `crates/dd-app/src/plan_live.rs` (+ one `pub mod` line) |
| T0-g | Screen taxonomy in `dd-app/screen.rs` and `dd-ui/clickables`: split into directories (`screen/`, `clickables/`) **after PR #42 merges** (it edits both files, +327/+42 lines) | M | `crates/dd-app/src/screen/*`, `crates/dd-ui/src/clickables/*` |

### 8.2 What can run in parallel, and what cannot
Rule: **one agent owns each file; shared files get one "wiring" commit first, then tracks edit only their own files.** Parallel agents work in separate `git worktree`s (CLAUDE.md git workflow).

| Parallel group | Tracks | Why safe |
|---|---|---|
| Group 1, first (blocking, sequential) | T0-a (`dd-core` types), then T0-b (`dd-plan` skeleton), T0-e0 (`dd-data` stubs) | They create the files everyone else edits; small |
| Group 2, after Group 1 (parallel) | T0-c (router), T0-d (map decode, needs user saves), T0-e1/e2/e3 (curios, trinkets+loot, campaign+dungeons loaders), T0-f (`plan_live`), T0-g (after PR #42) | Disjoint files; each depends only on Group 1 types |
| S1 combat work | `dd-sim`, `dd-brain` combat, `dd-train` | Disjoint from `dd-plan`; the fight-kernel generator (T1-k) lives in `dd-train` as a new file and calls `dd-sim` |
| S2 tracks | `prep` module (`dd-plan/src/prep.rs`), provisioning rules (`dd-plan/src/provision.rs`), quest/party/provision probes (`dd-app/src/screen/prep.rs`), clickables (`dd-ui/src/clickables/prep.rs`), HUD labels (`crates/dd-ui/locales/*/plan.ftl`, new file per module to avoid `.ftl` merge conflicts), expedition sim v0 (`dd-plan/src/exped/*`) | disjoint files |
| S3 tracks | `exped` extension (curio/trap/obstacle/light/camp: `dd-plan/src/exped/{light,curio,trap,obstacle}.rs`), `dungeon` (`dungeon.rs`, `path.rs`), `camp` (`camp.rs`), probes (`screen/dungeon.rs`, `screen/camp.rs`), clickables | disjoint; `exped/mod.rs` is the single shared file, owned by one agent who merges the others' module registration |
| S4 tracks | `town` (`town.rs`, `economy.rs`), `campaign` (`campaign.rs`, `campaign_sim.rs`), probes (`screen/town.rs`), clickables (`clickables/town.rs`) | disjoint |
| **Not parallel** | edits to `dd-app/src/main.rs` (2075 lines) and `live.rs` (1404 lines) that hook the router in; `dd-ui/src/layout.rs` HUD changes; `docs/decision-log.md` and `HANDOFF.md` rows (docs-lead writes them after each batch) | one integrator per stage; hot files |

**Hiring** (CLAUDE.md criteria): implement tracks sonnet/medium; `dd-core`/safety-relevant kinds, ConfirmGate floors and `enforce_legal` for new kinds stay with the lead (not Codex); design review of the `Module` contract and the utility terms opus/high; QA review opus/high; Codex-eligible: unit tests for loaders and decoders (not for safety code), rustdoc, mechanical splits (T0-g) when they pass the break-even rule.

## 9. Test strategy
1. **Schema and legality (S0):** every new `ActionKind` is covered by `ActionKind::ALL`, `name`/`parse` round trip, and an `is_irreversible` classification test (existing exhaustive match forces it [verified]); `enforce_legal` rejects unknown kinds and params; the router has one exit and no bypass test; a screen with no module returns "n/a" and no clickable.
2. **Percent invariants (all stages):** the ten tests of `hud-scoring.md` 10 apply per module output: sum to 100, tie splitting, determinism across thread counts, monotonicity, badge/row consistency, advice and auto-play identical numbers, fail closed for unverified anchors, no actuator path on screens without percents.
3. **Click-plan tests:** each plan's clicks exist in the registry, are `verified` before they can be drawn, the next-click percent equals the sum over live tasks (property test), and a plan with a false screen precondition sends nothing.
4. **Data loaders:** parse the repo's synthetic fixtures; `dd-data-check` on the user's install is a user-PC step (read-only) whose result is recorded in `docs/research/`, never copied into the repo. Loader fuzz: truncated/garbled input gives per-file errors, no panic.
5. **Map decode (T0-d):** unit tests on redacted or synthetic map documents (the `dd-save` redaction tools exist [verified `redact.rs`]); a decoded graph must satisfy invariants (connected, door symmetry, party room exists); the numeric meanings are accepted only after matching values visible in the game (design 3 acceptance rule: "values visible in the game").
6. **Simulator fidelity:** a ledger per module (`modelled/approximated/unsupported`); oracle tests against recorded real expeditions from `advice.jsonl` logs (local only, not committed): predicted torch, food and HP per room against observed values; rule switches default to strict (unsupported = "n/a" and counted).
7. **Whole-run behaviour cases** (the weights are checked against these, not the reverse): hand-built states where a fight-local or greedy rule loses to the expedition-aware rule: skip a curio at low HP vs use holy water, camp now vs push on at torch 25, retreat with the goal done vs enter the boss at low stress, spend on a Sanitarium slot vs an upgrade, dismiss vs keep a hero with one bad quirk.
8. **Paired-seed A/B gates (S3, S4, S5):** expedition success and campaign metrics with Wilson intervals; a change merges only when the interval on the paired difference excludes zero in the right direction (D-053 gate).
9. **Calibration (later):** reliability bins and Brier score of P(clear expedition) against real recorded expeditions; until there are enough, the "uncalibrated" badge stays (design 11.2).
10. **Safety:** ConfirmGate floor for `treat`, `provision` above the cap, `dismiss_hero`, `sell_item`, `embark`, `enter_boss`, `abandon`; spare-slot and `profile_0` rules (rule 1) are actuator conditions tested in `dd_ui::control`, not in `dd-plan`; `dd-plan` has no I/O and no input API (CI grep guard keeps `SendInput` and the like out [verified `ci.yml`]).
11. **Performance:** latency budget per decision type measured on the user's machine class and logged in `advice.jsonl`; anytime search returns best-so-far at the budget; town decisions may use seconds (no real-time pressure), dungeon walk decisions share the 3 s goal [verified HANDOFF: not met today for combat].

## 10. Open questions [unverified]
1. **Definition of "clear expedition":** goal met and party back (proposed), or additionally no hero died? The campaign clear is the final quest before the mode clocks. User to confirm; changes only labels and utility weights.
2. **Percent meaning for non-combat decisions** is the bootstrap "probability of being best" proposed in hud-scoring; spire-advisor's own definition was never read (hud-scoring Q2). Same open item, not new.
3. **Fight-kernel tables:** generated offline and shipped as data files (size?), or built at start-up from the user's install with `dd-sim` (time? the shipped exe then needs the install data, which it has)? Kernel validity depends on the combat policy version; version-stamp them.
4. **Map numbers** (`kind`, `knowledge`, `content`, `trap`) have no documented meaning; needs spare-slot saves and in-game comparison (T0-d). Walking position between save writes is unknown from the save [verified timing]; is memory or screen reliable enough?
5. **Town and camp save write timing** is unmeasured (experiment covered the tutorial dungeon only). The planner assumes the screen is the authority there.
6. **Where the week counter, hero-death counter and boss progress live** in the save (`persist.game`, `persist.campaign_log`, `persist.quest`?) is not read yet.
7. **Light band semantics** (`darkness.range_table`), trap rules, curio outcome tables, camp class skills: no wiki source was read (rules-coverage 1); they must come from install data via the new loaders. Until then `dungeon` rows using them are "n/a".
8. **Building and screen inventory:** the DLC town districts, the exact embark flow (who sells provisions, where the quest map is), heirloom exchange: from memory only; to be listed from the install's `campaign/town` data and a play-test.
9. **Out-of-combat formation swap** (is `move` allowed in a hallway?), **scouting mechanics**, **inventory size** (16 slots?): unverified.
10. **Mode limits** (Stygian week 86, 12 deaths; Bloodmoon 100, 16) come from wiki text; confirm in `modes/` data.
11. **Expedition sim speed** (thousands per second per core) and the **latency budget** for dungeon decisions are goals, not measurements.
12. **Amendment of D-053's module location** (models in `dd-plan` from the start; camp split from dungeon): needs the user's or head's approval, recorded in the decision log (D-072 proposes it).
13. **PR #42 overlap:** popup decisions are split between PR #42 (detection and dismiss) and `dungeon`/`town` (choices inside popups); S0 track T0-g must wait for that merge. D-069 appears twice in open work (slot binding, popup PR); numbering should be fixed by the head.

## 11. Relation to existing docs
- Fills `rules-coverage.md` section 4: "need a decision on whether it lives in `dd-sim` or a new `dd-plan` crate (needs a design note first)": decided here as `dd-plan` (proposal).
- Extends `hud-scoring.md` section 6 (phase 2): defines the expedition and campaign estimators, answers its open question 8 (proposal), and keeps sections 4, 8a and 10 unchanged.
- Amends the location sentence of D-053 (`modular-ai-architecture.md` 4.1) and splits `camp` out of `dungeon`; the router, value currency and stage order stand.
- `design.md` 4 layers 2-5 and 6 (legal-action filter for town and dungeon actions) are implemented by sections 3 and 5 here; `design.md` 7 (ConfirmGate deny-list) gains the kinds of section 3.3.
- `dd-hud.md` 5.1 "dungeon and town buttons need a non-combat Brain": section 5 here defines the clickable names to measure.

## 12. Status
**S0, track T0-b (partial), branch `feature/dd-plan-s0`:** the crate `crates/dd-plan` exists as a typed skeleton. It depends on `dd-core`, `dd-data` and `dd-sim` only (a unit test checks the manifest). No I/O, no game files, no click path, no ranking.

| Piece | Where | State |
|---|---|---|
| Modules `town`, `prep`, `dungeon`, `camp`, `campaign` | `crates/dd-plan/src/*.rs` | stubs implementing `PlanModule`; each returns `Unresolved::MissingInput` / `MissingData` / `WrongPhase` for absent inputs, and `NotImplemented` when inputs are complete (never a guessed default, rule 3); S0 text: `town`, `camp` and `prep` rule phases have since merged (PRs #64, #68, #71) |
| `Unresolved`, `Resolved<T>` | `lib.rs` | the single "n/a" type; a caller shows no advice and sends no click |
| `WorldView` | `world.rs` | S0 subset of 3.1, every field `Option`; `dd-app` fills it later (T0-f) |
| `Task`, `ClickPlan`, `ClickStep`, `PlanDecision` | `decision.rs` | percent-of-best split: whole percents summing to exactly 100 (largest remainder, same rule as `dd-app` `scoring::largest_remainder`), best first, ties keep input order; `next_click_percents` = sum over live tasks (3.2) |
| `legalize` | `decision.rs` | passes every decision through `dd_core::enforce_legal` (action identity), renormalises the survivors to 100, `NoLegalAction` when none remain |
| Campaign clock | `campaign.rs` | `Mode::{Stygian, Bloodmoon}`, `Limits` (from the install's mode rules via `dd_sim::mode::ModeClocks`, or `wiki_unverified`: Stygian 86 weeks / 12 deaths, Bloodmoon 100 / 16), `Clock::status` |
| Predicates | `campaign.rs` | `expedition_outcome` / `is_clear_expedition` (goal met and party back; deaths do not disqualify, open question Q1), `campaign_outcome` / `is_clear_campaign` (final quest done with its own clock reading inside the limits) |

**T0-a done (D-079, `feature/core-screen-actionkinds`):** `dd-core` has `Screen`, `Observation.screen`, the eight new `ActionKind`s (irreversibility pinned by a test: `provision`, `meal`, `end_camp`, `treat` irreversible; none auto-eligible) and `score.rs` (`rank_by_paired_utilities`, `largest_remainder`, headline types); `dd-plan` uses the shared `largest_remainder`. The stubs still use plain `Action` kinds until their modules are written.

**Follow-ups from the independent security review of this change (not implemented; `docs/reviews/2026-12-14-core-screen-actionkinds-security.md`):** (1) `Screen` is `non_exhaustive`: the router must treat a wildcard arm and `Screen::Other` as "no action"; (2) `navigate` must never tag a click that is irreversible; (3) a per-kind `Action.params` schema test comes with the router; (4) `dd-app` `scoring.rs` should delegate to `dd_core::score`; (5) the `dd-plan` `legalize` zero-weight even-split fallback should become an `Unresolved` result.

**A2 (sprint 2, `feature/exped-sim-v0`):** expedition simulator v0 (`dd_plan::exped`, movement-free steps, fidelity ledger, n/a counters, deterministic batch runner), provisioning arithmetic with a paired-seed Wilson-based comparison, fight kernel table with version stamp (`dd_plan::kernel`) and its generator (`dd-train` `kernel_gen`). Details, tags and evidence: `docs/design/exped-sim.md`.

**A10 router and A9 `plan_live` (sprint 2, `feature/screen-router`):** `crates/dd-plan/src/router.rs` maps `Observation.screen` to its owner: `town`, `prep`, `dungeon_explore`, `camp` go to the matching planner module, `combat` to the combat Brain, `popup` to the existing popup gate (never a planner module), `campaign` is never a screen target; `None` (not read), `Other` and any future `Screen` variant (wildcard arm, `Screen` is `non_exhaustive`) answer `Unresolved` with "screen not read" and nothing is clicked (follow-up 1 of the security review). `dispatch` calls only the routed module, re-applies `legalize`, and refuses a decision with a task of another module or a click plan for another screen. `crates/dd-plan/src/plan_live.rs` is the pure conversion of what the live reader obtained (`LiveRead`, `PlanData`: plain `Option` structs defined in `dd-plan`, no save or file access) into `WorldView`, `TownInput` and `PrepInput`: `None` in gives `None` out, unusable values (NaN, negative, duplicate ids, an away hero for prep) are `None` and reported as unusable, never clamped; `UnreadReport` names every unread input (`UnreadField`, message key `plan-na-<name>`, English reason, source, consuming modules) so the HUD can say why a plan is "n/a". Neither file is wired into `dd-app` (no click path, advice-only; the proposed hook is in the PR). Reader gaps that keep fields `None` today: hero level (resolve-to-level mapping), hero status codes, week and death counters, quest and town lists, skill launch masks, upgrade ids (hashed). Message keys are not yet in the dd-ui catalogs. Follow-up 3 of the security review (per-kind `Action.params` schema test) is still open.

**A9 and A10 status: PARTIAL (review fixes applied on `feature/screen-router`).** Zone deviation: sprint-2 names `dd-app` `plan_live.rs` and `dd-brain` `router.rs`; both were built in `dd-plan` (`router.rs`, `plan_live.rs`) because `dd-plan` cannot depend on `dd-brain` (planner.md 2). Open criteria: A9 (1) there is no save or fixture path yet (`LiveRead` is filled by tests only); A9 (2) there is no per-read provenance (a value does not say which read it came from); A10 budgets are not implemented; A10 "one `enforce_legal` exit" holds only inside `dd-plan`, because `PlanModule::rank` is public and a caller can bypass `dispatch`. The router also checks module ownership against a per-module `ActionKind` allowlist (`router::allowed_kinds`), and an empty click plan passes its screen check vacuously (acceptable for advice).

**Not done in S0 (deliberately; the router and `plan_live` have since been done in sprint 2, partial, see the A9/A10 status above):** `FightPolicy`, `PlanWeights`, the router (T0-c), `plan_live` (T0-f), map decode (T0-d), data loaders (T0-e), the CI dependency check (the unit test covers the manifest only).

**Unverified items:** the limit numbers (wiki, open question 10); whether reaching or exceeding the limit fails (`Limits::fail_on_reaching`, named switch, default reaching, [unverified]); the per-module required inputs and data domains are placeholders chosen for the skeleton, not game rules; "clear expedition" ignoring hero deaths is the proposed definition (Q1).

**Live dungeon and town operations (`feature/live-dungeon-ops`, game-operation team; rule phase, no click path, not wired into `dd-app`).** Goal: every dungeon, camp, prep and town operation can be *decided* from live-shaped state, so the actuator (`dd-act`) has an action with a target id, a whole percent and a rule reason to execute; what cannot be read yet is refused with a named reason (rule 3), never defaulted.
- `dungeon.rs` is now a real module (`Dungeon::new(input, config)`; `Dungeon::default()` has no input and answers `MissingInput("dungeon_input")` after the unchanged world gate). One decision = one set of candidates whose percents sum to 100: `walk` (rank 1..=3 by remaining path cost; target = area key; route cost = `rev[n] + tiles(target)`, the first hallway counted once; the boss room is never a walk target or a route step for any quest string, it is entered only through `enter_boss`; `room=regular` marker only when party HP, the props here, the boss-room fact (`FinalRoom::Unread` is kept apart from `NoBossRoom` and withholds it) and the next area's trap flag are read and clear, and neither the party's room nor the next area is the boss room or beside it; also no retreat trigger is active and the triggers are decidable: an unread torch stack or pack behind a torch of 0, or an unread torch or food reading, withholds it, so an undecidable abandon never coexists with an auto-tier walk). When the party health is unread the walk's rest term is omitted (skipped note `walk:rest`, "rest term omitted: health unread"); against non-walk candidates this equals need = 0, and among walks it changes no ranking, `enter_boss` (only from a neighbour of the final room, only when the party need is below a threshold), `interact` (curio or chest with its matching item or by hand, hazard-aware: a curio whose by-hand risk is above `max_hand_risk` and that has no item in the pack is not offered; trap disarm; obstacle with a shovel, research rule 11), `use_item` (torch at low light; an item use does not end the hero turn, `ITEM_USE_ENDS_TURN == !SimRules::default().item_ends_turn`), `camp` (gated by `camp::make_camp_task`: not the entrance room, firewood, legality), `abandon` (retreat triggers HP, stress, no light and no torch, no food; only when `retreat_allowed` is known true; always confirm) and, through `decide_loot` / `router::dispatch_loot`, the loot window (`dialog_choice take_all` when everything fits, else the best-valued `interact object=loot`). Reasons are a closed list with message keys `plan-dungeon-reason-*`. Percent = P(this is the best press now) by the paired bootstrap over uncertain rule weights (`DungeonWeights`, placeholders [unverified]), labelled `source-plan-rule` and `uncalibrated`; the verdict continue/camp/retreat is the top entry's kind (economy spec 6.4).
- `dungeon_live.rs` converts what a reader obtained (`DungeonRead`, `DungeonPlanData`) into `DungeonInput` plus a `DungeonReport` (message keys `plan-na-dungeon-*`), same rules as `plan_live`.
- `router.rs`: `owner_of(kind)` gives every `ActionKind` exactly one owner (a module or the combat Brain); `allowed_kinds` is derived from it. `Move`/`Retreat` left the dungeon list (combat flee is `retreat`, leaving a dungeon is `abandon`), `Camp` left the camp module's list (the camp button is on the map), `Equip` left town's, `Navigate` left prep's. Test `every_action_kind_has_exactly_one_owner`.
- Unread pack stacks (rule 3): a stack with an unread id, or a torch/shovel/item/firewood stack with an unread amount, is `MissingInput("inventory_stack")`, never "none" (so a dark party with an unreadable torch stack is not told to abandon). `needs_confirm` is `!reversible_auto_eligible(Dungeon)`, so camp and `use_item` ask and only a marked walk does not. `decide_loot` picks the best among the legal items. `Dungeon::candidate_actions` is test-only: a real caller's legal list comes from `StateSource::legal_actions`.
- Known design gap (not changed here): `navigate` (screen or dungeon panel switches) and `dialog_choice` (popups other than the loot window) are owned by a module on paper but no module emits them yet; the actuator has the vocabulary, the planner has no decision for them.
- `ops.rs`: the operation catalogue (`CATALOGUE`, `Readiness::{Live, Partial, NeedsData, NeedsReader, Refused}`) with one table-driven test row per operation (a decided case and a refusal that names its reason).
- `prep.rs`: when no party can be formed because every hero is excluded for an unread field, the answer is now `MissingInput(<field>)` instead of `NoLegalAction`.
- Unverified: the meaning of area `knowledge` (M3; the default config refuses to walk until a caller opts in with `KnowledgeMap`), hazard and curio numbers (caller rows), the firewood item id, every threshold and weight, that an inventory stack key equals its grid slot, that `walk rank` equals the map-target badge order of the real map panel.
