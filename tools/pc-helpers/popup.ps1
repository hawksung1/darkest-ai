# D-073 (accepted) helper, dot-sourced by act2.ps1 only (no input here):
# may `act2.ps1 -a popup-dismiss` send its ONE click now?
#
# The action closes a modal popup the advisor's screen reader sees: one click
# on one of two known buttons, nowhere else. Gates (all must hold; act2.ps1
# adds its own: STOP file, reason, one verified Darkest process, 1280x720,
# game in front, user away, 5 s pacing, verified advisor build and heartbeat
# freshness, never profile_0):
#  * the heartbeat says screen=popup for >= 5 heartbeats in a row and
#    popup_dismiss_ok (the advisor's own gate: profile_1, uptime, a battle
#    proven to be played in the watched slot within 10 min, other slots
#    quiet, exactly one known button, that button's registry flag verified);
#  * the heartbeat's popup_button is one of $PopupTargets at exactly its
#    point (the helper takes no coordinates from the caller) and verified;
#  * the HUD has shown the button's badge for >= 1 s (popup_badge_ms): every
#    click is badged before it is sent;
#  * one click per popup episode (popup_since_ms) and a new anchor (a battle
#    proven after the last POPUP_DONE) for every further click, at most $PopupMaxPerHour
#    clicks per hour, no unfinished earlier popup click;
#  * before 2026-12-26 (expiry of the trial rules).
# Log lines use their own kinds (POPUP_INTENT / POPUP_DONE / POPUP_ABORTED) so
# no battle rule (raid-write check, first click, D-066 retry, 150 cap) counts
# them.
$PopupMinStreak = 5
$PopupMaxPerHour = 4
$PopupExpiresMs = [int64]1798210800000
# The only points popup-dismiss may click (client 1280x720).
# `verified` mirrors crates/dd-ui/src/clickables.rs (a Rust test compares this
# text). For the close X it means: position measured from one frame,
# authorised for the first live click test, click result pending. The
# continue button is false (unmeasured). The helper needs true here AND in
# the heartbeat (M2).
$PopupTargets = @{
  popup_dismiss_close = @{ x = 1007; y = 115; verified = $true }
  popup_dismiss_continue = @{ x = 640; y = 672; verified = $false }
}

# The click point named by the heartbeat, or $null when it is not exactly one
# of the known buttons or not verified.
function Get-PopupPoint($hb) {
  $b = $hb.popup_button
  if ($null -eq $b -or $b.verified -ne $true) { return $null }
  $n = [string]$b.name
  if (-not $PopupTargets.ContainsKey($n)) { return $null }
  $t = $PopupTargets[$n]
  if ($t.verified -ne $true) { return $null }
  if ($null -eq $b.x -or $null -eq $b.y -or [int]$b.x -ne $t.x -or [int]$b.y -ne $t.y) { return $null }
  return , @($t.x, $t.y)
}

# M1: the re-check right before the click. The fresh heartbeat must name the
# same button point and the same popup episode that POPUP_INTENT logged.
# Returns "" or the reason.
function Test-PopupRecheck($hb, $loggedPt, [int64]$loggedSince, [int]$procId, [int64]$procStartMs) {
  $pt = Get-PopupPoint $hb
  if ($null -eq $pt -or $null -eq $loggedPt) { return "the popup button is gone or unverified at the re-check" }
  if ($pt[0] -ne $loggedPt[0] -or $pt[1] -ne $loggedPt[1]) { return "the popup button changed between the two checks" }
  if ($null -eq $hb.popup_game_pid -or [int]$hb.popup_game_pid -ne $procId -or [Math]::Abs([int64]$hb.popup_game_start_ms - $procStartMs) -gt 2000) { return "the game process changed between the two checks" }
  if ($null -eq $hb.popup_since_ms -or [int64]$hb.popup_since_ms -ne $loggedSince) { return "the popup episode changed between the two checks" }
  return ""
}

