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
$hbFc = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "restart after an ignored click: first-click path open" (Gate $hist $hbFc $now $proc 0 ([int64]3020000)) "first"
# The call's own second click (skill then target) re-checks.
$own = $hist + @("3100000 INTENT click first_click=True x=420 y=527 x2=965 y2=330 label=v15 reason=c", "3100400 STEP first click done label=v15")
CheckLike "own pair re-check on the first-click path" (Gate $own $hbFc ([int64]3100500) $proc ([int64]3100000) ([int64]3020000)) "first"
# After it: the game wrote the raid file, slot_live is true, the ordinary path applies.
$after = $own + @("3100900 DONE click label=v15")
$hbLive = [pscustomobject]@{ slot_live = $true; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]3103000 }
CheckLike "then the ordinary path" (Gate $after $hbLive ([int64]3110000) $proc 0 ([int64]3105000)) "ordinary"
$hbNoWrite = [pscustomobject]@{ slot_live = $true; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "ordinary path still needs a raid write after the first click" (Gate $after $hbNoWrite ([int64]3110000) $proc 0 ([int64]3105000)) "refused: no raid write"
CheckLike "a second first click in the same advisor process is refused" (Gate $after $hbFc ([int64]3110000) $proc 0 ([int64]3105000)) "refused: the first click of this advisor run is used up"
# Restart loop: a new advisor process without a raid write after the previous first click.
$proc2 = [int64]3200000
$hbFc2 = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3210000; raid_mtime_ms = [int64]1003000 }
CheckLike "restart without a raid write after the previous first click: refused" (Gate $after $hbFc2 ([int64]3300000) $proc2 0 ([int64]3220000)) "refused: no raid write of the watched slot after the previous first-click action"
$hbFc2w = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3210000; raid_mtime_ms = [int64]3103000 }
CheckLike "restart after a raid write: allowed" (Gate $after $hbFc2w ([int64]3300000) $proc2 0 ([int64]3220000)) "first"
$three = @("3000000 INTENT click first_click=True x=1 y=1 x2=-1 y2=-1 label=a reason=a", "3001000 INTENT click first_click=True x=1 y=1 x2=-1 y2=-1 label=b reason=b", "3002000 INTENT msg_click first_click=True x=1 y=1 x2=-1 y2=-1 label=c reason=c")
$hbFc3 = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]3410000; raid_mtime_ms = [int64]3003000 }
CheckLike "3 first clicks in the last hour: refused" (Gate $three $hbFc3 ([int64]3500000) ([int64]3400000) 0 ([int64]3420000)) "refused: 3 first-click"
$hbFc4 = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]6601000; raid_mtime_ms = [int64]3003000 }
CheckLike "an hour later: allowed" (Gate $three $hbFc4 ([int64]6610000) ([int64]6600000) 0 ([int64]6605000)) "first"
# Forged or inconsistent times fail closed.
$hbFuture = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]9999999; raid_mtime_ms = [int64]1003000 }
CheckLike "battle_seen_ms in the future: refused" (Gate $hist $hbFuture $now $proc 0 ([int64]3020000)) "refused: battle_seen_ms is in the future"
$hbEarly = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 1; battle_seen_ms = [int64]2999999; raid_mtime_ms = [int64]1003000 }
CheckLike "battle_seen_ms before the advisor process: refused" (Gate $hist $hbEarly $now $proc 0 ([int64]3020000)) "refused: battle_seen_ms predates"
CheckLike "unknown process start: refused" (Gate $hist $hbFc $now 0 0 ([int64]3020000)) "refused: the advisor process start time is unknown"
CheckLike "no advice record of this run: refused" (Gate $hist $hbFc $now $proc 0 ([int64]2990000)) "refused: no advice record"
CheckLike "no advice record at all: refused" (Gate $hist $hbFc $now $proc 0 $null) "refused: no advice record"
$hbNotOk = [pscustomobject]@{ slot_live = $false; first_click_ok = $false; profile = 1; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "first_click_ok false: refused" (Gate $hist $hbNotOk $now $proc 0 ([int64]3020000)) "refused: first_click_ok"
$hbP2 = [pscustomobject]@{ slot_live = $false; first_click_ok = $true; profile = 2; battle_seen_ms = [int64]3010000; raid_mtime_ms = [int64]1003000 }
CheckLike "another profile: refused" (Gate $hist $hbP2 $now $proc 0 ([int64]3020000)) "refused: not profile_1"
CheckLike "expired: refused" (Gate $hist $hbFc ([int64]1798210800000) $proc 0 ([int64]3020000)) "refused: D-064 expired"
$fcr = Get-FirstClickIntents @("1 INTENT click first_click=False x=1 label=a reason= first_click=True ", "2 INTENT click first_click=True x=1 label=b reason=x") 0
Check "first_click in the reason is not read" ($fcr.Count) 1
Check "the prefix field is read" ($fcr[0]) 2
exit $fail
