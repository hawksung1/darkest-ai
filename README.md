# DD-Advisor

A read-only advisor for Darkest Dungeon 1 (DD1) on Windows. While you fight on a spare save slot, it shows a small click-through panel over the game with ranked suggestions for the current turn and an estimated chance to win the fight. The overall idea is inspired by [spire-advisor](https://github.com/YuuLuo/spire-advisor).

The long-term goal is a program that plays the whole game (`docs/roadmap.md`). **That is not what you get today.** This guide describes what the shipped `dd-advisor.exe` really does now.

Coming home to run it? Start with the short checklist in `docs/run-guide.md`.

## Status (read this first)

Every statement below comes from the code in this repository or from the live play-test notes in `docs/research/advice-mode-playtest.md`. Nothing here has been checked on more than one PC.

| Area | State |
|---|---|
| Advice in a battle | Works in the live tests: the panel shows ranked skill/target suggestions for the acting hero. Tested only with DD1 build 28385, windowed, 1280x720 client area, Korean UI, spare slot `profile_1`, on the developers' PC. |
| Advice outside a battle | None. The panel hides when the battle screen is not on screen (town, dungeon corridors, loot window, popups). |
| Speed | Measured in the live tests: from the start of a hero's turn to the advice on screen, median 73 ms, maximum 0.50 s, 9 turns. The target for milestone M1 (3 s at p95 over at least 20 turns) is **not yet met by evidence**: the 20-turn sample was not reached. Details: `docs/research/advice-mode-playtest.md`. |
| Win probabilities | **Uncalibrated.** They come from a simplified fight simulator (200 random playouts per action by default) that does not read buffs, cooldowns or damage over time. The HUD says "uncalibrated" and labels the Brain as "rule Brain" / "heuristic". Treat the numbers as a ranking aid, not as odds. Values the tool cannot read are shown as "n/a". |
| Auto-play | **Not part of `dd-advisor.exe`.** The shipped program never sends a click or a key press. The hotkeys listed in the source (F7 to F11, emergency stop) are not registered by it. A set of PowerShell helper scripts in `tools/pc-helpers/` has sent single mouse clicks during developer play-tests; they are not in the release zip, are not needed by you, and some of their permissions expire on 2026-12-26 (`docs/decision-log.md`, D-061 to D-067). |
| Other screen setups | Borderless windowed, exclusive fullscreen, other resolutions and other aspect ratios are **untested**. A client area that is not 16:9 is not read at all. Other 16:9 sizes are read, but no highlight boxes are drawn on them. |
| Releases | No release or git tag exists yet. The zip described below is built by `.github/workflows/release.yml` when a tag `vX.Y.Z` is pushed, and CI uploads a dry-run zip of every build (artifact `windows-release-zip`). |

## What you need

- Windows, 64-bit. Only the developers' own PC has been used so far; other Windows versions are untested.
- Darkest Dungeon (DD1) installed through Steam. Steam installs are found automatically (registry plus `libraryfolders.vdf`); if that fails, pass `--game-dir "<folder>"` or set the environment variable `DD_GAME_DIR`.
- The game in **windowed mode with a 1280x720 client area** (set the game's resolution to 1280x720 and turn fullscreen off). This is the only setup that has been tested.
- A **spare save slot**: a new campaign in a slot that is not your real one (see "Which save slot is read").
- No Python, Java, .NET, Rust or administrator rights are needed. Nothing is installed; there is no installer.
- No internet connection or account is needed. Everything runs locally.

## Quick start (5 steps)

1. Download `dd-advisor-X.Y.Z-windows-x64.zip` and `SHA256SUMS.txt` from the project's Releases page. Compare the hash: in PowerShell, `Get-FileHash .\dd-advisor-X.Y.Z-windows-x64.zip -Algorithm SHA256` must print the same value as the zip's line in `SHA256SUMS.txt` (the CI log of the release run prints it too).
2. Extract the zip to a folder you can write to, for example `C:\Tools\dd-advisor\`. The advisor writes its logs next to the exe (`logs\advice\`), so do not put it in `Program Files`, the Steam folder or the game folder. Windows SmartScreen may warn about an unknown publisher because the exe is not signed.
3. In DD1: set windowed 1280x720, load your **spare** slot and enter a battle. (Start the game first: the overlay needs a running game window.)
4. Open PowerShell in the extracted folder (the one that holds `dd-advisor.exe`) and run:
   ```
   .\dd-advisor.exe advise --save-dir "C:\Program Files (x86)\Steam\userdata\<your Steam ID>\262060\remote\profile_1" --overlay
   ```
   Replace the path with your own Steam library and your spare slot's `profile_N` folder. Double-clicking `dd-advisor.exe` only prints the usage text and exits.
5. The panel appears over the game window while a battle is on screen. It follows the window and does not take clicks or keyboard focus. Stop the advisor with Ctrl+C in its window, or let it end after `--seconds` (default 900, that is 15 minutes; use `--seconds 5400` for a longer session).

To uninstall, delete the extracted folder. Nothing else was installed or written anywhere (see "What it writes").

### Files in the zip

| File | What it is |
|---|---|
| `dd-advisor.exe` | The advisor. This is the one you run (`dd-advisor.exe advise ...`). |
| `dd-hud-demo.exe` | Shows a sample panel on made-up data for 10 seconds and writes `dd-hud-demo.png`. Reads nothing from your game or saves, sends no input. Useful to see whether an overlay shows on your PC at all. |
| `dd-data-check.exe`, `dd-save-dump.exe` | Developer check tools (`docs/windows-verification.md`). Not needed for play. |
| `README.md`, `CHANGELOG.md`, `docs/windows-verification.md` | Documentation. |
| `LICENSE*`, `THIRD-PARTY-NOTICES.txt`, `licenses\` | License texts and the third-party notices (Inter font under the SIL OFL 1.1, the vendored save decoder, the list of Rust dependencies and their licenses). |

`dd-memscan.exe` (below) is **not** in the release zip. No game files or game assets are in the zip.

## Command line

```
dd-advisor.exe advise (--save-dir DIR | --once DIR) [options]
dd-advisor.exe read-png FILE...      (developer: run the screen reader on screenshots)
dd-advisor.exe --version
```

Exactly one of `--save-dir` and `--once` is required. These options are the ones the program accepts (checked against `crates/dd-app/src/main.rs`):

| Option | Meaning | Default |
|---|---|---|
| `--save-dir DIR` | Spare save slot to watch (a `profile_N` folder). Read-only. `profile_0` is refused. | none |
| `--once DIR` | Advise the save files in DIR once and exit (for a copy of a slot; offline testing). | none |
| `--game-dir DIR` | Game install folder (read-only). | `DD_GAME_DIR`, else Steam detection |
| `--out-dir DIR` | Where `advice.jsonl` and `frames\` are written. Refused if it is inside the save or game folders, contains `..`, or is inside a git working tree outside a `logs` folder. | `logs\advice` next to the exe |
| `--seconds N` | How long to watch, then exit. | 900 |
| `--rollouts N` | Simulator playouts per action for the win probability. | 200 |
| `--size WxH` | Size of the PNG frames (64 to 16384 each). | 1280x720 |
| `--no-png` | Do not write PNG frames. | PNGs on |
| `--settle-ms N` | Wait until the save files have been unchanged this long before reading. | 250 |
| `--overlay` | Windows: show the panel over the game window (click-through). Needs the game running. Without it you get only the log and PNG frames. | off |
| `--hide-in-background` | Hide the overlay while another window is in front of the game. | off (the panel stays over the game; it hides only when the game is minimized or closed) |
| `--show-in-background` | Accepted by the program but missing from its `--help` text: keep the overlay visible while another window is in front. Only matters together with `--capture-in-background`. | |
| `--no-screen` | With `--overlay`: do not read the game screen; advice comes from the save files only (slower, shows a "saves only" note). | screen is read |
| `--act-dry-run` | Experimental. With `--overlay`: the panel says what the Actuator WOULD click (target, pixel, percent, the gates that would still refuse). Sends no input and installs no input backend. | off |
| `--act` | Experimental, not run on the PC yet. With `--overlay`: carries out the advised action with the mouse, one click at a time, in single-step mode, only in a spare slot; every click needs its badge on screen and your hardware F9 press; the emergency stop key, the STOP file and moving the mouse stop it. Targets that were not measured stay refused. `docs/design/dd-act.md` section 12. | off |
| `--act-auto` | With `--act`: ask to turn on auto-play (needs one more F9). | off |
| `--capture-in-background` | **Experiment (D-063).** Also read the game's own window while another window is in front of it (uses `PrintWindow` on the game window; never falls back to copying the screen area). Implies `--hide-in-background` unless you also pass `--show-in-background`. Without this flag the screen is read only while the game is the active window. | off |
| `--dump-frames N` | Calibration: save every Nth captured **game** frame as a PNG under `OUT\capture`. These contain game graphics and stay on your PC. Limited to 300 frames per run. | off |
| `--locale TAG` | Language of the panel text. Only `en` is complete; `ko` is a stub that falls back to English per missing entry. | `en` |
| `-h`, `--help` | Print the usage text. | |

A bad argument prints an error plus the usage text and exits with code 2.

### `dd-memscan` (research tool, optional)

`dd-memscan.exe locate --save-dir DIR [--cap-mb N] [--seconds N] [--out FILE] [--use-locator yes]` is a separate research program that looks for where the running game keeps the party's hit points in memory, to measure whether memory would show HP earlier than the save file. It only **reads** the memory of the one process whose image is DD1's exe in the detected Steam install; it never writes, injects or hooks anything. `dd-advisor.exe` does not use it and works fully without it. Do not run it for normal play. It is built by CI and is in the CI artifact `windows-tools`, not in the release zip. Because it reads another program's memory, some antivirus programs may flag it; the source is in `crates/dd-memscan/`, and CI prints the SHA-256 of every exe it builds.

## Which save slot is read

- You choose it with `--save-dir`. It must be a spare slot: a `profile_N` folder inside `<Steam>\userdata\<your Steam ID>\262060\remote\`, where `262060` is DD1's Steam app ID. Create the spare slot by starting a new campaign in an empty slot in the game.
- `profile_0` is always refused, by folder name and by where the folder really points (links, junctions and similar are checked). It is treated as your real campaign. Only `profile_1` has been used in live tests.
- Three files of that slot are read, read-only: `persist.raid.json` (the battle), `persist.roster.json` (heroes) and `persist.game.json` (campaign mode, used for monster HP scaling). The game writes these only at certain moments, so a fresh save may take a moment to appear; the advisor waits until the files have been quiet for `--settle-ms`.
- Back up your save folder anyway before you try any new tool. Copy it while the game is closed. Steam Cloud syncs this folder, so if you ever restore a backup, close the game and Steam first, and choose the local files if Steam asks which copy to keep.

## What it never touches

- It never writes to the game folder or to any save folder, and it refuses an `--out-dir` inside them.
- It never opens or reads the contents of `profile_0`. For a safety check it does look at the **names and modification times** of the files in the other slot folders (including `profile_0`), never their contents (`crates/dd-app/src/slot_quiet.rs`).
- It sends no mouse or keyboard input, injects nothing into the game and does not change the window focus, size or position. The overlay is its own transparent window that takes no clicks and no focus.
- It does not use the internet and uploads nothing. The game's data files are read from the install folder (read-only) to know skills, monsters and rules.
- By default the overlay is visible in screenshots and recordings (capture exclusion is off).

## What it writes

Everything goes to `--out-dir` (default `logs\advice` next to the exe): `advice.jsonl` (one line per decision plus a status line every 2 seconds), `frames\` (rendered advice frames as PNG, unless `--no-png`), and `capture\` only if you pass `--dump-frames`. The files contain no save files, but the log lines contain your heroes' classes and HP, so look at them before you post them anywhere. Delete the `logs` folder at any time.

## The STOP file

`%USERPROFILE%\dd-watch\STOP` (a file named `STOP` in a folder `dd-watch` in your user profile) is the kill switch of the **developer PowerShell helper scripts** in `tools/pc-helpers/`: while it exists, every one of those helpers refuses to send input. `dd-advisor.exe` does not read it, because `dd-advisor.exe` has no input to stop. If you ever run those helper scripts (you do not need to), create the file to halt them and delete it to allow input again. Stopping the advisor itself: Ctrl+C in its window, or close the window.

## First-run checklist

1. The zip hash equals the line in `SHA256SUMS.txt`.
2. The game runs windowed, client area 1280x720.
3. You loaded a spare slot (not `profile_0`) and the path in `--save-dir` ends in that slot's `profile_N`.
4. You started the game before the advisor, and only one DD1 is running.
5. `dd-advisor.exe advise ...` prints `watching <folder> for 900 s (read-only); log ...` and no error.
6. Enter a battle. Within a second or two of a hero's turn starting you should see the panel with "Recommended actions". Between battles, in the loot window and under popups it is hidden by design.
7. Still nothing? Run `.\dd-hud-demo.exe`. If that panel shows over your desktop, the overlay works on your PC and the problem is the game state; if not, tell us (see below).

## Troubleshooting

| Problem | What to try |
|---|---|
| Nothing happens and usage text appears | `advise` and one of `--save-dir` / `--once` are required. Run it from PowerShell, not by double-click. |
| `error: Darkest Dungeon was not found; pass --game-dir or set DD_GAME_DIR` | Steam detection failed. Add `--game-dir "<Steam library>\steamapps\common\DarkestDungeon"`. |
| `error: no single running Darkest Dungeon process with a window under ...` or `Steam detection did not find Darkest Dungeon; the overlay needs it` | Start the game first, close a second copy if there is one. The overlay finds the window through the game process in the Steam install found by detection; `--game-dir` is not used for that. |
| The save folder is refused | You pointed at `profile_0` or at a folder that is not a `profile_N` slot of a save. Use a spare slot. |
| `--out-dir ... is inside the save or game folders` | Choose an output folder elsewhere, or leave the default. |
| HUD not shown | (a) Not in a battle: it is hidden on purpose. (b) The game client area is not 16:9, for example a resolution change or a different window size: the screen reader returns "unknown" and the panel stays hidden. Use windowed 1280x720. (c) The game window is minimized, or another window is in front: by default the screen is only read while the game is the active window, so click the game window. (d) A popup, tip or the loot window covers the battle: the panel hides until the battle screen is back. (e) The overlay is on another monitor or the game was moved after start: it follows the window; restart the advisor if it does not. (f) The game was restarted: restart the advisor. (g) `--hide-in-background` was given. |
| "screen unknown" / the panel says it advises from saves only | The screen could not be read (not 16:9, or not the battle screen). Advice then comes from the save files and can lag by seconds. `--no-screen` does the same on purpose. |
| Panel is in the way of a popup button | It does not take clicks, so clicks go through to the game. If it covers something you need to read, press Alt+Tab to another window with `--hide-in-background` set, or stop the advisor. There is no key to move or hide it yet. |
| Highlight boxes on the game are missing | They are drawn only at exactly 1280x720, and only for positions that were measured. |
| Percentages look wrong | They are uncalibrated and come from a simplified simulator (see Status). The ranking is what to look at. |

When you report a problem, send the last lines the advisor printed, your Windows version, the game's display mode and resolution, and `dd-hud-demo`'s PASTE-BACK SUMMARY (`docs/windows-verification.md`). Do not send save files or your Steam ID.

## Known limits

- One tested setup (see Status). Everything else is a guess until someone measures it.
- Combat only. No town, dungeon or campaign advice.
- The win percentage is a heuristic ranking aid (see Status).
- Exclusive fullscreen is likely to hide the overlay (a normal desktop overlay cannot draw over exclusive fullscreen); untested.
- Heroes' trinkets are not resolved in the simulator, and some mechanics are simplified; what is omitted is listed in the log line of the decision (`omitted`).
- Not affiliated with or endorsed by Red Hook Studios or Valve. "Darkest Dungeon" is a trademark of its owner.

---

## Developer guide

The repository is a Rust cargo workspace (ADR 0001; crates under `crates/`, layout in `CLAUDE.md`). Toolchain: Rust stable via `rust-toolchain.toml` (MSRV 1.97); on Windows use the MSVC toolchain.

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p dd-app -p dd-data -p dd-save    # target/release/dd-advisor.exe and the other tools
cargo run --release -p dd-train                                    # training tool (not shipped)
```

Release zip: `scripts/package-windows.ps1` (called by `.github/workflows/release.yml` on a `v*` tag, and by a dry run in `.github/workflows/ci.yml`) builds `dd-advisor-<version>-windows-x64.zip`, prints its SHA-256 and every exe's SHA-256 into the log and writes `SHA256SUMS.txt`. Release steps: `docs/releasing.md`. Demo bar: `docs/demo-readiness.md`.

Rules for all contributions (see `CLAUDE.md`): read-only access to the game and saves, every Brain output goes through the legal-action filter, unknown values stay unknown (`None`), automatic input only with an emergency stop and single-step mode, and every user-visible string goes through the message catalog.
