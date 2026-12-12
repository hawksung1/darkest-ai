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
exit $fail
