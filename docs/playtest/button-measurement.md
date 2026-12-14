# Button measurement procedure (M-ACT-1..12, E-ECO-5): screenshot-first, no game-affecting input

Status: procedure only, nothing has been run (2026-12-15). Author: tester. Executor: the CEO (PC steps; the tester has no PC tools). Sources: `docs/design/dd-act.md` sections 6 and 10, `docs/phase0-recon.md` 4a (M-ACT-0..12) and 4b (E-ECO-1..6), `docs/research/dungeon-walk-measurements.md`. Tags: [verified] seen in the repo, [unverified] not measured. This document authorises no click by an agent.

Goal: for each button of the click inventory, record its centre (and size) as normalized (x, y) of the 1280x720 client, with evidence from two independent captures that agree within 4 px, so that a later, separately reviewed change can fill `Own::placement` and the registry flags. Nothing here flips a flag.

Count note: the design table (section 6.2) lists **58** `Own` buttons, not 61 [verified: `Own::ALL`, asserted equal to the table by a Rust test]. The template adds the 10 registry targets that are still unverified (enemy_3, enemy_4, combat retreat, combat inventory 1-16, dungeon inventory 5-16, trinkets, walk targets, the three shared-pixel buttons), 68 entries in all. If the CEO's "61" counts something else, the template is the list to amend. Indexed buttons (for example `town.roster_hero` 1-24) are one entry with a `points` list.

## 1. Rules (binding)

1. Spare slot `profile_1` (or another slot the user made for experiments) only. Never open, read, copy or screenshot-navigate `profile_0` or a slot the user plays (rule 1, D-052). If the title screen or a slot list shows `profile_0` in a screenshot, do not save that screenshot; stop and tell the user.
2. This procedure sends **no click and no key** from our side. The player (the user, or the CEO asking the user) navigates the game by hand and clicks whatever play requires, in the spare slot. The CEO's only input is passive: screenshots, and for `COMMIT` buttons a **mouse move** onto the button (hover, no button press) to read the game's highlight. No Actuator, no `SendInput`, no window control, no focus change (Phase 3 approval is not given).
3. `COMMIT` buttons (effect column of the template) are never clicked to confirm: hover bounds only. The dialogs that exist only after a commit click (retreat "leave?", dismiss "dismiss?", item-use or curio choice popups) are captured **only** if the user reaches them in play on a throwaway spare-slot state and says so; otherwise the entry stays `null` with the reason `not reached`. Do not ask the user to commit something just to get a frame.
4. Pause whenever the user is using the PC (D-052): before each screenshot batch and each hover, ask or check that the last input on the PC is older than 60 s or is the player's agreed action. The user may stop at any time.
5. Nothing from the game is committed: no screenshot, no points file, no capture JSON, no save, no hero or estate names, no Steam id, no user name, no PC name. All artefacts live under the gitignored `logs/button-measure/` (section 7). The only committed result is a **redacted numbers table** written later (section 9).
6. The measurements file records numbers with units and the sample size; what was not measured is listed as such (null plus a reason), never guessed or filled from the registry or another resolution (rule 3).

Stop conditions (stop, record, tell the user): any `profile_0` path or name in a tool output or screenshot you were about to keep; more than one `Darkest.exe` or the process is not the verified Steam install; the `STOP` file (`%USERPROFILE%\dd-watch\STOP`) exists; the user starts using the PC; the game is not at a 1280x720 client; the client origin check of 3.3 fails; a screenshot would require taking the game's focus.

## 2. Roles

| Who | Does |
|---|---|
| User | Starts the game in the spare slot, plays by hand to each state of section 5 (the CEO asks "go to the Abbey"), stays away from mouse and keyboard while the CEO captures. |
| CEO | Everything on the PC: setup, screenshots (computer-use), hover moves for `COMMIT` buttons, reading pixel positions, running `tools/measure`, writing `logs/`. |
| Tester (this role) | Wrote this procedure; analyses what the CEO brings back (the `logs/` numbers, redacted), checks acceptance and writes the results note. |

