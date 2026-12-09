# Save experiment guide (E3 / E4) - for beginners

Goal: find out WHEN Darkest Dungeon rewrites its save files during a dungeon run, and what it restores after quitting. We only watch and copy files. We never edit or delete anything in the game's save folder.

Time needed: about 45 minutes. You need Windows PowerShell (Start menu, type "PowerShell", open it). No programs to install.

## 0. Safety rules
- Never edit, rename or delete files in the save folder. Only copy them out.
- Your real campaign is in `profile_0`. If you want zero risk to it, first make a full backup (step 1), or use a spare profile slot. The game saves automatically, so anything you do in the game counts.
- Do not restore a backup while Steam is running (Steam Cloud may sync it).
- Where your save folder is (yours may differ): `<Steam folder>\userdata\<your Steam ID>\262060\remote\profile_0`. If you cannot find it, open Steam, right-click Darkest Dungeon, Manage, Browse local files, then go up to the Steam folder and open `userdata`.

## 1. One-time setup: paste this into PowerShell
Replace the text in the first line with your real save folder path. Then paste the whole block and press Enter.

```powershell
$src = "F:\steam\userdata\<ID>\262060\remote\profile_0"   # CHANGE THIS to your own path
$out = "$HOME\dd-snapshots"
New-Item -ItemType Directory -Force $out | Out-Null
function Snap($label) {
  $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
  $dst = "$out\$stamp-$label"
  Copy-Item $src $dst -Recurse
  Get-ChildItem $src -File | Select-Object Name, Length, LastWriteTime |
    Format-Table -AutoSize | Out-File "$dst\_source-listing.txt"
  Get-ChildItem $dst -File | Get-FileHash -Algorithm SHA256 |
    Select-Object Hash, @{n='Name';e={Split-Path $_.Path -Leaf}} |
    Format-Table -AutoSize | Out-File "$dst\_hashes.txt"
  Write-Host "Saved snapshot: $dst"
}
```
Make the full backup now: type `Snap "00-backup-before-start"` and press Enter. A folder appears in `C:\Users\<you>\dd-snapshots`. (This is a copy; the originals are untouched.)

Tip: after the setup block you only need to type `Snap "label"` each time. If you close PowerShell, paste the block again.

## 2. What each snapshot records
- the copied files (so we can decode and compare them later),
- `_source-listing.txt`: file names, sizes and last-modified time of the ORIGINAL files at that moment,
- `_hashes.txt`: a fingerprint of each copied file. If a fingerprint changed between two snapshots, the game rewrote that file.
The files that matter most: `persist.game.json`, `persist.roster.json`, and, only while inside a dungeon, `persist.raid.json` and `persist.map.json`. Please also note the clock time you take each snapshot.

## 3. E3: when does the game save during a dungeon?
Take a snapshot at each step. Keep the game running between steps, wait about 3 seconds after each action before typing `Snap`, and write down what you did and the label. Do the steps in this order:
1. In town, before choosing a quest: `Snap "01-town"`
2. Embark. When the dungeon first appears and you can move: `Snap "02-dungeon-entered"`
3. Move through one hallway or room: `Snap "03-after-move"`
4. Walk until a fight starts, but do nothing yet: `Snap "04-battle-start"`
5. Use one skill on one enemy (hero acts, enemy turns animate, wait until it is your turn again): `Snap "05-after-1-skill"`
6. Use a second skill, then wait: `Snap "06-after-2-skills"`
7. If a hero gets stunned, bleeds or gets stressed, `Snap "07-status-effect"` (optional but valuable)
8. Finish the battle (all enemies dead): `Snap "08-battle-won"`
9. Optional, only if you are happy to risk it: start a later fight and retreat: `Snap "09-retreat"`
For each step also write one line in a text file: the time, what you did, and what you see on screen (for example round number, which hero is acting, HP/stress of the acting hero). That text is what we compare the files against.

## 4. E4: quitting and resuming in the middle of a fight
Do this in a separate run, one case at a time:
A. Normal quit. In the middle of a battle (after step 5 style), note the current state on screen (round, who acts, HP). `Snap "10-before-quit-normal"`. Use the in-game menu, Save and Quit (or Exit to desktop). `Snap "11-after-quit-normal"`. Start the game, load the profile, continue the dungeon, and write down what is restored (same round? same acting hero? did anything undo?). `Snap "12-after-resume-normal"`.
B. Forced quit (only if you accept the risk). Same idea, but close the game with Task Manager (End task) instead of the menu. Snapshots 13, 14, 15 with labels `before-quit-forced`, `after-quit-forced`, `after-resume-forced`. Write down what is restored.
If anything looks wrong with your real campaign after B, restore the backup from step 1 by copying the files back while the game and Steam are closed.

## 5. What to send us
Zip the whole `dd-snapshots` folder (right-click, Send to, Compressed folder) and your notes text file. Do NOT share your Steam ID in public places; the folder names contain it only inside the paths you typed, and the zip itself contains no ID unless you included `_source-listing` of a path. If you are unsure, check by opening the zip's text files and replacing your ID with `<ID>`.

## 6. What the team will do with it (so you know why)
We will decode the copied files on our side (read-only), diff them step by step, and fill a table: which file changes at which step, what battle information it holds (round, whose turn, enemy list, HP, stress), and what survives quitting. This decides whether the advisor can read battle state from the save files alone.
