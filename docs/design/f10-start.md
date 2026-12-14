# F10 = start (design and as built)

Date: 2026-12-14. Branch `feature/f10-start`. Decision: D-081 (user direction 2026-12-14 19:43 KST, recorded by the CEO; this note adds nothing to that row). **Safety-relevant: independent security review (opus/high) required before merge.**
Tags: **[built]** in this PR; **[design]** our choice; **[unverified]** needs the game or the user's PC (rule 8).
Inputs read: `docs/research/popup-first-start.md`, D-060, D-064..D-067, D-069, D-073, D-076, `crates/dd-app/src/popup.rs`, the first-click logic in `crates/dd-app/src/main.rs`, `tools/pc-helpers/`, `crates/dd-ui/src/control/`.

## 0. Status after the independent security review (PR #75 review round 1)
- **Only the combat F10 consent ships live.** The popup route (anchor kind `f10`) is built, tested and **latched off** by the compiled-in constant `dd_app::start::POPUP_F10_ANCHOR_LATCH = false` (CEO decision, option (b), review item B3/R1). While latched the advisor never mints a popup grant (blocker `popup_route_latched`, refusal shown to the user), never anchors a popup on F10, and the heartbeat says `f10_popup_latched: true`; `popup.ps1` also refuses the `f10` anchor unless the heartbeat carries `f10_popup_latched` as the boolean false (a missing or non-boolean field refuses). The latch opens only by a recorded decision plus a code change, after a slot-identity signal (E7) exists. Sections 3.1, 5 (T3) and 8 describe the popup route as built behind the latch.
- The listener runs on its own **hook thread** (review S1): the low-level hook is installed and pumped on a dedicated thread (`dd-f10-hook`), key events cross a bounded channel; the heartbeat's `f10_enabled` is true only while that thread is alive and has beaten in the last 2 s (a dead hook reports false and the helpers refuse). Known limit: Windows removes a low-level hook silently when its callback times out; a pumping thread that is alive cannot detect that. The heartbeat then still says enabled but no key ever arrives, so no grant can appear (fail closed).
- Keys the F10 filters cannot use (anything but modifiers and the default hotkeys) are dropped inside the hook callback (review A1/A2); only relevant virtual-key codes ever leave the hook.
- HUD (review A1): `crates/dd-ui/locales/{en,ko}/hud.ftl` have `f10-ready` (names the watched slot, shown only in the combat panel when `f10_blockers` is empty, the listener runs and `--auto-first-click` is off), `f10-granted` and one `f10-refused-<reason>` key per blocker reason (a test checks every reason has a text in both catalogs). The popup draws no panel, so the popup route has no text (it is latched anyway).
- Test support: `dd-ui` feature `test-support` (dev-dependency of `dd-app` and `dd-act` only; CI checks `cargo tree -e normal,features` of every shipped crate does not contain it, in `ci.yml` and `release.yml`) provides `StartPress::for_test`, because a `StartPress` can otherwise only come from the hook.
- Listing frequency (T14): so the HUD can say "ready" truthfully, the advisor lists the other slots' entry names and modification times through `slot_quiet::other_slots_quiet` (the D-064 exception, expires 2026-12-26) whenever a popup or combat screen is read, not only after a press. No new listing site, no content read.
- Round 2 hardening: (a) the latch is ANDed again inside `blockers()` and `popup_anchor()` (`popup_route_open`): a caller passing `popup_latch_open: true` still gets no popup route unless `POPUP_F10_ANCHOR_LATCH` is true; the only override is dd-app's dev-only `test-support` feature (self dev-dependency; CI checks it three ways: the `dd-app feature "test-support"` grep over the other shipped crates' trees, the inverted tree `cargo tree -p dd-app -e normal,features -i dd-app` which is the only view that shows dd-app's own feature nodes, and a static check that `crates/dd-app/Cargo.toml` mentions it only as the empty feature and the two dev-dependency lines; `ci.yml` and `release.yml`); (b) the three pre-existing `other_slots_quiet` calls of the binary (first-click gate, popup gate, walk context) go through `other_slots_quiet_before_expiry`: at or after 2026-12-26 00:00 KST nothing is listed and the answer is "not quiet" (fail closed); a test pins the number of listing sites; (c) the unused generic HUD key `f10-refused` was removed (only the per-reason keys remain).
- Review items A5, A6 and A8: the review text was not available to the author of this round. Generic known limits are listed in section 7 (heartbeat trust, combat badge not re-checked by the helper, hook silently removed); the coordinator was told that these three items need their text.
- A3: `Session::f10_press` takes the unforgeable `StartPress`, not an `Instant`. A4: `Get-F10Uses` counts a logged `f10=` within +/-1000 ms of the press.

