# Runs on CI (windows job): the D-066 no-op click retry rule, each negative.
$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent $PSScriptRoot) "noop.ps1")
$fail = 0
function Check($name, $got, $want) {
  if (($want -eq "" -and $got -ne "") -or ($want -ne "" -and $got -notlike "*$want*")) { Write-Host "FAIL $name (got '$got')"; $script:fail = 1 } else { Write-Host "ok   $name" }
}
$sig = "00112233aabbccdd"
$hb = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]990000; raid_mtime_ms = [int64]980000 }
$now = [int64]1010000
$base = @("980500 INTENT click first_click=False x=370 y=527 x2=760 y2=330 slot_live=True agree=True sig=$sig retry=0 label=a reason=x", "981000 STEP first click done label=a", "981400 DONE click label=a")
# The run of 2026-12-13: a target-only click on a skill the reader took as selected.
$single = @("1000000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 slot_live=True agree=True sig=$sig retry=0 label=b reason=y", "1000300 DONE click label=b")
Check "target-only click the game ignored: retry allowed" (Test-NoopRetry ($base + $single) $hb $now) ""
$stepOnly = @("1000000 INTENT click first_click=False x=420 y=527 x2=965 y2=330 slot_live=True agree=True sig=$sig retry=0 label=c reason=z", "1000400 STEP first click done label=c", "1000500 ABORTED the game lost the foreground")
Check "skill click then abort: retry allowed" (Test-NoopRetry ($base + $stepOnly) $hb $now) ""
$pair = @("1000000 INTENT click first_click=False x=420 y=527 x2=965 y2=330 slot_live=True agree=True sig=$sig retry=0 label=d reason=w", "1000400 STEP first click done label=d", "1000800 DONE click label=d")
Check "completed skill-then-target: refused" (Test-NoopRetry ($base + $pair) $hb $now) "completed"
Check "slot_live false at the previous click: refused" (Test-NoopRetry ($base + ($single -replace 'slot_live=True', 'slot_live=False')) $hb $now) "slot_live and agree"
Check "agree false at the previous click: refused" (Test-NoopRetry ($base + ($single -replace 'agree=True', 'agree=False')) $hb $now) "slot_live and agree"
$fc = @("1000000 INTENT click first_click=True x=965 y=330 x2=-1 y2=-1 slot_live=False agree=False sig=$sig retry=0 label=e reason=v", "1000300 DONE click label=e")
Check "after a first-click action: refused" (Test-NoopRetry ($base + $fc) $hb $now) "slot_live and agree"
$hbChanged = [pscustomobject]@{ state_sig = "ffffffffffffffff"; state_sig_since_ms = [int64]1000900; raid_mtime_ms = [int64]980000 }
Check "battle state changed: refused" (Test-NoopRetry ($base + $single) $hbChanged $now) "changed"
$hbRecent = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]1000100; raid_mtime_ms = [int64]980000 }
Check "state not stable since before the click: refused" (Test-NoopRetry ($base + $single) $hbRecent $now) "stable"
Check "less than 2 s after the click: refused" (Test-NoopRetry ($base + $single) $hb ([int64]1001500)) "2 s"
$retried = $base + ($single -replace 'retry=0', 'retry=1')
Check "second retry after the same raid write: refused" (Test-NoopRetry $retried $hb $now) "already used"
$hbNewWrite = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]990000; raid_mtime_ms = [int64]1000100 }
Check "a raid write after the earlier retry resets the count" (Test-NoopRetry $retried $hbNewWrite $now) ""
Check "no signature recorded: refused" (Test-NoopRetry ($base + ($single -replace " sig=$sig", '')) $hb $now) "signature"
Check "single click without DONE: refused" (Test-NoopRetry ($base + @($single[0])) $hb $now) "no DONE"
Check "expired: refused" (Test-NoopRetry ($base + $single) $hb ([int64]1798210800000)) "expired"
Check "no previous action: refused" (Test-NoopRetry @() $hb $now) "no previous"
exit $fail
