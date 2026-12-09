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
1. Start the game, choose the empty slot, start a new game, and note which folder appears (`profile_1` or `profile_2`): open File Explorer at `F:\steam\userdata`, open the one numbered folder, then `262060\remote`. If you are unsure which slot is which, tell the assistant before going on.
2. Open PowerShell (Start menu, type "PowerShell"). Do NOT run it as administrator (a normal window is right).
3. Copy the whole block below and paste it into the PowerShell window, then press Enter once if it does not start by itself. The Steam ID is found automatically; you only edit the two lines marked CHANGE, and only if they are wrong for you: `$steam` (your Steam library folder, default `F:\steam`) and `$slot` (the NEW slot folder, `profile_1` or `profile_2`; the script refuses `profile_0`). If it prints `STOP: ...`, nothing was recorded: read the message and tell the assistant.
4. Leave the window open and visible. Do not click inside it (clicking can freeze it; if that happens, press Esc or Enter once) and do not close it while you play.

```powershell
& {
  $steam = "F:\steam"      # CHANGE only if your Steam folder is elsewhere
  $slot  = "profile_1"     # CHANGE to the NEW slot folder (profile_1 or profile_2). Never profile_0.
  $maxMinutes = 90; $maxFileBytes = 5MB; $maxTotalBytes = 1GB
  if ($slot -notmatch '^profile_[1-9][0-9]*$') { Write-Host "STOP: `$slot must be profile_1, profile_2, ... (never profile_0)."; return }
  $ids = @(Get-ChildItem -LiteralPath "$steam\userdata" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^[0-9]+$' -and $_.Name -ne '0' })
  if ($ids.Count -ne 1) { Write-Host "STOP: expected exactly one numbered folder in $steam\userdata but found $($ids.Count). Tell the assistant."; return }
  $src = Join-Path $ids[0].FullName "262060\remote\$slot"
  if (-not (Test-Path -LiteralPath $src -PathType Container)) { Write-Host "STOP: folder not found (start the new game first): $($src.Replace($ids[0].Name,'<ID>'))"; return }
  $shown = $src.Replace($ids[0].Name, '<ID>')
  $out = Join-Path $env:USERPROFILE "dd-watch"
  New-Item -ItemType Directory -Force -Path (Join-Path $out "versions") | Out-Null
  $log = Join-Path $out "changes.log"
  $share = [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
  $sha = [System.Security.Cryptography.SHA256]::Create()
  $prev = @{}; $total = 0L
  $end = (Get-Date).AddMinutes($maxMinutes)
  function Utc { (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fff") + "Z" }
  "$(Utc) START watching $shown" | Add-Content -Path $log
  Write-Host "Recording to $out for up to $maxMinutes minutes. Press Ctrl+C to stop."
  try {
    while ((Get-Date) -lt $end) {
      $cur = @{}
      foreach ($f in @(Get-ChildItem -LiteralPath $src -File -Recurse -ErrorAction SilentlyContinue)) {
        $rel = $f.FullName.Substring($src.Length + 1)
        $bytes = $null
        if ($f.Length -gt $maxFileBytes) { $h = "TOOBIG-$($f.Length)" }
        else {
          try {
            $fs = [System.IO.File]::Open($f.FullName, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, $share)
            try { $ms = New-Object System.IO.MemoryStream; $fs.CopyTo($ms); $bytes = $ms.ToArray() } finally { $fs.Dispose() }
            $h = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '')
          } catch { if ($prev.ContainsKey($rel)) { $cur[$rel] = $prev[$rel] }; continue }
        }
        $cur[$rel] = $h
        if ($prev[$rel] -ne $h) {
          $ts = Utc
          $kind = if ($prev.ContainsKey($rel)) { "CHANGED" } else { "NEW" }
          "$ts $kind $rel size=$($f.Length) mtime=$($f.LastWriteTimeUtc.ToString('o')) sha256=$h" | Add-Content -Path $log
          if ($null -eq $bytes) { "$ts SKIPPED_TOO_BIG $rel" | Add-Content -Path $log }
          elseif ($total + $bytes.Length -gt $maxTotalBytes) { "$ts SKIPPED_DISK_CAP $rel" | Add-Content -Path $log }
          else {
            $copy = Join-Path $out ("versions\" + ($ts -replace ':', '') + "__" + ($rel -replace '\\', '__'))
            try { [System.IO.File]::WriteAllBytes($copy, $bytes); $total += $bytes.Length } catch { "$ts COPYFAILED $rel" | Add-Content -Path $log }
          }
        }
      }
      foreach ($k in @($prev.Keys)) { if (-not $cur.ContainsKey($k)) { "$(Utc) DELETED $k" | Add-Content -Path $log } }
      $prev = $cur
      Start-Sleep -Seconds 1
    }
  } finally {
    $sha.Dispose()
    "$(Utc) END (stopped or finished)" | Add-Content -Path $log
    Write-Host "Recorder stopped."
  }
}
```
What it does: every second it reads each file in that one slot folder (read-only, in a way that lets the game keep reading and writing; it never locks, edits, renames or deletes anything there), and writes one line per new/changed/deleted file to `%USERPROFILE%\dd-watch\changes.log` (UTC time to the millisecond, file, size, SHA-256). It keeps a copy of every new version in `%USERPROFILE%\dd-watch\versions`, named `<time>__<file>`. It touches nothing else: no network, no installs, no settings, nothing left running after it stops. It stops by itself after 90 minutes, or press Ctrl+C in that window when you are finished.

Disk use: the save files are small (tens to a few hundred KB each), so 90 minutes normally adds well under 100 MB. Hard limits: files over 5 MB are logged but not copied, and copying stops at 1 GB in total. Files that already exist when you start are logged as `NEW`. A version captured while the game was mid-write may be incomplete; the next line for that file will be the finished one.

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
3. Zip `%USERPROFILE%\dd-watch` (right-click, Send to, Compressed folder) if asked to share it. Your Steam ID is already replaced with `<ID>` in `changes.log` and does not appear in file names, so the zip is safe to share.

## 5. What the team will do with it
Compare your notes with `changes.log`: which file changes at which step and how many seconds later, what battle information each version holds (round, whose turn, enemy list, HP, stress), and what survives quitting. This decides whether the advisor can read battle state from the save files alone. The files that matter most: `persist.game.json`, `persist.roster.json`, and, only while inside a dungeon, `persist.raid.json` and `persist.map.json`.