## 1. Goal
The user must not click the game or the popup by hand at the start of a run. Either the AI starts by itself, or the user presses **F10** once. This PR builds the F10 route and keeps every other safety device. The "starts by itself" route stays OFF (section 6).

## 2. What F10 is
One **hardware** F10 key press while the game window is in front. It is the user's explicit consent to ONE first-contact click of the advisor run: the first popup (`act2.ps1 -a popup-dismiss`) or the first combat click (`act2.ps1 -a click`, the D-064 first-click path). It replaces the manual click; it does not replace any evidence about WHICH slot the game has loaded, except where stated in section 3.

### 2.1 Where the code lives
| Part | Where | Runs as |
|---|---|---|
| Hardware F10 detection: listen-only `WH_KEYBOARD_LL` hook, injected-event rejection, no modifier, one press per physical press, game in front, event age <= 1 s, stop chords reported as cancel | `crates/dd-ui/src/control/start_key.rs` (pure filter, tested on Linux), `crates/dd-ui/src/win32/safety.rs` (`StartKeyHook`, hook thread, the only `SetWindowsHookEx` site) | **dd-advisor.exe** (own hook thread; the overlay thread polls its channel) |
| Consent tracker: when a press mints a grant, what keeps it alive, when it dies | `crates/dd-app/src/start.rs` | **dd-advisor.exe** |
| Wiring, heartbeat fields `f10_*`, popup anchor kind `f10`, F10 requirement of `first_click_ok`, `--no-f10`, `--auto-first-click` | `crates/dd-app/src/main.rs`, `crates/dd-app/src/popup.rs` | **dd-advisor.exe** |
| Re-check of the grant right before the click, single use per press, per-game-process click budget, "the F10 key is the user's last input" | `tools/pc-helpers/firstclick.ps1` (`Test-F10Grant`, `Get-F10Uses`, `Test-F10Idle`, `Test-FirstClickGate`), `popup.ps1` (`f10` anchor in `Test-PopupDismissGate`), `act2.ps1`, `act_msg.ps1` (intent lines carry `f10=<press ms>`, idle rule) | **PowerShell helpers** (the only code that sends a click) |
| STOP file, 1280x720, verified Darkest process, one click per call, verified advisor build | unchanged | PowerShell helpers |

dd-advisor never sends input. The advisor decides what the heartbeat says; the helpers decide whether to click, from the heartbeat, the OS and the actions log.

## 3. Gates: what F10 satisfies, what remains
### 3.1 Popup (`popup_anchor_kind = "f10"`)
Satisfied by F10 (replaced):
- `no_anchor_chain` and `episode_not_after_play` (D-073 H1: a battle proven by this process followed by an unbroken chain). F10 is the user-supplied anchor for the FIRST popup of a run.
- The "5 popup heartbeats" streak: kept at 5 (10 s) but counted by the grant.
- D-076's `POPUP_FIRST_START_LATCH` and `--popup-first-start`: not needed, F10 is the consent that route lacked (R1, section 5 T3). **This whole route is latched off in the shipped build (section 0).**

