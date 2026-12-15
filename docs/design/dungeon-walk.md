# Dungeon walking v0: the AI walks the dungeon map by itself

Date: 2026-12-13. Status: **v0 implemented behind closed gates**: the planner, the save view, the HUD model and the PC-helper gate exist and are tested on fixtures; **no click can be sent** until the measurements in section 6 are made on the PC and recorded. Decision: D-074 (proposed, `docs/decision-log.md`). Source: user instruction of 2026-12-13 ("the AI must walk the dungeon by itself, like it must close popups"), delegation broad, safety model unchanged.
Tags: **[user]** stated by the user; **[design]** our choice; **[observed]** seen in the one real upstream fixture (`crates/dd-save/tests/fixtures/upstream/profile1`, Warrens, an `explore` quest, build 28385 era); **[unverified]** not measured on the running game; **[wiki]** from a key-binding list, not checked on the game.
Related: `docs/research/rules-coverage.md` (dungeon rows, backlog 4-7, 10-11), `docs/design/dd-hud.md` 5.2 (clickable registry), `docs/design/hud-scoring.md` 4 and 8a (percent meaning, badge before click), `docs/design/startup-slot-binding.md` (slot identity), `tools/pc-helpers/README.md` (input gates), PR #42 (popup handling, the pattern this follows).

## 1. Scope
In: walking between rooms and hallways of one expedition on the dungeon map screen, choosing the next area to go to, showing that choice as a percent badge, and a gated helper skeleton for the one click.
Out (later phases, each its own design): retreat and camp rules, curios, traps, obstacles, doors needing keys, light and food economy, heroes' health in the route, inventory use (`UseItem` is excluded here), leaving the dungeon, boss fights (combat Brain). Combat is unchanged and takes priority: the walk plan is `None` while the raid says a battle is running.

## 2. How the game is controlled for walking
Nothing here has been measured on the running game. What we have:

| Fact | Source | Status |
|---|---|---|
| The dungeon screen has a map panel at the bottom right of the 1280x720 client; the repo registry holds it as `map_panel` (868, 600, 430x200) with the code comment "click an adjacent room or corridor to travel" (our own earlier note, not a measurement) | `crates/dd-ui/src/clickables.rs` | position of the panel measured; **what a click on it does is [unverified]** |
| Default keys: `A` moves left, `D` moves right, `Tab` alternates the map and the inventory panel | [wiki] magicgameworld.com key-binding list (no other source read; it lists nothing for doors, interaction or moving up/down) | **[unverified]** on this build |
| The inventory and the map share the right-hand panel, so a map click needs the map to be the panel showing | follows from `Tab` above | **[unverified]** |

Two candidate control methods:
- **Mouse on the map (v0 choice).** One click on the icon of a neighbouring area, rooms and hallways alike. Pros: the helpers are mouse-only, CI forbids keyboard input everywhere (`tools/pc-helpers/README.md`: "No keyboard input"), and one click maps to one badge (D-070). Cons: needs the map-to-screen transform (section 6, M2).
- **Keyboard `A`/`D` in hallways.** Holding a key walks the party; releasing stops it. Pros: no transform needed. Cons: it is key input (a new category the safety model deliberately removed), it is continuous rather than one decision, and it cannot enter a room choice. Not used in v0. The keys are kept in the registry as data (`WALK_KEYS`, all `verified: false`) so M1 can confirm them by name; no code sends keys.

Which one the game really supports for walking, and whether a click on a **non-adjacent** area travels the whole way, is exactly measurement M1.

## 3. State from the save
`crates/dd-save/src/views/walk.rs`: `WalkSnapshot::new(&MapView, &RaidView)`, owned and read-only, joined from `persist.map.json` and `persist.raid.json`. Absent or mistyped fields are `None`; doors that name no area of the map are dropped; nothing is defaulted (rule 3).

| Field | From | What the fixture shows |
|---|---|---|
| areas: `id`, key (`rooB`, `coBF`), `kind` (0 room, 1 hallway), `knowledge`, tiles, door links | static `areas` + dynamic `areas` joined by key | **[observed]** 18 areas: rooms `roo*` (kind 0, 1 tile), hallways `co*` (kind 1, 5 tiles); a hallway `coXY` joins rooms X and Y |
| adjacency | door `area_to` of rooms; hallways carry no doors, so a hallway's neighbours are the rooms that point at it (`WalkSnapshot::neighbors` is symmetric) | **[observed]** every hallway touches exactly two rooms; flood fill from the entrance reaches all 18 |
| unused doors | `area_to` = hash `1701736302` ("none") | **[observed]**; the same hash is `final_room_id` of an explore quest, read as "no final room" |
| `here` | raid `in_area` (+ `areatile`) | **[observed]** names a hallway of the map |
| `entrance`, `final_room` | `map.entrance_id`, `map.final_room_id` | **[observed]** |
| goal | raid `goal_ids` (`explore_all_rooms`), `raid_instance.type` (`explore`), `dungeon` (`warrens`) | **[observed]**; `kill_monster` as the boss quest type is **[unverified]** (named in a doc comment only) |
| `in_battle`, `torchlight` | raid | **[observed]** |
| area/tile `knowledge` | dynamic parts | **[observed]** values 1 and 3 only; **meaning [unverified]**: v0 reads 3 as "explored" (everything the party must have crossed is 3), 1 as "seen, not entered", 0/missing as "not visible" |
| tile `content`, `trap`, `curio_prop`, `mash_index` | dynamic tiles | carried as stored, not interpreted in v0 |

