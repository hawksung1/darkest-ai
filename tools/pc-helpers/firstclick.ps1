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
# first-click path only DONE lines at or after this advisor run's
# first-battle start ($firstBattleMs, heartbeat battle_seen_ms) count: a new
# advisor run has proved the slot's identity afresh (strict party match,
# other slots quiet, watched slot idle), so a click an earlier run sent and
# the game ignored (no raid write) must not block it. On the ordinary path
# every DONE line counts, as before. 0 = no previous action to check.
function Get-LastDoneForRaidCheck([string[]]$lines, [bool]$firstClick, [int64]$firstBattleMs) {
  $last = [int64]0
  foreach ($l in $lines) {
    if ($l -match '^(\d+) DONE\b') {
      $t = [int64]$Matches[1]
      if ($firstClick -and $t -lt $firstBattleMs) { continue }
      if ($t -gt $last) { $last = $t }
    }
  }
  return $last
}