Remain, checked by the advisor at press time and on every heartbeat while the grant lives, and again by `popup.ps1`/`act2.ps1` before the click:
- Hardware press, game window in front at the press and at each heartbeat (`dd-ui`), game process identity (PID + creation time) read <= 3 s ago, unchanged since the press.
- Reading stable >= 5 heartbeats (10 s): same screen kind, same single popup button, same state signature, same process, no `none`/`unknown`, no gap > 3 s.
- Single known button with a **verified** registry entry (`popup_dismiss_close` only today).
- `profile_1` (never `profile_0`), under the detected Steam save folder; advisor uptime >= 30 s.
- Every other slot **quiet since the game process start** (names and modification times only, `slot_quiet`; not since the advisor start: stricter than D-073).
- `profile_1`'s raid file written after the game process started and within 30 min (D-076 R2 evidence kept).
- No battle anchor (the battle chain owns the popup then).
- The badge `1 . 100%` on the dismiss button presented >= 1 s (D-068/D-070).
- STOP file absent (the advisor now reads it too; unknown path = present), no stop chord (Pause, Ctrl+Break, Ctrl+Shift+Backspace) seen in this run.
- Grant TTL 120 s from the press, bound to the exact reading (a changed button, state signature or process voids it; a void grant is never revived, a new press is needed).
- Helpers: one click per call, single use per press (`f10=<ms>` in the intent lines), **one first-contact click (`process_save` or `f10`) per game process** and only for a popup that was up before any `POPUP_DONE` of that process (D-076 F2/F5, mirrored), at most 4 popup clicks per hour, 5 s pacing, reason, one verified Darkest process, 1280x720, game in front, `act2` caps, expiry 2026-12-26, verified advisor build.

