# Save timing experiment (E3 / E4 partial, E5 / E6 first data)

Date: 2026-12-11. Language: English. No user names, IDs, PC names, hero names or estate names are recorded here (heroes are given by class).
Tags: [observed] seen directly in the recorder log, copies or screenshots; [inferred] reasoned from observations; [unconfirmed] not tested or only one sample.

## 1. Setup
- Game build 28385 (save headers), windowed 1280x720 client area on a 2560x1080 screen, Korean UI, Steam DD1, tutorial dungeon (`weald`, quest id `tutorial`), experiment slot `profile_1` (a tutorial run). The campaign slot `profile_0` was never opened, loaded or read in this experiment.
- Recorder: read-only poller (1 s period, shared-read opens, copies of every changed file, SHA-256, UTC timestamps). So every write time below has up to ~1 s detection lag; file mtimes (ms precision, written by the game) are used for the delay table. Actions were issued by a helper script that logs a UTC timestamp at the moment of mouse-down / key-down.
- Decoding: `dd-save` (`Document::read`, flatten of the raid/roster trees). Bytes of a few later copies were inspected with a field-name scanner because the staging channel only reaches the connected save folder.
- Run window: 08:05 to 08:29 UTC. Two battles were played (a 1-enemy battle, then a 2-enemy battle that ended with a corpse object and a resumed battle). The forced-quit test (kill the game process) was NOT run (see 7).

## 2. Write behaviour [observed]
1. A "save cluster" is written as consecutive replace-style writes of `persist.roster.json`, `persist.raid.json`, `persist.game.json` (and `persist.map.json` on room/map events), all within ~30 ms. Example mtimes: roster .502, raid .523, game .531. `persist.raid.json` and `persist.roster.json` are therefore consistent with each other inside one cluster, but a reader that opens them 10 to 50 ms apart can straddle a cluster.
2. Some writes go through a temporary file (`persist.map.json.stmp`, `persist.game.json.stmp` appeared for about 1 s and then vanished). A watcher must ignore `*.stmp` (our `is_save_file_name` already does) and must retry on sharing errors; no sharing violation was seen on the game side while a shared-read poller ran every second (about 1,500 polls).
3. `persist.narration.json` and `persist.tutorial.json` change around tutorial popups (a few hundred ms before/after the raid write); they are not needed for state.
4. Entering a battle: first the room-entry cluster (`inbattle=0`, map and raid), then a battle-entry cluster with `inbattle=1`, `battle.round=0`, `before_turn_save=false` (battle enemies listed, initiative not yet final), then ~4 s later the round-start cluster `round=1`, `before_turn_save=true`, `currentturn=0` with initiative filled.
5. After every actor's action (hero action, hero pass, or monster action) the raid file is rewritten once, 2.2 to 3.9 s after the click for a hero action (animation length), 4 to 8 s for a monster turn. `before_turn_save=false`, `currentturn` is the index in the sorted initiative list of the actor that has just acted [inferred, see 4].
6. When the last actor of a round acts, the post-action write is the next round's start write (`round+1`, `before_turn_save=true`, `currentturn=0`). `currentturn` equal to the number of actors was never stored.
7. Killing an enemy that triggers a tutorial popup: the raid write was delayed until the popup was closed (+0.6 s and +0.8 s after the close click, 22 s and 21 s after the kill click). The save is not written while a modal popup is open [observed twice]. Whether non-tutorial modals (loot, curio) behave the same: the loot screen after battle 1 also wrote only after the popup was closed.
8. Battle end: one cluster with `inbattle=false`; `battle` fields leave the raid file (file shrinks from ~13 KB to 7 KB). Room entry and hallway walking write clusters at the doorway/room boundaries, not per step: holding D for 6 s produced writes only at room/tile boundaries (2 s and 5 s into the hold).
9. A click on an invalid target (a skill that cannot reach that rank) produced no write and no state change.

