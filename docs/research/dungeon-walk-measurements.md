# Dungeon walking: read-only live measurements M2-M5

Date: 2026-12-13. Status: **procedure only, nothing has been run.** For the test engineer, to run as soon as the game shows a dungeon map. Belongs to `docs/design/dungeon-walk.md` section 6 (M1 control and M6 interruptions need clicks or keys and are NOT part of this document; M7 identity is a design question).
Tags: **[user-action]** the user (or the test engineer playing by hand) does it in the game; **[read-only]** the engineer only captures or reads copies. **[unverified]** = what the measurement is meant to settle.

## 0. Ground rules (all binding)
- **No input from us.** Nothing here clicks, moves the mouse, or presses a key. The player (user or test engineer by hand) moves around the dungeon, opens or closes the map panel, and scrolls it. The helpers' `act2.ps1` is not used.
- **Spare slot only.** Saves are read from `profile_1` (or another spare slot the user made), never `profile_0`, never another campaign (CLAUDE.md rule 1). Work on **copies**, taken while no write is in progress (retry if a file is torn). Copies stay on the PC under the gitignored `logs/` folder or the tool folder; nothing from the game is committed or uploaded (CLAUDE.md rule 1, D-052). Screenshots may show the user's heroes and estate: keep them local too.
- **Capture is `PrintWindow` of the game's own client area** (the same as `act2.ps1`/`dd-advisor` capture, `PW_CLIENTONLY | PW_RENDERFULLCONTENT`), never a copy of the whole screen. The game window must be at a **1280x720 client**; record `GetClientRect` and the DPI.
- One process: exactly one `Darkest.exe` of the verified Steam install; the STOP file stops everything.
- The map must be **populated and the party in a real dungeon**; the tutorial map has implausible bounds (`MapView::bounds_reading`), do not use it for M2.

## 1. What to capture (a "sample")
One sample = a frame plus the saves that describe the same moment. Take at least **12 samples** over **3 different dungeons or runs** (so M2 can separate a per-map offset from a global one), spread over: party in a room, party in a hallway (start, middle, end), and map panel in each state the player can reach (default, scrolled, zoomed if the game allows it).

Per sample, in this order, all by the engineer except the player's own game actions:
1. **[user-action]** Hold still: no walking, no battle, no popup. Open the map panel (M5 asks to also take samples with the inventory panel showing).
2. **[read-only]** Capture one 1280x720 frame via `PrintWindow` and write down `unix_ms` at capture time. Either with `dd-advisor --dump-frames 1 --out-dir <dir>` (it writes `capture/<unix_ms>-a<rank>-s<slot>.png`, at most 300 frames per run; the file name is the timestamp) or with the capture the helpers use. Never both at once in a way that takes focus.
3. **[read-only]** Within 2 s, copy `persist.map.json` and `persist.raid.json` from the `profile_1` folder to `<dir>/sample-NN/` (also `persist.game.json` once per run). Record each copy's source modification time (UTC ms) next to the capture `unix_ms`. A copy whose modification time is **after** the capture time means the game wrote in between: discard the sample.
4. Write one line in `<dir>/samples.tsv`: `NN, capture_unix_ms, map_mtime_ms, raid_mtime_ms, client_w, client_h, dpi, panel_state (map|inventory|scrolled|zoomed), party_place (room|hallway start|mid|end), note`.

Decode offline with the repo tools on the copies only: `dd-save-dump <copy>` prints the redacted summary; for the joined view run a scratch test or example that builds `WalkSnapshot::new(&MapView, &RaidView)` from the copies and prints, per area: key, kind, knowledge, tile count, tile `mappos`, and the party `here` (a small `--walk` mode of `dd-save-dump` is a reasonable follow-up; none exists today). Redaction rules of the dump (no player-chosen text) apply to anything pasted into a report.

