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

## 3. Check a save file
Never run on `profile_0` directly: copy first.
1. Create a scratch folder, e.g. `C:\dd-scratch`.
2. Copy one `persist.*.json` from your Steam save folder (`...\remote\profile_0\`) into it.
3. Run:
```
.\dd-save-dump.exe C:\dd-scratch\persist.game.json
```
(use the real file name you copied; repeat for other `persist.*.json` files if you like).

## 4. What to send back
Paste the printed summary text of each tool (and any error message). The tools already redact names and IDs; still, do not send the save files themselves and never share your Steam ID or folder names that contain it.
