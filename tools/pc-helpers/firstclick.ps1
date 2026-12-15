# D-064 helper, dot-sourced by act2.ps1 and act_msg.ps1 (no input here).

# One advisor (review F1 of PR #86). The helpers trust the heartbeat in the
# advice log, so exactly one dd-advisor process may exist and it must be the
# process the heartbeat names; a second advisor (maybe with another flag
# set, maybe live) could otherwise leave a heartbeat that says act_live
# false while another process clicks. $runningIds: the ids of every running
# dd-advisor process; $hbPid: the heartbeat's pid. Returns "" or the reason.
function Test-SingleAdvisor($runningIds, $hbPid) {
  $ids = @($runningIds | Where-Object { $null -ne $_ })
  if ($null -eq $hbPid) { return "the heartbeat names no advisor process" }
  if ($ids.Count -ne 1) { return "expected exactly one dd-advisor process, found $($ids.Count)" }
  if ([int]$ids[0] -ne [int]$hbPid) { return "the running dd-advisor is not the process the heartbeat names" }
  return ""
}

# Single clicker (security review B1 of PR #86). While dd-advisor runs the
# Actuator wiring live (`--act`), the advisor's own Actuator is the only
# clicker: its heartbeat says "act_live":true (and publishes slot_live and
# agree as false). Every helper path (ordinary D-061, first click, dismiss,
# retry, walk) refuses on it, BEFORE any other path is considered. Returns
# "" when the heartbeat does not say act_live, else the reason (fail
# closed: a field that is present but is not the boolean false refuses; a
# heartbeat WITHOUT the field comes from a build that has no Actuator
# wiring at all and cannot act live).
function Test-ActLive($hb) {
  if ($null -eq $hb.PSObject.Properties["act_live"]) { return "" }
  if ($hb.act_live -isnot [bool] -or $hb.act_live) { return "the advisor's Actuator is live (act_live): it is the only clicker, the PC helpers stand down" }
  return ""
}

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
  # D-081: by default the advisor also needs the user's F10 for the first
  # click. A heartbeat without the field is an older build: refused.
  if ($null -eq $hb.PSObject.Properties["first_click_needs_f10"]) { return "the advisor build predates D-081 (no first_click_needs_f10)" }
  if ($hb.first_click_needs_f10 -eq $true) {
    $f10why = Test-F10Grant $hb "combat" $now
    if ($f10why) { return $f10why }
    if ((Get-F10Uses $lines ([int64]$hb.f10_press_ms) $ownCallMs) -gt 0) { return "this F10 press was already used for an action" }
  }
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

# D-081 (F10 = start): the user's hardware F10 press is the consent the
# advisor turns into a grant (heartbeat f10_*). These helpers re-check it
# (decided by dd-advisor's heartbeat, trusted exactly like the other
# heartbeat fields; docs/design/f10-start.md). No input here.
$F10GrantTtlMs = [int64]120000
# The user's last input on the PC must be the F10 key itself: at most this
# long after the advisor saw the last F10 event, and not earlier than
# $F10IdleEarlyMs before it (inconsistent clocks refuse).
$F10UseToleranceMs = [int64]1000
$F10IdleSlackMs = [int64]1000
$F10IdleEarlyMs = [int64]2000

# Returns "" when the heartbeat carries a live F10 grant of $kind ("combat"
# or the other start kind, passed by the caller), else the reason.
function Test-F10Grant($hb, [string]$kind, [int64]$now) {
  if ($hb.f10_enabled -ne $true) { return "the F10 listener is not running in this advisor run" }
  if ([string]$hb.f10_grant_kind -ne $kind) { return "no F10 grant of kind '$kind' (the user presses F10 while the game is in front)" }
  if ($null -eq $hb.f10_press_ms) { return "no F10 press time in the heartbeat" }
  $p = [int64]$hb.f10_press_ms
  if ($p -gt $now) { return "the F10 press is in the future" }
  if ($now - $p -gt $F10GrantTtlMs) { return "the F10 press is older than 120 s" }
  if ($null -eq $hb.f10_grant_expires_ms -or [int64]$hb.f10_grant_expires_ms -le $now) { return "the F10 grant has expired" }
  return ""
}

# How many INTENT / POPUP_INTENT lines name this F10 press (field f10=<ms>,
# read only from the fixed prefix before " label=", so a reason cannot forge
# or hide it). The current call's own lines (time >= $ownCallMs) are skipped.
function Get-F10Uses([string[]]$lines, [int64]$pressMs, [int64]$ownCallMs) {
  $n = 0
  foreach ($l in $lines) {
    if ($l -match '^(\d+) (INTENT|POPUP_INTENT) (.*?) label=') {
      $t = [int64]$Matches[1]
      $fields = " " + $Matches[3] + " "
      if ($ownCallMs -gt 0 -and $t -ge $ownCallMs) { continue }
      # The press time is logged as the advisor reported it; allow a small
      # tolerance so a rounding difference cannot hide a use (review A4).
      if ($fields -match ' f10=(\d+) ') {
        $logged = [int64]$Matches[1]
        if ([math]::Abs($logged - $pressMs) -le $F10UseToleranceMs) { $n++ }
      }
    }
  }
  return $n
}

# True when the last input on the PC was the user's F10 key (see above), so
# the F10 press itself does not count as "the user is using the PC".
function Test-F10Idle([int64]$idleMs, [int64]$now, $f10KeyMs) {
  if ($null -eq $f10KeyMs) { return $false }
  $key = [int64]$f10KeyMs
  $lastInput = $now - $idleMs
  return ($lastInput -le $key + $F10IdleSlackMs -and $lastInput -ge $key - $F10IdleEarlyMs)
}
