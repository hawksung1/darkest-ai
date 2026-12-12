# D-066 helper, dot-sourced by act2.ps1 (no input here): may the next action
# retry after a click the game ignored? Expires 2026-12-26.
# The normal rule (D-061) refuses every action until the watched slot's raid
# file is written again after our previous action. A click the game ignores
# (a selection or info click: the skill alone, or a target-only click when
# no skill was selected) writes nothing, so that rule would block for good.
# ONE retry is allowed when ALL hold:
#  * the previous call's INTENT line records slot_live=True and agree=True
#    (the slot's identity was proven by an earlier raid write; never after a
#    first-click (D-064) action);
#  * that call was a selection/info click: a single click that ended with
#    DONE (x2=-1), or a skill-then-target call that stopped after STEP
#    (ABORTED, no DONE); a completed skill-then-target call never qualifies;
#  * the advisor's battle-state signature (screen HP bars, context and
#    acting hero; the save's state hash) is the one recorded in that INTENT
#    line, unchanged since before that INTENT, and the call ended >= 2 s ago;
#  * no retry yet since the slot's last raid write (at most one per write);
#  * the date is before 2026-12-26.
# Every other gate of act2.ps1 still applies.
#   $lines: the whole actions log; $hb: the parsed heartbeat; $now: unix ms.
# Returns "" when the retry is allowed, else the reason it is refused.
function Test-NoopRetry([string[]]$lines, $hb, [int64]$now) {
  if ($now -ge 1798210800000) { return "D-066 expired" }
  $iIntent = -1
  for ($k = $lines.Count - 1; $k -ge 0; $k--) {
    if ($lines[$k] -match '^\d+ INTENT ') { $iIntent = $k; break }
  }
  if ($iIntent -lt 0) { return "no previous action" }
  $intent = $lines[$iIntent]
  $tIntent = [int64]($intent -split ' ')[0]
  if ($intent -notmatch ' slot_live=True ' -or $intent -notmatch ' agree=True ') {
    return "slot_live and agree were not both true when the previous click was sent"
  }
  $single = $intent -match ' x2=-1 '
  $after = @()
  if ($iIntent -lt $lines.Count - 1) {
    $after = @($lines[($iIntent + 1)..($lines.Count - 1)] | Where-Object { $_ -match '^\d+ (STEP|DONE|ABORTED)\b' })
  }
  $done = @($after | Where-Object { $_ -match '^\d+ DONE\b' })
  $step = @($after | Where-Object { $_ -match '^\d+ STEP\b' })
  $aborted = @($after | Where-Object { $_ -match '^\d+ ABORTED\b' })
  if ($single) {
    if ($done.Count -ne 1) { return "the previous single click has no DONE line" }
    $tEnd = [int64]($done[0] -split ' ')[0]
  } else {
    if ($done.Count -gt 0) { return "the previous call completed a skill-then-target action" }
    if ($step.Count -ne 1 -or $aborted.Count -ne 1) { return "the previous call did not stop after its first click" }
    $tEnd = [int64]($aborted[0] -split ' ')[0]
  }
  if ($now - $tEnd -lt 2000) { return "the previous click ended less than 2 s ago" }
  $sig = $null
  if ($intent -match ' sig=([0-9a-f]{16}) ') { $sig = $Matches[1] }
  if (-not $sig) { return "the previous click recorded no state signature" }
  if ($null -eq $hb.state_sig -or $hb.state_sig -ne $sig) { return "the battle state changed since the previous click" }
  if ($null -eq $hb.state_sig_since_ms -or [int64]$hb.state_sig_since_ms -gt $tIntent) { return "the battle state was not stable since before the previous click" }
  $raid = if ($null -eq $hb.raid_mtime_ms) { [int64]0 } else { [int64]$hb.raid_mtime_ms }
  $retries = @($lines | Where-Object { $_ -match '^(\d+) INTENT .* retry=1 ' -and [int64]$Matches[1] -gt $raid })
  if ($retries.Count -gt 0) { return "a retry was already used since the last raid write" }
  return ""
}
