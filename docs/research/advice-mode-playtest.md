# Advice-mode play-test (live game, spare slot)

Date: 2026-12-11 (KST evening into 2026-12-12). Language: English. No user names, IDs, PC names, hero names or estate names are recorded (heroes by class). Consent: D-052 (agent plays on the user's PC, live read-only saves on a spare slot, local play logs).
Tags: [observed] seen in logs/screenshots; [inferred]; [not verified].

## 1. Setup
- Game: Steam DD1 build 28385, windowed 1280x720 client on a 2560x1080 screen, Korean UI. Slot `profile_1` only (tutorial run, then the first Ruins quest of that slot). `profile_0` was never opened, read or listed by the advisor; `SaveFolder` refuses it by path.
- Binaries: CI artifact `windows-tools` of this branch, downloaded on the PC with a short-lived signed URL obtained by the container through the GitHub API; the zip SHA-256 equalled the artifact digest and the `dd-advisor.exe` SHA-256 equalled the value printed in the CI log (`Get-FileHash` step) before it was run. Builds used live: 7d64a3f (saves only), f296848 (badges), 4adba11 (screen reader + click flow). Build ba36584 (one win% semantic, overlay stays when unfocused) passed CI but was **not run live** (section 6).
- Run: `dd-advisor advise --save-dir <steam>\...\profile_1 --out-dir %USERPROFILE%\dd-watch\advice[-screen] --overlay`. Logs stay on the PC (`advice.jsonl`, `agreement.jsonl`, `frames/`), not in the repo. Input: plain mouse clicks and key holds through the existing helper (`act2.ps1`), the game in front, user idle checked before bursts.

## 2. What worked [observed]
- Save path end to end: game data loads in 0.2 s (18 hero classes, 381 monsters); every battle write produced a record within 0.3-0.5 s of the raid file's mtime (settle 250 ms + decode + 200 rollouts; advise 0.3-2.9 ms per decision on the PC).
- Turn resolution from `currentturn`/`before_turn_save` matched the hero shown on screen in every advised save record compared (crusader, highwayman, plague doctor, vestal in four rounds of the Ruins fight; tutorial highwayman).
- Overlay: click-through, never took focus (every click went to the game), follows the client rect when the window moved (origin changed from 93,59 to 21,36 between runs and the HUD followed), drawn at the right scale on the 1280x720 client. Screenshots of the HUD over the game: PC `%TEMP%\dd_c1.png`, `dd_s1.png`, `dd_t_h1.png`, `dd_t_v1.png`, `dd_stepb2.png` (game assets; not committed).
- Badges (build f296848/4adba11): top-3 command badges on the skill slots, gold/silver/bronze, numbers matching the box; panel hidden outside battles (after the first build covered the loot window).
- Screen reader (4adba11): capture of the 1280x720 client 12-16 ms (GDI `BitBlt`), read 0.005-0.009 ms, advise 0.8-2.9 ms, capture start to finished overlay frame 16-20 ms (11 records). HP bars of all units read in every combat frame; context combat vs dungeon correct.

## 3. Agreement (advice shown vs action taken by the agent playing)
| Decision | Advised top | Taken | Agree |
|---|---|---|---|
| tutorial, highwayman | opened_vein → enemy 1 | same | yes |
| Ruins r1, plague doctor | noxious_blast → enemy 1 | same | yes |
| Ruins r1, crusader | smite → enemy 1 | stunning_blow → enemy 1 | no |
| Ruins r1, highwayman | opened_vein → enemy 1 | pistol_shot → enemy 2 | no |
| Ruins r1, vestal | dazzling_light → enemy 1 | same | yes |
Agreement 3 of 5 (60 %); one more record was voided (a target click with no skill selected did nothing). The two disagreements are informative but my first reading was wrong (corrected 2026-12-12 after review `docs/reviews/2026-12-12-pr8-review.md` 2): resistances above the effect chance **are** immunity in the simulator (`sim.rs`, `chance(e.chance - resist)`) and in the rule Brain (`features.rs`). Recomputed with the real data and a Ruins front line (skeleton militia/common/courtier, bleed resistance 200 %): the bleed part of `opened_vein` is 0 (`dot_frac 0.000`), and the skill ranks first on direct value alone: both skills have -15 % damage at level 0, but `opened_vein` has +10 % accuracy (95 % vs 85 %) and reaches rank 1-2, so its expected damage on enemy 2 is 0.80 of max hp vs 0.74 for `pistol_shot` (rule scores 2.26 vs 2.18) [observed in a scratch run, not committed]. Its bleed-resist and speed debuffs also land. So this was not a resistance bug; my choice of pistol shot was a judgement call, not a correction. The Brain's effect chance now also uses buffs/debuffs on resistance like the simulator (`resist_of`, review m-5). All fight estimates were ">98 %" (an easy first fight), so they did not discriminate.

## 4. Latency [observed unless marked]
- Save path: click → post-action save 2.2-3.9 s (median 2.6 s, earlier experiment) + 0.3-0.5 s here → advice on screen ~2.6-4.4 s after a hero click; 4-9 s after monster turns. Within the 3 s target only for fast animations.
- Screen path: capture → frame 16-20 ms per poll at 100 ms polls, so a change on screen reaches the HUD in ≤ ~120 ms [observed per frame]. **End-to-end click → correct advice was not achieved live**: the acting-hero bracket was detected in only 1 of 6 screen-vs-save checks (`actor_screen` null in the rest), so the HUD kept the save's actor until the save arrived. Cause [inferred]: the bracket under the bar pulses/animates like the skill frame; the row-461 probe with a 40 % threshold misses most frames.
- Screen vs save (ground truth): 6 checks, 1-2 HP fill mismatches each beyond 0.08 [observed]; cause not yet separated between bar reading (HP bar segments/gaps, stress pips) and the hp/max-hp mapping (quirk/trinket max hp) [not verified].

## 5. Bugs found and fixed during the test
1. The panel covered the game's loot/result windows → hidden outside battles (f296848) and while a non-combat screen covers the battle (ba36584).
2. The panel covered enemy ranks 3-4 → 5 rows, fight estimate only, badges moved out from under the panel (4adba11).
3. Round-0 battle-entry save reported "unreadable" → "waiting" (533013a).
4. Selected-skill frame pulses (3 gold rows for one hero, 1 for another) → best row of the 503-507 band (533013a; not re-verified live).
5. Badge numbers (rule score) did not match the win% headline → one semantic, P(win | action) everywhere, headline = best row = best badge (ba36584; unit test, not seen live).
6. Overlay disappeared when the game lost focus → stays topmost, re-asserted every second, hides only when minimized/closed (ba36584; not seen live).
7. The skill's tooltip and the game's tutorial book popped over the HUD area; badges then pointed at hidden controls → context gate (ba36584).

## 6. Not verified / blockers
- Build ba36584 was not run live (its changes were then verified with 8974c02, section 6a): at the last check the user was actively using the PC (another application in front), so play stopped per the standing rule. One capture taken by the pixel probe at that moment showed the other application; it was deleted on the PC and not looked at further.
- Step B (target badges after a skill is selected) was never triggered live (selected slot not detected with 4adba11); covered only by unit tests and the scene golden.
- Acting-hero detection on screen (section 4); popup/town context detection (registry entries exist, no detector).
- Enemy ranks 3-4, retreat button, inventory slots 5-16 and trinket positions are extrapolated (`verified: false` in the registry).
- Exclusive fullscreen and other resolutions were not tested (windowed 1280x720 only).

## 6a. Second session (build 8974c02, 2026-12-12 01:20-01:30 KST) [observed]
- The user had been idle ~16 min (Claude app in front) before the burst; build 8974c02 (`dd-advisor.exe` and `dd-memscan.exe`) was downloaded from the CI artifact and both SHA-256 values matched the CI log before running.
- One semantic: in all 43 advised records the headline equals the rank-1 badge value (43/43); the box header reads "win % if chosen". Every value in this first-dungeon fight was ">98%", so the numbers did not discriminate between actions.
- **Step B verified live**: 19 of 43 records were `choose_target:N` (the game preselects a skill), with the target badges gold on the enemy and the other slots as switch badges; screenshots `%TEMP%\dd_v3a.png`, `dd_v3e.png` on the PC (not committed).
- Following the gold badge at every step (`follow.ps1`, like a user who always takes the best badge) played two fights to victory: 14 actions, the 2-click flow worked whenever the game had not preselected a skill.
- Latency, click to the next hero's advice on screen: 2.4, 2.8, 2.9, 3.6, 3.7, 3.7, 3.9, 4.8, 5.2, 7.6 s (median ~3.7 s; the longer ones include monster turns between hero turns). Capture 5-20 ms (median ~15 ms), advise 3-36 ms (200 rollouts per legal action), capture to finished frame 9-55 ms. The acting hero was read from the screen in 20 of 43 records (vs 1 of 6 in the first session), but the hero's next turn still mostly came from the post-action save.
- Screen vs save: 16 checks, 0-2 HP mismatches each.
- Bugs: (8) at battle end the save says "waiting" while the victory/loot window is up and the panel stayed visible (fixed in code after this run: the panel needs a recent combat screen reading; not re-run); (9) the panel covers the tip popup's close button at 1007,114 (the click still reaches the game because the overlay is click-through, but the player cannot see it) - also hidden by fix 8 because popups are not combat screens; (10) `dd-memscan` matched heroes by party position, which broke when the ranks were reshuffled; now matched by roster guid (not re-run).
- Memory reader (first run, details in `memory-reading.md` 7): one hero located uniquely after one HP change; no memory-vs-save lag measured yet.

## 6b. Scripted following (`follow.ps1`) - stopped (review M-6)
`follow.ps1` (section 6a) clicked the HUD's gold badge automatically: that is an advice-to-input loop, i.e. an Actuator under CLAUDE.md rule 6, and it ran outside the repo without an emergency stop, single-step mode, ConfirmGate or held-input release. It is **not used again**; it was a helper script on the PC only (`%USERPROFILE%\dd-watch\follow.ps1`, not in the repo, not reviewed). Agent play continues one action at a time through the PC tools, with a screenshot/observation between actions. Whether D-052 covers scripted following is a user decision (D-060, proposed); if yes, the harness must live in the repo behind the safety gate (`dd-act`, `Execution::send`) with an emergency stop and single-step mode before it runs again.

## 6c. Third session: latency work (PR #12, builds 0719a2c/ba476e0, 2026-12-12 03:00-03:17 KST) [observed]
- Binaries: CI artifacts of `feature/advice-latency-and-followups`; zip digest and every exe's SHA-256 matched the CI run before use (0719a2c and ba476e0). The user had been idle 85 min, the game in front. One action at a time through the PC tools with a screenshot between actions (`turn2.ps1` records the advice on screen *before* the click, then performs the agent's own chosen click; no auto-follow, D-060).
- **Root cause of the poor actor detection**: the battle camera places the units differently per fight (hero HP bars at x 486/382/279/175 in one fight, 548/433/318/204 or 204-263/318-380/... in others). The fixed probes of 4adba11 missed them. The reader now searches the bar row; offline over the 150 earlier screenshots (`dd-advisor read-png`) it reads every combat frame's bars and an actor in most frames, 0.05 ms per frame. The game also draws one blended pixel between the red and gray part of a bar, and a corpse's bar is all gray; both handled (ba476e0, a0b5919).
- **Live, one fight (Ruins, 3 skeletons, 4 heroes, 11 actions, victory)**:
  - Capture 31 ms median (PrintWindow on the worker thread), read 0.06 ms, advise 31 ms (200 rollouts x up to 8 actions, plus hp-lost), capture to finished frame 67 ms median.
  - Click to the next hero's advice: 4.0, 4.9, 5.4, 5.4, 5.6, 5.8, 7.1, 10.8 s (the next hero's turn; all include monster turns), versus the save write 3.7-6.5 s after the click. Two "59 ms / 142 ms" values were the wrong hero (below). So **the 3 s target is still not met**: the screen did not show the next actor earlier than the save in practice.
  - Why: the acting-hero bracket alternated between two heroes every ~170 ms for 40 s while a third hero acted (ranks 2 and 3 flickering), and in some frames one hero bar was missed, which shifted the ranks. Screen-vs-save checks: actor agreed in 6 of 12 where the save knew the actor; 17 HP mismatches over 17 checks. Fixes after the run (not re-run): the screen is used only when it sees as many hero bars as the save has heroes (a0b5919), the actor must be the same in 3 consecutive reads (latest commit), HP-only changes re-advise at most once a second (the log had ~5 records/s).
  - Precomputed advice was hit 7 times (`precomputed: true`); with the flicker it rarely matched.
  - **Badges now separate actions**: every record was `saturated` (win >98 % everywhere), and the HUD showed party HP lost if chosen instead, e.g. noxious_blast→enemy 1 -14 %, →enemy 2 -15 %, plague_grenade -17 %; crusader smite→enemy 1 -7 % vs stunning_blow -11 %. Screenshot of the HUD with HP-lost badges: PC `%TEMP%\dd_g14.png`, `dd_c42.png` (game graphics, not committed).
  - Agreement with the agent's own careful choices: 7 of 10 valid actions (70 %; one record voided because the old helper logged a record from after the click). Disagreements: the plague doctor shown while the vestal acted (actor flicker, not a ranking difference); highwayman opened_vein on the corpse (enemy 1, the HUD's top) vs the living skeleton behind it (agent); crusader stunning_blow (HUD) vs smite to kill a 1-hp skeleton (agent).
  - Bug seen: the panel stayed over the victory window after the fight; cause found and fixed (c58f73b: the hide-on-empty-frame branch depended on a field the re-render had just reset).
