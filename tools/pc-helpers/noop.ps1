# D-066 helper, dot-sourced by act2.ps1 (no input here): may the next action
# retry after a click the game ignored? Expires 2026-12-26.
# The normal rule (D-061) refuses every action until the watched slot's raid
# file is written again after our previous action. A click the game ignores
# (a selection or info click: the skill alone, or a target-only click when
# no skill was selected) writes nothing, so that rule would block for good.
# ONE retry is allowed when ALL hold:
#  * the previous call's INTENT line records slot_live=True and agree=True
#    (the slot's identity was proven by an earlier raid write; never after a
#    first-click (D-064) action, and never as a first-click action);
#  * that call was a selection/info click: a single click that ended with
#    DONE (x2=-1), or a skill-then-target call that stopped after STEP
#    (ABORTED, no DONE); a completed skill-then-target call never qualifies;
#  * the advisor's battle-state signature (screen HP bars, context and
#    acting hero; the save's state hash) is the one recorded in that INTENT
#    line, unchanged since before that INTENT, and the call ended at least
#    $NoopWaitMs ago (measured lags below);
#  * no retry yet since the slot's last raid write (at most one per write);
#  * the retry's points are each a repeat of a point of the previous click
#    or a clickable the advisor's latest record offers (badges, or the
#    target of a top-3 ranked action);
#  * the date is before 2026-12-26.
# Every other gate of act2.ps1 still applies.
# INTENT fields are read only from the fixed prefix before " label=" (the
# label is restricted and the free-text reason comes after it).
#
# Wait: measured 2026-12-13. Click to raid write: 2.2 to 3.9 s after a hero
# action, round-start write up to 8.9 s after the last hero click
# (docs/research/save-timing-experiment.md); 2.24 s in the live run of
# 2026-12-13 (actions.log t01 DONE to the next raid_mtime in advice-v14).
# Save to advice: median 0.41 s, p95 0.63 s, max 0.70 s over 96 save
# changes (advice-v* logs). 8.9 s + 0.7 s + margin = 12 s.
$NoopWaitMs = 12000

# Fields of the fixed INTENT prefix (before " label="), or $null.
function Get-IntentFields([string]$line) {
  if ($line -notmatch '^(\d+) INTENT (.*?) label=') { return $null }
  $t = [int64]$Matches[1]
  $prefix = $Matches[2]
  $f = @{ t = $t }
  foreach ($kv in ($prefix -split ' ')) {
    if ($kv -match '^([a-z_0-9]+)=(.*)$') { $f[$Matches[1]] = $Matches[2] }
  }
  return $f
}

# Client points of a clickable name (the measured 1280x720 layout of
# turn.ps1), or $null.
function Get-ClickablePoint([string]$n) {
  $slotX = @{ 1 = 370; 2 = 420; 3 = 471; 4 = 521; 5 = 572 }
  $enemyX = @{ 1 = 760; 2 = 865; 3 = 965; 4 = 1070 }
  $heroX = @{ 1 = 515; 2 = 415; 3 = 310; 4 = 205 }
  if ($n -match '^skill_([1-4])$') { return @($slotX[[int]$Matches[1]], 527) }
  if ($n -eq 'move') { return @($slotX[5], 527) }
  if ($n -match '^enemy_([1-4])$') { return @($enemyX[[int]$Matches[1]], 330) }
  if ($n -match '^hero_([1-4])$') { return @($heroX[[int]$Matches[1]], 330) }
  return $null
}

# Whether every retry point repeats a point of the previous click or lies on
# a clickable the advisor's record offers (+-25 px x, +-40 px y).
#   $points: @(@(x, y), ...); $intent: Get-IntentFields of the previous call;
#   $record: the latest advised record (parsed), or $null.
function Test-RetryPoints($points, $intent, $record) {
  $allowed = @()
  foreach ($p in @(@($intent.x, $intent.y), @($intent.x2, $intent.y2))) {
    if ($null -ne $p[0] -and [int]$p[0] -ge 0) { $allowed += , @([int]$p[0], [int]$p[1]) }
  }
  if ($record) {
    foreach ($b in @($record.badges)) { $pt = Get-ClickablePoint ([string]$b.clickable); if ($pt) { $allowed += , $pt } }
    foreach ($r in @($record.ranked | Select-Object -First 3)) {
      if ($null -ne $r.target) {
        $n = if ($r.side -eq "ally") { "hero_$($r.target)" } else { "enemy_$($r.target)" }
        $pt = Get-ClickablePoint $n; if ($pt) { $allowed += , $pt }
      }
    }
  }
  foreach ($p in $points) {
    $ok = $false
    foreach ($a in $allowed) { if ([Math]::Abs([int]$p[0] - $a[0]) -le 25 -and [Math]::Abs([int]$p[1] - $a[1]) -le 40) { $ok = $true; break } }
    if (-not $ok) { return $false }
  }
  return $true
}