## 3. Delay table (action to raid write)
Full rows: `docs/research/data/save-timing-events.csv`.
| Event | Delay, click mouse-down to raid mtime | n |
|---|---|---|
| Hero attack, target click to post-action write | 2.4 / 2.4 / 2.4 / 2.4 / 2.6 / 3.3 / 3.9 / 3.9 / 3.9 s (median 2.6) | 9 |
| Hero pass | 2.2 s | 1 |
| Monster turn (measured from the previous write) | 4.2 / 5.0 / 5.0 / 7.5 s | 4 |
| Round end (last actor) to round-start write | 4.1 to 8.9 s after the last hero click | 5 |
| Select skill (first click) | no write | 6 |
| Hover / invalid target | no write | 3 |
| Kill that opens a tutorial popup | write only after popup close, +0.6 / +0.8 s | 2 |
| Battle entry (room entry write to round 1 start write) | about 4 s | 2 |
The shorter delays (2.4 s) are the typical animation time; longer ones (3.9 s) coincide with a hit that applied a bleed effect [inferred, n small].

## 4. What the fields show versus the screen
- `inbattle`, `battle.round`, `before_turn_save`, `currentturn`, `performing_turn` of each actor (the per-actor counter of turns taken in the battle) move together and agree with the round counter displayed in the UI (round number shown on the top bar equalled `battle.round` at every compared point, 6 points).
- `battle.initiative` stores a 32-bit pattern per actor that is an IEEE-754 float when reinterpreted (examples: 10.007, 1.001, 0.601, 0.201; next round 10.007, 4.001, 8.006, -2.002). Values are re-rolled every round (hero values change, order changes). `currentturn` indexes the list sorted by descending initiative value, heroes and monsters mixed [inferred from three consistent samples: round 2 order hero 10.0, monster 8.0, hero 4.0, monster -2.0, with writes `currentturn=0,1,2` matching those actors by their `performing_turn` increments]. A dedicated verification run with all values logged is still open [unconfirmed].
- Hero HP in `persist.roster.json` is current at every post-action cluster (HP changes appear in the same cluster as the enemy HP changes), so a roster read next to a raid read is enough for HP and stress during a battle [observed, 6 points]. Stress values change in the roster in the same cluster.
- Enemy HP, stun, buffs (`buff_group`, with `stat_sub_type`, `amount`, `duration`, `duration_type`) and monster skill cooldowns (`skill_cooldown_keys/values`) update in the post-action cluster. A killed monster is replaced in `battle.enemies` by a corpse object (`monster_class` becomes a `corpse_*` class with its own HP) that occupies a rank and is a valid target; it is removed when its HP reaches 0.
- The ordered hero list is `party.heroes` (roster guids); enemy rank is the position in `battle.enemies` [consistent with the screen in all samples; no case with summons or shuffles was available].
- `torchlight` and `in_area`/`areatile` are stored as integers that are float bit patterns when used as floats (`torchlight` read as 86.0 by the existing view); consumers must use the typed views.

## 5. Quit and resume (E4)
- Normal "exit to main menu" from the escape menu, in a hallway out of battle (E4a): no extra write on exit (the last write before it was the previous room-entry cluster); choosing the profile slot and Continue rewrote the whole cluster within 1 s with unchanged content; the party reappeared at the same position [observed, n=1].
- Normal "exit to main menu" in the middle of a round (E4b, round 4, last write 21 s earlier, after a monster turn): after Continue the battle resumed at the same round and with the same hero choosing a skill, same HP (the screen showed 4/33 before and after), enemy list unchanged; the resume wrote one cluster with the same `round`, `currentturn`, `performing_turn` values as the last pre-quit write [observed, n=1]. So resume is from the last post-action save, no replay or undo was seen.
- Forced quit (kill the game process) [not run]. A later unplanned restart of the game (process start time changed, not caused by this runner) was seen at the re-check, so no conclusion about crash recovery can be drawn.
- No write happened between the last action and the quit, so an action that was started but not yet finished animating at quit time would be lost or replayed [inferred, not tested].