## 3. Setup (once per session)

3.1 **Display mode.** Windowed or borderless, client area exactly 1280x720, not exclusive fullscreen. Run M-ACT-0 first if no client size is on record (`docs/phase0-recon.md` 4a). Record: window mode, monitor resolution, DPI percent (100 % wanted; at a scaled DPI the screenshot and the screen differ and `--scale` matters), game build number (title screen or via `dd-save-dump` of a spare-slot copy), date.

3.2 **Screenshots.** Use computer-use screenshots of the whole screen (the game must already be in front; never bring it forward). Record the screenshot size `SW x SH` and the screen size; `scale = SW / screen width`. Prefer a setup with `scale = 1.0` (screenshot at native resolution). If the screenshot is downscaled, take a zoomed capture of the region around each button instead and record its own `scale` and origin in the points file's batch (one `norm` run per zoom), because a 4 px tolerance cannot be met from a heavily downscaled image. If the screenshot can be saved to a file, pass it as `--shot`; if it cannot, pass `--shot-size W H` (only the size is needed).

3.3 **Client origin (the one number everything depends on).** `origin = (ox, oy)` = screen position of the client area's top-left pixel. Get it read-only: the CEO's PC tools' window query (`GetWindowRect` plus the client offset, or `ClientToScreen(hwnd, (0,0))`) for the one `Darkest.exe` window, no move or focus. Fallback: in a windowed screenshot find the first game pixel inside the title bar and border by eye on a zoomed crop. Then run the **origin check C1**: the first time a screen shows a button whose position is `verified` in the registry [verified], measure it and compare with the registry value; the difference must be at most 4 px on each axis. Registry anchors to use: `inventory_1` (683, 545) in the dungeon inventory panel, and in combat the skill 1 gold frame spanning x 348-393, y 504-549 (centre 370.5, 526.5). If C1 fails, the origin or the scale is wrong: redo 3.3 and every capture taken since the last passing check. Repeat C1 after any window move, resolution or DPI change (re-read the origin and discard earlier captures of that state).

3.4 **Folder.** Create `logs/button-measure/<YYYYMMDD>/` with `shots/`, `points/`, `captures/`, `compare/`, and a `session.md` (section 7). Use the working copy's `logs/` (ignored by `/logs/` and `**/logs/` in `.gitignore`) or the tool folder on the PC; never a tracked path. Check with `git status` that nothing from `logs/` shows up.

## 4. Method per button

For each stage of section 5, once the user says the state is on screen and nothing is moving (no animation, no battle, no popup unless the popup is the target):

