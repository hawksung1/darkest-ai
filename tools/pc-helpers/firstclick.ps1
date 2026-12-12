# D-064 helper, dot-sourced by act2.ps1 and act_msg.ps1 (no input here).
# Is the first click of the advisor run's first battle already used?
#   $lines:       the whole actions log ("<unix ms> <KIND> ...")
#   $battleMs:    that battle's start (heartbeat battle_seen_ms)
#   $ownCallMs:   the start of the current call when this call itself took
#                 the first-click path (its own INTENT/STEP lines must not
#                 block its own second click: skill, then target); 0 otherwise.
# Any INTENT, STEP, DONE or ABORTED line at or after the battle start uses
# the first click up, except the lines of the current first-click call.
function Test-FirstClickUsed([string[]]$lines, [int64]$battleMs, [int64]$ownCallMs) {
  foreach ($l in $lines) {
    if ($l -match '^(\d+) (INTENT|STEP|DONE|ABORTED)\b') {
      $t = [int64]$Matches[1]
      if ($t -ge $battleMs -and ($ownCallMs -le 0 -or $t -lt $ownCallMs)) { return $true }
    }
  }
  return $false
}

# D-067 (expires 2026-12-26): the time of our previous action (last DONE line)
# for the "raid write after our previous action" check. On the D-064
# first-click path only DONE lines at or after $lowerMs count: the OS start
# time of the verified advisor process (review of #36). A new advisor run
# has proved the slot's identity afresh (strict party match, other slots
# quiet, watched slot idle), so a click an earlier run sent and the game
# ignored (no raid write) must not block it. On the ordinary path every
# DONE line counts, as before. 0 = no previous action to check.
function Get-LastDoneForRaidCheck([string[]]$lines, [bool]$firstClick, [int64]$lowerMs) {
  $last = [int64]0
  foreach ($l in $lines) {
    if ($l -match '^(\d+) DONE\b') {
      $t = [int64]$Matches[1]
      if ($firstClick -and $t -lt $lowerMs) { continue }
      if ($t -gt $last) { $last = $t }
    }
  }
  return $last
}

# Times of the first-click INTENT lines in the whole log (the field is read
# from the fixed prefix before " label="), without the current call's own.
function Get-FirstClickIntents([string[]]$lines, [int64]$ownCallMs) {
  $out = @()
  foreach ($l in $lines) {
    if ($l -match '^(\d+) INTENT (.*?) label=' -and (" " + $Matches[2] + " ") -like '* first_click=True *') {
      $t = [int64]$Matches[1]
      if ($ownCallMs -gt 0 -and $t -ge $ownCallMs) { continue }
      $out += $t
    }
  }
  return , $out
}

# The D-064 first-click gate as act2.ps1 / act_msg.ps1 apply it (testable
# without a game). Returns "" when the first-click path may be taken, else
# the reason it is refused (fail closed).
#   $hb: parsed heartbeat; $now: unix ms; $procStartMs: OS start time of the
#   verified advisor process the heartbeat names; $ownCallMs: start of the
#   current call when it already took this path (its own second click), else
#   0; $recordMs: unix_ms of the advisor's latest advice record, or $null.
# Rules: first_click_ok, profile 1, before 2026-12-26; battle_seen_ms
# present, not in the future and not before the process start; an advice
# record of this advisor run (newer than its start); one first click per
# advisor process, used up by any action line at or after its start
# (D-064/D-067); restart loop (review of #36): a raid write of the watched
# slot after the previous first-click action (of any earlier run), and at
# most 3 first clicks in any hour.
function Test-FirstClickGate([string[]]$lines, $hb, [int64]$now, [int64]$procStartMs, [int64]$ownCallMs, $recordMs) {
  if ($now -ge 1798210800000) { return "D-064 expired" }
  if ($hb.first_click_ok -ne $true) { return "first_click_ok is not true" }
  if ($null -eq $hb.profile -or [int]$hb.profile -ne 1) { return "not profile_1" }
  if ($procStartMs -le 0) { return "the advisor process start time is unknown" }
  if ($null -eq $hb.battle_seen_ms) { return "no battle_seen_ms" }
  $bs = [int64]$hb.battle_seen_ms
  if ($bs -gt $now) { return "battle_seen_ms is in the future" }
  if ($bs -lt $procStartMs) { return "battle_seen_ms predates the advisor process" }
  if ($null -eq $recordMs -or [int64]$recordMs -lt $procStartMs) { return "no advice record of this advisor run" }
  if (Test-FirstClickUsed $lines $procStartMs $ownCallMs) { return "the first click of this advisor run is used up" }
  $fc = Get-FirstClickIntents $lines $ownCallMs
  if ($fc.Count -gt 0) {
    $prev = ($fc | Measure-Object -Maximum).Maximum
    $raid = if ($null -eq $hb.raid_mtime_ms) { [int64]0 } else { [int64]$hb.raid_mtime_ms }
    if ($raid -le [int64]$prev) { return "no raid write of the watched slot after the previous first-click action" }
  }
  $hour = @($fc | Where-Object { $_ -ge $now - 3600000 }).Count
  if ($hour -ge 3) { return "3 first-click actions in the last hour" }
  return ""
}