### 3.2 First combat click (`first_click_needs_f10`, default true)
Satisfied by F10: **nothing of D-064/D-065.** The identity evidence of a battle (strict screen-vs-save party match incl. the acting hero, stable 5 heartbeats, `save_in_battle`, raid file age, watched slot idle, other slots quiet, first battle of the run, advisor uptime) cannot be replaced by a key press without opening `profile_0` (a battle on screen carries party data that a spare slot's save can contradict; a key press cannot). So F10 here is the **consent** on top of the existing gates:
- The heartbeat's `first_click_ok` additionally needs a live combat grant (blocker `f10_not_pressed`); the helpers refuse when `first_click_needs_f10` is true and no fresh grant is in the heartbeat, and refuse a heartbeat of an older build (field missing).
- The grant itself needs: all D-064/D-065 gates open, screen stable >= 10 s, a ranked action and the combat badge presented >= 1 s, game in front, `profile_1`, others quiet since the game start, STOP absent.
- Consequence, stated plainly: **where the D-064 gates are closed (for example `party_mismatch` or `raid_age`), F10 does not open them.** If the user wants F10 to lift a D-064 gate for combat, that is a new relaxation needing its own decision and security review (section 8, question 1).

### 3.3 The idle rule
`act2.ps1` refuses while the user's last input is not ours (idle < 60 s). The F10 press is the user's input, so it would block its own click for 60 s. With a grant, the rule now passes only if the **last input on the PC is the F10 key itself** (`Test-F10Idle`: last input at most 1 s after the advisor's last F10 key event and at most 2 s before it). Any later key or mouse move refuses, as before.

## 4. Flags (all in dd-advisor.exe)
- Default: F10 listener on (overlay mode) and F10 required for the first combat click. The popup F10 route is latched off (section 0), so the first popup click still needs the user's own manual click until the latch is opened by decision (`--popup-first-start` stays latched too).
- `--no-f10`: no listener. Then no F10 grant can exist and the first-click paths stay closed: fail closed. Use it when F10 must not be read at all.
- `--auto-first-click` (**default OFF**): the D-064 first combat click needs no F10, exactly as before D-081. This is "starting automatically" for combat; it relaxes nothing of D-064 and adds nothing. Leaving it off is the safer state; turning it on is the user's/CEO's decision.
- Automatic start for popups: `--popup-first-start` (D-076) remains the only automatic option, remains latched (`POPUP_FIRST_START_LATCH = false`) and OFF. Not touched here.
- The meaning of F10 in D-058 (auto-play toggle) is not wired in dd-advisor today (`SafetyRoot`/hotkeys are not installed by the binary). `start_key.rs` has a test that the start key equals the D-058 `AssistMode` chord so the two cannot drift silently. When auto-play is wired, F10 must not do both: the CEO/user must pick the key then.

## 5. Threat and bypass analysis
| # | Threat | Control | Residual |
|---|---|---|---|
| T1 | A program injects F10 (SendInput, scripts, another agent) | LL hook flags `LLKHF_INJECTED`/`LOWER_IL_INJECTED` and our `dwExtraInfo` tag are rejected, injected key-up cannot re-arm; `StartPress` cannot be built outside dd-ui; the PC helpers send mouse clicks only (CI guard forbids keyboard injection everywhere) | A driver-level injector without the flags (same as the D-058 Confirm gesture) |
| T2 | Forged heartbeat claims a grant | Heartbeat trust is unchanged (verified build hash, running advisor, log written <= 5 s; README "heartbeat forgery is a residual risk") | Anything that can write the advisor log |
| T3 | F10 on `profile_0` or another slot | Watched slot must be `profile_1`; others must be quiet since the GAME START (no write, no raid file); popup also needs `profile_1`'s raid written after the game start; combat also needs the strict party match against `profile_1`'s save | **R1**: user presses F10 while `profile_0` is loaded and nothing was written there since the game started, and `profile_1`'s raid file was written earlier in the same process. On a popup nothing can contradict that (a popup carries no slot data); the F10 route trusts the user's attestation there. Mitigation: the click is a measured tutorial close X, the window is 120 s and one click per game process. Closing R1 needs a slot identity signal (E7 in `phase0-recon.md`, candidate memory string, D-076 section 8). |
| T4 | Stale/old press used later | Press <= 4 s old at the heartbeat that mints, TTL 120 s, bound to the reading, never revived, single use per press (helpers), per-process budget | Within the TTL on the same unchanged reading |
| T5 | F10 held / repeated | One press per physical press at the hook; a press while a grant lives is ignored and does not extend it | none |
| T6 | Game not in front, or another window in front | Hook checks the foreground process live at the press; advisor checks the game window state every heartbeat; helpers check the foreground window at each click | none |
| T7 | STOP file or stop chord | Refused at press, voids a live grant, no revival when STOP is removed (a new press on a fresh stable reading is needed); a stop chord ends F10 for the run; helpers re-check STOP right before the button goes down | none |
| T8 | Unknown popup / button not verified / several buttons | `popup_button_unknown_or_unverified`; only the table's points can be clicked (helpers take no coordinates) | A popup that looks exactly like the measured tutorial popup but is another dialog (unchanged R3) |
| T9 | Unstable screen (flicker, transition) | 10 s stable run with identical reading and no gap, grant dies on any change | none |
| T10 | Trial rules expired | `F10_EXPIRES_MS` = 2026-12-26 00:00 KST in the advisor, `popup.ps1`, and D-064's own expiry in `firstclick.ps1` | Renewing the trial is a recorded decision |
| T11 | F10 as a second click source (user presses F10 repeatedly to farm clicks) | Per-game-process budget of ONE first-contact click (popup), combat first click once per advisor run (D-064), popup path closed after any earlier `POPUP_DONE` | none |
| T12 | User moves the mouse after F10 | The helper's idle rule refuses unless the F10 key is the last input | none |
| T13 | No badge shown | Popup: >= 1 s presented badge (clock counts only frames the renderer reports as presented). Combat: a combat badge presented >= 1 s and a ranked action are grant conditions; the helper does not read the badge for combat (as today) | Combat badge is checked by the advisor only, not re-checked by the helper (same level as D-064) |
| T14 | New listing/read sites | The F10 route calls the existing `slot_quiet::other_slots_quiet` with the same arguments as D-076 and only on a press or while a grant lives; no `read_dir`, no save read added; the STOP check is a single-file `metadata` | The listing exception (D-064) expires with the trial; the F10 listing stops at the same expiry |

## 6. The automatic option (kept OFF)
Starting with no key press is possible in two ways, both OFF and untouched: `--popup-first-start` (latched) and `--auto-first-click` (D-064 as before). They differ from F10 only in having no human attestation. The F10 route was built so that nothing automatic needs to be switched on.

## 7. Unverified (needs the game / the user's PC)
- That `LLKHF_INJECTED` rejection and the hook behave as documented for the user's keyboard, and that DD1 ignores a key-down of F10 (it uses no function keys per `hotkeys.rs`; the hook never swallows the key). Experiment: press F10 in the game with the advisor running and read `f10_last_key_ms`/`f10_press_ms` in the heartbeat; then try a tool-injected F10 and confirm no grant.
- That GetLastInputInfo's last input equals the F10 key (within the 1 s slack) on the user's PC after a real press, and that `act2.ps1` then passes the idle rule once.
- Whether DD1 writes slots at load/launch (E7): it decides how often "others quiet since the game start" or "raid file written after the game start" refuses. Fail closed either way.
- The F10 status line in the combat panel (section 0) is implemented but has never been seen on screen on the user's PC; its wording and placement are unmeasured. The reason a press was refused is also in the heartbeat (`f10_last_refusal`, `f10_blockers`).
- Heartbeat trust: the helpers trust the advisor's heartbeat fields (as for D-064/D-073); they re-check the grant's age, kind, press, single use and the idle rule, but not the combat badge or the stable streak themselves.
- Whether Windows silently removes the low-level hook (callback timeout) is not detectable from the hook thread; it fails closed (no key, no grant).
- PowerShell tests were written for Windows CI (`windows-latest`); they could not be run in the Linux authoring environment.

## 8. Decisions needed
1. Does the user want F10 to lift any D-064 combat gate (3.2)? Recommendation: no.
2. Decided (CEO, option (b)): the popup route ships latched off until E7 / a slot-identity signal exists; R1 is therefore not accepted live. Opening the latch needs a new recorded decision and security review.
3. `--auto-first-click` default OFF changes today's live behaviour (the first combat click now needs F10). Confirm.
4. F10's D-058 meaning (auto-play toggle) when auto-play is wired.

## 9. Tests
Rust (run on every OS in CI): `dd-ui` `control::start_key::tests` (hardware vs injected incl. tagged, modifiers, auto-repeat, injected key-up, game not in front, stale/future event, other keys, stop chords), `dd-app` `start::tests` (each blocker, unstable readings of every kind, stale/future/boundary press, repeated press, grant death and no revival, stop chord, STOP-file fail-closed), `dd-advisor` `tests::*f10*` (heartbeat level: grant and anchor `f10`, refusals for another slot written after the game start, `profile_0`, STOP file, game not in front, unstable, unknown button, void by STOP file / stop chord, no listener, default needs F10, flags). PowerShell (Windows CI): `tests/firstclick.tests.ps1` (grant kinds, TTL boundaries, expiry, single use, own-call exemption, forged reason, missing field, `--auto-first-click` shape, idle rule), `tests/popup.tests.ps1` (`f10:` block incl. the latch). Heartbeat-level tests with every D-064 gate open (review S2): no press -> `first_click_ok` false with only `f10_not_pressed`; press -> combat grant and `first_click_ok` true and no popup anchor; D-064 closed + press -> no grant (`first_click_gates_closed`); the popup route latched in the shipped build; the HUD status line. Mutation results: see the PR description.
