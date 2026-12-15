# Runs on CI (windows job): the D-073 (accepted) popup-dismiss gate, each
# negative. act2.ps1 itself cannot run on CI (it needs the game window).
$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent $PSScriptRoot) "firstclick.ps1")
. (Join-Path (Split-Path -Parent $PSScriptRoot) "popup.ps1")
$fail = 0
function Check($name, $got, $want) {
  if (($want -eq "" -and $got -ne "") -or ($want -ne "" -and $got -notlike "*$want*")) { Write-Host "FAIL $name (got '$got')"; $script:fail = 1 } else { Write-Host "ok   $name" }
}
$now = [int64]1000000000000
$pid0 = 4242
$pst0 = [int64]999000000000
# Shipped table (M2): the measured close X is verified, the continue button (on Embark) is not: it must refuse even when the heartbeat claims verified.
Check "shipped continue button (verified false in the table): refused" (Test-PopupDismissGate @() ([pscustomobject]@{ screen = "popup"; profile = 1; popup_dismiss_ok = $true; popup_blockers = @(); popup_anchor_ms = [int64]($now - 30000); popup_episode_ok = $true; popup_game_pid = 4242; popup_game_start_ms = [int64]999000000000; popup_streak = 5; popup_badge_ms = [int64]1500; popup_since_ms = [int64]999999980000; popup_button = [pscustomobject]@{ name = "popup_dismiss_continue"; x = 640; y = 672; verified = $true } }) $now 0 $pid0 $pst0) "known, verified"
# The rest runs as if the head had also verified the continue button.
Check "shipped close X (verified true in the table): open" (Test-PopupDismissGate @() ([pscustomobject]@{ screen = "popup"; profile = 1; popup_dismiss_ok = $true; popup_blockers = @(); popup_anchor_ms = [int64]($now - 30000); popup_episode_ok = $true; popup_game_pid = 4242; popup_game_start_ms = [int64]999000000000; popup_streak = 5; popup_badge_ms = [int64]1500; popup_since_ms = [int64]999999980000; popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1007; y = 115; verified = $true } }) $now 0 $pid0 $pst0) ""
$PopupTargets.popup_dismiss_continue.verified = $true
function Hb($over) {
  $b = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1007; y = 115; verified = $true }
  $h = [pscustomobject]@{ screen = "popup"; profile = 1; popup_dismiss_ok = $true; popup_blockers = @(); popup_anchor_ms = [int64]($now - 30000); popup_episode_ok = $true; popup_game_pid = 4242; popup_game_start_ms = [int64]999000000000; popup_streak = 5; popup_badge_ms = [int64]1500; popup_since_ms = [int64]($now - 20000); popup_button = $b }
  foreach ($k in $over.Keys) { $h.$k = $over[$k] }
  return $h
}
$none = @()
Check "open gate" (Test-PopupDismissGate $none (Hb @{}) $now 0 $pid0 $pst0) ""
# Security review B1 (PR #86): the advisor's live Actuator is the only clicker.
$hAct = Hb @{}; $hAct | Add-Member -NotePropertyName act_live -NotePropertyValue $true
Check "act_live true refuses even with an open gate" (Test-PopupDismissGate $none $hAct $now 0 $pid0 $pst0) "act_live"
$hNo = Hb @{}; $hNo | Add-Member -NotePropertyName act_live -NotePropertyValue $false
Check "act_live false changes nothing" (Test-PopupDismissGate $none $hNo $now 0 $pid0 $pst0) ""
Check "continue button at its point" (Test-PopupDismissGate $none (Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_continue"; x = 640; y = 672; verified = $true } }) $now 0 $pid0 $pst0) ""
Check "expired" (Test-PopupDismissGate $none (Hb @{}) ([int64]1798210800000) 0 $pid0 $pst0) "expired"
Check "battle screen" (Test-PopupDismissGate $none (Hb @{ screen = "combat" }) $now 0 $pid0 $pst0) "not a popup"
Check "dungeon screen" (Test-PopupDismissGate $none (Hb @{ screen = "dungeon_explore" }) $now 0 $pid0 $pst0) "not a popup"
Check "profile_0" (Test-PopupDismissGate $none (Hb @{ profile = 0 }) $now 0 $pid0 $pst0) "not profile_1"
Check "no profile" (Test-PopupDismissGate $none (Hb @{ profile = $null }) $now 0 $pid0 $pst0) "not profile_1"
Check "advisor gate closed" (Test-PopupDismissGate $none (Hb @{ popup_dismiss_ok = $false; popup_blockers = @("button_unverified") }) $now 0 $pid0 $pst0) "button_unverified"
Check "short streak" (Test-PopupDismissGate $none (Hb @{ popup_streak = 4 }) $now 0 $pid0 $pst0) "fewer than"
Check "badge not shown" (Test-PopupDismissGate $none (Hb @{ popup_badge_ms = $null }) $now 0 $pid0 $pst0) "badge"
Check "badge shown too briefly" (Test-PopupDismissGate $none (Hb @{ popup_badge_ms = [int64]999 }) $now 0 $pid0 $pst0) "badge"
Check "no since" (Test-PopupDismissGate $none (Hb @{ popup_since_ms = $null }) $now 0 $pid0 $pst0) "popup_since_ms"
Check "since in the future" (Test-PopupDismissGate $none (Hb @{ popup_since_ms = [int64]($now + 1) }) $now 0 $pid0 $pst0) "popup_since_ms"
Check "no button" (Test-PopupDismissGate $none (Hb @{ popup_button = $null }) $now 0 $pid0 $pst0) "known, verified"
Check "unverified button" (Test-PopupDismissGate $none (Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1007; y = 115; verified = $false } }) $now 0 $pid0 $pst0) "known, verified"
Check "unknown button name" (Test-PopupDismissGate $none (Hb @{ popup_button = [pscustomobject]@{ name = "loot_take_all"; x = 825; y = 388; verified = $true } }) $now 0 $pid0 $pst0) "known, verified"
Check "known name at another point" (Test-PopupDismissGate $none (Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1008; y = 115; verified = $true } }) $now 0 $pid0 $pst0) "known, verified"
Check "known name with the other button's point" (Test-PopupDismissGate $none (Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 640; y = 672; verified = $true } }) $now 0 $pid0 $pst0) "known, verified"
$since = $now - 20000
$one = @("$($now - 5000) POPUP_INTENT popup_since=$since x=1007 y=115 label=a reason=x", "$($now - 4500) POPUP_DONE popup-dismiss label=a")
Check "second click in the same popup" (Test-PopupDismissGate $one (Hb @{}) $now 0 $pid0 $pst0) "already clicked"
Check "a new popup episode WITHOUT a newer anchor is refused (flicker/hover)" (Test-PopupDismissGate $one (Hb @{ popup_since_ms = [int64]($now - 1000) }) $now 0 $pid0 $pst0) "since the last popup click"
Check "anchor equal to the DONE time is refused" (Test-PopupDismissGate $one (Hb @{ popup_since_ms = [int64]($now - 1000); popup_anchor_ms = [int64]($now - 4500) }) $now 0 $pid0 $pst0) "since the last popup click"
Check "a new popup episode after a newer battle may be clicked" (Test-PopupDismissGate $one (Hb @{ popup_anchor_ms = [int64]($now - 3000); popup_since_ms = [int64]($now - 1000) }) $now 0 $pid0 $pst0) ""
$open = @("$($now - 5000) POPUP_INTENT popup_since=1 x=1007 y=115 label=a reason=x")
Check "unfinished earlier click" (Test-PopupDismissGate $open (Hb @{}) $now 0 $pid0 $pst0) "no DONE"
$aborted = $open + @("$($now - 4900) POPUP_ABORTED the game lost the foreground")
Check "aborted earlier click does not block" (Test-PopupDismissGate $aborted (Hb @{}) $now 0 $pid0 $pst0) ""
$many = @()
for ($i = 1; $i -le 4; $i++) { $many += "$($now - $i * 600000) POPUP_INTENT popup_since=$i x=1007 y=115 label=m$i reason=x"; $many += "$($now - $i * 600000 + 400) POPUP_DONE popup-dismiss label=m$i" }
Check "4 clicks in the last hour" (Test-PopupDismissGate $many (Hb @{}) $now 0 $pid0 $pst0) "in the last hour"
$old = @()
for ($i = 1; $i -le 4; $i++) { $old += "$($now - 3600000 - $i * 1000) POPUP_INTENT popup_since=$i x=1007 y=115 label=o$i reason=x"; $old += "$($now - 3600000 - $i * 1000 + 400) POPUP_DONE popup-dismiss label=o$i" }
Check "clicks older than an hour do not count" (Test-PopupDismissGate $old (Hb @{}) $now 0 $pid0 $pst0) ""
# The re-check right before the click ignores the call's own INTENT line.
$own = [int64]($now - 100)
$ownLines = @("$($now - 50) POPUP_INTENT popup_since=$since x=1007 y=115 label=b reason=y")
Check "own INTENT does not block its own re-check" (Test-PopupDismissGate $ownLines (Hb @{}) $now $own $pid0 $pst0) ""
Check "without own marker it would" (Test-PopupDismissGate $ownLines (Hb @{}) $now 0 $pid0 $pst0) "already clicked"
# Other line kinds are not popup clicks.
$battle = @("$($now - 1000) INTENT click first_click=False x=1007 y=115 label=c reason=z", "$($now - 900) DONE click label=c")
Check "battle actions do not count as popup clicks" (Test-PopupDismissGate $battle (Hb @{}) $now 0 $pid0 $pst0) ""
# H1: identity chain.
Check "no anchor" (Test-PopupDismissGate $none (Hb @{ popup_anchor_ms = $null }) $now 0 $pid0 $pst0) "anchor"
Check "anchor older than 10 min" (Test-PopupDismissGate $none (Hb @{ popup_anchor_ms = [int64]($now - 600001) }) $now 0 $pid0 $pst0) "anchor"
Check "episode not after play" (Test-PopupDismissGate $none (Hb @{ popup_episode_ok = $false }) $now 0 $pid0 $pst0) "right after play"
Check "other process id" (Test-PopupDismissGate $none (Hb @{}) $now 0 4243 $pst0) "not the one proven"
Check "restarted game (other start time)" (Test-PopupDismissGate $none (Hb @{}) $now 0 $pid0 ([int64]999000005000)) "not the one proven"
Check "no identity in the heartbeat" (Test-PopupDismissGate $none (Hb @{ popup_game_pid = $null }) $now 0 $pid0 $pst0) "identity"
Check "start time within 2 s is the same process" (Test-PopupDismissGate $none (Hb @{}) $now 0 $pid0 ([int64]999000001500)) ""
Check "re-check, other process" (Test-PopupRecheck (Hb @{}) (Get-PopupPoint (Hb @{})) ([int64](Hb @{}).popup_since_ms) 4243 $pst0 "battle") "process changed"
# M1: the re-check must see the same button and the same episode.
$h0 = Hb @{}
$pt0 = Get-PopupPoint $h0
Check "re-check, nothing changed" (Test-PopupRecheck $h0 $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0 "battle") ""
$hEp = Hb @{ popup_since_ms = [int64]($now - 1000) }
Check "re-check, new episode" (Test-PopupRecheck $hEp $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0 "battle") "episode changed"
$hBtn = Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_continue"; x = 640; y = 672; verified = $true } }
Check "re-check, other button" (Test-PopupRecheck $hBtn $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0 "battle") "button changed"
$hGone = Hb @{ popup_button = $null }
Check "re-check, button gone" (Test-PopupRecheck $hGone $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0 "battle") "gone"
$PopupTargets.popup_dismiss_close.verified = $false
Check "re-check, flag flipped back" (Test-PopupRecheck $h0 $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0 "battle") "gone"
# D-076: the process_save anchor (default off in the advisor; this is the helper's mirror of its conditions).
# (the table flag was flipped back above for the re-check test: restore it)
$PopupTargets.popup_dismiss_close.verified = $true
$adv0 = [int64]($now - 3600000)
function HbFs($over) {
  # A copy of Hb with the D-076 fields; plain dictionary assignment so that $null values work.
  $h = Hb @{ popup_anchor_ms = [int64]($now - 5000); popup_episode_ok = $false; popup_streak = 15 }
  $o = [ordered]@{}
  foreach ($p in $h.PSObject.Properties) { $o[$p.Name] = $p.Value }
  $o["popup_anchor_kind"] = "process_save"
  $o["popup_first_start_enabled"] = $true
  $o["popup_first_start_stable"] = 15
  $o["raid_mtime_ms"] = [int64]($now - 600000)
  $o["popup_first_start_quiet_since_ms"] = $pst0
  foreach ($k in $over.Keys) { $o[$k] = $over[$k] }
  return [pscustomobject]$o
}
Check "fs: open (episode_ok is not needed on this path)" (Test-PopupDismissGate $none (HbFs @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: battle kind still needs its episode" (Test-PopupDismissGate $none (HbFs @{ popup_anchor_kind = "battle" }) $now 0 $pid0 $pst0 $adv0) "right after play"
Check "fs: a heartbeat without the kind field is the battle path" (Test-PopupDismissGate $none (Hb @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: unknown kind" (Test-PopupDismissGate $none (HbFs @{ popup_anchor_kind = "x" }) $now 0 $pid0 $pst0 $adv0) "unknown popup anchor kind"
Check "fs: null kind" (Test-PopupDismissGate $none (HbFs @{ popup_anchor_kind = $null }) $now 0 $pid0 $pst0 $adv0) "unknown popup anchor kind"
Check "fs: flag off in the advisor run" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_enabled = $false }) $now 0 $pid0 $pst0 $adv0) "off in this advisor run"
Check "fs: flag field null" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_enabled = $null }) $now 0 $pid0 $pst0 $adv0) "off in this advisor run"
Check "fs: popup streak 14" (Test-PopupDismissGate $none (HbFs @{ popup_streak = 14 }) $now 0 $pid0 $pst0 $adv0) "fewer than 15"
Check "fs: the 5-heartbeat streak of the battle path is not enough" (Test-PopupDismissGate $none (HbFs @{ popup_streak = 5 }) $now 0 $pid0 $pst0 $adv0) "fewer than 15"
Check "fs: stable count 14" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_stable = 14 }) $now 0 $pid0 $pst0 $adv0) "not been stable"
Check "fs: stable count null" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_stable = $null }) $now 0 $pid0 $pst0 $adv0) "not been stable"
Check "fs: no anchor time" (Test-PopupDismissGate $none (HbFs @{ popup_anchor_ms = $null }) $now 0 $pid0 $pst0 $adv0) "anchor"
Check "fs: anchor older than 10 min" (Test-PopupDismissGate $none (HbFs @{ popup_anchor_ms = [int64]($now - 600001) }) $now 0 $pid0 $pst0 $adv0) "anchor"
Check "fs: other process id" (Test-PopupDismissGate $none (HbFs @{}) $now 0 4243 $pst0 $adv0) "not the one proven"
Check "fs: restarted game" (Test-PopupDismissGate $none (HbFs @{}) $now 0 $pid0 ([int64]999000005000) $adv0) "not the one proven"
Check "fs: no process identity recorded" (Test-PopupDismissGate $none (HbFs @{ popup_game_pid = $null; popup_game_start_ms = $null }) $now 0 $pid0 $pst0 $adv0) "identity"
Check "fs: raid file time missing" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = $null }) $now 0 $pid0 $pst0 $adv0) "no profile_1 raid"
Check "fs: raid file older than the game process" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = [int64]($pst0 - 1) }) $now 0 $pid0 $pst0 $adv0) "not written after the game process"
Check "fs: raid file written at the very start instant" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = $pst0 }) $now 0 $pid0 $pst0 $adv0) "not written after the game process"
Check "fs: raid file in the future" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = [int64]($now + 1) }) $now 0 $pid0 $pst0 $adv0) "last 30 min"
Check "fs: raid file 30 min and 1 ms old" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = [int64]($now - 1800001) }) $now 0 $pid0 $pst0 $adv0) "last 30 min"
Check "fs: raid file exactly 30 min old" (Test-PopupDismissGate $none (HbFs @{ raid_mtime_ms = [int64]($now - 1800000) }) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: other slots quiet-since missing (another slot changed or not checked)" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_quiet_since_ms = $null }) $now 0 $pid0 $pst0 $adv0) "not shown quiet"
Check "fs: other slots quiet since the advisor start only" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_quiet_since_ms = [int64]($now - 60000) }) $now 0 $pid0 $pst0 $adv0) "not shown quiet"
Check "fs: quiet-since within 2 s of the process start" (Test-PopupDismissGate $none (HbFs @{ popup_first_start_quiet_since_ms = [int64]($pst0 + 1500) }) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: advisor start time unknown" (Test-PopupDismissGate $none (HbFs @{}) $now 0 $pid0 $pst0) "advisor process start time"
Check "fs: badge still needed" (Test-PopupDismissGate $none (HbFs @{ popup_badge_ms = [int64]999 }) $now 0 $pid0 $pst0 $adv0) "badge"
Check "fs: unverified button still refused" (Test-PopupDismissGate $none (HbFs @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1007; y = 115; verified = $false } }) $now 0 $pid0 $pst0 $adv0) "known, verified"
Check "fs: profile_0 still refused" (Test-PopupDismissGate $none (HbFs @{ profile = 0 }) $now 0 $pid0 $pst0 $adv0) "not profile_1"
Check "fs: advisor gate closed still refused" (Test-PopupDismissGate $none (HbFs @{ popup_dismiss_ok = $false; popup_blockers = @("other_slots_not_quiet") }) $now 0 $pid0 $pst0 $adv0) "other_slots_not_quiet"
Check "fs: expired" (Test-PopupDismissGate $none (HbFs @{}) ([int64]1798210800000) 0 $pid0 $pst0 $adv0) "expired"
# One click per advisor run on this path.
$fsOne = @("$($now - 1900000) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=f1 reason=first start", "$($now - 1899500) POPUP_DONE popup-dismiss label=f1")
Check "fs: a second process_save click in the same game process" (Test-PopupDismissGate $fsOne (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "one click"
Check "fs: an aborted process_save intent also uses the run's click" (Test-PopupDismissGate @("$($now - 1900000) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=f1 reason=first start", "$($now - 1899900) POPUP_ABORTED the game lost the foreground") (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "one click"
# F2: the click budget is per GAME process: a restarted advisor in the same game process stays refused.
$fsOld = @("$($now - 7200000) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=f0 reason=earlier advisor run", "$($now - 7199500) POPUP_DONE popup-dismiss label=f0")
Check "fs: a process_save click of an EARLIER advisor run in the SAME game process still counts (advisor restarted)" (Test-PopupDismissGate $fsOld (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "one click"
Check "fs: ... also with an earlier advisor that only aborted" (Test-PopupDismissGate @("$($now - 7200000) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=f0 reason=earlier advisor run", "$($now - 7199900) POPUP_ABORTED the game lost the foreground") (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "one click"
$fsPrevGame = @("$($pst0 - 500000) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=g0 reason=an earlier game process", "$($pst0 - 499500) POPUP_DONE popup-dismiss label=g0")
Check "fs: a click made before this game process started does not count" (Test-PopupDismissGate $fsPrevGame (HbFs @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: with the advisor older than the game process the earlier start bounds the run" (Test-PopupDismissGate @("$($pst0 - 500) POPUP_INTENT popup_since=11 anchor=process_save x=1007 y=115 label=g1 reason=before the game started", "$($pst0 - 400) POPUP_DONE popup-dismiss label=g1") (HbFs @{}) $now 0 $pid0 $pst0 ([int64]($pst0 - 1000))) "one click"
# F5: only a popup that was up before any play: any POPUP_DONE since the start refuses, whatever its anchor kind.
$fsBattle = @("$($now - 1900000) POPUP_INTENT popup_since=11 anchor=battle x=1007 y=115 label=b1 reason=anchor=process_save", "$($now - 1899500) POPUP_DONE popup-dismiss label=b1")
Check "fs: an earlier battle-anchored popup click in this game process closes the process_save path" (Test-PopupDismissGate $fsBattle (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "since the game process started"
Check "fs: a pre-D-076 popup click line (no anchor field) closes it too" (Test-PopupDismissGate @("$($now - 1900000) POPUP_INTENT popup_since=11 x=1007 y=115 label=b1 reason=old", "$($now - 1899500) POPUP_DONE popup-dismiss label=b1") (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "since the game process started"
Check "fs: a battle-anchored popup click BEFORE this game process started does not" (Test-PopupDismissGate @("$($pst0 - 500000) POPUP_INTENT popup_since=11 anchor=battle x=1007 y=115 label=b2 reason=earlier game", "$($pst0 - 499500) POPUP_DONE popup-dismiss label=b2") (HbFs @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: an aborted battle popup try (no DONE) does not close it" (Test-PopupDismissGate @("$($now - 1900000) POPUP_INTENT popup_since=11 anchor=battle x=1007 y=115 label=b3 reason=aborted one", "$($now - 1899900) POPUP_ABORTED the game lost the foreground") (HbFs @{}) $now 0 $pid0 $pst0 $adv0) ""
$fsOwn = @("$($now - 50) POPUP_INTENT popup_since=$($now - 20000) anchor=process_save x=1007 y=115 label=f2 reason=this call")
Check "fs: the call's own INTENT does not block its own re-check" (Test-PopupDismissGate $fsOwn (HbFs @{}) $now ([int64]($now - 100)) $pid0 $pst0 $adv0) ""
Check "fs: without the own marker the same line blocks (already clicked)" (Test-PopupDismissGate $fsOwn (HbFs @{}) $now 0 $pid0 $pst0 $adv0) "already clicked"
# The battle path after the process_save click: it needs a battle anchor newer than the last POPUP_DONE.
$fsRecent = @("$($now - 5000) POPUP_INTENT popup_since=$($now - 20000) anchor=process_save x=1007 y=115 label=f3 reason=first start", "$($now - 4500) POPUP_DONE popup-dismiss label=f3")
Check "fs: a later battle-anchored popup after the process_save click needs a newer anchor" (Test-PopupDismissGate $fsRecent (HbFs @{ popup_anchor_kind = "battle"; popup_episode_ok = $true; popup_streak = 5; popup_anchor_ms = [int64]($now - 30000); popup_since_ms = [int64]($now - 1000) }) $now 0 $pid0 $pst0 $adv0) "since the last popup click"
Check "fs: ... and passes with a battle proven after it" (Test-PopupDismissGate $fsRecent (HbFs @{ popup_anchor_kind = "battle"; popup_episode_ok = $true; popup_streak = 5; popup_anchor_ms = [int64]($now - 3000); popup_since_ms = [int64]($now - 1000) }) $now 0 $pid0 $pst0 $adv0) ""
Check "fs: the process_save path cannot repeat after its click even with a newer anchor time" (Test-PopupDismissGate $fsRecent (HbFs @{ popup_anchor_ms = [int64]($now - 3000); popup_since_ms = [int64]($now - 1000) }) $now 0 $pid0 $pst0 $adv0) "one click"
# The re-check right before the click also pins the anchor kind.
$hf = HbFs @{}
$ptf = Get-PopupPoint $hf
Check "fs: re-check, same kind" (Test-PopupRecheck $hf $ptf ([int64]$hf.popup_since_ms) $pid0 $pst0 "process_save") ""
Check "fs: re-check, kind changed to battle" (Test-PopupRecheck (HbFs @{ popup_anchor_kind = "battle" }) $ptf ([int64]$hf.popup_since_ms) $pid0 $pst0 "process_save") "anchor kind changed"
Check "fs: re-check, kind changed to process_save" (Test-PopupRecheck $hf $ptf ([int64]$hf.popup_since_ms) $pid0 $pst0 "battle") "anchor kind changed"
Check "fs: re-check, kind logged empty" (Test-PopupRecheck $hf $ptf ([int64]$hf.popup_since_ms) $pid0 $pst0 "") "anchor kind changed"
# D-081: the f10 anchor (the user's F10 press on a stable popup).
function HbF10($over) {
  # A copy of Hb with the D-081 fields; plain dictionary assignment so that $null values work.
  $h = Hb @{ popup_anchor_ms = [int64]($now - 5000); popup_episode_ok = $true; popup_streak = 5 }
  $o = [ordered]@{}
  foreach ($p in $h.PSObject.Properties) { $o[$p.Name] = $p.Value }
  $o["popup_anchor_kind"] = "f10"
  $o["f10_enabled"] = $true
  $o["f10_grant_kind"] = "popup"
  $o["f10_popup_latched"] = $false
  $o["f10_press_ms"] = [int64]($now - 5000)
  $o["f10_grant_expires_ms"] = [int64]($now + 100000)
  $o["f10_last_key_ms"] = [int64]($now - 4900)
  $o["f10_quiet_since_ms"] = $pst0
  $o["raid_mtime_ms"] = [int64]($now - 600000)
  foreach ($k in $over.Keys) { $o[$k] = $over[$k] }
  return [pscustomobject]$o
}
Check "f10: open" (Test-PopupDismissGate $none (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "f10: the popup route is latched" (Test-PopupDismissGate $none (HbF10 @{ f10_popup_latched = $true }) $now 0 $pid0 $pst0 $adv0) "latched off"
Check "f10: the latch field is missing" (Test-PopupDismissGate $none (HbF10 @{ f10_popup_latched = $null }) $now 0 $pid0 $pst0 $adv0) "latched off"
Check "f10: listener not running" (Test-PopupDismissGate $none (HbF10 @{ f10_enabled = $false }) $now 0 $pid0 $pst0 $adv0) "listener is not running"
Check "f10: no grant kind" (Test-PopupDismissGate $none (HbF10 @{ f10_grant_kind = $null }) $now 0 $pid0 $pst0 $adv0) "no F10 grant"
Check "f10: a combat grant does not serve a popup" (Test-PopupDismissGate $none (HbF10 @{ f10_grant_kind = "combat" }) $now 0 $pid0 $pst0 $adv0) "no F10 grant"
Check "f10: no press time" (Test-PopupDismissGate $none (HbF10 @{ f10_press_ms = $null }) $now 0 $pid0 $pst0 $adv0) "no F10 press time"
Check "f10: press in the future" (Test-PopupDismissGate $none (HbF10 @{ f10_press_ms = [int64]($now + 1); popup_anchor_ms = [int64]($now - 5000) }) $now 0 $pid0 $pst0 $adv0) "in the future"
Check "f10: press older than 120 s" (Test-PopupDismissGate $none (HbF10 @{ f10_press_ms = [int64]($now - 120001); popup_anchor_ms = [int64]($now - 120001) }) $now 0 $pid0 $pst0 $adv0) "older than 120 s"
Check "f10: grant expired" (Test-PopupDismissGate $none (HbF10 @{ f10_grant_expires_ms = $now }) $now 0 $pid0 $pst0 $adv0) "expired"
Check "f10: anchor is not the press" (Test-PopupDismissGate $none (HbF10 @{ popup_anchor_ms = [int64]($now - 4000) }) $now 0 $pid0 $pst0 $adv0) "not the F10 press"
Check "f10: stable only 4 heartbeats" (Test-PopupDismissGate $none (HbF10 @{ popup_streak = 4 }) $now 0 $pid0 $pst0 $adv0) "fewer than 5"
Check "f10: other process id" (Test-PopupDismissGate $none (HbF10 @{}) $now 0 4243 $pst0 $adv0) "not the one proven"
Check "f10: raid file older than the game process" (Test-PopupDismissGate $none (HbF10 @{ raid_mtime_ms = [int64]($pst0 - 1) }) $now 0 $pid0 $pst0 $adv0) "not written after the game process"
Check "f10: raid file 30 min and 1 ms old" (Test-PopupDismissGate $none (HbF10 @{ raid_mtime_ms = [int64]($now - 1800001) }) $now 0 $pid0 $pst0 $adv0) "last 30 min"
Check "f10: other slots not shown quiet since the game start" (Test-PopupDismissGate $none (HbF10 @{ f10_quiet_since_ms = $null }) $now 0 $pid0 $pst0 $adv0) "not shown quiet"
Check "f10: quiet only since the advisor start" (Test-PopupDismissGate $none (HbF10 @{ f10_quiet_since_ms = [int64]($now - 60000) }) $now 0 $pid0 $pst0 $adv0) "not shown quiet"
Check "f10: advisor start time unknown" (Test-PopupDismissGate $none (HbF10 @{}) $now 0 $pid0 $pst0) "advisor process start time"
Check "f10: badge still needed" (Test-PopupDismissGate $none (HbF10 @{ popup_badge_ms = [int64]999 }) $now 0 $pid0 $pst0 $adv0) "badge"
Check "f10: profile_0 refused" (Test-PopupDismissGate $none (HbF10 @{ profile = 0 }) $now 0 $pid0 $pst0 $adv0) "not profile_1"
Check "f10: advisor gate closed (unknown button) refused" (Test-PopupDismissGate $none (HbF10 @{ popup_dismiss_ok = $false; popup_blockers = @("button_unknown") }) $now 0 $pid0 $pst0 $adv0) "button_unknown"
Check "f10: unverified button refused" (Test-PopupDismissGate $none (HbF10 @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_close"; x = 1007; y = 115; verified = $false } }) $now 0 $pid0 $pst0 $adv0) "known, verified"
Check "f10: expired trial" (Test-PopupDismissGate $none (HbF10 @{}) ([int64]1798210800000) 0 $pid0 $pst0 $adv0) "expired"
$f10Press = [int64]($now - 5000)
$f10Used = @("$($now - 3000) POPUP_INTENT popup_since=1 anchor=f10 x=1007 y=115 f10=$f10Press label=u1 reason=first start")
Check "f10: the same press cannot be used twice" (Test-PopupDismissGate $f10Used (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) "already used"
Check "f10: a forged f10= in the reason is not read" (Test-PopupDismissGate @("$($now - 3000) INTENT click first_click=False f10=0 x=1 y=1 label=u2 reason=f10=$f10Press ") (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) ""
Check "f10: the call's own INTENT does not block its own re-check" (Test-PopupDismissGate $f10Used (HbF10 @{}) $now ([int64]($now - 3000)) $pid0 $pst0 $adv0) ""
Check "f10: one first-contact click per game process (another press)" (Test-PopupDismissGate @("$($now - 90000) POPUP_INTENT popup_since=1 anchor=f10 x=1007 y=115 f10=$($now - 95000) label=u3 reason=earlier", "$($now - 89000) POPUP_ABORTED the game lost the foreground") (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) "one click"
Check "f10: a process_save click also uses the budget" (Test-PopupDismissGate @("$($now - 90000) POPUP_INTENT popup_since=1 anchor=process_save x=1007 y=115 label=u4 reason=earlier", "$($now - 89000) POPUP_ABORTED x") (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) "one click"
Check "f10: any earlier popup click since the start closes the path" (Test-PopupDismissGate @("$($now - 90000) POPUP_INTENT popup_since=1 anchor=battle x=1007 y=115 label=u5 reason=earlier", "$($now - 89000) POPUP_DONE popup-dismiss label=u5") (HbF10 @{ popup_anchor_ms = [int64]($now - 5000) }) $now 0 $pid0 $pst0 $adv0) "since the game process started"
Check "f10: a click before this game process started does not" (Test-PopupDismissGate @("$($pst0 - 500000) POPUP_INTENT popup_since=1 anchor=f10 x=1007 y=115 f10=1 label=u6 reason=earlier game", "$($pst0 - 499500) POPUP_DONE popup-dismiss label=u6") (HbF10 @{}) $now 0 $pid0 $pst0 $adv0) ""
$hf10 = HbF10 @{}
$ptf10 = Get-PopupPoint $hf10
Check "f10: re-check, same grant" (Test-PopupRecheck $hf10 $ptf10 ([int64]$hf10.popup_since_ms) $pid0 $pst0 "f10" $f10Press) ""
Check "f10: re-check, other press" (Test-PopupRecheck (HbF10 @{ f10_press_ms = [int64]($now - 1000) }) $ptf10 ([int64]$hf10.popup_since_ms) $pid0 $pst0 "f10" $f10Press) "F10 grant changed"
Check "f10: re-check, press gone" (Test-PopupRecheck (HbF10 @{ f10_press_ms = $null }) $ptf10 ([int64]$hf10.popup_since_ms) $pid0 $pst0 "f10" $f10Press) "F10 grant changed"
Check "f10: re-check, kind changed to battle" (Test-PopupRecheck (HbF10 @{ popup_anchor_kind = "battle" }) $ptf10 ([int64]$hf10.popup_since_ms) $pid0 $pst0 "f10" $f10Press) "anchor kind changed"
# act2.ps1 wiring: the intent line carries the kind, the gate gets the OS start time of the advisor.
$act2src = Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) "act2.ps1") -Raw
Check "act2 logs the F10 press in the intent lines" $(if (($act2src -match 'anchor=\$\(\$script:popupKind\) x=\$\(\$script:popupPt\[0\]\) y=\$\(\$script:popupPt\[1\]\) f10=\$\(\$script:f10Press\) label=') -and ($act2src -match 'first_click=\$\(\[bool\]\$script:firstClickUsed\) f10=\$\(\$script:f10Press\) x=')) { "" } else { "missing" }) ""
Check "act2 lets only the F10 key itself count as user input" $(if ($act2src -match 'Test-F10Idle \$idle \(NowMs\) \$script:f10KeyMs') { "" } else { "missing" }) ""
Check "act2 logs the anchor kind right after popup_since" $(if ($act2src -match 'POPUP_INTENT popup_since=\$\(\$script:popupSince\) anchor=\$\(\$script:popupKind\) x=') { "" } else { "missing" }) ""
Check "act2 passes the advisor's OS start time to the gate" $(if ($act2src -match 'Test-PopupDismissGate \(ActLines\) \$j \(NowMs\) \$own \(\[int\]\$gp\[0\]\.Id\) \(\[int64\]\$gpStart\) \(\[int64\]\$advStart\)') { "" } else { "missing" }) ""
Check "act2 passes the logged kind to the re-check" $(if ($act2src -match 'Test-PopupRecheck .* \$script:popupKind') { "" } else { "missing" }) ""
# Click always releases the button: mouse-up sits in a finally block.
$act2 = Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) "act2.ps1") -Raw
Check "Click releases the mouse in a finally block" $(if ($act2 -match '(?s)try \{\s*\[DdInput\]::\w+\(0x2.*?\}\s*finally \{\s*if \(\$down\) \{ \[DdInput\]::\w+\(0x4') { "" } else { "mouse-up is not in a finally block" }) ""
exit $fail