# Returns "" when the click may be sent, else the reason (fail closed).
#   $ownCallMs: start of the current call when its INTENT is already logged
#   (the re-check right before the click), else 0.
function Test-PopupDismissGate([string[]]$lines, $hb, [int64]$now, [int64]$ownCallMs, [int]$procId, [int64]$procStartMs) {
  if ($now -ge $PopupExpiresMs) { return "D-073 expired" }
  if ($hb.screen -ne "popup") { return "screen is '$($hb.screen)', not a popup" }
  if ($null -eq $hb.profile -or [int]$hb.profile -ne 1) { return "not profile_1" }
  if ($hb.popup_dismiss_ok -ne $true) { return "the advisor's popup gate is closed: $(@($hb.popup_blockers) -join ',')" }
  # H1: the identity chain (the advisor's own gate repeats it): a recent
  # anchor (a battle proven in the watched slot by THIS Darkest process),
  # an unbroken chain of fresh readings since, and the popup episode that
  # began right after play. The process the heartbeat recorded at the anchor
  # must be the one running now.
  if ($null -eq $hb.popup_anchor_ms -or [int64]$hb.popup_anchor_ms -gt $now -or $now - [int64]$hb.popup_anchor_ms -gt 600000) { return "no recent identity anchor (a proven battle within 10 min)" }
  if ($hb.popup_episode_ok -ne $true) { return "the popup did not begin right after play in an unbroken chain" }
  if ($null -eq $hb.popup_game_pid -or $null -eq $hb.popup_game_start_ms -or $procId -le 0) { return "no game process identity in the heartbeat" }
  if ([int]$hb.popup_game_pid -ne $procId -or [Math]::Abs([int64]$hb.popup_game_start_ms - $procStartMs) -gt 2000) { return "the running Darkest process is not the one proven at the anchor" }
  if ($null -eq $hb.popup_streak -or [int]$hb.popup_streak -lt $PopupMinStreak) { return "fewer than $PopupMinStreak popup heartbeats in a row" }
  if ($null -eq $hb.popup_since_ms -or [int64]$hb.popup_since_ms -gt $now) { return "no valid popup_since_ms" }
  if ($null -eq $hb.popup_badge_ms -or [int64]$hb.popup_badge_ms -lt 1000) { return "the popup badge has not been shown for 1 s (every click is badged before it is sent)" }
  if ($null -eq (Get-PopupPoint $hb)) { return "popup_button is not a known, verified dismiss button at its known point" }
  $since = [int64]$hb.popup_since_ms
  $hour = 0
  $lastKind = ""
  $lastT = [int64]0
  $lastDone = [int64]0
  foreach ($l in $lines) {
    if ($l -notmatch '^(\d+) (POPUP_INTENT|POPUP_DONE|POPUP_ABORTED)\b') { continue }
    $t = [int64]$Matches[1]
    $kind = $Matches[2]
    if ($ownCallMs -gt 0 -and $t -ge $ownCallMs) { continue }
    $lastKind = $kind; $lastT = $t
    if ($kind -eq "POPUP_DONE" -and $t -gt $lastDone) { $lastDone = $t }
    if ($kind -ne "POPUP_INTENT") { continue }
    if ($l -match '^\d+ POPUP_INTENT popup_since=(\d+) ' -and [int64]$Matches[1] -eq $since) { return "this popup was already clicked once" }
    if ($t -ge $now - 3600000) { $hour++ }
  }
  # No repeat click after a flicker/hover: a new click needs a fresh anchor,
  # i.e. a battle proven AFTER the last POPUP_DONE.
  if ($lastDone -gt 0 -and [int64]$hb.popup_anchor_ms -le $lastDone) { return "no battle proven since the last popup click (popup_anchor_ms is not newer than POPUP_DONE)" }
  if ($lastKind -eq "POPUP_INTENT") { return "the previous popup click has no DONE or ABORTED line" }
  if ($hour -ge $PopupMaxPerHour) { return "$PopupMaxPerHour popup clicks in the last hour" }
  return ""
}