## 2. M2: map-to-screen transform (the only thing that can fill the click table)
Question: at which pixel does the game draw each area's icon on the map panel, as a function of the save's tile `mappos`?
Capture: the samples above, with the map panel showing, in every panel state the player can reach.
Analysis (offline, on the PNGs and the decoded copies):
1. In each frame find the **map panel rect** and, inside it, the icon centre of every area that is drawn (rooms and hallways). Mark them by hand on a zoomed crop or by a simple colour probe; record `(area key, pixel x, y)` in `<dir>/m2-points.tsv`. At least 6 areas per sample, including one room and one hallway end.
2. For each area take its tiles' `mappos` from the copy: the room's single tile, a hallway's first and last tile (a hallway has 5 tiles in the fixture; do they draw as one icon or a line?).
3. Fit `px = ax * x + bx`, `py = ay * y + by` per panel state by least squares (the repo's `fit_frame` in dd-ui can be used) and report the **maximum residual in pixels**. Check: is `ay` negative (y up in the save, down on screen)? Does the fit hold across the 3 runs, or does the panel recentre on the party (offset moves with `here`)?
4. Click-target size: measure the icon's drawn width and height (a click must land inside). A transform is **accepted** only if the maximum residual is less than a third of the smallest icon dimension on all samples.
Output to record: the formula per panel state, the residual, whether the panel scrolls/zooms/recentres, the icon sizes, the sample list. Until this exists, `MAP_TRANSFORM_CALIBRATED` stays false and the registry rects stay `verified: false`. Nothing is clicked to confirm a transform here: confirming it by a click is M1/the first gated action, a later change.

## 3. M3 inputs (knowledge): read-only part
M3 asks what `knowledge` 0/1/2/3 mean. Without clicks it can only observe: for each sample list every area's `knowledge` and whether the frame draws it (icon visible, dimmed, or absent). Compare consecutive samples after the **player** walks into a new room or hallway: which areas changed from what to what, and which appear on the map only after the change. Output: a table (knowledge value versus "drawn/dimmed/absent" and "party has been there"), and whether never-seen areas are stored as 0 or are missing from the dynamic part. This decides `KNOWLEDGE_EXPLORED` in `walk_plan.rs`.

## 4. M4: when the saves are written while walking
Question: when are `persist.map.json` and `persist.raid.json` written during player-driven walking, and how long after the screen changes?
Capture (read-only, no input): while the player walks a few hallways and rooms at normal pace, poll the **modification times and sizes** of the two files of `profile_1` every 100 ms into `<dir>/m4-writes.tsv` (`unix_ms, file, mtime_ms, size`), and capture a frame every 500 ms (timestamped). Directory metadata only; read file contents only when a change is seen, into a copy. Also note the player's own events with timestamps (entered hallway, reached door, entered room, battle start, popup) in `<dir>/m4-events.txt` (the player calls them out; no automation).
Analysis: per player event, the first write of each file after it (lag in ms, median and maximum), whether a write happens during a hallway walk or only at room entry, and whether `in_area` / `areatile` in the written file equal the screen at that time or lag behind. Output: the lag numbers. They set the plan-age limit (`WALK_PLAN_MAX_AGE_MS`, 5 s) and decide whether "one click per map write" is workable.

## 5. M5: screen reader for the dungeon panels
Question: can the screen reader tell **map panel** from **inventory panel** and the plain dungeon view from a curio popup, from a frame alone?
Capture: samples (section 1) in these states, at least 4 frames each, with the panel switched by the **player** (the `Tab` key by hand; whether `Tab` does it is itself an observation to record): map showing, inventory showing, a curio or tip popup over the dungeon, hero panel (right-click on a hero by hand), party walking (motion blur), camping prompt if reachable.
Analysis: run `dd-advisor read-png <frames>` (the existing screen reader; it prints context, bars and probes) and list per frame what it says. For the panel: find a stable pixel probe set (a coloured border, the map frame, the inventory slot grid) that separates the two panels in all frames and in the 3 runs; give the probe positions and the colour thresholds with the margin between the classes (as `popup_measures` did for popups). Output: the probe definition plus a confusion table; no code is changed by this measurement. Until a probe exists, the walk step cannot know the map is the panel showing, which is one more reason it stays closed.

## 6. What to write back
`docs/research/dungeon-walk-measurements-results.md` (new file, one section per M, with the raw tables or their paths under `logs/`, the sample list, the client size and DPI, build number from `persist.game.json` via the dump, and for every number whether it holds on all 3 runs). Then, as separate reviewed changes: registry rects and `verified` flags, `MAP_TRANSFORM_CALIBRATED`, `KNOWLEDGE_EXPLORED`, the plan-age limit, and the panel probe. Nothing in this document authorises a click.

## 7. Stop conditions
Stop and tell the user if: any `profile_0` path appears in a command or tool output; the game is not exactly one verified process; the STOP file exists; a copy is torn twice in a row; the capture would take the game's focus; the user starts using the PC (these are observations of a game the user may be playing, pause then).
