# PC helpers for live play-tests

PowerShell helpers for the advice-mode play-tests on the test PC
(`docs/research/advice-mode-playtest.md`). They are the authorized
one-action-per-call PC tools of D-052/D-060. They are not part of the
product, and the release zip does not include them.

**`act2.ps1` is the only input gate.** Every mouse or keyboard input goes
through it, and it runs all checks right before each input:

- **STOP file:** `%USERPROFILE%\dd-watch\STOP` halts every helper. Delete it to allow input again.
- **Reason:** each input action needs a meaningful reason (12+ characters, 3+ words). It is logged in `dd-watch\actions.log` before the action.
- **Game process:** exactly one `Darkest` process, and its image must be `<Steam library>\steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe`. The library is detected from the registry and `libraryfolders.vdf`.
- **Game window:** already in front (the helpers never take focus), with a 1280x720 client area.
- **Live session on a spare slot:** the advisor's newest `heartbeat` log line (written every 2 s) must be at most 5 s old, name a profile other than 0, and show a battle or dungeon screen. So there is never input on the title or profile screen, and never without the advisor watching a spare slot.
- **User away:** the last input on the PC was ours (within 700 ms) or at least 60 s ago. Idle time uses unsigned tick arithmetic, so it is safe across counter wrap.
- **Pace:** at least 5 s between actions, and at most 150 actions in 3 hours.
- **Click point:** inside the client area, and the window under it (root ancestor) is the game's window. This is checked again right before the mouse button goes down. A second click (skill, then target) re-runs the checks first.
- **Keys:** only the game's movement and interaction keys A, D and W.
- **Logging:** if the log cannot be written, nothing is sent. An action without a `DONE` line blocks the next call.
- **Screenshot:** taken with `PrintWindow` of the game's own client area, never a copy of the screen.

No loops and no auto-follow: a helper never plays the advisor's choice by itself.

| script | what |
|---|---|
| `act2.ps1` | one click (optionally a second click: skill, then target) or one key on the game, then a screenshot |
| `turn.ps1` | one battle action (skill slot + target) through `act2.ps1`; logs the advice shown before the click, the action taken and the reason |
| `latency.ps1` | read-only: turn start to advice (median/p95), click to turn start, correct-hero rate per record |

CI keeps all input-sending calls (`mouse_event`, `keybd_event`, `SendInput`, `SetCursorPos`, `PostMessage`, `SendMessage`) inside `tools/pc-helpers/` and the gated actuator `crates/dd-ui/src/control/`.
