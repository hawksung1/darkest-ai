# Runs on CI (windows job): the D-066 no-op click retry rule, each negative.
# act2.ps1 itself cannot run on CI (it needs the game's window, the Darkest
# process and a live advisor heartbeat before any check), so the decision it
# takes at its raid-write check is factored into Resolve-NoopRetry and tested
# here: first-click exclusion, the once-per-call grant and the pair re-check.
$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent $PSScriptRoot) "noop.ps1")
$fail = 0
function Check($name, $got, $want) {
  if (($want -eq "" -and $got -ne "") -or ($want -ne "" -and $got -notlike "*$want*")) { Write-Host "FAIL $name (got '$got')"; $script:fail = 1 } else { Write-Host "ok   $name" }
}
function CheckB($name, $got, $want) { if ($got -ne $want) { Write-Host "FAIL $name (got $got)"; $script:fail = 1 } else { Write-Host "ok   $name" } }
$sig = "00112233aabbccdd"
$hb = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]990000; raid_mtime_ms = [int64]980000 }
$now = [int64]1020000
$base = @("980500 INTENT click first_click=False x=370 y=527 x2=760 y2=330 slot_live=True agree=True sig=$sig retry=0 label=a reason=x", "981000 STEP first click done label=a", "981400 DONE click label=a")
# The run of 2026-12-13: a target-only click on enemy 3 the game ignored.
$single = @("1000000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 slot_live=True agree=True sig=$sig retry=0 label=b reason=y", "1000300 DONE click label=b")
$same = @(, @(965, 330))
$rec = [pscustomobject]@{ badges = @([pscustomobject]@{ clickable = "skill_2" }, [pscustomobject]@{ clickable = "skill_3" }); ranked = @([pscustomobject]@{ target = 3; side = "enemy" }) }
$skillThenTarget = @(@(420, 527), @(965, 330))
Check "repeat of the ignored click: allowed" (Test-NoopRetry ($base + $single) $hb $now $same $null) ""
Check "skill then the offered target: allowed" (Test-NoopRetry ($base + $single) $hb $now $skillThenTarget $rec) ""
Check "a point the record does not offer: refused" (Test-NoopRetry ($base + $single) $hb $now @(@(420, 527), @(1070, 330)) $rec) "not a repeat"
Check "skill then target without a record: refused" (Test-NoopRetry ($base + $single) $hb $now $skillThenTarget $null) "not a repeat"
$stepOnly = @("1000000 INTENT click first_click=False x=420 y=527 x2=965 y2=330 slot_live=True agree=True sig=$sig retry=0 label=c reason=z", "1000400 STEP first click done label=c", "1000500 ABORTED the game lost the foreground")
Check "skill click then abort: allowed" (Test-NoopRetry ($base + $stepOnly) $hb $now $skillThenTarget $null) ""
$pair = @("1000000 INTENT click first_click=False x=420 y=527 x2=965 y2=330 slot_live=True agree=True sig=$sig retry=0 label=d reason=w", "1000400 STEP first click done label=d", "1000800 DONE click label=d")
Check "completed skill-then-target: refused" (Test-NoopRetry ($base + $pair) $hb $now $skillThenTarget $null) "completed"
Check "slot_live false at the previous click: refused" (Test-NoopRetry ($base + ($single -replace 'slot_live=True', 'slot_live=False')) $hb $now $same $null) "slot_live and agree"
Check "agree false at the previous click: refused" (Test-NoopRetry ($base + ($single -replace 'agree=True', 'agree=False')) $hb $now $same $null) "slot_live and agree"
$fc = @("1000000 INTENT click first_click=True x=965 y=330 x2=-1 y2=-1 slot_live=False agree=False sig=$sig retry=0 label=e reason=v", "1000300 DONE click label=e")
Check "after a first-click action: refused" (Test-NoopRetry ($base + $fc) $hb $now $same $null) "slot_live and agree"
# Fields after " label=" are the free-text reason: never read.
$inj = @("1000000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 slot_live=False agree=False sig=$sig retry=0 label=f reason= slot_live=True agree=True sig=$sig retry=0 ", "1000300 DONE click label=f")
Check "fields injected in the reason are ignored: refused" (Test-NoopRetry ($base + $inj) $hb $now $same $null) "slot_live and agree"
$inj2 = @("1000000 INTENT click first_click=False x=965 y=330 x2=-1 y2=-1 slot_live=True agree=True sig=none retry=0 label=g reason=sig=$sig", "1000300 DONE click label=g")
Check "INTENT with sig=none (signature only in the reason): refused" (Test-NoopRetry ($base + $inj2) $hb $now $same $null) "signature"
$hbChanged = [pscustomobject]@{ state_sig = "ffffffffffffffff"; state_sig_since_ms = [int64]1000900; raid_mtime_ms = [int64]980000 }
Check "battle state changed: refused" (Test-NoopRetry ($base + $single) $hbChanged $now $same $null) "changed"
$hbRecent = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]1000100; raid_mtime_ms = [int64]980000 }
Check "state not stable since before the click: refused" (Test-NoopRetry ($base + $single) $hbRecent $now $same $null) "stable"
Check "less than the wait after the click: refused" (Test-NoopRetry ($base + $single) $hb ([int64]1000300 + $NoopWaitMs - 1) $same $null) "less than"
CheckB "the wait is at least 6 s" ($NoopWaitMs -ge 6000) $true
$retried = $base + ($single -replace 'retry=0', 'retry=1')
Check "second retry after the same raid write: refused" (Test-NoopRetry $retried $hb $now $same $null) "already used"
$hbNewWrite = [pscustomobject]@{ state_sig = $sig; state_sig_since_ms = [int64]990000; raid_mtime_ms = [int64]1000100 }
Check "a raid write after the earlier retry resets the count" (Test-NoopRetry $retried $hbNewWrite $now $same $null) ""
Check "no signature recorded: refused" (Test-NoopRetry ($base + ($single -replace " sig=$sig", '')) $hb $now $same $null) "signature"
Check "single click without DONE: refused" (Test-NoopRetry ($base + @($single[0])) $hb $now $same $null) "no DONE"
Check "INTENT without a label field: refused" (Test-NoopRetry ($base + @(($single[0] -replace ' label=b reason=y', ''), $single[1])) $hb $now $same $null) "no label"
Check "expired: refused" (Test-NoopRetry ($base + $single) $hb ([int64]1798210800000) $same $null) "expired"
Check "no previous action: refused" (Test-NoopRetry @() $hb $now $same $null) "no previous"
# act2.ps1's decision at the raid-write check.
$r = Resolve-NoopRetry $false $true ($base + $single) $hb $now $same $null
CheckB "first-click call: never a retry" $r.ok $false
$r = Resolve-NoopRetry $false $false ($base + $single) $hb $now $same $null
CheckB "first check of a retry call: granted" ($r.ok -and $r.granted) $true
# The pair re-check of the same call: its own INTENT (retry=1) is now the
# last line; the grant held by the call lets the second click through.
$own = $base + $single + @("1020000 INTENT click first_click=False x=420 y=527 x2=965 y2=330 slot_live=True agree=True sig=$sig retry=1 label=h reason=u", "1020400 STEP first click done label=h")
$r = Resolve-NoopRetry $true $false $own $hb ([int64]1020500) $skillThenTarget $rec
CheckB "pair re-check within the granted call: passes" ($r.ok -and $r.granted) $true
$r = Resolve-NoopRetry $false $false ($own + @("1020900 DONE click label=h")) $hb ([int64]1040000) $same $null
CheckB "a new call after the retry (no raid write): refused" $r.ok $false
$popupAfter = $base + $single + @("1000900 POPUP_INTENT since=1 x=1007 y=115 label=p reason=z", "1001000 POPUP_DONE x label=p")
Check "a popup action after the previous click: refused" (Test-NoopRetry $popupAfter $hb $now $same $null) "POPUP_ line"
exit $fail
