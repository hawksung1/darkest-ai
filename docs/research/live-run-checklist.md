# Live-run checklist (advice mode, spare slot)

Status: D-061 (the PC helpers as the authorized one-action-per-call tools)
was accepted by the user on 2026-12-12; runs follow this list. This lists the remaining live items from
play-test 6d/6e (`advice-mode-playtest.md`), with exact commands, expected
output and abort conditions.

Remaining items:
- **A.** At least 30 hero turns: the median and p95 of turn start → advice, and the correct-hero rate.
- **B.** The overlay hides at battle end (c58f73b).
- **C.** Memory reader: locate → signature re-find → memory-vs-save lag.

Paths below use `%USERPROFILE%\dd-watch` (outside the repo, never committed).
`<slot>` is the spare slot's save folder, `...\262060\remote\profile_1`; never
`profile_0`. `<run>` is a new folder name per run, e.g. `advice-v8`.

## 0. Before anything

**Stop at once if any of these holds:**
- Someone other than us is using the PC: last input not ours and < 60 s ago, or another window is in front.
- `%USERPROFILE%\dd-watch\STOP` exists.
- The game shows the title, profile or menu screen.
- Any hash differs from the CI log.

1. **Binaries come only from our CI artifact.**
   - Use the `windows-tools` artifact of the latest green `push` run on `develop`.
   - From the windows job log (`gh api repos/hawksung1/darkest-ai/actions/jobs/<job>/logs`), take the zip digest (artifact API `digest`) and the `Get-FileHash target/release/*.exe` lines.
   - **The download link is a short-lived bearer link.** The artifact's download URL is a signed blob URL: whoever holds it can download until it expires (minutes).
     - Never paste it into logs, docs, commits, PR text or chat.
     - Never echo it. Keep it in a variable or a temp file that is deleted afterwards.
   - **Get it with an authenticated request** to `repos/hawksung1/darkest-ai/actions/artifacts/<id>/zip`, never an anonymous one. Use the `gh` token, or the session's authenticating proxy.
     - `gh api` follows the redirect itself and prints the signed URL in its error when the blob host is not reachable, so read the `Location` header without following the redirect. For example, in bash:
       `url=$(curl -s -o /dev/null -D - -H "Authorization: Bearer $(gh auth token)" https://api.github.com/repos/hawksung1/darkest-ai/actions/artifacts/<id>/zip | sed -n 's/^[Ll]ocation: //p' | tr -d '\r')`.
     - Hand `$url` to the PC download command without printing it.
   - On the PC:
     ```powershell
     $d="$env:USERPROFILE\dd-watch\bin-<sha7>"; New-Item -ItemType Directory -Force $d | Out-Null
     Invoke-WebRequest -Uri $url -OutFile "$d\windows-tools.zip" -UseBasicParsing    # $url never written out
     (Get-FileHash "$d\windows-tools.zip" -Algorithm SHA256).Hash   # must equal the artifact digest
     Expand-Archive "$d\windows-tools.zip" -DestinationPath $d -Force
     Get-ChildItem $d -Filter *.exe | % { "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash) $($_.Name)" }  # must equal the CI log
     ```
   - Abort on any mismatch; never run another binary.
2. **The user loads the spare slot and enters a battle.** The helpers refuse all
   input outside battles, and agents never navigate the menus or the profile screen.
   Between battles the user walks the party; the dungeon screen stays refused.
