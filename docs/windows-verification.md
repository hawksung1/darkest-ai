# Windows verification (for the user)

The Windows build was never run on a real PC. CI builds the tools on `windows-latest`; you run them and send back the output.

## 1. Download the tools
1. Open the repository on GitHub, tab **Actions**, workflow **ci**.
2. Pick the latest run on `main` (green or not). To start one: **Run workflow** (button on the workflow page).
3. Scroll to **Artifacts** at the bottom of the run page and download **windows-tools** (kept 14 days).
4. Unzip it into a scratch folder, e.g. `C:\dd-tools`. It holds `dd-data-check.exe`, `dd-save-dump.exe` and `dd-advisor.exe`.

## 2. Check the game data (read-only)
```
cd C:\dd-tools
.\dd-data-check.exe "F:\steam\steamapps\common\DarkestDungeon"
```

### 2b. Probe the guessed semantics (`--probe`, read-only)
The parser and the simulator rest on guesses about the data files (what the `@`, `~`, `?` target prefixes mean, the order of `.move a b`, what a key without a value means, the crit records, the effect key list, the JSON key names). `--probe` re-reads the install and prints, per guess, the parsed values and a verdict:
```
.\dd-data-check.exe --probe "F:\steam\steamapps\common\DarkestDungeon"
```
* `PASS`: the files fit the guess and nothing contradicts it (not a proof).
* `UNKNOWN`: the files cannot settle it (for example the `.move` order needs an in-game tooltip), they contradict it, or there was nothing to check. The details say which.

The output has two parts. The first (DETAILS) lists parsed skills with their game ids so you can compare a few with the in-game tooltips (for example: a skill whose tooltip says "move forward" should show its move number second). The second part sits between the lines `===== PASTE-BACK SUMMARY` and `===== END OF PASTE-BACK SUMMARY =====`: counts, shapes, schema key names and the verdicts only, with no names, no game ids and no paths except the last folder name of the install. To print only that part: add `--summary-only`. Redirect to a file if the console is too short: `.\dd-data-check.exe --probe "F:\...\DarkestDungeon" > C:\dd-scratch\probe.txt`.

Please paste back the PASTE-BACK SUMMARY, and tell us what you saw for the tooltip comparison of the `.move` and `?` target lines (the `[UNKNOWN]` ones).

## 3. Check a save file
Never run on `profile_0` directly: copy first.
1. Create a scratch folder, e.g. `C:\dd-scratch`.
2. Copy one `persist.*.json` from your Steam save folder (`...\remote\profile_0\`) into it.
3. Run:
```
.\dd-save-dump.exe C:\dd-scratch\persist.game.json
```
(use the real file name you copied; repeat for other `persist.*.json` files if you like).

### 3b. Optional: check the `profile_0` guard against a Windows junction
This confirms on Windows that a folder that merely looks like another slot is still refused (the Linux tests only cover symlinks). In `C:\dd-scratch` (never in your Steam folder):
```
mkdir C:\dd-scratch\remote\profile_0
copy persist.game.json C:\dd-scratch\remote\profile_0\
mklink /J C:\dd-scratch\remote\profile_1 C:\dd-scratch\remote\profile_0
.\dd-save-dump.exe C:\dd-scratch\remote\profile_1\persist.game.json
```
Expected: the tool refuses (exit code 3, text "refusing: the path goes through profile_0"). If it prints a summary instead, tell us: that is a guard bug. Delete `C:\dd-scratch\remote` afterwards (removing the junction does not delete the target).

## 4. What to send back
Paste the printed summary text of each tool (for `--probe`: the PASTE-BACK SUMMARY block) and any error message. The tools already redact names and IDs; still, do not send the save files themselves and never share your Steam ID or folder names that contain it.
