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

Design commitments (planned, not yet implemented):
- One Windows program (`dd-advisor.exe`, written in Rust). Nothing is injected into the game, and no game file is changed (the optional memory reader only reads).
- All decisions run locally on your CPU. No internet connection or API key is needed. An LLM is an optional extra that is off by default; the tool never stores an API key.
- An on-screen HUD like spire-advisor's: a box with the top suggested actions and their percentages, a win-probability readout, and highlights on the game screen showing what to click.

---

## User guide

### 1. Requirements (planned)
- Windows 10 version 1903 (build 18362) or later, or Windows 11, 64-bit. Screen capture uses the Windows Graphics Capture API, which needs 1903+ for capturing a single window. On Windows 10 a yellow border around the captured game window is shown while capture runs; Windows 10 does not let the tool turn it off.
- Darkest Dungeon (DD1) **installed through Steam**. Other stores and other platforms are not supported. DD1 is single-player; the tool does not touch any online feature.
- Graphics settings: the goal is to support windowed, borderless windowed and fullscreen, resolutions from 720p up to 4K, aspect ratios 4:3, 16:9, 16:10 and 21:9, Windows display scaling, and multiple monitors. **None of these is tested with DD1 yet.** Advice from save files works with any graphics setting. In-game highlights and auto-play need screen capture and the overlay; if they do not work in your setup (most likely in exclusive fullscreen), the tool shows its advice in a separate window instead. Borderless windowed is the recommended setting.
- No Python, Java, .NET or Rust installation is needed. The tool ships as a single exe (plus model files).
- Any game language should work. The tool identifies game content by internal IDs, not by on-screen text. The tool's own interface is in English for now; more languages can be added later.

### 2. Before you start: back up your saves (do this now)
DD1 has permadeath and autosaves, so a mistake by the auto-player cannot be undone in game (dead heroes stay dead). Before you use auto-play, **copy your whole save folder somewhere safe**, and **try auto-play on a spare save slot (a new campaign) first**, not on your main campaign:

```
<Steam folder>\userdata\<your Steam ID>\262060\remote\
```
(`262060` is DD1's Steam app ID. Each `profile_N` folder is one save slot.)

The tool will also make its own timestamped backups when auto-play starts and after each expedition (planned). These backups go into the tool's own data folder, never into the game folder. Keep your manual backup anyway.

Steam Cloud syncs this folder. If you ever restore a backup, close the game and Steam first, and when Steam asks which copy to keep (local or cloud), choose the local files; or turn off Steam Cloud for Darkest Dungeon before restoring (Steam: right-click the game, Properties, General). Otherwise Steam may overwrite the restored files. Copy a backup only while the game is closed, so the copy is not taken in the middle of a save.

### 3. Install (planned)
1. Download the latest release zip from the project's Releases page (none exists yet).
2. Extract it to any folder you can write to, for example `C:\Tools\dd-advisor\`. No installer and no admin rights are needed.
3. Run `dd-advisor.exe`. If Windows SmartScreen warns about an unknown publisher, check that you downloaded the file from the official Releases page before you continue.

To uninstall, delete the folder and the data folder from section 5.

Live-state sources (planned, `docs/research/memory-reading.md`): the tool reads the game's state in the fastest way that currently checks out and shows which one is active: (1) a **read-only** memory reader (`dd-memscan.exe` in the same zip; it only reads the game's memory, never writes, injects or hooks anything), (2) the screen, (3) the save files. Only the current Steam build of DD1 is guaranteed for (1); (2) and (3) work on every build.
Antivirus note: a program that reads another program's memory can be flagged by antivirus software as a false positive. The source code is open, every release file's SHA-256 is published with the release and in the CI log, and you can delete `dd-memscan.exe` to run without it (screen and saves still work). Report false positives to your antivirus vendor.

### 4. Finding the game and saves (planned)
On first start, the tool looks for the game automatically:
1. It reads the Steam install path from the Windows registry.
2. It reads Steam's library list (`steamapps\libraryfolders.vdf`) to find the library that contains app `262060`. This covers games installed on another drive, for example `D:\SteamLibrary\steamapps\common\DarkestDungeon`.
3. It finds your save folder under `<Steam folder>\userdata\<ID>\262060\remote\`. If there is more than one Steam account or save slot, it asks which one to use.

If detection fails, or picks the wrong folder, set the paths by hand in the config file:

```toml
# config.toml  (planned format, keys may change)
[paths]
game_dir = 'D:\SteamLibrary\steamapps\common\DarkestDungeon'
save_dir = 'C:\Program Files (x86)\Steam\userdata\12345678\262060\remote\profile_1'   # a spare slot; profile_0 is always refused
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

What you see (planned): a box over the game listing the top suggested actions (up to 8) with a percentage each, a small always-visible panel with the estimated chance to win the current fight or expedition, and highlights on the game screen (skill, target, room, item or town action). Numbers marked "uncalibrated" have not yet been checked against real games; do not rely on them. If the overlay cannot be shown in your graphics setup, the same advice appears in a separate window (put it on a second monitor or next to the game).

Optional: play-log collection. If you agree, the tool records (state, your action, result) from advice mode to your local data folder to help improve the model. It is off until you opt in, and nothing is uploaded.

### 7. Hotkeys: advice, auto-play and emergency stop (planned, default keys may change)
| Action | Default key |
|---|---|
| HUD (advice overlay) on/off | `Ctrl+Shift+H` |
| Single-step: run exactly one suggested action | `Ctrl+Shift+S` |
| Auto-play on/off | `Ctrl+Shift+A` |
| Confirm an action that cannot be undone | `Ctrl+Shift+Enter` |
| Settings | `Ctrl+Shift+O` (or the tray icon) |
| **Emergency stop** (stops all input immediately and releases any held key or mouse button) | `Pause/Break`, or `Ctrl+Shift+Backspace` on laptops without a Pause key |

Auto-play modes (planned):
- **Single-step mode**: the tool does one action each time you press the step key. Use this first.
- **Continuous mode**: the tool plays on its own until you stop it.

Safety rules that are always active in auto-play (planned):
- Moving your mouse or pressing a key pauses auto-play at once.
- If the game window loses focus, or the screen does not look like what the tool expects, it stops instead of guessing.
- Actions that cannot be undone (dismissing a hero, selling items, large spending, permanent upgrades, retreating from an expedition, entering a boss or final dungeon, risky curio interactions) ask you to confirm first. This is the default setting, and it is active from the first version that can play on its own.
- There is a limit on how fast it clicks, and on how much gold it can spend per session.

### 8. Troubleshooting (planned)
| Problem | What to try |
|---|---|
| "Game not found" | Set `game_dir` in `config.toml` (section 4). |
| "Save folder not found" or wrong slot | Set `save_dir` to the right `profile_N` folder. |
| Overlay does not show (often in fullscreen) | Switch the game to borderless windowed (recommended) or windowed. Or use the separate advice window on a second monitor or next to the game; advice from save files still works. Turn off other overlays to test. |
| Highlights are in the wrong place, or the tool says "calibration needed" | Happens after you change resolution, aspect ratio, Windows display scaling or monitor. Let the tool recalibrate (settings, "Calibrate"), keep the whole game window on one monitor, and do not move or resize it during auto-play. Please report your resolution, aspect ratio, scaling and display mode if it keeps failing. |
| Auto-play is greyed out in my graphics setup | Auto-play is enabled only for setups that have been tested. Use borderless windowed, or use advice mode. |
| Auto-play clicks do nothing | The game may be running as administrator. Run both the game and the tool normally, **not** as administrator. This is not tested with DD1 yet. |
| Clicks land in the wrong place | Do not resize or move the game window while auto-play is on. Check that Windows display scaling is the same as when you started, then recalibrate. |
| Tool stops often in auto-play | This is the safety system: it stops when it is unsure. Look at the latest log in `%LOCALAPPDATA%\dd-advisor\logs\` for the reason. |
| Something went wrong with a save | Close the game **and Steam**, then restore your manual backup (section 2) or a tool backup from `%LOCALAPPDATA%\dd-advisor\backups\`. Handle the Steam Cloud prompt as described in section 2, or Steam may overwrite the restored files. |
| Yellow border around the game | Windows 10 shows it while a window is captured. It cannot be turned off on Windows 10. |

### 9. Disclaimer (planned design commitments; the tool does not exist yet)
- This tool **will not modify** any game file, game install folder, or save file. It will read saves only through copies and read the game's data files read-only. It will not inject code into the game or read its memory.
- It will control the game only through normal mouse and keyboard input, like a person would.
- DD1 is single-player; the tool does not interact with any online feature.
- Auto-play can make bad decisions, and DD1 has permadeath. Use auto-play at your own risk and keep backups.
- This is an unofficial fan project. It is not affiliated with or endorsed by Red Hook Studios or Valve. "Darkest Dungeon" is a trademark of its owner.

---

## Developer guide

### Build and checks
The repository is a Rust cargo workspace (ADR 0001; crates under `crates/`, layout in `CLAUDE.md`). Only placeholders and the core types exist so far. Toolchain: Rust stable via `rust-toolchain.toml` (MSRV 1.97); on Windows use the MSVC toolchain.

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p dd-app          # shipped exe: target/release/dd-advisor.exe
cargo run --release -p dd-train          # training tool (not shipped)
```

Rules that apply to all contributions (see `CLAUDE.md`): read-only access to the game and saves, every Brain output goes through the legal-action filter, unknown values stay unknown (`None`), auto-input only with emergency stop and single-step mode, and every user-visible string goes through the i18n message catalog.
