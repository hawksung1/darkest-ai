# PC helpers for live play-tests

PowerShell helpers for the advice-mode play-tests on the test PC
(`docs/research/advice-mode-playtest.md`). They are the authorized one-action-per-call PC tools of D-052/D-060
(D-061, accepted by the user 2026-12-12). They are not part of the
product, and the release zip does not include them.

**`act2.ps1` is the only input gate** (since D-063: `act2.ps1` and the experimental `act_msg.ps1`; the D-061 row itself is unchanged). Every input (mouse clicks only) goes
through it, and it runs all checks right before each input:

- **STOP file:** `%USERPROFILE%\dd-watch\STOP` halts every helper. Delete it to allow input again.
- **Reason:** each input action needs a meaningful reason (12+ characters, 3+ words), different from the reasons of the last 10 actions. It is logged in `dd-watch\actions.log` before the action.
- **Game process:** exactly one `Darkest` process, and its image must be `<Steam library>\steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe`. The library is detected from the registry and `libraryfolders.vdf`.
- **Game window:** already in front (the helpers never take focus), with a 1280x720 client area.
- **A battle played in the watched spare slot (input only in battles):** the advisor's newest `heartbeat` log line (written every 2 s) must be at most 5 s old, name a profile other than 0, and show the battle screen. The dungeon, title and profile screens are refused. The heartbeat must also have `slot_live`: the slot's save says a battle is running, and its raid file was written at or after the moment the screen first showed this battle (2 s slack). There must be a raid write after our previous action (every hero action writes one). And `agree` must hold: within the last 10 s, the party on screen matched that slot's party (hero count, HP within 15 %, the acting hero's portrait learned for that rank's hero). Portraits are learned only while `slot_live` holds. So a battle in another profile, even with the same classes in the same ranks at full HP, is refused: it does not write this slot's raid file.
- **User away:** the last input on the PC was ours (within 700 ms) or at least 60 s ago. Idle time uses unsigned tick arithmetic, so it is safe across counter wrap.
- **Pace:** at least 5 s between actions, and at most 150 actions in 3 hours.
- **Click point:** inside the client area, and the window under it (root ancestor) is the game's window. This is checked again right before the mouse button goes down. A second click (skill, then target) re-runs the checks first.
- **No keyboard input:** the A/D/W key action was removed. Input is battle-only, and battles need only clicks.
- **A click the game ignores blocks further actions:** every hero action writes the slot's raid file, and the next action needs a raid write newer than the previous `DONE`. If the game ignored a click (an animation, a popup), every further action is refused until the raid file is written again. This means the game advanced, or the user acts. Look at the screenshot before going on; there is no override.
- **Advisor logs are never written by agents:** only dd-advisor writes `advice.jsonl` and its heartbeats. Agents and helpers only read them, and never write, edit or fabricate them (D-061).
- **Logging:** if the log cannot be written, nothing is sent. An action without a `DONE` line blocks the next call.
- **Screenshot:** taken with `PrintWindow` of the game's own client area, never a copy of the screen.

No loops and no auto-follow: a helper never plays the advisor's choice by itself.

| script | what |
|---|---|
| `act2.ps1` | one click (optionally a second click: skill, then target) on the game, then a screenshot |
| `act2.ps1 -a popup-dismiss` | D-073 (accepted): one click on the one known dismiss button of a modal popup (no coordinates; `popup.ps1` holds the table and the gate: popup on screen for 5 heartbeats, advisor popup gate, one per popup, 4 per hour; D-076: with the advisor flag `--popup-first-start` (default off) a popup that is up with no battle played may use the `process_save` anchor, see `docs/research/popup-first-start.md` section 7); the close X is `verified: true` (position measured from one frame, click result pending), the continue button stays `verified: false` and is refused |
| `focus.ps1` | D-062: brings the game window to the front (restore if minimized; no input, no move/resize) when the user has been idle >= 120 s, at most once per 10 min, with a reason; then `act2.ps1` can act |
| `act_msg.ps1` | D-063 experiment: one click sent as posted mouse messages to the verified game window (game in the background or on another virtual desktop); every `act2.ps1` gate except game in front / user idle / window under the point; needs dd-advisor `--capture-in-background` |
| `turn.ps1` | one battle action (skill slot + target) through `act2.ps1`; logs the advice shown before the click, the action taken and the reason |
| `latency.ps1` | read-only: turn start to advice (median/p95), click to turn start, correct-hero rate per record |

