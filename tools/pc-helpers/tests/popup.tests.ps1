# Runs on CI (windows job): the D-073 (accepted) popup-dismiss gate, each
# negative. act2.ps1 itself cannot run on CI (it needs the game window).
$ErrorActionPreference = "Stop"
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
Check "re-check, other process" (Test-PopupRecheck (Hb @{}) (Get-PopupPoint (Hb @{})) ([int64](Hb @{}).popup_since_ms) 4243 $pst0) "process changed"
# M1: the re-check must see the same button and the same episode.
$h0 = Hb @{}
$pt0 = Get-PopupPoint $h0
Check "re-check, nothing changed" (Test-PopupRecheck $h0 $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0) ""
$hEp = Hb @{ popup_since_ms = [int64]($now - 1000) }
Check "re-check, new episode" (Test-PopupRecheck $hEp $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0) "episode changed"
$hBtn = Hb @{ popup_button = [pscustomobject]@{ name = "popup_dismiss_continue"; x = 640; y = 672; verified = $true } }
Check "re-check, other button" (Test-PopupRecheck $hBtn $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0) "button changed"
$hGone = Hb @{ popup_button = $null }
Check "re-check, button gone" (Test-PopupRecheck $hGone $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0) "gone"
$PopupTargets.popup_dismiss_close.verified = $false
Check "re-check, flag flipped back" (Test-PopupRecheck $h0 $pt0 ([int64]$h0.popup_since_ms) $pid0 $pst0) "gone"
# Click always releases the button: mouse-up sits in a finally block.
$act2 = Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) "act2.ps1") -Raw
Check "Click releases the mouse in a finally block" $(if ($act2 -match '(?s)try \{\s*\[DdInput\]::mouse_event\(0x2.*?\}\s*finally \{\s*if \(\$down\) \{ \[DdInput\]::mouse_event\(0x4') { "" } else { "mouse-up is not in a finally block" }) ""
exit $fail
