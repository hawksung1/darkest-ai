# Feedback backlog

Part of the continuous cycle ordered by the investor: test team plays continuously -> feedback role collects -> planning (`pm`) selects -> dev builds -> test team verifies. This file is the feedback role's single backlog. Facts only, each with a source; guesses are marked `[guess]`. Nothing from the game (saves, screenshots with IDs, user names, personal paths) is stored here; refer to logs by run id and frame number as written in the digest (`docs/status/playtest-digest-template.md`). Playtests use a spare slot only (rule 1, D-052).

## 1. Intake format
One row (or block) per item. Fields:

| Field | Meaning |
|---|---|
| id | `FB-NNN`, never reused |
| date | UTC date first observed (YYYY-MM-DD) |
| source | run id + log/frame ref from a digest, or the report/PR it came from. No personal paths |
| observed | what happened, with units and sample size; what was not measured |
| expected | what the game or the design says should have happened |
| severity | P0 / P1 / P2 (rule in section 2) |
| area | combat / popup / walk / town / prep / camp / items / HUD / latency |
| user-visible | yes / no (yes = the investor sees it in play or on the overlay) |
| acceptance test | measurable check the test team can repeat to verify a fix (command, run length, threshold) |
| status | unaddressed / planned (planner decision ref) / in PR (#n) / merged (#n, D-xxx) / verified (run id) / wontfix (reason) |

Rules: one observation per id; re-observations add a line under the same id, not a new id. A fix is "verified" only by a later playtest run of the acceptance test, not by the PR merging.

## 2. Triage rule
- P0: blocks progress toward "AI clears the game": the run cannot continue or cannot start without a human (stuck popup, no action exists for a required game step, loop that plays nothing, wrong-slot or safety risk).
- P1: wrong or harmful advice or action: the AI acts or advises, but the choice loses HP/stress/resources versus a sensible alternative, or a displayed number is misleading.
- P2: polish: cosmetic, latency inside the target, readability, wording.
Ties go to the higher level. Safety or read-only violations (rules 1, 2, 6) are P0 and go straight to the CEO and `security-reviewer`, not through the backlog queue.

## 3. First backlog (from live play up to 2026-12-14, from session and test-engineer reports)
Sources are session reports; per-frame refs were not provided to this role, so they are marked `report` `[not re-measured here]`.

| id | date | area | sev | user-visible | observed | expected | status | proposed acceptance test |
|---|---|---|---|---|---|---|---|---|
| FB-001 | 2026-12-13 | combat | P1 | yes | The AI played 5 actions and won the battle correctly, but hero stress was already high at fight start and rose: crusader 65->85, highwayman 72->108, plague doctor 100->115, vestal 41->74 (stress points; one fight, 4 heroes). No stress-heal skill was equipped. | Stress managed before and between fights (heal skills equipped, camp or town treatment); no hero pushed toward the breaking point by avoidable choices. | unaddressed (the stress rise in the fight itself is not separated from the high start; cause not analysed) | Over a full dungeon run, record stress at every battle start and end; no hero crosses its break threshold without a logged reason; stress-heal skill present in party loadouts before departure. |
| FB-002 | 2026-12-13 | items | P1 | yes | Torchlight was low (6-12, then 24) while 7 torches were in inventory; at that time no item action existed, so the AI could not use them. | Torches used when light is low and a torch is available. | merged: UseItem as a first-class combat action (PR #51, D-071, D-075; inventory badges off in combat). Torch use outside combat (walk) and live proof are not covered `[guess: not in PR #51 scope; confirm with pm]` | In a dungeon run with torches in inventory, light never stays below a set threshold for more than N rooms; count torch uses in the digest `item use` table. Live-verify UseItem once. |
| FB-003 | 2026-12-13 | popup | P0 | yes | After the fight a tutorial popup blocked the dungeon and nothing could dismiss it. | The popup is dismissed and play continues. | in PR #52 (popup first-start gate, D-076), merged but default off (latched off until slot proof); unverified live | With the gate enabled in a spare slot, a post-fight tutorial popup is dismissed within a set time and the next screen is reached; 3 consecutive occurrences, zero human clicks. |
| FB-004 | 2026-12-13 | HUD | P1 | yes | HUD showed fight 98% and negative rows. | Row numbers are probabilities of being the best press (D-068). | merged: PR #46 (rows are best-press percents). Not yet re-checked in live play | Over >= 30 turns in a live run, no row negative and every row in 0..100; sum per advice panel is consistent with D-068. |
| FB-005 | 2026-12-13 | latency | P2 | yes | Click -> next hero's turn on screen: median 7.3 s (sample size not given in the report; includes monster turns and animations). | Not a target by itself: the advice-side target is the next row. | unaddressed (largely game animation time `[guess]`) | Digest reports n, median, p95 of click -> next hero turn over >= 30 turns; track, no fixed threshold until planner sets one. |
| FB-006 | 2026-12-13 | latency | P2 | yes | Turn start -> advice on screen: median 407 ms (sample size not given in the report). Earlier measurement: median 73 ms, n = 9, max 0.50 s (`docs/research/advice-mode-playtest.md` section 6). | Within 0.7 s. | met in both measurements; the >= 30-sample bar was not reached | >= 30 turns, report median and p95; pass if p95 <= 0.7 s. |
| FB-007 | 2026-12-13 | walk | P0 | yes | The continuous loop played nothing for 20 min because the helpers only act on battle screens. | The loop keeps playing on every screen it needs (walk, rooms, popups, loot). | unaddressed | A continuous run of >= 20 min on a spare slot produces actions on non-battle screens (hallway walk, room entry) and no idle period longer than a set bound without a logged refusal reason. |
| FB-008 | 2026-12-13 | camp | P0 | yes | Stress, camp, tavern, abbey and sanitarium management does not exist. | Between dungeons the AI treats stress and afflictions, and uses camp when needed. | unaddressed | In a spare slot, a hero above the stress threshold is sent to a treatment building and returns lower; log shows the building action and the stress before/after. |
| FB-009 | 2026-12-13 | prep | P0 | yes | Party composition, provisioning and expedition choice do not exist. | The AI picks heroes, buys supplies, and chooses a quest before departure. | unaddressed | From the town screen in a spare slot, the AI departs on an expedition with a legal party and provisions, with no human click; digest shows each prep step. |
| FB-010 | 2026-12-14 | popup | P0 | yes | Test engineer digest v19 (2026-12-14 00:39 KST): a popup that appears before any battle anchor (here the "The Blood" tutorial popup on spare slot `profile_1`) is a dead end: 0 game actions in the run; only the user closing it by hand or D-076 (latched off pending E7) would clear it. | The AI dismisses a popup that is up before any battle anchor and play continues. | unaddressed (D-076 merged but latched off; blocked by E7) | With the gate enabled on a spare slot, a first-start popup is dismissed with zero human clicks; 3 consecutive occurrences. Same acceptance as FB-003. |
| FB-011 | 2026-12-14 | HUD | P1 | yes | Same digest: the overlay keeps showing stale combat advice while a non-combat popup is on screen. | Stale advice is cleared or marked when the screen is not a battle screen. | unaddressed | With a popup on screen after a fight, the overlay shows no combat ranking within a set time (<= 1 s after the screen read changes). |
| FB-012 | 2026-12-14 | capture | P2 | no | Same digest: the game window in the background reads `screen=none` until `focus.ps1` brings it forward (D-062 is needed whenever the Claude app is in front). | The screen read does not depend on foreground state, or the dependency is documented and handled. | unaddressed (workaround: D-062 focus helper) | Same screen state read with the game in front and in background gives the same screen kind, or the background case is reported as "unreadable" and not as `none`. |
| FB-013 | 2026-12-14 | capture | P2 | no | Same digest: the same popup read `screen=popup` or `screen=none` depending only on foreground state. | Consistent read; see FB-012. | unaddressed (same cause as FB-012 suspected `[guess]`) | Same as FB-012; add the popup case to the screen-read test set. |

Update 2026-12-14 (docs-lead, from merged PRs #58-#71 and D-081; statuses in the table above are the feedback role's and are not rewritten):
- FB-002: PR #58 (D-078) makes library-buff supplies legal live; torch outside combat still not covered.
- FB-007, FB-009: planner rule phases merged but not wired, no click path: prep PR #64 (A3, partial), router/plan_live PR #70 (A9/A10, partial; wiring blockers in D-082). Still unaddressed for play.
- FB-008: town PR #68 (A4) and camp PR #71 (A6) rule phases merged, no click path; still unaddressed for play.
- FB-001: depends on FB-008/FB-009 wiring; the rule-phase planners exist but nothing selects heal skills live.
- FB-003, FB-010: D-081 (accepted 2026-12-14 19:43 KST): the user must not do a manual first click; start is automatic or F10. Implementation pending in `feature/f10-start` with independent security review; D-076 latch unchanged.
- Merged PRs #58-#71 cover no other FB row.

## 4. Questions for the planner
Unaddressed P0/P1 items, in priority order toward "AI clears the game". The P0 order reflects the dependency chain `[guess: order is the feedback role's proposal; the planner decides]`.

1. FB-007 (P0, walk): make the continuous loop act outside battle screens. Without it nothing after a fight is played, so every other item stays unreachable. Question: which non-battle screens are in the first slice (hallway walk, room, loot, popup)?
2. FB-003 (P0, popup): who decides when the popup gate is turned on, and what counts as "slot proof"? It is merged but off; it blocks the dungeon after the first fight.
3. FB-009 (P0, prep): party composition, provisioning and expedition choice. Question: rule-based first (fixed provisions list) or sim-driven?
4. FB-008 (P0, camp/town): stress, camp, tavern, abbey and sanitarium management. Question: does the first slice cover only stress treatment, or also resolve and afflictions?
5. FB-001 (P1, combat): stress at fight start and stress change per fight; needs FB-008 and FB-009 (heal skills in loadout) and a measurement that separates carried-over stress from stress gained in the fight.
6. FB-002 (P1, items): torch use outside combat and live proof of UseItem; confirm what PR #51 covers.
7. FB-004 (P1, HUD): live re-check of PR #46 only (no new work unless the check fails).

P2 (FB-005, FB-006): no planner decision needed now; keep measuring.