The raid save is written when the game decides to (every hero action in a battle; **when it is written while walking is unmeasured**, M4). The plan therefore carries the age of the read and the gate refuses a plan older than 5 s.

Information note [design, flagged for the user]: the static part of the map lists **every** area, including ones the player has not discovered. v0 plans only over areas with `knowledge >= 1` ("visible"), so it never routes through a part of the map the player cannot see; this also matches what can be clicked. If the user wants the AI to use the full layout, it is one switch in `walk_plan.rs`.

## 4. Policy v0 (`crates/dd-app/src/walk_plan.rs`, pure)
1. No plan while `in_battle == Some(true)`, with no map, or with an unknown party position (`NoWalk` reasons are logged).
2. **Objective first.** Quest type `kill_monster` with a visible final room: go to the final room. Standing in it: nothing to walk (the boss is a combat decision). Any other quest type: explore; a type other than `explore` sets `objective_unmodeled` and the HUD says so.
3. Otherwise **the nearest unexplored visible area** (`knowledge` in 1..2): lowest path cost, rooms before hallways, then lowest id. Path cost counts the tiles walked (a hallway is 5, a room 1), blocked at the party's own area, through visible areas only.
4. **Candidates** are the visible neighbours of the party's area that lie on a path to that target, each with its remaining cost. Those with the minimum cost split the probability equally; the others get 0 and stay listed. The sum is 1.
5. Deterministic: same snapshot, same plan (no flicker), tests include the real fixture and the tie cases.

Known limits (all intended for later phases): the position inside a hallway is ignored (both ends are candidates; the cost does not know the party is halfway), traps and curios are not avoided or sought, no hero or torch state enters the route, an unexplored area behind a hidden hallway makes the plan `Unreachable` instead of exploring the hallway edge.