1. **Capture** the full-screen screenshot; save it to `shots/<stage>-<run>-<nn>.png` (run = `A` or `B`, see 4.5). Write a one-line state description in `session.md` (screen, sub-screen, what is open; no hero or estate names).
2. **Read the position** of every listed button on the stage, on a zoomed crop: centre `(cx, cy)` and, where the button has a visible edge or highlight, size `(w, h)`, in screenshot pixels. Centre of the clickable area means the middle of the drawn button or highlight. For list or grid buttons (rows, cards, cells) read the first and the last visible index (and one middle one) with their own `id@index`; origin plus pitch is derived afterwards from those points, and the maximum index seen is recorded.
3. **Hover pass for `COMMIT` buttons** (capture mode `hover` in the template): move the mouse onto the button's centre as read in step 2 (mouse move only, never press), take a screenshot, and check that the game's own highlight or tooltip appears and that its edges give the bounds. Then move the mouse to a neutral place inside the client that has no button (the game's background of that screen; record where), and take one more screenshot to prove nothing was pressed (state unchanged). Hover is a mouse move only; if the user is at the PC, skip it and tell them it is pending.
4. **Normalize:** write the points file `points/<stage>-<run>.txt` (format in `tools/measure/README.md`) and run
   `python3 -I tools/measure/measure_norm.py norm --shot shots/<file>.png --origin OX OY --scale S --screen SW_screen SH_screen --capture-id <stage>-<run> --label "<state>" --out captures/<stage>-<run>.json`
   The script refuses a point outside the client area (wrong origin or reading), and a screenshot size that does not match `--screen` and `--scale`. It reads only the PNG header.
5. **Second, independent capture.** Run B is taken after the screen has been left and re-entered (the user goes out of the building and back in, or the state is reached in a new session/game start), with the screenshot taken afresh and the positions read again **without looking at run A's numbers**. Where a stage cannot be left and re-entered in the same session (a one-off popup), run B is another occurrence of the same popup kind; if none occurs, the entry stays `single capture` and is not accepted.
6. **Compare:** `python3 -I tools/measure/measure_norm.py compare --a captures/<stage>-A.json --b captures/<stage>-B.json --tol 4 --out compare/<stage>.json`. A point is **accepted** only if centre x, centre y and, when both runs recorded it, width and height each differ by at most 4 px (`max_delta_px <= 4`). Disagreements are re-read once from fresh screenshots; if they still disagree, record both values and the cause if known (animation, scroll position, list offset) and leave the entry unaccepted. (`docs/phase0-recon.md` 4a asks for 3 px; this procedure uses 4 px as instructed and also prints `max_delta_px`, so the 3 px rule can be checked by running `--tol 3`.)
7. **Fill:** `python3 -I tools/measure/measure_norm.py fill --template docs/playtest/button-coordinates.template.json --compare compare/<stage>.json --out logs/button-measure/<date>/button-coordinates.json` (repeat per stage, feeding the previous output back in as `--template`). Never write into the template under `docs/`; it stays all-null.
8. Record in `session.md` after each stage: times, accepted and unaccepted ids, the sample size (number of captures per point: 2 when accepted), and anything unreachable.

Sub-screen probes: each state's full screenshot is also the evidence for the sub-screen probe the Actuator needs (`Hamlet`, `Abbey`, ..., `PopupInfo`, `Hallway`, `Room`, `MapPanel`, `InventoryPanel`, `CampMeal`, `CampSkills`, `PrepQuest`, `PrepParty`, `PrepProvision`, ...). Keep one clean screenshot per sub-screen and per run (no hover highlight, no cursor over a button) under `shots/probe-<subscreen>-<run>.png`; the probe pixels themselves are chosen offline later from these (M-ACT common method step 4) and are outside this procedure's acceptance.

## 5. Ordered state list (passive-first: states the user reaches without risk first)

Stages follow the game's flow so the user moves forward once. "Shot" = screenshot reading; "hover" = hover pass (COMMIT). Ids are those of the template; indexed ids list the range.

| Stage | State the user shows (spare slot) | Buttons | Mode | M-ACT |
|---|---|---|---|---|
| S1 Hamlet | Hamlet overview, no window open | `town.abbey`, `town.tavern`, `town.sanitarium`, `town.blacksmith`, `town.guild`, `town.nomad_wagon`, `town.stage_coach`, `town.survivalist`, `town.graveyard`, `town.roster_open`, `registry.embark_or_prepare` (the pixel (640,672) in the registry; record the Embark button's rectangle) | shot | 8, 3 |
| S2 Treatment and upgrade windows | Abbey, then Tavern, then Sanitarium open (each as its own capture); in each: the treatment slots, hero picker, activity list, the upgrade tree | `town.building_close`, `town.treat_slot` 1-3, `town.treat_hero` 1-24 (rows, note scroll), `town.treat_activity` 1-4, `town.treat_confirm`, `town.upgrade_node` 1-40, `town.upgrade_confirm` | shot; hover for the two confirms | 9, 10 |
| S3 Blacksmith | Blacksmith open with a hero picked | `town.building_hero` 1-24, `town.smith_weapon`, `town.smith_armour`, `town.upgrade_node` (blacksmith tree) | shot; hover for smith buttons | 10 |
| S4 Guild | Guild open with a hero picked | `town.building_hero`, `town.guild_skill` 1-7, `town.upgrade_node` (guild tree) | shot; hover for skills | 10 |
| S5 Nomad Wagon | Wagon open, stash visible | `town.stash_item` 1-16, `town.sell_confirm` | shot; hover for the confirm | 10 |
| S6 Stage Coach | Coach open with recruits shown | `town.recruit_card` 1-9, `town.recruit_confirm` | shot; hover for the confirm | 8 |
| S7 Roster | Roster open, then one hero's detail page | `town.roster_hero` 1-24, `town.hero_dismiss` | shot; hover for dismiss | 11 |
| S8 Prep | Embark map (quests), then party stage, then provisioning (the user presses proceed by hand) | `prep.quest` 1-9, `prep.proceed` (in the quest stage and in the party stage: two rectangles), `prep.roster_card` 1-24, `prep.party_slot` 1-4, `prep.trinket_stash` 1-16, `prep.trinket_slot` 1-8, `prep.provision_buy` 1-12, `prep.provision_sell` 1-12, `prep.embark` | shot; hover for buy, sell, embark | 12 |
| S9 Popups | Each popup the user meets in play: tutorial/tip, item explanation, loot window, results/return, level-up/quirk result, confirmation, curio/event choice | `popup.ok`, `popup.confirm_no`, `popup.confirm_yes`, `popup.choice` 1-4, `loot.item` 1-8, `registry.popup_dismiss_continue`, `registry.next_or_return` (results popup rectangle) | shot; hover for yes and choice | 2, 3, 4 |
| S10 Dungeon | In a populated dungeon (not the tutorial map): party in a hallway, in a room; map panel; inventory panel; a door; if reached a boss door, a curio, a trap, an obstacle; the camp prompt | `dungeon.hallway_ahead`, `dungeon.hallway_back`, `dungeon.door`, `dungeon.boss_door`, `dungeon.curio` (chests are curios; there is no separate chest button), `dungeon.trap`, `dungeon.obstacle`, `dungeon.hero` 1-4, `dungeon.panel_map`, `dungeon.panel_inventory`, `dungeon.camp`, `dungeon.retreat`, `registry.dungeon_inventory` 1-16, `registry.trinket` 1-2, `registry.walk_target` 1-3 (map icons) | shot; hover for boss door, curio, trap, obstacle, camp, retreat, inventory slots | 3, 4, 5, 6 |
| S11 Camp | Camp meal screen, then the skill bar | `camp.meal` 1-4, `camp.hero` 1-4, `camp.skill` 1-7, `camp.target` 1-4, `camp.end` | shot; hover for meal, skill, end | 7 |
| S12 Combat | A fight with 4 enemies alive (the user plays it normally) | `registry.enemy_3`, `registry.enemy_4`, `registry.retreat`, `registry.combat_inventory` 1-16 | shot; hover for retreat and inventory | 1 |

Reachability notes: the dungeon, camp and combat stages need a spare-slot expedition the user plays by hand (a short one; the CEO never starts it). Objects that scroll with the party (curio, trap, obstacle) are noted with where they appear relative to the party; if they move, record "scrolls, not fixed" and leave the entry unmeasured (M-ACT-4 says those stay refused). A boss door, trap or obstacle the user does not meet in the session stays `not reached`; do not ask the user to hunt for one.

Dungeon map/transform samples (the `registry.walk_target` and `dungeon-walk-measurements.md` M2): do not use the button method. Take the 12 samples of that document (at least 3 runs, map panel in each reachable state) as screenshots only, read at least 6 area-icon centres per sample into `points/map-<sample>.txt` (`map_icon@n` ids), and record the client origin and `unix_ms` per sample. The save copies and the least-squares fit are done there, not here; this procedure only supplies the icon pixel table. The same-moment save copy needs the user's spare slot only (`profile_1`).

Loot, rewards, inventory (E-ECO-5): the S9, S10 and S12 screenshots are shared evidence; do not measure twice. E-ECO-1..4 and 6 (counts, outcomes, effects, prices) are observation tasks, not coordinate work, and are not covered here.

## 6. What to record per capture (in `session.md`, all local)

`capture_id`, stage, run (A/B), date/time, game build, window mode, monitor and screenshot size, DPI percent, `scale`, client origin, C1 result (registry anchor, delta in px), screen and sub-screen shown, how the state was reached (player, by hand), whether the cursor was visible/over a button, user-active check result, hover-only buttons and what the highlight showed, and for each id `accepted` / `unaccepted` / `not reached` with `max_delta_px`. A screenshot's filename carries only stage, run and a counter.

## 7. Local layout (gitignored; nothing here is committed)

```
logs/button-measure/<YYYYMMDD>/
  session.md                      section 6 records
  shots/<stage>-<run>-<nn>.png    screenshots, may show heroes and estate
  shots/probe-<subscreen>-<run>.png
  points/<stage>-<run>.txt        pixel readings
  captures/<stage>-<run>.json     dd-button-capture/1
  compare/<stage>.json            dd-button-compare/1
  button-coordinates.json         the filled copy of the template (dd-button-coordinates/1)
```

## 8. Acceptance

- A button is **measured** only when two independent captures (different runs, re-entered state, fresh screenshot and fresh readings) give centre x, centre y (and size, when recorded) within 4 px of each other (`compare` status `accepted`), and the origin check C1 passed for both. Its value is the mean of the two.
- An indexed button is **measured** when the first, last and one middle index are accepted and the pitch derived from them is consistent (each of the three intermediate positions predicted from origin and pitch lies within 4 px of the reading); the maximum index seen is recorded. Lists that scroll: record the visible window only and mark the entry `partial`.
- A `COMMIT` button's value comes from the hover highlight in both runs; the entry carries `capture_mode: hover`.
- Shared-pixel buttons (`registry.embark_or_prepare`, `registry.next_or_return`, `registry.popup_dismiss_continue`, `prep.proceed`/`prep.embark`) need one rectangle per state they appear in, plus the screenshots of each state for the probe work; the flags `BOTTOM_CENTER_PROBE_MEASURED` and `PREP_PROCEED_PROBE_MEASURED` stay false until the probe is recorded and reviewed separately.
- Anything else stays `null` with its reason. No registry value, extrapolation or neighbour is substituted.

## 9. After the session

1. The CEO brings back `session.md` and `button-coordinates.json` (numbers only; no screenshots), after checking they hold no hero, estate, user, PC or Steam names.
2. The tester analyses: acceptance per id, deltas, list pitch consistency, overlaps of auto-tier targets with `COMMIT` targets on the same screen (the `tier2_commit_overlaps` rule of `target.rs`), the registry values that disagree with the new ones, and the list of unmeasured buttons with reasons. Result goes into `docs/research/dd-act-measurements-results.md` as a redacted table (id, centre norm, size, captures, max delta, mode), with units and sample sizes, plus "not measured".
3. Filling `Own::placement` or flipping any `verified`/`*_MEASURED` flag is a separate reviewed change (security review, D-083 conditions); not part of this procedure.

## 10. Known limits of this method [unverified]

- A hover highlight may be larger or smaller than the clickable area; only a click would show the real hit box, and none is made here. Bounds are therefore the highlight's, and the first Actuator click on a `COMMIT` button stays under single step and a hardware confirm (M-ACT common method step 5).
- Screenshots carry no cursor in some capture paths; the highlight is the evidence of hover.
- Computer-use screenshot scaling or DPI virtualization can add error; C1 is the guard. Two captures with the same systematic error would still agree, so C1 against a registry-verified button (itself measured by other means) is mandatory.
- Anything that is a click-effect question (does the first click consume? does a click move the party? M-ACT common step 6, M-ACT-3 click-to-move, E-ITEM) cannot be answered by screenshots and is outside this procedure; it needs the gated Actuator later.
