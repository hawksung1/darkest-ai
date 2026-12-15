# Security review summary: act wiring (PR #86, `feature/act-wiring`), 2026-12-15

Short record of the independent review rounds of the dd-app wiring of `dd-act` (design `docs/design/dd-act.md` section 12). Verdicts and finding titles only, as relayed to the implementing agent by the coordinator; the full review texts are the reviewer's. No secrets, no paths of the user's PC. Nothing here approves any live input: no live `SendInput` runs before a recorded investor go (finding A10).

## Round 1 (head a4bc2f8): blocking findings, fixed in 3fc62cb..731e7fe
| ID | Finding | Fix |
|---|---|---|
| B1 | PC helpers' stand-down incomplete: `act2.ps1` / `act_msg.ps1` clicked on the ordinary D-061 path when `slot_live` and a fresh `agree` held, ignoring `act_live` | heartbeat publishes `act_live:true`, `slot_live:false`, `agree:false` under `--act`; the helpers refuse on `act_live` before any path (`Test-ActLive`); tests |
| B2 | rule 1 / D-064 scope: the dd-ui slot guard listed every `profile_*` folder (profile_0 included) with sizes and no expiry | the guard lists nothing itself; `dd_app::slot_quiet::GuardLister` (names and mtimes only, refused from the D-064 expiry); CI listing guards extended; `crates/dd-ui/clippy.toml` |
| A1 | first combat click unreachable (`first_click_ok` needs the slot idle, the guard needs it written) | not loosened; options in design 12.8 for a decision |
| A2 | `refresh()` re-stamped an old decision | retry only after a new read of the same screen and sub-screen |
| A3 | `confirm_visible` came from `model.notes` | from what the renderer drew (`note_keys`) |
| A4 | no release on Ctrl+C / console close | `SetConsoleCtrlHandler` + `Gate::stop_and_wait_released` |
| A5 | CI guards G10 / G11 / G15 too wide | narrowed; re-export and alias guards; each mutated red |
| A6, A7, A9 | F9 key-down vs idle clock; agent PC tool is not the user; design 12.2 layer list | W3a, W3b, design text |
| A8 | missing tests: foreground check, re-check after F9, never re-enter single step, dwell reset | added, each mutation killed |
| A10 | no live `SendInput` before a recorded investor go | unchanged |

## Round 2 (head 731e7fe): GO-with-fixes
| ID | Finding | Fix |
|---|---|---|
| (merge) | PR #85 merged into develop: conflicts with #86 | merged; `note_keys` carried into #85's `Presented`, confirm text taken from it; `act_live` masking, `box_*` and walk badge fields closed under `act_live` |
| F1 | a second dd-advisor process could leave a heartbeat that says `act_live:false` while another process clicks | helpers refuse unless exactly one dd-advisor exists and it is the heartbeat's pid; `--act` refuses to start beside another advisor |
| F2 | design 12.8 Option 1 is not a working fallback (after a manual first action `first_click_blockers` reports `watched_slot_changed` / `save_written_in_battle`, so the run never starts) | corrected; reviewer's Option 2a added; nothing implemented |
| A-a | `walk_step_ok` and drawn-badge heartbeat fields open under `act_live` | closed with blocker `act_live`, badge/box fields null |
| A-b | mutation tests M5, M7, M8, M15 survived | tests added |
| A-c | logoff / shutdown claim of the console handler unsupported | `WM_QUERYENDSESSION` / `WM_ENDSESSION` handled in the overlay window; W3c logoff case |
| A-e | `act_live` derived from the controller's existence | derived from `--act` for the whole process lifetime |
| G15 | type-alias / function-pointer re-exports of `dd_act` | guard added, mutated red |

## Round 3 (head 8d1fad8): GO-with-fixes
| ID | Finding | Fix |
|---|---|---|
| B-1 | Windows CI red: `CheckLike` is a prefix match, two F1 expectations were middle fragments | expectations changed to the strings' prefixes (`the running dd-advisor is not`, `the heartbeat names no advisor`); every other F1 expectation re-read against `Test-SingleAdvisor` |
| A1 | mutant M11 (open first-click verdict published open under `--act`) survived | test `an_open_first_click_verdict_is_published_closed_while_act_is_live` |
| A2 | renamed `dd-act` dependency (`act = { package = "dd-act" }`) hides the crate path from the name greps | CI guard requires `rename == null` for every `dd-act` dependency; probed red |
| A3 | G15 is a name grep | design 12.2 says so (partial, backed by review) |
| A4 | no PC step for a second advisor | W6b added (renamed exe evades the name listing; noted) |
| A5 | `walk.ps1` could be wired standalone | design 12.4: only through the `Heartbeat` of `act2.ps1` |
| A6 | plan and F10 grant fields published under `act_live` | `walk_best`, `walk_plan_pct`, `walk_target` and the F10 grant/key/press fields null, `f10_enabled:false`; tests; gates unchanged |
| A7 | doc said the window procedure returns FALSE | design: window procedure returns 1, console handler FALSE |
| A8 | "every click needs F9" read as true for `--act-auto` | design 12.3 says `--act` only |

## Still open (decisions, not code)
- A1 / F2: which run-gate option the CEO records (design 12.8), and the investor's go before any live click.
- Everything in `docs/phase0-recon.md` W1-W8 (W3a-c, W6) is unverified until run on the user's PC.
