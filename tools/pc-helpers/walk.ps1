# Dungeon-walk gate (docs/design/dungeon-walk.md), SKELETON. Dot-sourced by
# nothing yet: act2.ps1 does not call it, there is no Click in this file and
# no input of any kind. It exists so the gate is written, reviewed and tested
# BEFORE the action is wired in (a separate, security-reviewed change).
#
# Question it answers: may `act2.ps1 -a walk-step` send its ONE click now?
# It is CLOSED: $WalkTargets is empty, so Get-WalkPoint never returns a point
# and Test-WalkStepGate always ends in "no verified walk target point". The
# table is filled only from a recorded live measurement (design 6,
# measurement 2: where the map draws each area). Every other gate is already
# in force so that filling the table is the only change needed:
#  * the heartbeat says screen=dungeon_explore for >= 5 heartbeats in a row
#    and walk_step_ok (the advisor's own gate: profile_1, uptime, a battle
#    proven to be played in the watched slot within 10 min, other slots
#    quiet, a fresh plan, the target verified in the registry, the map
#    transform calibrated, the badge drawn);
#  * the HUD has shown the walk badge ON THE CLICK TARGET'S OWN ANCHOR for
#    >= 1 s (walk_badge_ms) and its number (walk_badge_pct) equals the logged
#    plan (walk_plan_pct), and the frame that carried it names the best
#    candidate (walk_badge_area = walk_best = walk_target.area): every click
#    is badged before it is sent (D-070). The number in the corner box
#    (box_*, walk_box_sum) is NOT this badge and never satisfies the gate; the
#    advisor reports it separately, and this file re-compares the numbers
#    itself instead of trusting walk_step_ok alone;
#  * the click point comes from this file's own table, never from the caller
#    or the heartbeat;
#  * one click per map write (walk_save_mtime_ms): after a click, the watched
#    slot's map/raid must have been written again before the next one;
#  * at most $WalkMaxPerHour clicks per hour, no unfinished earlier click;
#  * before 2026-12-26 (expiry of the trial rules).
# Log lines use their own kinds (WALK_INTENT / WALK_DONE / WALK_ABORTED) so no
# battle rule (raid-write check, first click, D-066 retry, 150 cap) counts them.
$WalkMinStreak = 5
$WalkMaxPerHour = 20
$WalkExpiresMs = [int64]1798210800000
# Verified click points by walk target name (client 1280x720). EMPTY on
# purpose. An entry is (x, y) of the map icon, added only with the recorded
# measurement and reviewed by the security reviewer.
$WalkTargets = @{}

# The click point for the heartbeat's walk target, or $null (fail closed).
function Get-WalkPoint($hb) {
  $t = $hb.walk_target
  if ($null -eq $t -or $t.verified -ne $true) { return $null }
  $n = [string]$t.name
  if (-not $WalkTargets.ContainsKey($n)) { return $null }
  $p = $WalkTargets[$n]
  return , @($p[0], $p[1])
}

# Returns "" when the click may be sent, else the reason (fail closed).
#   $ownCallMs: start of the current call when its INTENT is already logged
#   (the re-check right before the click), else 0.
function Test-WalkStepGate([string[]]$lines, $hb, [int64]$now, [int64]$ownCallMs) {
  if ($now -ge $WalkExpiresMs) { return "walk expired" }
  # Single clicker (review B1 of PR #86), same rule as Test-ActLive in firstclick.ps1 (inline: this file is also read alone).
  if ($null -ne $hb.PSObject.Properties["act_live"] -and ($hb.act_live -isnot [bool] -or $hb.act_live)) { return "the advisor's Actuator is live (act_live): it is the only clicker" }
  if ($hb.screen -ne "dungeon_explore") { return "screen is '$($hb.screen)', not the dungeon map" }
  if ($null -eq $hb.profile -or [int]$hb.profile -ne 1) { return "not profile_1" }
  if ($hb.walk_step_ok -ne $true) { return "the advisor's walk gate is closed: $(@($hb.walk_blockers) -join ',')" }
  if ($null -eq $hb.walk_streak -or [int]$hb.walk_streak -lt $WalkMinStreak) { return "fewer than $WalkMinStreak dungeon heartbeats in a row" }
  if ($null -eq $hb.walk_badge_ms -or [int64]$hb.walk_badge_ms -lt 1000) { return "the walk badge has not been shown for 1 s (every click is badged before it is sent)" }
  if ($null -eq $hb.walk_plan_pct -or [int]$hb.walk_plan_pct -lt 1 -or [int]$hb.walk_plan_pct -gt 100) { return "no logged plan percent for the walk badge" }
  # D-070, re-checked here: the badge number on the target is the plan's number
  # and both name the best candidate (a corner-box number is not a badge).
  if ($null -eq $hb.walk_badge_pct -or [int]$hb.walk_badge_pct -ne [int]$hb.walk_plan_pct) { return "the number on the click target's badge is not the logged plan percent" }
  $best = [string]$hb.walk_best
  if ([string]::IsNullOrEmpty($best) -or [string]$hb.walk_badge_area -ne $best -or ($null -ne $hb.walk_target -and [string]$hb.walk_target.area -ne $best)) { return "the badge or the click target does not name the best candidate" }
  if ($null -eq $hb.walk_save_mtime_ms) { return "no walk save time" }
  if ($null -eq (Get-WalkPoint $hb)) { return "no verified walk target point" }
  $mtime = [int64]$hb.walk_save_mtime_ms
  $hour = 0
  $lastKind = ""
  foreach ($l in $lines) {
    if ($l -notmatch '^(\d+) (WALK_INTENT|WALK_DONE|WALK_ABORTED)\b') { continue }
    $t = [int64]$Matches[1]
    $kind = $Matches[2]
    if ($ownCallMs -gt 0 -and $t -ge $ownCallMs) { continue }
    $lastKind = $kind
    if ($kind -ne "WALK_INTENT") { continue }
    if ($l -match '^\d+ WALK_INTENT save_mtime=(\d+) ' -and [int64]$Matches[1] -eq $mtime) { return "the map was not written since the last walk click" }
    if ($t -ge $now - 3600000) { $hour++ }
  }
  if ($lastKind -eq "WALK_INTENT") { return "the previous walk click has no DONE or ABORTED line" }
  if ($hour -ge $WalkMaxPerHour) { return "$WalkMaxPerHour walk clicks in the last hour" }
  return ""
}
