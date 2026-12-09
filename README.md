# DD-Advisor

An AI that reads Darkest Dungeon 1 (DD1), gives advice, and can play the whole game on its own (town management, dungeons and combat), with the long-term goal of finishing the game.
The overall idea is inspired by [spire-advisor](https://github.com/YuuLuo/spire-advisor).

> **Status: design phase (Phase 0).** There is no usable release yet. The user guide below describes the **planned** behavior. Every item marked **(planned)** is not implemented. Do not expect any of it to work today.

Design docs: `docs/design.md`, `docs/roadmap.md`, `docs/adr/0001-language-and-architecture.md`, `docs/phase0-recon.md`.

## How it works (planned)

```
DD1 (unmodified) --save files (read-only copies)--> StateSource --> Observation
                 --screen capture------------------>                  |
                                                                       v
             Overlay (advice) <-- RankedActions <-- legal-action filter <-- Brain (rules / local model)
             Actuator (auto-play, mouse/keyboard input) <-- safety gate <--'
```

- One Windows program (`dd-advisor.exe`, written in Rust). Nothing is injected into the game, and no game file is changed.
- All decisions run locally on your CPU. No internet connection or API key is needed. An LLM is an optional extra that is off by default.

---

## User guide

### 1. Requirements (planned)
- Windows 10 or 11, 64-bit. The exact minimum Windows build is not confirmed yet (screen capture uses the Windows Graphics Capture API).
- Darkest Dungeon (DD1) **installed through Steam**. Other stores and other platforms are not supported.
- Run the game in **windowed or borderless windowed** mode. Exclusive fullscreen may hide the overlay or block screen capture. This is not tested yet.
- No Python, Java, .NET or Rust installation is needed. The tool ships as a single exe (plus model files).
- Any game language should work. The tool identifies game content by internal IDs, not by on-screen text. The tool's own interface is in English for now; more languages can be added later.

### 2. Before you start: back up your saves (do this now)
DD1 has permadeath and autosaves, so a mistake by the auto-player cannot be undone in game. Before you use auto-play, **copy your whole save folder somewhere safe**:

```
<Steam folder>\userdata\<your Steam ID>\262060\remote\
```
(`262060` is DD1's Steam app ID. Each `profile_N` folder is one save slot.)

The tool will also make its own timestamped backups when auto-play starts and after each expedition (planned). These backups go into the tool's own data folder, never into the game folder. Keep your manual backup anyway.

### 3. Install (planned)
1. Download the latest release zip from the project's Releases page (none exists yet).
2. Extract it to any folder you can write to, for example `C:\Tools\dd-advisor\`. No installer and no admin rights are needed.
3. Run `dd-advisor.exe`. If Windows SmartScreen warns about an unknown publisher, check that you downloaded the file from the official Releases page before you continue.

To uninstall, delete the folder and the data folder from section 5.

### 4. Finding the game and saves (planned)
On first start, the tool looks for the game automatically:
1. It reads the Steam install path from the Windows registry.
2. It reads Steam's library list (`steamapps\libraryfolders.vdf`) to find the library that contains app `262060`. This covers games installed on another drive, for example `F:\steam\steamapps\common\DarkestDungeon`.
3. It finds your save folder under `<Steam folder>\userdata\<ID>\262060\remote\`. If there is more than one Steam account or save slot, it asks which one to use.

If detection fails, or picks the wrong folder, set the paths by hand in the config file:

```toml
# config.toml  (planned format, keys may change)
[paths]
game_dir = 'F:\steam\steamapps\common\DarkestDungeon'
save_dir = 'C:\Program Files (x86)\Steam\userdata\12345678\262060\remote\profile_0'
```

### 5. Config and data locations (planned)
| What | Where |
|---|---|
| Config file | `%APPDATA%\dd-advisor\config.toml` |
| Logs, save backups, collected play logs | `%LOCALAPPDATA%\dd-advisor\` |
| Portable mode | If a `config.toml` exists next to `dd-advisor.exe`, that one is used instead |

The tool only writes inside these folders. It never writes to the game folder or the Steam save folder.

### 6. Running it (planned)
1. Start Darkest Dungeon from Steam and load your save.
2. Start `dd-advisor.exe`. A tray icon appears and the overlay attaches to the game window.
3. Advice mode is on by default. Auto-play is always **off** at start.

Optional: play-log collection. If you agree, the tool records (state, your action, result) from advice mode to your local data folder to help improve the model. It is off until you opt in, and nothing is uploaded.

### 7. Hotkeys: advice, auto-play and emergency stop (planned, default keys may change)
| Action | Default key |
|---|---|
| Advice overlay on/off | `F9` |
| Auto-play on/off | `F10` |
| Single-step: run exactly one suggested action | `F11` |
| **Emergency stop** (stops all input immediately) | `Pause/Break` (also `Ctrl+Alt+End`) |

Auto-play modes (planned):
- **Single-step mode**: the tool does one action each time you press the step key. Use this first.
- **Continuous mode**: the tool plays on its own until you stop it.

Safety rules that are always active in auto-play (planned):
- Moving your mouse or pressing a key pauses auto-play at once.
- If the game window loses focus, or the screen does not look like what the tool expects, it stops instead of guessing.
- Actions that cannot be undone (dismissing a hero, large spending, entering a boss or final dungeon, risky curio interactions) ask you to confirm first. This is the default setting.
- There is a limit on how fast it clicks, and on how much gold it can spend per session.

### 8. Troubleshooting (planned)
| Problem | What to try |
|---|---|
| "Game not found" | Set `game_dir` in `config.toml` (section 4). |
| "Save folder not found" or wrong slot | Set `save_dir` to the right `profile_N` folder. |
| Overlay does not show | Switch the game to windowed or borderless windowed. Turn off other overlays to test. |
| Auto-play clicks do nothing | The game may be running as administrator. Run both normally (not as admin), or both as admin. This is not tested with DD1 yet. |
| Clicks land in the wrong place | Do not resize or move the game window while auto-play is on. Check that Windows display scaling is the same as when you started. |
| Tool stops often in auto-play | This is the safety system: it stops when it is unsure. Look at the latest log in `%LOCALAPPDATA%\dd-advisor\logs\` for the reason. |
| Something went wrong with a save | Close the game and restore your manual backup (section 2), or a tool backup from `%LOCALAPPDATA%\dd-advisor\backups\`. |

### 9. Disclaimer
- This tool **does not modify** any game file, game install folder, or save file. It reads saves only through copies and reads the game's data files read-only. It does not inject code into the game or read its memory.
- It controls the game only through normal mouse and keyboard input, like a person would.
- Auto-play can make bad decisions, and DD1 has permadeath. Use auto-play at your own risk and keep backups.
- This is an unofficial fan project. It is not affiliated with or endorsed by Red Hook Studios or Valve. "Darkest Dungeon" is a trademark of its owner.

---

## Developer guide

### Current state (what exists today)
The repository still contains an early Python schema draft (`src/dd_advisor/`, `tests/`). It will be ported to Rust and then removed (see ADR 0001, follow-ups). Until then:

```
pip install -e ".[dev]"
python -m pytest tests -q
ruff check src tests
ruff format --check src tests
```

### Planned Rust build (not set up yet)
Target layout and toolchain are in ADR 0001 section 4.2. Planned commands once the Cargo workspace exists:

```
# Windows, MSVC Rust toolchain (stable)
cargo build --release -p dd-advisor     # shipped exe
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo fmt --check
cargo run --release -p dd-train          # training tool (not shipped)
```

Rules that apply to all contributions (see `CLAUDE.md`): read-only access to the game and saves, every Brain output goes through the legal-action filter, unknown values stay unknown (`None`), auto-input only with emergency stop and single-step mode, and every user-visible string goes through the i18n message catalog.