CI forbids input-sending calls everywhere, with these narrow per-file exemptions:

- `mouse_event` and `SetCursorPos` are allowed only in `tools/pc-helpers/act2.ps1`.
- `PostMessage*` is allowed only in `tools/pc-helpers/act_msg.ps1` (D-063 experiment, mouse messages only) and, once the investor decision proposed in `docs/design/background-input.md` is recorded, in the one Rust file `crates/dd-ui/src/win32/bgpost.rs` (the diagnostic `dd-advisor bg-probe`).
- `SetWindowsHookEx*` is allowed only in `crates/dd-ui/src/win32/safety.rs`, the emergency-stop keyboard hook, which only listens.
- `SetForegroundWindow` is allowed only in `tools/pc-helpers/focus.ps1`. The other focus or activation calls (`BringWindowToTop`, `SwitchToThisWindow`, `SetActiveWindow`, `AllowSetForegroundWindow`, `LockSetForegroundWindow`, `SetFocus`, `AttachThreadInput`, `OpenIcon`, `FlashWindow*`) are allowed nowhere. `ShowWindow` is allowed only in `focus.ps1` and, in `crates/dd-ui/src/win32.rs`, only as `ShowWindow(self.hwnd, ...)` on the overlay's own window.

`SendInput`, `keybd_event`, `SendMessage*` (including `SendMessageTimeout*` and `SendMessageCallback*`), `BroadcastSystemMessage*`, `SendDlgItemMessage*`, `SendNotifyMessage*`, `PostThreadMessage*`, and in scripts `SendKeys`, `SendWait` and `WScript.Shell` are allowed nowhere. Neither is any DllImport `EntryPoint =` renaming, nor `[Cursor]::Position`, UI Automation (`InvokePattern`, `UIAutomation`), `AppActivate`, or input tools (`nircmd`, AutoHotkey / `.ahk`, `xdotool`). The names are matched as bare identifiers with word boundaries, so imports, aliases and comments count too.

