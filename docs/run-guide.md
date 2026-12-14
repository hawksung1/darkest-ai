# Run guide: starting dd-advisor when you get home

This page is the short, practical version of `README.md` for the person who sits down at the PC and wants to run `dd-advisor`. It does not claim the AI plays or clears the game. It does not. Today the shipped program shows combat advice; a narrow, gated set of single clicks exists only in developer helper scripts (see section 3). Last checked against the code on 2026-12-14. Nothing here has been measured on more than one PC.

Placeholders: `<Steam>` = your Steam install folder, `<ID>` = your Steam user ID, `<user>` = your Windows user name.

## 1. Start dd-advisor from the latest CI-built zip

There is no tagged release yet, so use the zip that CI builds on every run.

1. Open the repository's Actions page, pick the newest green `ci` run on `develop`, and download the artifact `windows-release-zip` (it holds `dd-advisor-<version>-windows-x64.zip` and `SHA256SUMS.txt`). Do not run anything from a red or unfinished run.
2. Verify the hash. In PowerShell: `Get-FileHash .\dd-advisor-<version>-windows-x64.zip -Algorithm SHA256`. The value must equal the zip's SHA-256 printed in that run's log (the packaging step prints it) and the zip's line in `SHA256SUMS.txt`. If it differs, stop and do not run the exe.
3. Extract to a writable folder such as `C:\Tools\dd-advisor\` (not `Program Files`, not the Steam or game folder; logs go next to the exe). SmartScreen may warn: the exe is unsigned.
4. Start the game first (windowed, 1280x720), load the spare campaign, then in PowerShell in the extracted folder:

```
.\dd-advisor.exe advise --save-dir "<Steam>\userdata\<ID>\262060\remote\profile_1" --overlay --seconds 5400
```

Use `profile_1` (the spare slot) only. **Never pass `profile_0`**: it is your real campaign and the program refuses it by name and by real path. Do not point it at any slot you actually play.

Useful options (full table: `README.md`, "Command line"):

| Option | Use |
|---|---|
| `--overlay` | Show the click-through panel over the game. Without it you get only logs and PNG frames. |
| `--seconds N` | Run length; default 900 (15 min). 5400 is 90 min. |
| `--hide-in-background` | Hide the panel while another window is in front of the game. |
| `--no-screen` | Advise from the save only (slower, "saves only" note). |
| `--act-dry-run` | **Experimental, no input.** With `--overlay`: the panel also says what the Actuator WOULD click (target, pixel, percent). Installs no input backend. Procedure: `docs/phase0-recon.md` W1-W2. |
| `--act` | **Experimental, OFF by default, not run on the PC yet.** With `--overlay`: carries out the advised action with the mouse, one click at a time, each after its badge and your F9 press; stop key and the STOP file stop it. Spare slot only. Read `docs/design/dd-act.md` section 12 and run the W-procedures first. |
| `--act-auto` | With `--act`: ask to turn on auto-play (one more F9). |
| `--out-dir DIR` | Where `advice.jsonl` and `frames\` go (default `logs\advice` next to the exe). |
| `--game-dir DIR` | Only if Steam detection fails. |
| `--no-png`, `--rollouts N`, `--locale en` | Fewer files, simulator playouts per action (default 200), panel language. |
| `--popup-first-start` | Default off and latched off in code until experiment E7 is recorded; do not rely on it. |

Stop the advisor with Ctrl+C or by closing its window. It prints `watching <folder> for N s (read-only); log ...` when it is running.

## 2. Your checklist

1. The zip hash matched (section 1).
2. The game is in front, windowed, client area exactly 1280x720. Other sizes or fullscreen are untested; a non-16:9 client area is not read at all.
3. You loaded the **spare** campaign in `profile_1`, and `--save-dir` ends in `profile_1`.
4. Only one Darkest Dungeon is running, and it was started before the advisor.
5. If the tutorial popup is on screen, close its X yourself once (top right of the popup). The advisor does not do this for you today (the automatic popup path is gated off, see section 4), and while a popup is up the panel is hidden and nothing is advised.
6. Enter a battle. Within a second or two of a hero's turn starting, the panel with "Recommended actions" should appear.
7. To halt the developer helper scripts at once (if any are in use): create an empty file `%USERPROFILE%\dd-watch\STOP` (folder `dd-watch` in your user profile; create the folder if needed). While it exists every helper refuses to send input; delete it to allow input again. `dd-advisor.exe` itself does not read this file, because it sends no input; stop it with Ctrl+C. Taking over the mouse also pauses the helpers (they require that you were idle).

## 3. What is automated today, and what is not

| Area | Today | Notes |
|---|---|---|
| Combat advice (ranked skills/targets, click badges) | Works in live tests on one PC | `dd-advisor.exe advise`. Tested only on build 28385, windowed 1280x720, spare slot. Advice appears 0.2-0.7 s after a save write; the move-to-next-hero case is 3-12 s, bounded by the game. |
| HUD percentages | Shown, **uncalibrated** | Share of rollouts in which an action was best, whole percents summing to 100; expedition and campaign headlines show "n/a". Weights are placeholders. A ranking aid, not odds. |
| Combat auto-play (clicks) | Narrow, gated, not in the exe | `dd-advisor.exe` never sends input. Single clicks come only from developer PowerShell helpers (`tools/pc-helpers/`, not in the zip), one action per call, and only when the advisor's heartbeat says every gate is open (profile_1 only, battle on screen, party matches the save, other slots quiet, user idle, pace limits). The first-click permission expires 2026-12-26 unless renewed (D-064/D-065). A ConfirmGate and an emergency stop are required by the rules for anything wider; no autonomous loop exists. |
| Tutorial popup close | Gated, unproven in a real run | Helper path under D-073; first-start variant default off. |
| Dungeon walking | **Not yet** | Planner and map snapshot exist as pure code; no click path; measurements M1-M7 not run. |
| Town (treat, upgrade, recruit) | **Not yet** | `dd-plan` town module exists; not wired to the app; no click path. |
| Expedition prep (party, supplies) | **Not yet** | Rule-phase planner only; not wired; no click path. |
| Camp | **Not yet** | Rule-phase camp planner only; not wired; no click path. |
| Screen routing / live reads for the above | **Not yet** | `router.rs` and `plan_live.rs` (PR #70) are pure and not wired into dd-app; screen readers for town, prep, camp and dungeon screens are unmeasured. |
| Clearing the game | **No** | This is the long-term goal in `docs/roadmap.md`, not something you can expect today. |

So at home you should expect: a panel in battles, nothing outside battles, and no AI playing the game by itself.

Pending work, not in any verified build yet:
- PR #75 (F10 start, pending independent security review) is intended to replace the manual first click with pressing F10 once. It is pending and NOT in any verified build; until it is reviewed and merged, the manual first click described above still applies. After review it ships as **combat F10 consent only**: pressing F10 (game in front, the panel says it is ready for `profile_1`) is the user's consent for the first combat click, and it opens none of the existing first-click gates. The **popup** F10 route is latched off (`f10_popup_latched` is true in the heartbeat), so the first popup still needs the manual click. `--auto-first-click` (default off) restores the old automatic first combat click; `--no-f10` turns the key listener off.
- PR #76 (`dd-act` input module) is pending, so `dd-advisor.exe` still sends no input today.

## 4. Gate blockers in the heartbeat

Every 2 seconds the advisor writes a `heartbeat` line to `advice.jsonl` (in the output folder). `first_click_blockers` and `popup_blockers` / `popup_first_start_blockers` list the conditions that are currently failing. An empty list means that gate is open. A blocker is not an error: it says why no helper click is allowed. A closed gate is the safe default.

| Blocker | Meaning | What to do |
|---|---|---|
| `watched_slot_changed` | The watched slot changed since the advisor started in a way the gate does not accept. | Usually nothing: it clears when the slot is quiet. If it stays, restart the advisor after you finish what you were doing in the game. |
| `raid_age` | The slot's `persist.raid.json` is missing or older than 6 hours (or from the future). | Play a turn so the game writes it, or restart the battle. Not an error for advice. |
| `save_written_in_battle`, `not_first_battle`, `battle_start_unknown` | The first-click permission is for the first action of the first battle the advisor run saw only. | Normal after the first battle. Restart the advisor to get a new "first battle". |
| `other_slots_not_quiet`, `save_folder_not_detected`, `not_profile_1` | Another slot changed, the save folder is not the one Steam detection reports, or the slot is not `profile_1`. | Do not play other slots while the advisor runs; use the real `profile_1` path, not a copy. |
| `uptime`, `screen_streak`, `party_not_stable`, `party_mismatch` | Advisor too new (under 30 s), battle screen not seen in 5 reads in a row, or the on-screen party does not match the save. | Wait; check the game is 1280x720 and in front. |
| `expired` | The permission window ended (2026-12-26). | Needs a renewed approval; not something to bypass. |
| `popup_streak`, `popup_not_stable_long_enough` | The popup has not been on screen long enough (5 reads, or 15 for the first-start anchor). | Wait, or close the popup yourself. |
| `not_popup_screen`, `popup_button_or_state_unknown`, `button_unknown`, `button_unverified` | No popup is on screen, or the close button is not a measured one. | If a popup is blocking the game, close it by hand. |
| `no_anchor_chain`, `anchor_too_old`, `episode_not_after_play`, `game_identity_unconfirmed`, `raid_file_missing` | No battle has been seen in this run to anchor the popup click, it is older than 10 minutes, or the game process is not confirmed. | The popup path stays closed. Close the popup by hand and enter a battle. |
| `badge_not_shown` | A click's badge must be visible for at least 1 s first. | Use `--overlay`. |

If a blocker is not in the table, look it up in `crates/dd-app/src/main.rs` (`first_click_blockers`) or `crates/dd-app/src/popup.rs` (`popup_dismiss_blockers`).

## 5. Troubleshooting

See the full table in `README.md` ("Troubleshooting"). The short list:

- Usage text and exit: run `advise` with `--save-dir` from PowerShell, not by double-click.
- `Darkest Dungeon was not found`: add `--game-dir "<Steam>\steamapps\common\DarkestDungeon"`.
- `no single running Darkest Dungeon process ...`: start the game first; close a second copy.
- Save folder refused: you pointed at `profile_0` or a non-slot folder; use the spare slot.
- Panel not shown: not in a battle (hidden by design); popup or loot window on top; client area not 16:9 ("screen unknown"); game not the active window (click it, or see `--capture-in-background`, an experiment); game restarted (restart the advisor).
- Nothing at all: run `.\dd-hud-demo.exe`. If its sample panel shows, the overlay works and the issue is game state.
- Percentages look odd: they are uncalibrated.
- Stuck on a popup with the panel hidden: close the popup by hand. A popup before any battle is a known dead end for the automatic path (feedback FB-010..FB-013 in `docs/status/feedback-backlog.md`).

When reporting a problem, send the last lines the advisor printed, your Windows version, display mode and resolution, and the `dd-hud-demo` summary. Do not send save files or your Steam ID. The log lines contain hero classes and HP; read them before posting.