#   $lines: the whole actions log; $hb: the parsed heartbeat; $now: unix ms;
#   $points: the retry's points; $record: the advisor's latest advised record.
# Returns "" when the retry is allowed, else the reason it is refused.
function Test-NoopRetry([string[]]$lines, $hb, [int64]$now, $points, $record) {
  if ($now -ge 1798210800000) { return "D-066 expired" }
  $iIntent = -1
  for ($k = $lines.Count - 1; $k -ge 0; $k--) {
    if ($lines[$k] -match '^\d+ INTENT ') { $iIntent = $k; break }
  }
  if ($iIntent -lt 0) { return "no previous action" }
  # D-073: a POPUP_ line after the previous battle INTENT means the screen
  # changed; no retry then. (POPUP_ lines only.)
  for ($k = $iIntent + 1; $k -lt $lines.Count; $k++) {
    if ($lines[$k] -match '^\d+ POPUP_') { return "a POPUP_ line follows the previous click" }
  }
  $f = Get-IntentFields $lines[$iIntent]
  if (-not $f) { return "the previous INTENT line has no label field" }
  if ($f.slot_live -ne "True" -or $f.agree -ne "True") {
    return "slot_live and agree were not both true when the previous click was sent"
  }
  $after = @()
  if ($iIntent -lt $lines.Count - 1) {
    $after = @($lines[($iIntent + 1)..($lines.Count - 1)] | Where-Object { $_ -match '^\d+ (STEP|DONE|ABORTED)\b' })
  }
  $done = @($after | Where-Object { $_ -match '^\d+ DONE\b' })
  $step = @($after | Where-Object { $_ -match '^\d+ STEP\b' })
  $aborted = @($after | Where-Object { $_ -match '^\d+ ABORTED\b' })
  if ($f.x2 -eq "-1") {
    if ($done.Count -ne 1) { return "the previous single click has no DONE line" }
    $tEnd = [int64]($done[0] -split ' ')[0]
  } else {
    if ($done.Count -gt 0) { return "the previous call completed a skill-then-target action" }
    if ($step.Count -ne 1 -or $aborted.Count -ne 1) { return "the previous call did not stop after its first click" }
    $tEnd = [int64]($aborted[0] -split ' ')[0]
  }
  if ($now - $tEnd -lt $NoopWaitMs) { return "the previous click ended less than $($NoopWaitMs / 1000) s ago" }
  if ($f.sig -notmatch '^[0-9a-f]{16}$') { return "the previous click recorded no state signature" }
  if ($null -eq $hb.state_sig -or $hb.state_sig -ne $f.sig) { return "the battle state changed since the previous click" }
  if ($null -eq $hb.state_sig_since_ms -or [int64]$hb.state_sig_since_ms -gt $f.t) { return "the battle state was not stable since before the previous click" }
  $raid = if ($null -eq $hb.raid_mtime_ms) { [int64]0 } else { [int64]$hb.raid_mtime_ms }
  foreach ($l in $lines) {
    $g = Get-IntentFields $l
    if ($g -and $g.retry -eq "1" -and $g.t -gt $raid) { return "a retry was already used since the last raid write" }
  }
  if (-not (Test-RetryPoints $points $f $record)) { return "the retry is not a repeat of the previous click or a clickable the advisor offers" }
  return ""
}

# The decision act2.ps1 takes at its raid-write check (testable without a
# game): $granted = this call already holds the retry (its own second click
# re-checks without asking again); $firstClick = this call took the D-064
# first-click path (never combined with a retry).
# Returns @{ ok = bool; granted = bool; why = string }.
function Resolve-NoopRetry([bool]$granted, [bool]$firstClick, [string[]]$lines, $hb, [int64]$now, $points, $record) {
  if ($firstClick) { return @{ ok = $false; granted = $false; why = "a first-click action cannot be a D-066 retry" } }
  if ($granted) { return @{ ok = $true; granted = $true; why = "" } }
  $why = Test-NoopRetry $lines $hb $now $points $record
  if ($why) { return @{ ok = $false; granted = $false; why = $why } }
  return @{ ok = $true; granted = $true; why = "" }
}