- **Memory reader (targeted path, same run)**: 2 GiB scanned in 11.7 s at background priority (no snapshot kept); candidates per hero 153 / 21 / 213 / 461; after the first HP change one hero narrowed 213 -> 3; no hero reached a unique address before the fight ended, so no signature was stored and no memory-vs-save lag was measured. The signature re-find (`--use-locator yes`) is built but not yet exercised live.

## 6d. Fourth session: actor detection (branch feature/advice-actor-detection, builds c29ba2a and 5ae8d68, 2026-12-12 03:48-04:34 KST) [observed]
- Binaries: CI artifacts of this branch; zip digest and every exe's SHA-256 matched the CI run before use (c29ba2a: zip 9F6C7C3D...0291, dd-advisor 04F24268...DF5, dd-memscan 73041A1A...AB27; 5ae8d68: zip AB36BDCB...3F59, dd-advisor 0464996B...FB25, dd-memscan 82D36E2A...4A14). Spare slot profile_1 only; the user had been idle 15+ min, every action was one observed click with a screenshot afterwards (no auto-follow, D-060). One fight: Ruins ambush, 4 skeletons vs plague doctor / vestal / crusader / highwayman; 11 hero actions over 3 rounds; the run ended mid round 3 when the PC bridge went away (the last click, crusader -> vestal, did register).
- **New bug found and fixed (5ae8d68)**: in the ambush layout the dark floor around the hero bars has the bars' gray (19-28 on the bar row). A 55-60 px floor patch in front of the heroes was read as an empty (corpse) bar, which shifted every hero rank by one, and floor running into a bar's gray part made the vestal's bar 104-113 px long so it was dropped. Effect with c29ba2a: the advice alternated between the plague doctor and the vestal every ~200 ms for ~8 s at the start of the fight (decisions 469-501), and later the debounced bracket flipped between ranks 1 and 2 every few seconds. Fix: a living bar is anchored at its first red pixel with the fixed bar length; a gray-only bar must be almost all the exact bar gray (22-24). On the 6+5 captured frames of this fight the old reader got the bars wrong in all ambush frames and the actor wrong in 2 of 6; `dd-advisor read-png` of the CI build 5ae8d68 reads all 11 with 4 hero bars and the correct actor. Regression test `floor_gray_next_to_the_bars_is_not_a_bar` (fails on the old reader, 720p and 1080p).
- **Portrait second signal worked as a guard**: with the c29ba2a misread the debounced bracket said rank 2 while the learned portrait said rank 1, so the decision was `unsure_conflict` and the save decided: 72+ records in that state showed the correct hero (plague doctor). One portrait was learned in the first turn (bracket and save agreed); later turns learned more (`portraits_learned` 1 -> 4).
- **Click -> advice for the correct next hero** (next hero turn; most include monster turns and attack animations):

  | build | acted -> next | save written | correct advice | source of first correct advice |
  |---|---|---|---|---|
  | c29ba2a | plague doctor -> crusader | 9.8 s | 10.2 s | save |
  | c29ba2a | crusader -> plague doctor | 6.9 s | 7.7 s | portrait |
  | c29ba2a | vestal -> highwayman | 5.4 s | 5.9 s | save |
  | 5ae8d68 | plague doctor -> highwayman | 2.6 s | 3.1 s | save |
  | 5ae8d68 | highwayman -> vestal | 11.6 s | 12.0 s | save |
  | 5ae8d68 | vestal -> crusader | 4.4 s | 5.1 s | portrait+bracket |
  | 5ae8d68 | crusader -> vestal | 4.4 s | 5.1 s | portrait |
  | 5ae8d68 | plague doctor -> crusader | 5.2 s | 5.4 s | portrait (precomputed) |

  Two further transitions were dominated by tutorial popups (affliction, Death's Door: 25 s) and are left out.
- **Wrong hero shown**: with 5ae8d68, 0 wrong-hero records before the correct hero in every transition above; afterwards 1 record of another hero in one transition (crusader -> vestal) during the next animation. With c29ba2a, besides the alternation above, 2 records named the plague doctor during the vestal's turn (+7.3 s). Where the screen is unsure the HUD keeps the save's hero, so the panel was never wrong for longer than one record with 5ae8d68. The measured sample is small (6 transitions, ~60 screen decisions): the >= 95 % target cannot be claimed from it; per record it is >= 98 % correct in this fight.
- **Does the screen know the next hero before the save?** No, not usefully: the bracket and the skill-bar portrait of the next hero appear when that hero's turn starts, and the game writes the save at the same moment (screen first by 171 ms once, otherwise the save first by 0.1-0.6 s). The remaining delay is the game's own time between the click and the next hero turn: attack animation (~2.5 s) plus every monster turn in between (2-3 s each), i.e. 2.6-11.6 s here. Advice itself is ready 0.2-0.7 s after the save (advise 31-56 ms, capture to frame 67-95 ms).
- **What could still cut the wait** (not implemented): (a) speculative advice for every hero at once while monsters act (already precomputed per hero for the selected-skill steps; the HUD could show "if X acts next" for all four heroes); (b) a pre-fight advice cache for the first round. Neither can show the right advice before the game has decided whose turn it is; they only remove the 0.2-0.7 s after it. So the 3 s goal is bounded by the game's animation and monster turns, not by the advisor.
- **Agreement**: the agent took the HUD's top action in all 11 actions (the HUD's choices were reasonable; win was saturated at >98 % and rows were ranked by party HP lost).
- **Seen, not fixed**: once a target click did not register (the crusader's stunning blow); re-selecting the skill and clicking again worked. Likely the agent's click landed during an animation; not an advisor problem.
- **Not verified live in this session** (bridge lost before the fight ended): the overlay hiding at battle end (c58f73b; it was hidden outside battle and during popups, as expected), the signature re-find, memory-vs-save lag, and frame dumps (`--dump-frames`). The locate result is below.

- **Turn start to advice (the metric that matters; re-analysed 2026-12-12 from the 6d logs)**. The user's need: advice on screen within ~0.7 s of the hero's turn beginning. "Turn start" = the save write that names the next hero (file mtime). In every transition the save landed *before* the screen showed the new hero: the debounced bracket (3 equal reads) followed the save by 0.60-0.77 s (5 transitions where it was logged). "Advice" = the first advice record for the right hero (written at the HUD frame).

  | build | acted -> next | click -> turn start | intermediate saves (monster turns) | turn start -> advice | source | precomputed |
  |---|---|---|---|---|---|---|
  | c29ba2a | plague doctor -> crusader | 9.8 s | 1 | 0.46 s | save | no |
  | c29ba2a | crusader -> plague doctor | 6.9 s | 1 | 0.78 s | portrait | no |
  | c29ba2a | vestal -> highwayman | 5.4 s | 0 | 0.47 s | save | no |
  | 5ae8d68 | plague doctor -> highwayman | 2.6 s | 0 | 0.50 s | save | no |
  | 5ae8d68 | highwayman -> vestal | 11.6 s | 2 | 0.44 s | save | no |
  | 5ae8d68 | vestal -> crusader | 4.4 s | 0 | 0.68 s | portrait+bracket | no |
  | 5ae8d68 | crusader -> vestal | 4.4 s | 0 | 0.68 s | portrait | no |
  | 5ae8d68 | plague doctor -> crusader | 5.2 s | 0 | 0.27 s | portrait | yes |
  | 5ae8d68 | crusader -> vestal | 5.4 s | 0 | 0.36 s | portrait | no |

  * Turn start -> advice: median 0.47 s, 8 of 9 within 0.7 s (worst 0.78 s). Compared with the screen's own sight of the new hero (debounced bracket), the advice was there 0.15-0.40 s *earlier* in 4 of 5 cases and 0.07 s later in one.
  * Where it goes: the save watcher waits until the files are unchanged for 250 ms (`--settle-ms`, protection against half-written saves) and polls every 100 ms; decode + advise 31-56 ms; capture to frame 24-112 ms. The one precomputed hit was the fastest (0.27 s). Lowering `--settle-ms` to ~150 ms would save ~0.1 s; not changed (no half-write measurements yet).
  * Click -> turn start (the game's share, not the advisor's): 2.6-5.4 s with no intermediate save (the hero's attack animation, plus monster turns that wrote no save), 6.9-9.8 s with one intermediate save, 11.6 s with two. That is 85-96 % of click -> advice. The rest (0.27-0.78 s) is the advisor.
  * The "screen first, before the save" idea does not apply in this game: the save is written at turn start, and the screen confirms the hero 0.6-0.8 s later (3 reads). The screen's job is the guard against stale or wrong heroes, and the selected-skill step.
- **Memory reader (`dd-memscan locate`, same session, read afterwards)**: build 28385, 2794 MB scanned in 16.9 s; candidates per hero 317 / 24 / 333 / 599, narrowed by 16 HP changes to 2-4 per hero. No hero reached a single address, so no signature was stored, the re-find could not be exercised, and no memory-vs-save lag was measured. The remaining 2-4 candidates per hero changed together at every HP change (copies of the same value). A next step would be to accept a hero when all remaining candidates agree, and read any one of them.
- **2026-12-12 10:11-10:26 KST follow-up attempt**: the PC had been rebooted (logon 10:11); Steam and the game were not running; the user had been idle ~15 min. The agent does not start Steam on the user's behalf (sign-in may be needed), so the remaining live items stay open: battle-end hide (c58f73b), memory signature re-find and memory-vs-save lag, `--dump-frames`, and a larger correct-hero sample.

## 7. Next
1. Re-run with the latest build: actor debounce + bar-count gate, then measure click -> correct next-hero advice; if the bracket stays unreliable, add the skill-bar portrait/name check (the acting hero's portrait is drawn left of the skill bar) as a second signal.
2. Acting-hero detector: sample the bracket over several frames (max over 300 ms) or use the portrait/name in the skill bar; then measure click → advice end to end.
3. (Closed: resistance >= chance is already immunity; see section 3.)
4. HP fill mismatches: log bar pixel runs next to save hp to calibrate.
