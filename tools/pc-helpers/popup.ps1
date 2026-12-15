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
# D-076 (accepted, default OFF: the advisor needs --popup-first-start, which
# the head sets only after the profile-switch experiment and a security
# review): a second anchor kind, popup_anchor_kind = "process_save", for a
# popup already up when no battle was played. The battle anchor rules above
# are unchanged. For process_save ALL of these must also hold (re-checked
# here from the heartbeat, the OS process table and the actions log):
#  * popup_first_start_enabled, and the popup stable for >= $PopupFirstStartStreak
#    heartbeats (popup_streak and popup_first_start_stable);
#  * exactly one Darkest process (act2.ps1) whose PID and creation time are
#    the ones the heartbeat recorded;
#  * the heartbeat's raid_mtime_ms (profile_1's raid file) is after that
#    process's creation time, not in the future and at most 30 min old;
#  * popup_first_start_quiet_since_ms equals that process's creation time:
#    the advisor verified every other slot quiet since the GAME PROCESS start
#    (names and times only; this helper lists no save folder itself);
#  * at most ONE click per GAME PROCESS on this path (review F2): no
#    POPUP_INTENT line with anchor=process_save at or after the earlier of the
#    game process's and the advisor process's OS start times (so restarting
#    the advisor inside the same game process does not grant another click);
#  * the path serves only a popup that was up before any play (review F5):
#    refused when any POPUP_DONE exists since that same start (the advisor
#    itself spends the path once it has seen a battle anchor).
# D-081 (F10 = start; needs firstclick.ps1 dot-sourced first): a third
# anchor kind, popup_anchor_kind = "f10": the user's hardware F10 press on a
# popup that has been stable for 10 s, turned into a grant by the advisor
# (f10_grant_kind = "popup"). For f10 ALL of these must also hold (re-checked
# here from the heartbeat, the OS process table and the actions log):
#  * Test-F10Grant: listener running, a grant of this kind, press <= 120 s
#    old, not expired; popup_anchor_ms IS the press time;
#  * the same process / raid / quiet rules as process_save (the raid file of
#    profile_1 written after the game process started and within 30 min;
#    f10_quiet_since_ms equals the game process start: the advisor verified
#    every other slot quiet since then, names and times only);
#  * the popup stable for >= $PopupF10Streak heartbeats (popup_streak);
#  * single use: no POPUP_INTENT / INTENT line names this press (f10=<ms>);
#  * at most ONE first-contact click (process_save or f10) per GAME process
#    (since the earlier of the game and advisor process start) and only for
#    a popup that was up before any play (no POPUP_DONE since that start).
# Log lines use their own kinds (POPUP_INTENT / POPUP_DONE / POPUP_ABORTED) so
# no battle rule (raid-write check, first click, D-066 retry, 150 cap) counts
# them.
$PopupMinStreak = 5
$PopupMaxPerHour = 4
$PopupExpiresMs = [int64]1798210800000
# D-076 process_save path.
$PopupFirstStartStreak = 15
$PopupFirstStartRaidMaxAgeMs = [int64]1800000
# D-081 f10 path (same raid bound).
$PopupF10Streak = 5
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
function Test-PopupRecheck($hb, $loggedPt, [int64]$loggedSince, [int]$procId, [int64]$procStartMs, [string]$loggedKind, [int64]$loggedF10Press = 0) {
  $pt = Get-PopupPoint $hb
  if ($null -eq $pt -or $null -eq $loggedPt) { return "the popup button is gone or unverified at the re-check" }
  if ($pt[0] -ne $loggedPt[0] -or $pt[1] -ne $loggedPt[1]) { return "the popup button changed between the two checks" }
  if ($null -eq $hb.popup_game_pid -or [int]$hb.popup_game_pid -ne $procId -or [Math]::Abs([int64]$hb.popup_game_start_ms - $procStartMs) -gt 2000) { return "the game process changed between the two checks" }
  if ($null -eq $hb.popup_since_ms -or [int64]$hb.popup_since_ms -ne $loggedSince) { return "the popup episode changed between the two checks" }
  if ((Get-PopupAnchorKind $hb) -ne $loggedKind) { return "the popup anchor kind changed between the two checks" }
  if ($loggedKind -eq "f10" -and ($null -eq $hb.f10_press_ms -or [int64]$hb.f10_press_ms -ne $loggedF10Press)) { return "the F10 grant changed between the two checks" }
  return ""
}

