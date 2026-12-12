# PC helpers for live play-tests

PowerShell helpers for the advice-mode play-tests on the test PC
(`docs/research/advice-mode-playtest.md`). They are the authorized one-action-per-call PC tools of D-052/D-060
(D-061, accepted by the user 2026-12-12). They are not part of the
product, and the release zip does not include them.

**`act2.ps1` is the only input gate.** Every input (mouse clicks only) goes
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
| `focus.ps1` | D-062: brings the game window to the front (restore if minimized; no input, no move/resize) when the user has been idle >= 120 s, at most once per 10 min, with a reason; then `act2.ps1` can act |
| `turn.ps1` | one battle action (skill slot + target) through `act2.ps1`; logs the advice shown before the click, the action taken and the reason |
| `latency.ps1` | read-only: turn start to advice (median/p95), click to turn start, correct-hero rate per record |

CI forbids input-sending calls everywhere, with two narrow exemptions:

- `mouse_event` and `SetCursorPos` are allowed only in `tools/pc-helpers/act2.ps1`.
- `SetWindowsHookEx*` is allowed only in `crates/dd-ui/src/win32/safety.rs`, the emergency-stop keyboard hook, which only listens.
- `SetForegroundWindow` and the other focus-changing calls (`BringWindowToTop`, `SwitchToThisWindow`, `SetActiveWindow`, `AllowSetForegroundWindow`, `LockSetForegroundWindow`, `SetFocus`) are allowed only in `tools/pc-helpers/focus.ps1`. `ShowWindow` is allowed only there and in `crates/dd-ui/src/win32.rs`, for the overlay's own window.

`SendInput`, `keybd_event`, `PostMessage*`, `SendMessage*` (including `SendMessageTimeout*`), `SendNotifyMessage*`, `PostThreadMessage*`, and in scripts `SendKeys`, `SendWait` and `WScript.Shell` are allowed nowhere. Neither is any DllImport `EntryPoint =` renaming, nor `[Cursor]::Position`, UI Automation (`InvokePattern`, `UIAutomation`), `AppActivate`, or input tools (`nircmd`, AutoHotkey / `.ahk`, `xdotool`). The names are matched as bare identifiers with word boundaries, so imports, aliases and comments count too.
