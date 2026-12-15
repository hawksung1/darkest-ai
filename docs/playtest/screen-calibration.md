# Screen recogniser calibration (hamlet, buildings, roster, prep, camp, loot, curio, menu)

Status: procedure plus offline tool, nothing measured yet (2026-12-15). Code: `crates/dd-app/src/screenrec.rs` (recogniser) and `crates/dd-app/src/screenrec/calib.rs` (`dd-advisor screen-calib`). Tags: [verified] seen in this repo's code or tests, [unverified] needs the PC. This procedure sends **no click and no key**; it only reads PNG files and writes under `logs/`.

## 1. What this adds and what it does not

The HP-bar reader (`crates/dd-app/src/screen.rs`) knows combat, dungeon_explore, popup and unknown. Every other screen read as unknown, so nothing could be advised or operated there. The recogniser adds the screens below as **pixel probes**: fixed positions on the 16:9 client frame (normalized, so one table serves 1280x720 and any other 16:9 size) and the colour range the 5x5-pixel patch mean must lie in [verified, unit tests with synthetic images only].

| Probe label (stable id) | Coarse `dd_core::Screen` | `dd-act` sub-screen it will feed (later wiring) |
|---|---|---|
| `hamlet` | town | Hamlet |
| `abbey` `tavern` `sanitarium` `blacksmith` `guild` `nomad_wagon` `stage_coach` `survivalist` `graveyard` | town | the building of the same name |
| `roster`, `hero_detail` | town | Roster, HeroDetail |
| `prep_quest`, `prep_party`, `prep_provision` | prep | PrepQuest, PrepParty, PrepProvision |
| `camp_meal`, `camp_skills` | camp | CampMeal, CampSkills |
| `loot`, `curio` | popup | PopupLoot, PopupChoice |
| `menu` | other | (none) |

Combat, dungeon_explore and popup stay with the existing reader. A calibrated `loot` / `curio` may refine a popup, and a calibrated `camp_*` may replace a bare dungeon_explore (the camp view also shows hero bars) [unverified]; hamlet and the others only decide when the reader says unknown.

Rules built in (CLAUDE.md rule 3, no guesses):
- The committed default table has **no measured colour**: it holds only registry anchor positions with `range: None` (the `unmeasured` state). Nothing is recognised until a local probes file is loaded.
- A label with any unmeasured probe, or fewer than 8 probes, is not recognisable. A frame matches a label when at least 90 % of its probes match. No match, or two labels matching (ambiguous), reads as unknown, never the nearest label.
- Not 16:9 (within 1 %) or a short buffer: unknown.
- A reading is reported only after 3 identical frames in a row; one unknown frame resets the count.
- Default OFF. The app reads the probes only with `--screen-recog FILE`, and then only logs a `screen_recog` line to `advice.jsonl` on every change of the stable screen (screen, label, source, the phase of the resulting `Observation`). No input code was added or changed (`dd-act` untouched), and nothing in the app acts on the value yet.
- A popup or the menu hides what is under it: `observation_for` makes no `Observation` for them (no guessed phase).

## 2. Rules for the PC session (binding)

1. Spare slot `profile_1` (or another experiment slot) only. Never open, read or screenshot `profile_0` or a slot the user plays. The title or load menu may list slot names: capture `menu` only on a screen that does not show `profile_0`; if one does, do not save it and tell the user. The tool also refuses any screenshot path containing `profile_0`.
2. The player (the user, or the CEO asking the user) moves through the game by hand. The CEO's only action is taking screenshots. No Actuator, no `SendInput`, no focus change. Pause when the user is using the PC (D-052).
3. Nothing from the game is committed: not the screenshots, not the capture files, not `probes.local.json`. Everything lives under the gitignored `logs/` (the tool refuses to write anywhere else). Screenshots may show hero and estate names: keep them local and do not paste them into reports.
4. Report numbers only (section 6), never images.

## 3. Capture rules for each screenshot

- Source: the game's **client area**, exactly 1280x720 (other 16:9 sizes work; the probe positions scale, but calibrate and run at the same setup). `dd-advisor advise ... --dump-frames N` saves such frames as PNG (local logs only), or any window-client capture (`PrintWindow` with `PW_CLIENTONLY`). A whole-desktop screenshot must be cropped to the client first.
- Opaque PNG (the tool refuses transparency). No hover highlight (move the mouse to a neutral spot first, or out of the client), no tooltip, no animation caught mid-fade (wait about 2 s after the screen appears).
- Name files `logs/screen-calib/shots/<label>-<run>-<n>.png` (for example `hamlet-A-1.png`). The labels are the stable ids of the table above; `dd-advisor screen-calib labels` lists them.