# The anchor kind of a heartbeat: "battle" (D-073; an older advisor build
# without the field counts as battle: it cannot produce process_save),
# "process_save" (D-076), "f10" (D-081), or "" for anything else (refused).
function Get-PopupAnchorKind($hb) {
  if ($null -eq $hb.PSObject.Properties["popup_anchor_kind"]) { return "battle" }
  $k = [string]$hb.popup_anchor_kind
  if ($k -eq "battle" -or $k -eq "process_save" -or $k -eq "f10") { return $k }
  return ""
}

# Returns "" when the click may be sent, else the reason (fail closed).
#   $ownCallMs: start of the current call when its INTENT is already logged
#   (the re-check right before the click), else 0.
#   $advStartMs: the OS start time of the advisor process (unix ms; needed
#   only for the process_save rules, 0 = unknown = refused). With the game
#   process start ($procStartMs) it bounds the one-click-per-game-process
#   and no-earlier-POPUP_DONE rules of the process_save path.
function Test-PopupDismissGate([string[]]$lines, $hb, [int64]$now, [int64]$ownCallMs, [int]$procId, [int64]$procStartMs, [int64]$advStartMs = 0) {
  if ($now -ge $PopupExpiresMs) { return "D-073 expired" }
  if ($hb.screen -ne "popup") { return "screen is '$($hb.screen)', not a popup" }
  if ($null -eq $hb.profile -or [int]$hb.profile -ne 1) { return "not profile_1" }
  # Single clicker (review B1 of PR #86), same rule as Test-ActLive in firstclick.ps1 (inline: this file is also read alone).
  if ($null -ne $hb.PSObject.Properties["act_live"] -and ($hb.act_live -isnot [bool] -or $hb.act_live)) { return "the advisor's Actuator is live (act_live): it is the only clicker" }
  if ($hb.popup_dismiss_ok -ne $true) { return "the advisor's popup gate is closed: $(@($hb.popup_blockers) -join ',')" }
  # H1: the identity chain (the advisor's own gate repeats it): a recent
  # anchor (a battle proven in the watched slot by THIS Darkest process),
  # an unbroken chain of fresh readings since, and the popup episode that
  # began right after play. The process the heartbeat recorded at the anchor
  # must be the one running now.
  $anchorKind = Get-PopupAnchorKind $hb
  if ($anchorKind -eq "") { return "unknown popup anchor kind '$($hb.popup_anchor_kind)'" }
  if ($null -eq $hb.popup_anchor_ms -or [int64]$hb.popup_anchor_ms -gt $now -or $now - [int64]$hb.popup_anchor_ms -gt 600000) { return "no recent identity anchor (a proven battle within 10 min, or the D-076 process_save anchor)" }
  if ($anchorKind -eq "battle" -and $hb.popup_episode_ok -ne $true) { return "the popup did not begin right after play in an unbroken chain" }
  if ($null -eq $hb.popup_game_pid -or $null -eq $hb.popup_game_start_ms -or $procId -le 0) { return "no game process identity in the heartbeat" }
  if ([int]$hb.popup_game_pid -ne $procId -or [Math]::Abs([int64]$hb.popup_game_start_ms - $procStartMs) -gt 2000) { return "the running Darkest process is not the one proven at the anchor" }
  $minStreak = if ($anchorKind -eq "process_save") { $PopupFirstStartStreak } elseif ($anchorKind -eq "f10") { $PopupF10Streak } else { $PopupMinStreak }
  if ($null -eq $hb.popup_streak -or [int]$hb.popup_streak -lt $minStreak) { return "fewer than $minStreak popup heartbeats in a row" }
  if ($anchorKind -eq "process_save") {
    # D-076: the process + save proof, mirrored from the advisor's own gate.
    if ($hb.popup_first_start_enabled -ne $true) { return "the process_save path is off in this advisor run (flag not given, or the compiled-in latch is still false)" }
    if ($null -eq $hb.popup_first_start_stable -or [int]$hb.popup_first_start_stable -lt $PopupFirstStartStreak) { return "the popup has not been stable for $PopupFirstStartStreak heartbeats (same button, same state, no gap)" }
    if ($procStartMs -le 0) { return "the game process start time is unknown" }
    if ($null -eq $hb.raid_mtime_ms) { return "no profile_1 raid file time in the heartbeat" }
    $raid = [int64]$hb.raid_mtime_ms
    if ($raid -le $procStartMs) { return "profile_1's raid file was not written after the game process started" }
    if ($raid -gt $now -or $now - $raid -gt $PopupFirstStartRaidMaxAgeMs) { return "profile_1's raid file was not written within the last 30 min" }
    if ($null -eq $hb.popup_first_start_quiet_since_ms -or [Math]::Abs([int64]$hb.popup_first_start_quiet_since_ms - $procStartMs) -gt 2000) { return "the other save slots are not shown quiet since the game process start" }
    if ($advStartMs -le 0) { return "the advisor process start time is unknown" }
  }
  if ($anchorKind -eq "f10") {
    # D-081: the grant, mirrored from the advisor's own gate.
    # B3 (review R1): the popup route ships latched off in dd-advisor
    # (POPUP_F10_ANCHOR_LATCH). Fail closed unless the heartbeat says the
    # latch is open, so a stale or hand-edited heartbeat cannot open it.
    if (-not ($hb.f10_popup_latched -is [bool]) -or $hb.f10_popup_latched) { return "the F10 popup route is latched off (f10_popup_latched is not false)" }
    $f10why = Test-F10Grant $hb "popup" $now
    if ($f10why) { return $f10why }
    if ([int64]$hb.popup_anchor_ms -ne [int64]$hb.f10_press_ms) { return "the popup anchor is not the F10 press" }
    if ($procStartMs -le 0) { return "the game process start time is unknown" }
    if ($null -eq $hb.raid_mtime_ms) { return "no profile_1 raid file time in the heartbeat" }
    $raid = [int64]$hb.raid_mtime_ms
    if ($raid -le $procStartMs) { return "profile_1's raid file was not written after the game process started" }
    if ($raid -gt $now -or $now - $raid -gt $PopupFirstStartRaidMaxAgeMs) { return "profile_1's raid file was not written within the last 30 min" }
    if ($null -eq $hb.f10_quiet_since_ms -or [Math]::Abs([int64]$hb.f10_quiet_since_ms - $procStartMs) -gt 2000) { return "the other save slots are not shown quiet since the game process start" }
    if ($advStartMs -le 0) { return "the advisor process start time is unknown" }
    if ((Get-F10Uses $lines ([int64]$hb.f10_press_ms) $ownCallMs) -gt 0) { return "this F10 press was already used for a click" }
  }
  if ($null -eq $hb.popup_since_ms -or [int64]$hb.popup_since_ms -gt $now) { return "no valid popup_since_ms" }
  if ($null -eq $hb.popup_badge_ms -or [int64]$hb.popup_badge_ms -lt 1000) { return "the popup badge has not been shown for 1 s (every click is badged before it is sent)" }
  if ($null -eq (Get-PopupPoint $hb)) { return "popup_button is not a known, verified dismiss button at its known point" }
  $since = [int64]$hb.popup_since_ms
  $hour = 0
  $runFirstStart = 0
  $doneInRun = 0
  # process_save: the run starts at the EARLIER of the game and the advisor
  # process (both known: checked above).
  $runStart = [int64]0
  if ($anchorKind -ne "battle") { $runStart = [Math]::Min([int64]$procStartMs, [int64]$advStartMs) }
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
    if ($kind -eq "POPUP_DONE" -and $anchorKind -ne "battle" -and $t -ge $runStart) { $doneInRun++ }
    if ($kind -ne "POPUP_INTENT") { continue }
    # D-076 (review F2): one click per GAME process on the process_save path.
    # The fields before reason= are fixed by act2.ps1 (the label is
    # restricted), so a reason cannot forge or hide this marker.
    if ($l -match '^\d+ POPUP_INTENT popup_since=\d+ anchor=(process_save|f10) ' -and $t -ge $runStart) { $runFirstStart++ }
    if ($l -match '^\d+ POPUP_INTENT popup_since=(\d+) ' -and [int64]$Matches[1] -eq $since) { return "this popup was already clicked once" }
    if ($t -ge $now - 3600000) { $hour++ }
  }
  # No repeat click after a flicker/hover: a new click needs a fresh anchor,
  # i.e. a battle proven AFTER the last POPUP_DONE.
  if ($lastDone -gt 0 -and [int64]$hb.popup_anchor_ms -le $lastDone) { return "no battle proven since the last popup click (popup_anchor_ms is not newer than POPUP_DONE)" }
  if ($lastKind -eq "POPUP_INTENT") { return "the previous popup click has no DONE or ABORTED line" }
  if ($hour -ge $PopupMaxPerHour) { return "$PopupMaxPerHour popup clicks in the last hour" }
  if ($anchorKind -ne "battle" -and $runFirstStart -gt 0) { return "the $anchorKind path (process_save or f10) already had its one click in this game process (the advisor may have been restarted)" }
  if ($anchorKind -ne "battle" -and $doneInRun -gt 0) { return "a popup click already happened since the game process started: the $anchorKind path is only for a popup that was up before any play" }
  return ""
}
