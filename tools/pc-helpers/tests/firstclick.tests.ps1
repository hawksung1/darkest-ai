# Runs on CI (windows job): the D-064 first-click bookkeeping.
$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent $PSScriptRoot) "firstclick.ps1")
$fail = 0
function Check($name, $got, $want) { if ($got -ne $want) { Write-Host "FAIL $name (got $got)"; $script:fail = 1 } else { Write-Host "ok   $name" } }
$battle = [int64]1000000
$before = @("900000 INTENT click first_click=False", "900500 DONE click")
Check "no actions in this battle" (Test-FirstClickUsed $before $battle 0) $false
# The pair: the call starts at 1001000, logs INTENT and STEP, then re-checks.
$call = [int64]1001000
$pair = $before + @("1001000 INTENT click first_click=True reason=x", "1001400 STEP first click done")
Check "own pair re-check passes" (Test-FirstClickUsed $pair $battle $call) $false
$done = $pair + @("1001900 DONE click")
Check "a second call in the same battle is refused" (Test-FirstClickUsed $done $battle 0) $true
Check "own call does not hide an earlier action" (Test-FirstClickUsed ($done + @("1003000 INTENT click first_click=True")) $battle 1003000) $true
Check "an aborted try uses it up" (Test-FirstClickUsed ($before + @("1000500 ABORTED STOP file present")) $battle 0) $true
Check "a STEP uses it up" (Test-FirstClickUsed ($before + @("1000600 STEP first click done")) $battle 0) $true
Check "other lines do not count" (Test-FirstClickUsed ($before + @("1000700 FOCUS reason=x", "1000800 FOCUS_RESULT in_front=True")) $battle 0) $false
# D-067: the raid-write check on the first-click path counts only this
# advisor run's actions (DONE at or after its first-battle start).
$run = [int64]2000000
# The live run of 2026-12-13: t02, a target-only click of an earlier advisor
# run that the game ignored, logged in the pre-D-066 format (no fields).
$legacy = @("1000000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 label=t02 reason=old", "1000300 DONE click label=t02")
Check "legacy ignored click of an earlier run does not block the first click" (Get-LastDoneForRaidCheck $legacy $true $run) 0
Check "the ordinary path still counts it" (Get-LastDoneForRaidCheck $legacy $false $run) 1000300
$fields = @("1500000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 slot_live=True agree=True sig=00112233aabbccdd retry=0 label=a reason=x", "1500300 DONE click label=a")
Check "an earlier run's action with fields does not block either" (Get-LastDoneForRaidCheck ($legacy + $fields) $true $run) 0
$mine = $legacy + @("2000500 INTENT click first_click=True x=420 y=527 x2=965 y2=330 label=b reason=y", "2000900 STEP first click done label=b", "2001300 DONE click label=b")
Check "an action of this run after its start counts on the first-click path" (Get-LastDoneForRaidCheck $mine $true $run) 2001300
Check "and consumes the first click" (Test-FirstClickUsed $mine $run 0) $true
Check "a DONE exactly at the run's start counts (boundary)" (Get-LastDoneForRaidCheck ($legacy + @("2000000 DONE click label=c")) $true $run) 2000000
Check "a DONE 1 ms before the run's start does not (boundary)" (Get-LastDoneForRaidCheck ($legacy + @("1999999 DONE click label=c")) $true $run) 0
Check "the first click is still unused with only earlier-run lines" (Test-FirstClickUsed ($legacy + $fields) $run 0) $false
Check "lines that are not DONE never count" (Get-LastDoneForRaidCheck @("2000100 INTENT click x2=-1 label=d reason=z", "2000200 ABORTED STOP file present", "2000300 STEP first click done") $true $run) 0
Check "an empty log" (Get-LastDoneForRaidCheck @() $true $run) 0
# Review of #36: the advisor process start bounds the first click; restart
# loop; forged times. Test-FirstClickGate is the first-click decision of
# act2.ps1 and act_msg.ps1. act2.ps1 itself cannot run on CI (game window,
# Darkest process, live advisor), so Gate below replays its heartbeat path:
# the first-click gate when slot_live is false, then the raid-write check.
function CheckLike($name, $got, $want) { if ("$got" -notlike "$want*") { Write-Host "FAIL $name (got $got)"; $script:fail = 1 } else { Write-Host "ok   $name" } }
function Gate($lines, $hb, [int64]$now, [int64]$proc, [int64]$own, $rec) {
  $first = $false
  if ($hb.slot_live -ne $true) {
    $why = Test-FirstClickGate $lines $hb $now $proc $own $rec
    if ($why) { return "refused: $why" }
    $first = $true
  }
  $prev = Get-LastDoneForRaidCheck $lines $first $proc
  if ($prev -gt 0 -and ($null -eq $hb.raid_mtime_ms -or [int64]$hb.raid_mtime_ms -le $prev)) { return "refused: no raid write since our previous action" }
  if ($first) { return "first" } else { return "ordinary" }
}
$proc = [int64]3000000
$now = [int64]3100000
# The 2026-12-13 log: t01 (first click of an earlier run, raid write after it), t02 ignored.
$hist = @("1000000 INTENT click first_click=True x=370 y=527 x2=760 y2=330 label=t01 reason=a", "1000400 STEP first click done label=t01", "1000700 DONE click label=t01",
  "1030000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 label=t02 reason=b", "1030300 DONE click label=t02")