## 5. How the choice shows as a percent badge
- Meaning is the one of `docs/design/hud-scoring.md` 1/4: **the probability that this is the click to make now**, summing to 100 % over the candidates. v0's number is the degenerate case of the design's rule: best-cost candidates share it equally, the rest get 0. It is a **rule, not a simulation**; the notes line says "Walking rule v0: nearest unexplored area, not simulated". No win chance is claimed.
- `walk_model` (`crates/dd-app/src/walk.rs`): one row per candidate ("Walk to rooB", percent), badges for the best three on the anchors `AnchorId::WalkMapTarget(1..=3)`, `ScoreKind::Probability`. A plan with nothing to do or an error has no rows and no badge, only a note.
- **Update 2026-12-15 (binding, security review of PR #85):** the box (rows with percent and reason, or the named n/a reason) is now always drawn on the dungeon screen, but it does **not** satisfy the badge-before-click invariant (D-070) for a walk click. The gate needs the badge on the click target's own anchor (`WalkMapTarget(1)` for the best candidate), presented by the renderer for >= 1 s with a number equal to `walk_plan_pct`, in a frame whose top row names the best area: advisor blockers `target_badge_not_presented`, `badge_not_shown`, `badge_number_mismatch`; heartbeat `walk_badge_ms` / `walk_badge_pct` / `walk_badge_area` carry only that badge; the corner box is `box_*` / `walk_box_sum`, informational. `walk_target` follows the best candidate (its own anchor, with `area`). The map badge on `WalkMapTarget` is still undrawn (unverified), so today the gate is closed three more ways. See `dd-hud.md` 5.7.
- Where the badge would go: the registry knows only the map panel rect for these anchors (the pixel of an area's icon needs the transform of M2), so they are `verified: false`. **Unverified anchors are never drawn** (`docs/design/dd-hud.md` 5.1), so today the HUD shows the rows and the note, and the badge-before-click invariant (hud-scoring 8a) **cannot be satisfied**: no click is possible.
- Every plan change is logged to `advice.jsonl` as `{"kind":"walk", candidates:[{area, cost, pct}], ...}`; a click needs this logged number (8a). The heartbeat carries `walk_step_ok`, `walk_blockers`, `walk_streak`, `walk_badge_ms`, `walk_plan_pct`, `walk_save_mtime_ms`, `walk_target`.

## 6. Measurements the head must run on the PC (nothing here was run)
Each needs the user's consent for PC use as in D-052 (spare slot `profile_1`, STOP file, user away). Record results in `docs/research/dungeon-walk-measurements.md` (to create) and in the decision log; only then may a flag change.
- **M1 control.** In a spare-slot dungeon with the map panel showing: (a) click the icon of the adjacent hallway; (b) click the room icon beyond it; (c) click a non-adjacent area; (d) hold `D` / `A` for 1 s in a hallway; (e) press `Tab`. Per step: screenshot before/after, save diff (`in_area`, `areatile`, `persist.map.json` write time). Output: which of these moves the party, whether a click travels more than one area, whether a click on the map while the inventory panel shows does anything.
- **M2 map transform.** On three maps at 1280x720: pixel centre of every area icon in the panel versus the tile `mappos` grid (`[-9..9] x [-6..7]` in the fixture) and the area key. Fit scale and offset, find whether the panel scrolls or zooms, whether hallways are one icon or five, the clickable size. Output: the formula plus its residual in pixels. Fills the click-point table of `tools/pc-helpers/walk.ps1` and the registry rects.
- **M3 knowledge.** Record `knowledge` per area and tile before and after entering a room, after a hallway, after a scout. Output: what 0, 1, 2, 3 mean, and whether undiscovered areas are absent from the dynamic part or stored as 0.
- **M4 save timing.** When `persist.map.json` and `persist.raid.json` are written while walking (per step? on room entry? after an encounter?) and the lag to the screen. Needed for the 5 s plan age, the "one click per map write" rule, and the retry story.
- **M5 screen reader.** A probe that tells the map panel from the inventory panel (and `DungeonExplore` from the corridor with a curio popup); today `Context::DungeonExplore` means "heroes visible, no enemies" from the HP bars.
- **M6 interruptions.** What a click does when the party is walking into an encounter, a trap, or a curio popup; whether it queues, is ignored, or breaks something. Defines the retry and abort rules.
- **M7 identity.** How a walk-only session proves it plays the watched slot (today the gate needs a battle played in the slot within 10 min, which a fresh dungeon entry does not have; the D-064 first-click idea has no walk analogue yet).

## 7. Safety model (unchanged; what v0 adds is closed)
Layers, outermost first, and what each does for walking:
1. `act2.ps1` is the only input gate and **does not know the walk action yet**: no `Click` call for it exists. Wiring (`-a walk-step`, following the popup-dismiss pattern of D-073 now in `act2.ps1`) is a separate change and needs its own security review.
2. `tools/pc-helpers/walk.ps1`: the gate `Test-WalkStepGate`, tested on Windows CI (`tests/walk.tests.ps1`). Its table of verified click points is **empty**, so `Get-WalkPoint` returns nothing and the gate always ends in "no verified walk target point". Other conditions already in force: dungeon screen for 5 heartbeats, advisor `walk_step_ok`, badge shown >= 1 s with its number equal to the logged `walk_plan_pct`, one click per map write, no unfinished click, 20 clicks/hour, expiry 2026-12-26, `profile_1`. CI (`ci.yml`) keeps the walk names inside `walk.ps1` and forbids any input call there.
3. The advisor's `walk_step_blockers` (`walk.rs`): `target_unverified` (registry), `map_transform_uncalibrated` (constant `MAP_TRANSFORM_CALIBRATED = false`), `badge_not_shown`, `plan_stale`, `no_recent_battle_proof`, `other_slots_not_quiet`, plus profile, uptime, streak, expiry and `badge_number_mismatch`. A test proves the step stays closed with every other input open.
4. Unchanged: STOP file, one verified Darkest process, heartbeat gate, rate limits, `verified:false` blocks clicks end to end, rule 1 (profile_1 only; the save reader goes through `SaveFolder::open`, which refuses `profile_0`).
To open walking after M1/M2: record the measurement, set the registry rects and flags, fill the helper table, flip the constant, wire `act2.ps1`, security review. Each is a separate reviewed change.

## 8. Code map
`dd-save/src/views/walk.rs` (snapshot; tests include the real fixture), `dd-app/src/walk_plan.rs` (planner), `dd-app/src/walk.rs` (reader, tracker, model, gate, heartbeat, log), `dd-ui` (`AnchorId::WalkMapTarget`, registry entries, `walk_targets()`, `WALK_KEYS`, 5 catalog keys en/ko), `dd-app/src/main.rs` (field, heartbeat fields, one dungeon-screen branch), `tools/pc-helpers/walk.ps1` + test, `ci.yml`.

## 9. Open questions
1. Is the hash `1701736302` really "no area" everywhere (it is both the unused-door target and the explore quest's final room)? v0 only treats ids that name a map area as areas.
2. Should the AI use the undiscovered part of the layout (section 3 note)?
3. First walk of a fresh dungeon has no battle proof (M7): widen the identity rule, or require one battle first (current, conservative).
4. When the user turns walking on, does the percent of a two-way tie (50/50) need a deterministic tiebreak for the click? Today either is a legal click and shows 50 %.
