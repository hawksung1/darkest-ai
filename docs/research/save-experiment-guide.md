# Save experiment guide (E3 / E4) - for beginners

Goal: find out WHEN Darkest Dungeon rewrites its save files during a dungeon run, and what it restores after quitting. We only watch and copy files. We never edit or delete anything in the game's save folder.

Time needed: about 60-90 minutes. You need Windows PowerShell (Start menu, type "PowerShell", open it). No programs to install.

Status of automation (checked 2026-12-09): the assistant cannot see or control the game window, and a background logger on the assistant's side does not survive between its commands. So the "recorder" below runs in a PowerShell window on YOUR PC. It is automated (you start it once and leave it open); the only manual parts are playing and noting the order of actions.

## 0. Safety rules
- Use a NEW, EMPTY save slot only. In the game's profile screen pick slot 2 or 3 (its folder will be `profile_1` or `profile_2`; it is created when you start the new game). Never load or play your existing campaign (`profile_0`).
- The recorder only READS and COPIES. It never writes into the save folder. Never edit, rename or delete files there.
- After the test the new slot is not needed. You can delete it in the game's profile screen (or just leave it).
- Save folder: `<Steam folder>\userdata\<your Steam ID>\262060\remote\<profile_N>`. If you cannot find it, in Steam right-click Darkest Dungeon, Manage, Browse local files, go up to the Steam folder and open `userdata`.

## 1. Start the recorder (automated part)
1. Start the game, choose the empty slot, start a new game, and see which folder appears (`profile_1` or `profile_2`). If you are unsure which slot is which, tell the assistant before going on.
2. Open PowerShell, change the first line to your real path, paste the whole block, press Enter. Leave this window open and visible (do not close it, do not press keys in it while it runs).

```powershell
$src = "F:\steam\userdata\<ID>\262060\remote\profile_1"   # CHANGE: your ID and the NEW slot folder
$out = "$HOME\dd-watch"
New-Item -ItemType Directory -Force "$out\versions" | Out-Null
$log = "$out\changes.log"
$prev = @{}
$end = (Get-Date).AddMinutes(90)
function Utc { (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fff") + "Z" }
"$(Utc) START watching $src" | Add-Content $log
while ((Get-Date) -lt $end) {
  $cur = @{}
  if (Test-Path $src) {
    foreach ($f in Get-ChildItem $src -File -Recurse -ErrorAction SilentlyContinue) {
      $rel = $f.FullName.Substring($src.Length + 1)
      try { $h = (Get-FileHash $f.FullName -Algorithm SHA256 -ErrorAction Stop).Hash }
      catch { if ($prev.ContainsKey($rel)) { $cur[$rel] = $prev[$rel] }; continue }
      $cur[$rel] = $h
      if ($prev[$rel] -ne $h) {
        $ts = Utc
        $kind = if ($prev.ContainsKey($rel)) { "CHANGED" } else { "NEW" }
        "$ts $kind $rel size=$($f.Length) mtime=$($f.LastWriteTimeUtc.ToString('o')) sha256=$h" | Add-Content $log
        $copy = "$out\versions\" + ($ts -replace '[:]', '') + "__" + ($rel -replace '\\', '__')
        try { Copy-Item $f.FullName $copy -ErrorAction Stop } catch { "$ts COPYFAILED $rel" | Add-Content $log }
      }
    }
  }
  foreach ($k in @($prev.Keys)) { if (-not $cur.ContainsKey($k)) { "$(Utc) DELETED $k" | Add-Content $log } }
  $prev = $cur
  Start-Sleep -Seconds 1
}
"$(Utc) END" | Add-Content $log
```
It checks every second, writes one line per change to `%USERPROFILE%\dd-watch\changes.log` (UTC time to the millisecond, file, size, hash) and keeps a copy of every new version of every file in `%USERPROFILE%\dd-watch\versions`. It stops itself after 90 minutes, or press Ctrl+C in that window when you are finished.

## 2. Play (manual part)
Play normally but slowly: about 10 seconds between actions, so the recorder can tell the steps apart. Keep a plain text file (Notepad) open and write the TIME (your PC clock, hh:mm:ss) next to each action below. Only the order and the rough time matter; you do not need to write what the screen shows (but a quick note like "round 2, hero 3 acting" helps).

Do these in order, one run:
1. In town, before choosing a quest (wait 15 s).
2. Embark. Dungeon entered (wait 15 s).
3. Move to the next room or hallway.
4. Walk until a fight starts; do nothing yet (wait 15 s).
5. Use one skill on one enemy; wait until the animations end.
6. Use a second skill; wait.
7. End of a round (after every hero and enemy has acted); wait.
8. If a hero gets stunned, bleeds or gets stressed, note it (optional).
9. Finish the battle, then walk through a corridor a little.
10. Retreat or exit the dungeon (only if you are happy to; wait 15 s).

## 3. E4: quit and resume (manual part, separate run is fine)
A. Normal quit. Start another dungeon run, begin a fight and use one skill. Write the time and the state on screen (round, who acts, HP). Use the in-game menu Save and Quit (or exit to desktop). Wait 15 s. Start the game, load the SAME new slot, continue the dungeon, and write down what is restored (same round? same acting hero? did anything undo?).
B. Forced quit (only if you accept the risk; use the NEW slot only). Same, but close the game with Task Manager (End task on Darkest Dungeon only). Wait 15 s, relaunch, load the same new slot, write down what is restored.

## 4. When you are done
1. Press Ctrl+C in the recorder window (or let it finish).
2. Tell the assistant you are done and paste/attach your notes text file.
3. Zip `%USERPROFILE%\dd-watch` (right-click, Send to, Compressed folder) if asked to share it. Do not share your Steam ID publicly: file names inside the zip do not contain it, but the first line of `changes.log` holds your path, so replace the ID with `<ID>` first.

## 5. What the team will do with it
Compare your notes with `changes.log`: which file changes at which step and how many seconds later, what battle information each version holds (round, whose turn, enemy list, HP, stress), and what survives quitting. This decides whether the advisor can read battle state from the save files alone. The files that matter most: `persist.game.json`, `persist.roster.json`, and, only while inside a dungeon, `persist.raid.json` and `persist.map.json`.

## 6. Optional: assistant-side polling (not needed)
The assistant can also poll the folder in repeated 3-minute commands while it is active, but gaps between commands make it a weaker recorder than the PowerShell block above. Prefer the block.