$hbFc = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "restart after an ignored click: first-click path open" (Gate $hist $hbFc $now $proc 0 ([int64]3020000)) "first"
# The call's own second click (skill then target) re-checks.
$own = $hist + @("3100000 INTENT click first_click=True x=420 y=527 x2=965 y2=330 label=v15 reason=c", "3100400 STEP first click done label=v15")
CheckLike "own pair re-check on the first-click path" (Gate $own $hbFc ([int64]3100500) $proc ([int64]3100000) ([int64]3020000)) "first"
# After it: the game wrote the raid file, slot_live is true, the ordinary path applies.
$after = $own + @("3100900 DONE click label=v15")
$hbLive = [pscustomobject]@{ slot_live = $true; first_click_needs_f10 = $false; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]3103000 }
CheckLike "then the ordinary path" (Gate $after $hbLive ([int64]3110000) $proc 0 ([int64]3105000)) "ordinary"
$hbNoWrite = [pscustomobject]@{ slot_live = $true; first_click_needs_f10 = $false; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "ordinary path still needs a raid write after the first click" (Gate $after $hbNoWrite ([int64]3110000) $proc 0 ([int64]3105000)) "refused: no raid write"
CheckLike "a second first click in the same advisor process is refused" (Gate $after $hbFc ([int64]3110000) $proc 0 ([int64]3105000)) "refused: the first click of this advisor run is used up"
# Restart loop: a new advisor process without a raid write after the previous first click.
$proc2 = [int64]3200000
$hbFc2 = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3210000; raid_mtime_ms = [int64]1003000 }
CheckLike "restart without a raid write after the previous first click: refused" (Gate $after $hbFc2 ([int64]3300000) $proc2 0 ([int64]3220000)) "refused: no raid write of the watched slot after the previous first-click action"
$hbFc2w = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3210000; raid_mtime_ms = [int64]3103000 }
CheckLike "restart after a raid write: allowed" (Gate $after $hbFc2w ([int64]3300000) $proc2 0 ([int64]3220000)) "first"
$three = @("3000000 INTENT click first_click=True x=1 y=1 x2=-1 y2=-1 label=a reason=a", "3001000 INTENT click first_click=True x=1 y=1 x2=-1 y2=-1 label=b reason=b", "3002000 INTENT msg_click first_click=True x=1 y=1 x2=-1 y2=-1 label=c reason=c")
$hbFc3 = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3410000; raid_mtime_ms = [int64]3003000 }
CheckLike "3 first clicks in the last hour: refused" (Gate $three $hbFc3 ([int64]3500000) ([int64]3400000) 0 ([int64]3420000)) "refused: 3 first-click"
$hbFc4 = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]6601000; raid_mtime_ms = [int64]3003000 }
CheckLike "an hour later: allowed" (Gate $three $hbFc4 ([int64]6610000) ([int64]6600000) 0 ([int64]6605000)) "first"
# Forged or inconsistent times fail closed.
$hbFuture = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]9999999; raid_mtime_ms = [int64]1003000 }
CheckLike "battle_seen_ms in the future: refused" (Gate $hist $hbFuture $now $proc 0 ([int64]3020000)) "refused: battle_seen_ms is in the future"
$hbEarly = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]2999999; raid_mtime_ms = [int64]1003000 }
CheckLike "battle_seen_ms before the advisor process: refused" (Gate $hist $hbEarly $now $proc 0 ([int64]3020000)) "refused: battle_seen_ms predates"
CheckLike "unknown process start: refused" (Gate $hist $hbFc $now 0 0 ([int64]3020000)) "refused: the advisor process start time is unknown"
CheckLike "no advice record of this run: refused" (Gate $hist $hbFc $now $proc 0 ([int64]2990000)) "refused: no advice record"
CheckLike "no advice record at all: refused" (Gate $hist $hbFc $now $proc 0 $null) "refused: no advice record"
$hbNotOk = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "first_click_ok false: refused" (Gate $hist $hbNotOk $now $proc 0 ([int64]3020000)) "refused: first_click_ok"
$hbP2 = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $false; first_click_ok = $true; profile = 2; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "another profile: refused" (Gate $hist $hbP2 $now $proc 0 ([int64]3020000)) "refused: not profile_1"
CheckLike "expired: refused" (Gate $hist $hbFc ([int64]1798210800000) $proc 0 ([int64]3020000)) "refused: D-064 expired"
$fcr = Get-FirstClickIntents @("1 INTENT click first_click=False x=1 label=a reason= first_click=True ", "2 INTENT click first_click=True x=1 label=b reason=x") 0
Check "first_click in the reason is not read" ($fcr.Count) 1
Check "the prefix field is read" ($fcr[0]) 2
# D-081 (F10 = start): the combat first click needs the user's F10 grant on top of everything above.
$hbF = [pscustomobject]@{ slot_live = $false; first_click_needs_f10 = $true; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000; f10_enabled = $true; f10_grant_kind = "combat"; f10_press_ms = [int64]3095000; f10_grant_expires_ms = [int64]3200000; f10_last_key_ms = [int64]3095100 }
function HbWith($base, $over) {
  $o = [ordered]@{}
  foreach ($p in $base.PSObject.Properties) { $o[$p.Name] = $p.Value }
  foreach ($k in $over.Keys) { $o[$k] = $over[$k] }
  return [pscustomobject]$o
}
CheckLike "f10: first click with a live combat grant" (Gate $hist $hbF $now $proc 0 ([int64]3020000)) "first"
CheckLike "f10: listener not running" (Gate $hist (HbWith $hbF @{ f10_enabled = $false }) $now $proc 0 ([int64]3020000)) "refused: the F10 listener is not running"
CheckLike "f10: no grant" (Gate $hist (HbWith $hbF @{ f10_grant_kind = $null }) $now $proc 0 ([int64]3020000)) "refused: no F10 grant"
CheckLike "f10: a grant of another kind" (Gate $hist (HbWith $hbF @{ f10_grant_kind = "other" }) $now $proc 0 ([int64]3020000)) "refused: no F10 grant"
CheckLike "f10: no press time" (Gate $hist (HbWith $hbF @{ f10_press_ms = $null }) $now $proc 0 ([int64]3020000)) "refused: no F10 press time"
CheckLike "f10: press in the future" (Gate $hist (HbWith $hbF @{ f10_press_ms = [int64]($now + 1) }) $now $proc 0 ([int64]3020000)) "refused: the F10 press is in the future"
CheckLike "f10: press older than 120 s" (Gate $hist (HbWith $hbF @{ f10_press_ms = [int64]($now - 120001) }) $now $proc 0 ([int64]3020000)) "refused: the F10 press is older"
CheckLike "f10: press exactly 120 s old is still fine" (Gate $hist (HbWith $hbF @{ f10_press_ms = [int64]($now - 120000); f10_grant_expires_ms = [int64]($now + 1) }) $now $proc 0 ([int64]3020000)) "first"
CheckLike "f10: grant expired" (Gate $hist (HbWith $hbF @{ f10_grant_expires_ms = $now }) $now $proc 0 ([int64]3020000)) "refused: the F10 grant has expired"
CheckLike "f10: first_click_ok still needed" (Gate $hist (HbWith $hbF @{ first_click_ok = $false }) $now $proc 0 ([int64]3020000)) "refused: first_click_ok"
CheckLike "f10: profile still needed" (Gate $hist (HbWith $hbF @{ profile = 2 }) $now $proc 0 ([int64]3020000)) "refused: not profile_1"
CheckLike "f10: an advisor build that predates D-081 (no field) is refused" (Gate $hist ([pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }) $now $proc 0 ([int64]3020000)) "refused: the advisor build predates D-081"
CheckLike "f10: --auto-first-click (needs_f10 false) needs no grant, as before D-081" (Gate $hist (HbWith $hbF @{ first_click_needs_f10 = $false; f10_enabled = $false; f10_grant_kind = $null }) $now $proc 0 ([int64]3020000)) "first"
$usedLine = "3099500 INTENT click first_click=True f10=3095000 x=1 y=1 x2=-1 y2=-1 label=z reason=r"
CheckLike "f10: the same press named by an earlier INTENT is refused" (Gate ($hist + @($usedLine)) $hbF $now $proc 0 ([int64]3020000)) "refused: this F10 press was already used"
CheckLike "f10: the call's own INTENT (skill then target) does not block its own re-check" (Gate ($hist + @($usedLine, "3099800 STEP first click done label=z")) $hbF ([int64]3099900) $proc ([int64]3099500) ([int64]3020000)) "first"
CheckLike "f10: a press named only in a reason is not read" (Gate ($hist + @("3099500 INTENT click first_click=False f10=0 x=1 y=1 label=z reason=f10=3095000 ")) $hbF $now $proc 0 ([int64]3020000)) "refused: the first click of this advisor run is used up"
Check "f10 uses: counts only the fixed prefix" (Get-F10Uses @("5 INTENT click f10=777 x=1 label=a reason=f10=888 ", "6 POPUP_INTENT popup_since=1 anchor=f10 x=1 y=1 f10=777 label=b reason=q") 777 0) 2
Check "f10 uses: the reason is not read" (Get-F10Uses @("5 INTENT click f10=0 x=1 label=a reason=f10=5000 ") 5000 0) 0
Check "f10 uses: own call skipped" (Get-F10Uses @("5 INTENT click f10=777 x=1 label=a reason=q") 777 5) 0
Check "f10 uses: within the tolerance counts" (Get-F10Uses @("5 INTENT click f10=1000 x=1 label=a reason=q") 1999 0) 1
Check "f10 uses: within the tolerance counts (below)" (Get-F10Uses @("5 INTENT click f10=1999 x=1 label=a reason=q") 1000 0) 1
Check "f10 uses: 1001 ms away is not the same press" (Get-F10Uses @("5 INTENT click f10=1000 x=1 label=a reason=q") 2001 0) 0
Check "f10 uses: a forged reason is not read" (Get-F10Uses @("5 INTENT click f10=0 x=1 label=a reason= f10=9000 ") 9000 0) 0
Check "f10 uses: another press far away is not counted" (Get-F10Uses @("5 INTENT click f10=777 x=1 label=a reason=q") 5000 0) 0
# The user's own F10 key is the last input; anything later or inconsistent is not.
$tn = [int64]1000000
Check "f10 idle: last input is the F10 key" (Test-F10Idle 1500 $tn ([int64]999000)) $true
Check "f10 idle: boundary slack (1 s after the key)" (Test-F10Idle 0 $tn ([int64]999000)) $true
Check "f10 idle: input 1 ms past the slack" (Test-F10Idle 0 $tn ([int64]998999)) $false
Check "f10 idle: the user moved the mouse after F10" (Test-F10Idle 500 ([int64]1002000) ([int64]999000)) $false
Check "f10 idle: input long before the key (inconsistent)" (Test-F10Idle 5000 $tn ([int64]999000)) $false
Check "f10 idle: no key time" (Test-F10Idle 1500 $tn $null) $false
# Security review B1 (PR #86): single clicker. While the advisor's own
# Actuator is live every helper path refuses on act_live, whatever the other
# heartbeat fields say (the advisor also publishes slot_live and agree as
# false then; both layers are tested: here the helper side).
Check "act_live: absent field (a build without the Actuator wiring) is not a stand-down" (Test-ActLive ([pscustomobject]@{ slot_live = $true })) ""
Check "act_live: false is not a stand-down" (Test-ActLive ([pscustomobject]@{ act_live = $false })) ""
CheckLike "act_live: true stands the helpers down" (Test-ActLive ([pscustomobject]@{ act_live = $true })) "the advisor's Actuator is live"
CheckLike "act_live: a string is not the boolean false" (Test-ActLive ([pscustomobject]@{ act_live = "false" })) "the advisor's Actuator is live"
CheckLike "act_live: null is not the boolean false" (Test-ActLive ([pscustomobject]@{ act_live = $null })) "the advisor's Actuator is live"
CheckLike "act_live: 0 is not the boolean false" (Test-ActLive ([pscustomobject]@{ act_live = 0 })) "the advisor's Actuator is live"
# The ordinary D-061 path (slot_live true, agree fresh, a raid write after
# our previous action) is the one the review found open: replay the order
# of act2.ps1 / act_msg.ps1 (Test-ActLive first, before any path).
function GateWithActLive($lines, $hb, [int64]$now, [int64]$proc, [int64]$own, $rec) {
  $why = Test-ActLive $hb
  if ($why) { return "refused: $why" }
  return Gate $lines $hb $now $proc $own $rec
}
$ordinary = [pscustomobject]@{ act_live = $false; slot_live = $true; agree = $true; agree_age_ms = [int64]500; first_click_needs_f10 = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1031000 }
CheckLike "act_live: the ordinary path opens without it (control)" (GateWithActLive $hist $ordinary $now $proc 0 ([int64]3020000)) "ordinary"
CheckLike "act_live: the ordinary D-061 path (slot_live, fresh agree, raid write) is refused" (GateWithActLive $hist (HbWith $ordinary @{ act_live = $true }) $now $proc 0 ([int64]3020000)) "refused: the advisor's Actuator is live"
CheckLike "act_live: the first-click path is refused" (GateWithActLive $hist (HbWith $hbF @{ act_live = $true }) $now $proc 0 ([int64]3020000)) "refused: the advisor's Actuator is live"
# Review F1 of PR #86: exactly one dd-advisor process, the heartbeat's own.
Check "one advisor: the heartbeat's own process" (Test-SingleAdvisor @(4242) 4242) ""
CheckLike "one advisor: none running" (Test-SingleAdvisor @() 4242) "expected exactly one"
CheckLike "one advisor: a second advisor" (Test-SingleAdvisor @(4242, 5) 4242) "expected exactly one"
CheckLike "one advisor: a second advisor, even when the first is the heartbeat's" (Test-SingleAdvisor @(5, 4242) 4242) "expected exactly one"
CheckLike "one advisor: another process than the heartbeat names" (Test-SingleAdvisor @(5) 4242) "the running dd-advisor is not"
CheckLike "one advisor: no pid in the heartbeat" (Test-SingleAdvisor @(4242) $null) "the heartbeat names no advisor"
CheckLike "one advisor: null ids count as none" (Test-SingleAdvisor @($null) 4242) "expected exactly one"
# The checks of act2.ps1 and act_msg.ps1 cannot run on CI (game window), so
# pin by source that each Heartbeat calls Test-ActLive (and fails on it)
# before the first look at slot_live, i.e. before any path.
foreach ($f in @("act2.ps1", "act_msg.ps1")) {
  $src = @(Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) $f))
  $iAct = -1; $iSlot = -1; $iFail = -1
  for ($i = 0; $i -lt $src.Count; $i++) {
    if ($iAct -lt 0 -and $src[$i] -match '^\s*\$actWhy = Test-ActLive \$j') { $iAct = $i }
    if ($iFail -lt 0 -and $src[$i] -match 'if \(\$actWhy\) \{ Fail \$actWhy \}') { $iFail = $i }
    if ($iSlot -lt 0 -and $src[$i] -match '^\s*(if \(\$j\.slot_live|if \(-not \$script:popup|if \(\$script:popup\) \{)') { $iSlot = $i }
  }
  $iOne = -1
  for ($i = 0; $i -lt $src.Count; $i++) { if ($iOne -lt 0 -and $src[$i] -match '^\s*\$oneWhy = Test-SingleAdvisor ') { $iOne = $i } }
  Check "$f calls Test-SingleAdvisor right after the act_live check, before any path" ($iOne -eq $iAct + 3 -and $src[$iOne + 1] -match 'if \(\$oneWhy\) \{ Fail \$oneWhy \}' -and $iSlot -gt $iOne) $true
  Check "$f calls Test-ActLive in Heartbeat" ($iAct -ge 0) $true
  Check "$f fails on its verdict right after" ($iFail -eq $iAct + 1) $true
  Check "$f checks act_live before the first slot_live or popup path" ($iAct -ge 0 -and $iSlot -gt $iAct) $true
}
exit $fail