3. **Helpers come from the merged repo,** copied unchanged from `tools/pc-helpers/` to
   `%USERPROFILE%\dd-watch\pc-helpers\`. They must parse (CI checks this).
   Agents never write or edit `advice.jsonl` (D-061).

## 1. Start the tools (one advisor, one memory reader)

```powershell
$b="$env:USERPROFILE\dd-watch\bin-<sha7>"; $o="$env:USERPROFILE\dd-watch\<run>"; $m="$env:USERPROFILE\dd-watch\mem-<run>"
New-Item -ItemType Directory -Force $o,$m | Out-Null
$sd='<slot>'
$a=Start-Process "$b\dd-advisor.exe" -ArgumentList @('advise','--save-dir',$sd,'--out-dir',"`"$o`"",'--overlay','--seconds','5400') -RedirectStandardError "$o\stderr.txt" -RedirectStandardOutput "$o\stdout.txt" -PassThru -WindowStyle Hidden
$k=Start-Process "$b\dd-memscan.exe" -ArgumentList @('locate','--save-dir',$sd,'--cap-mb','3072','--seconds','5400','--use-locator','yes','--out',"`"$m\locate.jsonl`"") -RedirectStandardError "$m\stderr.txt" -PassThru -WindowStyle Hidden
"advisor=$($a.Id) memscan=$($k.Id)"   # write both PIDs down; stop only these
```

**Expected:**
- `stderr.txt` of the advisor shows `game data loaded in ... s`.
- Within 2 s, `advice.jsonl` gets `{"kind":"heartbeat",...,"profile":1,"screen":"combat","slot_live":...,"agree":...,"raid_mtime_ms":...,"panel_visible":...}`.
- `slot_live` turns true after the first raid write in this battle. `agree` turns true once the acting hero's portrait is learned, i.e. after each hero's first turn (no input needed).
- dd-memscan prints `refused: the slot was not written since the game started` if the slot was not written yet. That is fine: start it again after the first raid write.

**Abort conditions:**
- The heartbeat shows `profile` 0 or null.
- `slot_live` or `agree` stays false for a whole round while the game visibly plays the spare slot (the helpers would refuse anyway; investigate instead of forcing).
- The advisor or the memory reader exits with an error.

## 2. Item A: at least 30 hero turns

One observed action per call, the agent's own choice and reason. Look at a
screenshot first, then:

```powershell
powershell -ExecutionPolicy Bypass -File "$env:USERPROFILE\dd-watch\pc-helpers\turn.ps1" -slot <1-5|0> -target <enemyN|allyN|rankN> -taken "skill:<id>@<target>" -reason "<why, own words>" -log <run> -name t<N>
```

**Expected per call:** `decision=... actor=... advised=... taken=... agree=True|False`, then
`action=click ... file=...\dd_t<N>.png`.
`ABORT: ...` lines are the gate working. Read the reason, and do not retry the
same call blindly:
- `no raid write ... since our previous action` means the game ignored the click. Wait for the game, or let the user act.
- `user input ...`: stop; the user is back.

After the run (read-only):

```powershell
powershell -ExecutionPolicy Bypass -File "$env:USERPROFILE\dd-watch\pc-helpers\latency.ps1" -log <run>
```

**Expected:** one JSON row per transition, then:
- `n=<N> turn_to_advice median=<ms> p95=<ms> max=<ms> within700=<k>`
- `click_to_turn median=... p95=...`
- `records after the correct hero: ok=... wrong=... rate=...%`

**Done when:** `n >= 30`. The targets are median ≤ 700 ms, p95 reported, and a correct-hero
rate ≥ 95 %. Report the numbers as they are, including misses, and the share
of the game's own time (click → turn start).

**Abort conditions:** any of section 0. The action cap (150 per 3 h) is reached. A
wrong-hero panel persists for more than 1 s three times in a row: stop and
analyse before more turns.

## 3. Item B: the overlay hides at battle end

Play the battle to its end as in item A. The killing blow is the last helper
action. Afterwards (read-only):

```powershell
$f="$env:USERPROFILE\dd-watch\<run>\advice.jsonl"
Get-Content $f -Tail 300 | ? { $_ -like '*"kind":"heartbeat"*' } | % { $j=$_|ConvertFrom-Json; "$($j.unix_ms) screen=$($j.screen) panel_visible=$($j.panel_visible)" } | Select -Last 15
```

**Expected:** after the last `screen=combat` heartbeat, every heartbeat shows
`panel_visible=False`, including on the victory/loot screen (`screen=unknown`
or `none`). The heartbeat is the evidence.

The helpers' `PrintWindow` shot (`act2.ps1 -a shot`) contains only the game's
window. The overlay is a separate window, so it does not appear there. A
visual check of the overlay therefore needs a desktop screenshot:
- take it only while the game is in front and fills the area captured;
- crop it to the game's client rectangle, so it contains only the game (and the overlay over it);
- keep it local on the PC, never committed or uploaded.

**Fail:** any `panel_visible=True` with `screen` other than `combat`. Record the
lines and the screenshot. No input on the loot screen; the user closes it.

## 4. Item C: memory locate → re-find → lag

During items A and B, the memory reader runs alongside. Afterwards (read-only):

```powershell
Get-Content "$env:USERPROFILE\dd-watch\mem-<run>\locate.jsonl" | % { $_.Substring(0,[Math]::Min(200,$_.Length)) }
```

**Expected sequence:**
1. `{"kind":"scan","build":...,"mb":~2800,"candidates":[...],"ms":<= 25000}`.
2. `narrow` lines as HP changes in the saves.
3. A `located` line per hero with `copies` 1-4 and `narrows` ≥ 3, or 1 for a single copy.
4. `mem_change` lines.
5. `lag` lines `{"kind":"lag","hero_guid":...,"memory_before_save_ms":<ms>}`. A positive value means memory knew before the save.
6. Possibly `rescan` or `unlocated` lines; they are part of the result.

`located` also appends signatures to `locator.jsonl` next to the log.

**Re-find:** in the next battle, or after restarting the game by the user:
1. Stop the memory reader (by its PID only).
2. Start it again with the same command and the same `--out` folder, so `locator.jsonl` is found.

**Expected:**
- `{"kind":"refind","hero_guid":...,"hits":1..4,"matches_save":true}` per located hero.
- `{"kind":"refind_walk","patterns":<n>,"mb":...,"ms":<= 20000}`.
- Re-found heroes with several hits need one real HP change before they count (`HeroTrack`).

**Report:**
- scan time (`ms` of the `scan`, `rescan` and `refind_walk` lines);
- peak memory of dd-memscan: its peak working set, read before stopping it:
  `(Get-Process -Id <memscan pid>).PeakWorkingSet64 / 1MB`;
- candidates per hero;
- changes needed to locate;
- re-find hits and time;
- the memory-before-save lag: median, min and max over all `lag` lines.

**Abort conditions:**
- dd-memscan prints anything but its JSON lines and the known refusals.
- The game stutters visibly (the scan runs at background priority; stop it if not).
- The game exits: the reader stops itself with `game_exited`.

## 5. End of the run

```powershell
foreach($i in <advisor pid>,<memscan pid>){ $p=Get-Process -Id $i -EA SilentlyContinue; if($p -and $p.Name -in 'dd-advisor','dd-memscan'){ Stop-Process -Id $i } }
```

- Stop only our own PIDs, and never touch the game.
- Write the numbers into `advice-mode-playtest.md` (new section). No logs,
  screenshots, game assets, Steam ids, or PC or user names are committed.
