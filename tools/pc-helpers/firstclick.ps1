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