## 4. What to capture (the CEO's list)

For every **probe label** (20): **at least 2 captures from independent runs** (run A, then leave the screen and come back, or restart the session, and capture again as run B), preferably 3 with different content (a different building tab, another hero selected, scrolled list, daytime estate state). The probes keep only points that are steady over all of a label's captures, so more variety gives fewer, better probes.

| Label | State to show |
|---|---|
| `hamlet` | hamlet overview, no window open |
| `abbey`, `tavern`, `sanitarium`, `blacksmith`, `guild`, `nomad_wagon`, `stage_coach`, `survivalist`, `graveyard` | that building's main window open (tabs may differ between runs) |
| `roster` | roster list; `hero_detail`: one hero's page |
| `prep_quest` | embark map with the quest choices; `prep_party`: party selection; `prep_provision`: provisioning |
| `camp_meal` | the camp meal choice; `camp_skills`: the camping skill bar after the meal |
| `loot` | the loot window; `curio`: a curio or event choice popup (only if it comes up in normal play; never ask the player to hunt for one) |
| `menu` | the title/main menu without a slot list showing `profile_0` |

Plus **reference captures** (not recognised by probes, used only so that probes do not match them): `combat` (2-3), `dungeon_explore` (2-3, hallway and room), `popup` (2-3: tutorial popup, results popup), `loading` (if seen). Reference captures matter: a probe is kept only if it differs from every other capture, so a screen that was never captured is not protected.

A screen that cannot be reached in the session simply stays `unmeasured` (the tool says so); do not substitute another screen.

## 5. Commands (on the PC, from a working copy or the tool folder; the default output paths are under `logs/screen-calib/`)

```
dd-advisor screen-calib extract --shot logs/screen-calib/shots/hamlet-A-1.png --label hamlet
  ... one extract per screenshot (writes logs/screen-calib/hamlet-hamlet-A-1.json)
dd-advisor screen-calib build logs/screen-calib/*.json
  (prints per label: measured with N probes from K captures, or unmeasured and why;
   then the self-check: every capture must read as its own label, reference and
   unmeasured captures must read as none; writes logs/screen-calib/probes.local.json)
dd-advisor screen-calib read --probes logs/screen-calib/probes.local.json logs/screen-calib/shots/fresh-*.png
dd-advisor advise --save-dir <spare slot> --overlay --screen-recog logs/screen-calib/probes.local.json
```

What `extract` stores: at 576 grid points plus the registry anchors (`dd_ui::clickables`: the embark button, loot take-all, popup close, inventory slots, ...), the mean colour of a 5x5 patch. What `build` does per label: keeps points whose colour spread over the label's captures is at most 14 per channel, pads the range by 10 per side, keeps those whose padded range is disjoint (by at least 6 in some channel) from every other capture at the same point, takes the 16 best-separated. Fewer than 8 survivors: the label stays unmeasured with the reason printed.

## 6. Acceptance and what to bring back

For each label, with numbers only:
1. `build` says `measured` with its probe count and capture count (or `unmeasured` with the reason and what was not reachable).
2. The self-check line shows every capture read as expected.
3. **Held-out check**: take at least one more screenshot per measured label after the build (a fresh visit, not used in the build) and run `read`; it must print that label. Also run `read` on 2-3 combat / dungeon / popup frames: they must keep the reader's result and no probe label.
4. A short live run with `--screen-recog`: walk through the screens by hand and check that the `screen_recog` lines in `advice.jsonl` follow what is on screen, with no flicker between labels (note any). Bring the counts (lines, wrong lines) and the `build` console output. No screenshots, names, Steam id or user name.

A label is **recognisable** only when 1-3 hold. Probes found by the tool are evidence about the captured screens only: a screen nobody captured could collide, which is why step 3 and the live run matter, and why the committed default stays unmeasured.

## 7. After the session

The CEO decides, separately and reviewed, whether to commit a redacted measured table (positions and colour ranges only, no images) so every install recognises the screens without calibration, or to keep `probes.local.json` per machine. Until then every install behaves as today (unknown). Wiring the recognised label into the Actuator's `ScreenProbe` (`dd-act`) and the planner router is a later, separately reviewed change [unverified].

## 8. Known limits [unverified]

- Colour probes depend on the game's art state: estate upgrades, hero portraits, weather or time-of-day variants may move colours; varied captures reduce but do not remove this.
- A screen with large animated areas may flicker across the 90 % match line; the streak turns flicker into "unknown", not into a wrong screen.
- Only 16:9 is read. Other aspect ratios stay unknown, like the existing reader.
- The camp-over-dungeon refinement and the popup-kind refinement are design choices not yet checked on the game.
