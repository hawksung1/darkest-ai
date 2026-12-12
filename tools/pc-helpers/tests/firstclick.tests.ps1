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
exit $fail
