# Demo readiness bar

User-approved 2026-12-12 with the company org (`docs/company.md`). The CEO reports to the investor only when a milestone passes **every** line of the general bar plus its own bar, or for an escalation. Interim progress stays in `docs/status/` and `docs/HANDOFF.md`.

## General bar (every milestone)
1. **Works on the investor's PC**, not only in CI: run from an installable zip (GitHub Release or CI artifact) with checksums, following the README in at most 5 steps, no developer tools needed.
2. **Evidence, not claims**: `docs/qa/<item>.md` with QA sign-off (`QA: pass`), measured numbers (median and p95, sample size, hardware), and redacted screenshots or logs.
3. **Safe**: `security-reviewer` approve on record; no writes to the game folder or saves (verified); `profile_0` untouched; no programmatic input injection by our code unless the milestone is about it and the investor approved it (agent play-tests through PC tools follow rule 1 / D-052).
4. **Honest UI**: unreadable values show "n/a"; heuristic or uncalibrated numbers are labelled so.
5. **Merged and green**: on `develop` (or released on `main` if the investor asked for a release), CI green on ubuntu and windows.
6. **Known limits listed**: what does not work yet and what the investor must decide, in plain words.

## Milestones (each adds to the general bar)
| ID | Milestone | Own bar |
|---|---|---|
| M1 | Advice HUD in a real fight | In a real fight on a spare slot, the HUD over the game shows ranked advice for the current turn whose state (heroes, enemies, HP, stress, turn) matches the game, within 3 s of the state change (p95, at least 20 turns measured), in windowed and borderless mode; rule Brain labelled "heuristic"; README covers install, start, hotkeys, uninstall. |
| M2 | Trained combat model beats the rule Brain | In `dd-sim` on a fixed held-out fight set with paired seeds, the model's win rate is higher than the rule Brain's with a 95 % CI that excludes 0; HUD shows its advice in a real fight within the M1 latency bar. |
| M3 | Combat auto-play on a spare slot | Phase 3 completion criteria (`docs/roadmap.md`): 10 fights without human input; emergency stop halts within one input event every time with nothing held; user input pauses every time; investor approved input for this phase. |
| M4+ | Dungeon, town, campaign, clear | Phase 4-7 completion criteria in `docs/roadmap.md`, on a spare slot. |

## Report format (CEO -> investor, Korean in chat)
What it does now (1-3 lines) - how to try it (link + steps) - evidence (numbers, screenshots) - known limits - decisions needed (from `docs/product/decisions-memo.md`) - only the actions the investor must do themselves, listed separately - next milestone.