**Window-message experiment (D-063).** `act_msg.ps1` posts mouse messages to the game window while the user keeps using the PC.
- dd-advisor must run with `--capture-in-background`. This also hides the panel whenever the game is not in front, unless `--show-in-background` is given; otherwise the topmost panel would cover the user's own windows.
- Background frames that are identical to the previous one are not read, so a stale frame never keeps the heartbeat on "combat".
- While the game is in front, the act2 idle rule still applies: the user must have been idle 60 s, or the last input was ours. D-063 says "user idle" is replaced; as implemented (review of #24), the idle rule is dropped only while the game is in the background.
- **Open question:** during the ~90 ms between button down and up, SDL may capture the mouse, and the user's real mouse could be misrouted to the game. This is unverified and is checked once in the first experiment.
- The experiment ends for review after its first results, or after 14 days (2026-12-26), whichever comes first.

**Focus helper caveat (D-062).** `focus.ps1` waits until the user has been idle for at least 120 s, and checks this again right before the call. A user who stopped typing for more than 2 minutes and then starts again can still see the game jump in front mid-typing. The idle gate is the protection against this, and it must not be loosened. The STOP file stops the helper at once.

**First click of an already running battle (D-064, expires 2026-12-26).** If dd-advisor starts while a battle is running, `slot_live` stays false until the game writes the raid file, and it does that only after a hero acts. Then, and only for the **first action of the first battle this advisor run sees**, the helpers accept the advisor's `first_click_ok` in place of `slot_live` and `agree`. A skill and its target in one call count as one action. `first_click_ok` holds only when all of these hold:

- the watched slot is profile_1, and its parent folder is the save folder Steam detection reports;
- the advisor has run at least 30 s, and the battle screen showed in 5 heartbeats in a row;
- the strict party check against the save passed within 10 s: hero count, HP within 0.10, and the acting hero on screen is the one the save's battle record names;
- the save says a battle is running, its raid file is at most 6 hours old (D-065; was 15 minutes under D-064), and it predates this battle;
- every other slot folder (profile_0, which must exist, and any other campaign) has no raid file, and neither the folder nor any entry in it changed since the advisor started. `dd_app::slot_quiet` reads only entry names and modification times, never contents;
- it is before 2026-12-26 00:00 KST.

The first click is used up by any `INTENT`, `STEP`, `DONE` or `ABORTED` line at or after that battle's start, read from the whole actions log. It is allowed once per advisor run: a battle that re-starts on screen, after a popup or a later battle, never re-opens it. After that first action, `slot_live`, `agree` and the raid-write-after-the-previous-action rule apply again. Every other gate stays. The `INTENT` line logs `first_click=True`.

**Heartbeat forgery is a residual risk.** Anything that can write the advisor log could forge a heartbeat. This is a rule, not enforced. The helpers only check that the log file was written within 5 s, and that the heartbeat's process is a running `dd-advisor` whose image is under `dd-watch\bin-*` and whose SHA-256 is listed in `dd-watch\verified-builds.txt`. The agent writes that list after matching the build against the CI log, so it proves no more than that.

**D-064: the code is stricter than the decision row.** The D-064 row names profile_0. The code also requires all of the following; the row stays as accepted:
- every other slot is quiet, not only profile_0;
- each slot folder's own modification time has not changed;
- the watched slot's parent is the save folder Steam detection reports;
- it is the first battle of the advisor run, and the save predates that battle.

A skill-then-target call is one action: its second click re-uses the first-click path of the same call (`firstclick.ps1`, tested on CI). A second call in the same battle is refused.

**Why is the first-click gate closed?** The heartbeat's `first_click_blockers` lists each failed D-064 condition:
- `expired`
- `not_profile_1`
- `uptime`
- `screen_streak`
- `party_mismatch`
- `party_not_stable` (D-065)
- `watched_slot_changed` (D-065)
- `save_not_in_battle`
- `raid_age`
- `save_folder_not_detected`
- `other_slots_not_quiet`
- `battle_start_unknown`
- `not_first_battle`
- `save_written_in_battle`

The list is for reporting only; it changes no condition. The live run on 2026-12-13 would have shown `["raid_age"]` (a save 51 minutes old).

**D-065 (2026-12-13).** The first-click raid-file age limit is 6 hours instead of 15 minutes, so a battle left waiting for its first action can still be played. In return:
- the strict party check uses HP within 0.05 and must pass in 5 heartbeats in a row on an unchanged screen state;
- profile_1 itself must be idle: neither its folder nor any entry changed since the advisor started.

All other conditions are unchanged.

What the identity proof rests on (review of #29): with the 6-hour limit, the raid-file age says little. The proof that the game is playing this battle on profile_1 rests on two checks:
- all other slots are quiet (no raid file, nothing changed since the advisor started);
- the strict party match against profile_1's save is stable (hero count, HP within 0.05, the acting hero, 5 heartbeats on an unchanged state).

profile_1 being idle since the start is consistent with a battle waiting for its first action. It does not prove more.

**First-click raid-write check scoped to the advisor run (D-067, expires 2026-12-26).** On the D-064 first-click path, the "raid write after our previous action" check counts only `DONE` lines at or after the OS start time of the verified advisor process the heartbeat names. A new advisor run proves the slot's identity afresh, so a click an earlier run sent and the game ignored no longer blocks it. Live run 2026-12-13: `t02` of the previous run blocked the first click of the run on ccadf04.

The same process start time bounds the first click itself (review of #36). Refusals, all fail closed:
- the first click is used up by any `INTENT`, `STEP`, `DONE` or `ABORTED` line at or after the process start.
- `battle_seen_ms` in the future, or earlier than the process start.
- no advice record written by this advisor process (a decision record newer than its start).
- restart loop: the `INTENT ... first_click=True` lines of the whole log are counted. Another advisor run's first click needs a raid write of the watched slot after the previous first-click action, and there may be at most 3 first clicks in any hour.

The ordinary (`slot_live`) path keeps the full check, and D-066 never applies on the first-click path. `act_msg.ps1` is scoped the same way. Code: `Test-FirstClickGate` and `Get-LastDoneForRaidCheck` in `firstclick.ps1`. Tests in `tests/firstclick.tests.ps1` replay the heartbeat path: the first-click path, the call's own pair re-check, then the ordinary path; restarts; forged times.

Clarification (the D-067 row stays as written): the row names "a fresh advice record" among the identity proofs. The helpers enforce only that an advice record of this advisor process exists. They do not enforce an age limit such as 10 s: the advisor writes a record only when the save or the screen state changes, so on a battle screen waiting for input the latest record can be much older (39 s in the run on ccadf04). Freshness rests on the heartbeat, which must be at most 5 s old and carry `first_click_ok`; the advisor recomputes that every heartbeat from the strict party check of the last 10 s.

**One retry after a click the game ignored (D-066, expires 2026-12-26).** Every hero action writes the raid file, so the helpers refuse every action until the watched slot's raid file has been written after our previous action (D-061). A click the game ignores writes nothing: a skill click alone, or a target-only click when no skill was selected (live run 2026-12-13: the reader took a gold skill frame for a selection, and the target-only click only opened the enemy panel). Without a retry rule, that blocks every later click. `act2.ps1` now allows ONE retry (`noop.ps1`, tests in `tests/noop.tests.ps1`) when all of these hold:
- the previous call's `INTENT` line records `slot_live=True` and `agree=True`: identity was already proven by an earlier raid write. Never after, and never as, a first-click (D-064) action.
- the previous call was a selection or info click: either a single click that ended with `DONE` (`x2=-1`), or a skill-then-target call that stopped after `STEP` (`ABORTED`, no `DONE`). A completed skill-then-target call never qualifies.
- the advisor's `state_sig` equals the `sig=` recorded in that `INTENT` line, and `state_sig_since_ms` is at or before that `INTENT`. The signature covers the screen's context, HP bars (5 % steps) and debounced acting hero, plus the save's state hash; it leaves out the selected skill and the right-hand panel.
- the previous call ended at least 12 s ago. Measured 2026-12-13:

  | Lag | Value | Source |
  |---|---|---|
  | Click to raid write, hero action | 2.2 to 3.9 s | `docs/research/save-timing-experiment.md` |
  | Last hero click to the round-start write | up to 8.9 s | same |
  | Click to raid write, live run | 2.24 s | `t01` DONE in `actions.log` to the next `raid_mtime_ms` in the advice-v14 heartbeats |
  | Save to advice | median 0.41 s, p95 0.63 s, max 0.70 s | 96 save changes in the advice-v* logs |

  8.9 s + 0.7 s + margin = 12 s.
- every retry click repeats a point of the previous click, or lies on a clickable the advisor's latest advised record offers (its badges, or the target of a top-3 ranked action), within 25 px across and 40 px up or down.
- no `INTENT ... retry=1` line since the slot's last raid write (at most one retry per write).
- every other gate: STOP file, reason, 5 s spacing, caps, battle screen only, `agree` now, verified advisor build.

`INTENT` fields are read only from the fixed prefix before ` label=`. The free-text reason comes after it. `-name` (the label) must match `^[A-Za-z0-9_-]{1,32}$` in `act2.ps1` and `act_msg.ps1`. The retry's `INTENT` line logs `retry=1`. The grant holds for the whole call, so its own second click re-checks without asking again. `act_msg.ps1` (D-063 experiment) has no retry.

## First live popup click (D-073, accepted; head runs it, nobody else)
`act2.ps1 -a popup-dismiss` may click only `popup_dismiss_close` (1007,115); `verified` means: position measured from one frame, authorised for the first live click test, click result pending (tutorial/item-explanation popup only). Nothing else is verified: the continue button (640,672, on Embark) never clicks.

Preconditions (all must hold; the advisor and `popup.ps1` refuse otherwise):
- dd-advisor is a verified build (SHA-256 in `verified-builds.txt`), running `--save-dir` on `profile_1` only, started at least 30 s ago; no STOP file; exactly one Darkest process (its PID and start time are in the heartbeat); the game is in front at 1280x720 and the user is away (act2 rules).
- A battle in `profile_1` was played with the advisor running (so an anchor exists: heartbeat `slot_live` and `agree`), then a tutorial popup appears right after play and stays up for >= 5 heartbeats (10 s) with the HUD badge `1 · 100%` on its X for >= 1 s.
- Read the newest heartbeat first (`advice.jsonl`): `"screen":"popup"`, `"popup_dismiss_ok":true`, `"popup_blockers":[]`, `popup_episode_ok:true`, `popup_anchor_ms` <= 10 min old, `popup_game_pid`/`popup_game_start_ms` equal to the running Darkest, `popup_button` `{"name":"popup_dismiss_close","x":1007,"y":115,"verified":true}`, `popup_badge_ms` >= 1000. Look at a `PrintWindow` screenshot: the popup is the tutorial kind (a "Blood"-like explanation with a red X at its top-right), nothing else is open.
- Command (one call, no coordinates): `act2.ps1 -a popup-dismiss -log <advice dir> -name p01 -reason "<your own words, 3+ words>"`.

Expected `actions.log` lines: `POPUP_INTENT popup_since=<ms> x=1007 y=115 label=p01 reason=...` then `POPUP_DONE popup-dismiss label=p01`. Expected advice log: a heartbeat with `screen` other than `popup` within ~5 s, and a `popup` log line with `button:null` or none. Expected game: the popup closes, the dungeon screen is back, no raid-file change is required.

Extra checks for this first click (head, by hand):
- Read the last 3 heartbeats: abort if `popup_button` differs between any of them, if `profile` is not 1, or if `popup_blockers` is non-empty at the second read right before the call.
- A `PrintWindow` screenshot does not contain the overlay, so it cannot show the badge: the badge is proven only by `popup_badge_ms` >= 1000 in the heartbeat.
- Create the STOP file right after `POPUP_DONE` and keep it until the result is recorded. Record the evidence (`dd-advisor read-png` measures before and after, the `POPUP_*` lines, the heartbeats around the click) in `docs/research/advice-mode-playtest.md`.
- No other agent calls `popup-dismiss` until that result is recorded (also in `docs/HANDOFF.md`). Present failures of the overlay are not counted in the heartbeat [known gap, advisory 7]; the badge clock only counts frames the renderer reports as presented.
- A further popup click needs a battle proven after the last `POPUP_DONE` (a new `popup_anchor_ms`): a flicker or a hover reading never repeats the click.

Repairing the log: if `act2.ps1` exits 3 ("action sent but DONE not logged") the click really was sent, so an operator who closes the open `POPUP_INTENT` by hand must append `POPUP_DONE popup-dismiss label=<name>`, never `POPUP_ABORTED`; only then the fresh-anchor rule (a battle proven after the last `POPUP_DONE`) still applies.

Abort / stop conditions (any of these: do not call again, STOP file, report): `POPUP_ABORTED` (the reason after it says which gate refused); the popup is still open 10 s after `POPUP_DONE` (the position or the kind is wrong: leave `verified` as is, set it to `false` in `clickables.rs` and `popup.ps1`, and record the measurement); anything else changed on screen (another window, the dungeon moved, a dialog opened); the user touched the PC; `slot` or `profile_0` anything. At most one click per popup episode and 4 per hour are enforced; there is no retry path for popups.

## First-start popup (D-076, default OFF and latched; the head enables it, nobody else)
Two switches, both off: the advisor flag `--popup-first-start` and a compiled-in latch (`POPUP_FIRST_START_LATCH` in `crates/dd-app/src/popup.rs`, `false` until experiment E7 in `docs/phase0-recon.md` is recorded and security-reviewed; flipping it is a reviewed code change). While the latch is `false` the flag does nothing and the heartbeat says `popup_first_start_enabled: false`. The flag appears in no launch script or command line of this repo and must not be added to one before then. Without it nothing changes: `popup_anchor_kind` is `battle` or `null` and a popup that was up before any battle stays unclicked (close it by hand, or play one battle with the advisor running).

When enabled, the heartbeat reports `popup_anchor_kind: "process_save"` once ALL of these held for 15 heartbeats in a row (30 s): one followed Darkest process (PID and creation time), `profile_1`'s raid file written after that process started and within the last 30 min, every other slot quiet since the game process start, the same single known button and the same state signature (no `none`/`unknown`/other screen, no gap), the trial rules not expired, and no battle anchor seen in this advisor run (a battle anchor spends the path). `popup.ps1` re-checks the ones it can (flag and latch via `popup_first_start_enabled`, streak 15, raid time against the real process start, `popup_first_start_quiet_since_ms` equal to it, the kind unchanged at the re-check) and refuses (a) a second `POPUP_INTENT ... anchor=process_save` since the EARLIER of the game process start and the advisor process start (one click per GAME process: restarting the advisor does not grant another) and (b) any `POPUP_DONE` since that start (the path is only for a popup already up before any play). Expected `actions.log` line: `POPUP_INTENT popup_since=<ms> anchor=process_save x=1007 y=115 label=<name> reason=...`. All other first-click rules above (the live result of the close X is still pending, abort conditions, STOP file, the screenshot check) apply unchanged to the first process_save click. Read the heartbeat first: `popup_anchor_kind`, `popup_first_start_blockers` (empty with an anchor), `popup_first_start_stable` >= 15, `popup_blockers` empty.

## F10 = start (D-081; design `docs/design/f10-start.md`)
The user's one explicit consent that replaces the manual first click. dd-advisor listens for a **hardware** F10 press (listen-only low-level hook, game in front, no modifier, injected events rejected) and, only when every condition of the design holds on a stable reading, reports a grant in the heartbeat (`f10_grant_kind` `popup` or `combat`, `f10_press_ms`, `f10_grant_expires_ms`, `f10_quiet_since_ms`, `f10_last_key_ms`; why not: `f10_blockers`, `f10_last_refusal`). The helpers re-check it (`Test-F10Grant`, `Get-F10Uses`, `Test-F10Idle` in `firstclick.ps1`; the `f10` anchor in `popup.ps1`):
- popup (**latched off in the shipped build**: `f10_popup_latched` is true; `popup.ps1` refuses the `f10` anchor unless the heartbeat carries `f10_popup_latched` as the boolean false): `popup_anchor_kind = "f10"` replaces the battle chain for the FIRST popup of a game process (one first-contact click per game process, shared with `process_save`; refused after any earlier `POPUP_DONE` since the process start); the raid-file, quiet-since-game-start, badge, stable-streak and verified-button rules stay.
- combat: `first_click_needs_f10` (default true) adds the F10 grant on top of every D-064/D-065 gate; a heartbeat without that field (an older build) is refused. `--auto-first-click` (advisor flag, default off) restores the pre-D-081 behaviour.
- single use: the intent lines carry `f10=<press ms>`; a press named by an earlier line (fixed prefix only, within +/-1000 ms) is refused; the grant lives at most 120 s and dies with any change of the reading.
- idle rule: the F10 press is the user's input, so `act2.ps1`/`act_msg.ps1` accept it as the last input only (at most 1 s after the advisor's last F10 key event); any later key or mouse move refuses as before.
Everything else is unchanged: STOP file, reason, one verified Darkest process, 1280x720, game in front, 5 s pacing, caps, verified advisor build, never `profile_0`, expiry 2026-12-26. The PowerShell tests (`tests/firstclick.tests.ps1`, `tests/popup.tests.ps1`) run on the Windows CI job.