## 6. UI positions and input reliability (E5/E6)
Fractions of the client area (1280x720, origin at the client top-left); the layout should be recognised by template, not fixed, for other resolutions.
| Element | x, y (px) | fraction |
|---|---|---|
| Hero skill 1 button | 371, 527 | 0.290, 0.732 |
| Hero skill 2 button | 421, 527 | 0.329, 0.732 |
| Pass button | 606, 527 | 0.473, 0.732 |
| Enemy target, rank 1 (varies with sprite) | 765 to 810, 340 | 0.60 to 0.63, 0.47 |
| Enemy target, rank 2 | 965 to 981, 340 to 361 | 0.75 to 0.77, 0.47 to 0.50 |
| Corpse (rank 1) | 810, 380 | 0.633, 0.528 |
| Popup close (tutorial and loot popups) | 1008, 115 | 0.787, 0.160 |
| Loot "take" | 825, 388 | 0.645, 0.539 |
| Escape menu "exit to main menu" | 640, 486 | 0.500, 0.675 |
| Main menu "campaign" | 640, 628 | 0.500, 0.872 |
| Profile slot 2 (experiment slot) | 590, 611 | 0.461, 0.849 |
| "Continue" in slot dialog | 640, 400 | 0.500, 0.556 |
Not measured: hero portraits, retreat, map button, inventory slots, camping, town screens.
Input reliability [observed]:
- Mouse: move to the point, wait 200 ms, move 1 px, wait 100 ms, mouse-down, 90 ms, mouse-up. All 40+ clicks that were on valid controls worked; two clicks on an unreachable target did nothing (a game rule, not an input fault).
- Keyboard: `keybd_event` needs both the virtual key and the scan code (D: vk 0x44 sc 0x20 walks right while held; W: vk 0x57 sc 0x11 interacts; Esc: vk 0x1B sc 0x01 opens the menu). A hold of 3 to 6 s moves the party several tiles and ends at a room boundary. Space without a scan code did nothing (earlier run).
- Foreground: the helper focuses the game with a short Alt tap plus `SetForegroundWindow` and aborts if the game is not foreground afterwards; it worked on every action in this run (50 actions, no abort). Foreground was stolen earlier, from a different app, when the assistant's own window took focus between commands; at the final re-check another application (a browser) was in front and the user had input within the last 30 s, so the experiment was stopped.
- Screenshot: `CopyFromScreen` of the client rectangle (DPI aware) works while the game is in front; it returns whatever is in front otherwise, so every capture should be checked against the foreground title.
- Waiting: after a click that starts an action, the next input is safe only after the next save write or about 4 s (hero action), 8 s (monster turn); clicks that arrive during animations are ignored or queued [unconfirmed which].

## 7. Confirmed versus unconfirmed
Confirmed (observed, small n): write per action with the delays above; round start cluster with `before_turn_save=true`; consistent roster/raid clusters; no write on pure skill selection; popup-delayed writes; menu exit mid-round and resume from the last post-action state; `currentturn` increments per actor and resets per round.
Unconfirmed: forced-quit recovery; behaviour with stun/daze/deferred initiative, summons, shuffles, riposte/guard interactions; retreat; torch changes; multi-room dungeons beyond the tutorial; whether `currentturn` indexes the sorted order in every case; delay dependence on the game speed setting and window size; behaviour on build 25688; anything on profile slots other than the experiment slot.

## 8. Recommendation: state reading
Saves-only is enough for the planning-relevant state at decision points: at "my hero is to act" the previous post-action write is already on disk (it is written ~2.4 to 4 s after the preceding action, before the next hero's turn starts in most cases) and contains round, per-actor HP/stress/buffs/cooldowns, enemy list with ranks, initiative and `currentturn`. The remaining gap is small but real: (a) up to ~4 s staleness while an animation plays, (b) no write while a modal popup is open (state looks like the previous one), (c) a selected-but-not-confirmed skill and the current target hover are never in the file, (d) the identity of the acting hero when `currentturn` is ambiguous.
Recommended: saves-first with a thin screen check. Use the save as the source of truth and use screen recognition only for (1) "is a modal popup or animation active" (blocks input, tells the advisor to wait), (2) which hero's skill bar is shown (cross-check of `currentturn`), (3) position of controls when auto-playing (template matching at the client rectangle; the table above is only valid at 1280x720). Do not use OCR for state values (language dependent, and saves already carry them). Auto-play should gate each action on "a new post-action save with a higher `performing_turn` sum has been seen and no popup is up" instead of fixed sleeps.
Follow-ups: (1) a dedicated run logging every initiative value and `currentturn` through three rounds with a stun; (2) forced-quit test on a fresh experiment slot, with the game started and stopped by the user or after explicit confirmation; (3) a 20-battle timing run for delay distributions at different game speeds; (4) a read-stability check of the live files with our watcher (retry on partial writes).
Slot hygiene: the experiment slot `profile_1` now holds a tutorial run in battle (round 5 of the second battle). It can be deleted from the game's profile screen if desired; nothing else was changed in the save folder.
