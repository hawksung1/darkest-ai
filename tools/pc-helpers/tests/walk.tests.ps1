# Runs on CI (windows job): the dungeon-walk gate skeleton, each negative.
# The table of verified click points is EMPTY in the shipped file, so the
# real gate is closed; the tests fill it for the duration of the run only,
# to exercise every other condition.
$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent $PSScriptRoot) "walk.ps1")
$fail = 0
function Check($name, $got, $want) {
  if (($want -eq "" -and $got -ne "") -or ($want -ne "" -and $got -notlike "*$want*")) { Write-Host "FAIL $name (got '$got')"; $script:fail = 1 } else { Write-Host "ok   $name" }
}
$now = [int64]1000000000000
function Hb($over) {
  $t = [pscustomobject]@{ name = "walk_target_1"; x = 868; y = 600; verified = $true; area = "corE" }
  $h = [pscustomobject]@{ screen = "dungeon_explore"; profile = 1; walk_step_ok = $true; walk_blockers = @(); walk_streak = 5; walk_badge_ms = [int64]1500; walk_plan_pct = 100; walk_badge_pct = 100; walk_badge_area = "corE"; walk_best = "corE"; walk_save_mtime_ms = [int64]($now - 3000); walk_target = $t }
  foreach ($k in $over.Keys) { $h.$k = $over[$k] }
  return $h
}
$none = @()

# 1. The shipped table is empty: nothing can ever be clicked.
Check "shipped table is empty" "$($WalkTargets.Count)" "0"
Check "closed with a perfect heartbeat" (Test-WalkStepGate $none (Hb @{}) $now 0) "no verified walk target point"

# 2. With a point injected (tests only), every other condition counts.
$WalkTargets["walk_target_1"] = @(700, 640)
Check "open gate" (Test-WalkStepGate $none (Hb @{}) $now 0) ""
# Security review B1 (PR #86): the advisor's live Actuator is the only clicker.
$hAct = Hb @{}; $hAct | Add-Member -NotePropertyName act_live -NotePropertyValue $true
Check "act_live true refuses even with an open gate" (Test-WalkStepGate $none $hAct $now 0) "act_live"
Check "expired" (Test-WalkStepGate $none (Hb @{}) ([int64]1798210800000) 0) "expired"
Check "battle screen" (Test-WalkStepGate $none (Hb @{ screen = "combat" }) $now 0) "not the dungeon map"
Check "popup screen" (Test-WalkStepGate $none (Hb @{ screen = "popup" }) $now 0) "not the dungeon map"
Check "profile_0" (Test-WalkStepGate $none (Hb @{ profile = 0 }) $now 0) "not profile_1"
Check "no profile" (Test-WalkStepGate $none (Hb @{ profile = $null }) $now 0) "not profile_1"
Check "advisor gate closed" (Test-WalkStepGate $none (Hb @{ walk_step_ok = $false; walk_blockers = @("target_unverified") }) $now 0) "target_unverified"
Check "short streak" (Test-WalkStepGate $none (Hb @{ walk_streak = 4 }) $now 0) "fewer than"
Check "badge not shown" (Test-WalkStepGate $none (Hb @{ walk_badge_ms = $null }) $now 0) "badge"
Check "badge shown too briefly" (Test-WalkStepGate $none (Hb @{ walk_badge_ms = [int64]999 }) $now 0) "badge"
Check "badge number differs from the plan (corner box number is not a badge)" (Test-WalkStepGate $none (Hb @{ walk_badge_pct = 99 }) $now 0) "badge is not the logged plan percent"
Check "no badge number" (Test-WalkStepGate $none (Hb @{ walk_badge_pct = $null }) $now 0) "badge is not the logged plan percent"
Check "badge frame names another area" (Test-WalkStepGate $none (Hb @{ walk_badge_area = "rooB" }) $now 0) "best candidate"
Check "no badge area" (Test-WalkStepGate $none (Hb @{ walk_badge_area = $null }) $now 0) "best candidate"
Check "no best area" (Test-WalkStepGate $none (Hb @{ walk_best = $null }) $now 0) "best candidate"
Check "target of another area" (Test-WalkStepGate $none (Hb @{ walk_target = [pscustomobject]@{ name = "walk_target_1"; x = 868; y = 600; verified = $true; area = "rooB" } }) $now 0) "best candidate"
Check "no plan percent" (Test-WalkStepGate $none (Hb @{ walk_plan_pct = $null }) $now 0) "plan percent"
Check "zero plan percent" (Test-WalkStepGate $none (Hb @{ walk_plan_pct = 0 }) $now 0) "plan percent"
Check "no save time" (Test-WalkStepGate $none (Hb @{ walk_save_mtime_ms = $null }) $now 0) "save time"
Check "no target" (Test-WalkStepGate $none (Hb @{ walk_target = $null }) $now 0) "no verified walk target point"
Check "unverified target" (Test-WalkStepGate $none (Hb @{ walk_target = [pscustomobject]@{ name = "walk_target_1"; x = 868; y = 600; verified = $false; area = "corE" } }) $now 0) "no verified walk target point"
Check "target not in the table" (Test-WalkStepGate $none (Hb @{ walk_target = [pscustomobject]@{ name = "walk_target_2"; x = 868; y = 600; verified = $true; area = "corE" } }) $now 0) "no verified walk target point"
Check "the point comes from the table, not the heartbeat" ("$((Get-WalkPoint (Hb @{ walk_target = [pscustomobject]@{ name = 'walk_target_1'; x = 1; y = 2; verified = $true } }))[0])") "700"

# 3. Pacing: one click per map write, no unfinished click, hourly cap.
$mt = $now - 3000
$one = @("$($now - 5000) WALK_INTENT save_mtime=$mt x=700 y=640 label=a reason=x", "$($now - 4500) WALK_DONE walk-step label=a")
Check "second click without a map write" (Test-WalkStepGate $one (Hb @{}) $now 0) "not written"
Check "a new map write may be clicked" (Test-WalkStepGate $one (Hb @{ walk_save_mtime_ms = [int64]($now - 1000) }) $now 0) ""
$open = @("$($now - 5000) WALK_INTENT save_mtime=1 x=700 y=640 label=a reason=x")
Check "unfinished earlier click" (Test-WalkStepGate $open (Hb @{}) $now 0) "no DONE"
$aborted = $open + @("$($now - 4900) WALK_ABORTED the game lost the foreground")
Check "aborted earlier click does not block" (Test-WalkStepGate $aborted (Hb @{}) $now 0) ""
$many = @()
for ($i = 1; $i -le 20; $i++) { $many += "$($now - $i * 100000) WALK_INTENT save_mtime=$i x=700 y=640 label=m$i reason=x"; $many += "$($now - $i * 100000 + 400) WALK_DONE walk-step label=m$i" }
Check "20 clicks in the last hour" (Test-WalkStepGate $many (Hb @{}) $now 0) "in the last hour"
$old = @()
for ($i = 1; $i -le 20; $i++) { $old += "$($now - 3600000 - $i * 1000) WALK_INTENT save_mtime=$i x=700 y=640 label=o$i reason=x"; $old += "$($now - 3600000 - $i * 1000 + 400) WALK_DONE walk-step label=o$i" }
Check "clicks older than an hour do not count" (Test-WalkStepGate $old (Hb @{}) $now 0) ""
# The re-check right before the click ignores the call's own INTENT line.
$own = [int64]($now - 100)
$ownLines = @("$($now - 50) WALK_INTENT save_mtime=$mt x=700 y=640 label=b reason=y")
Check "own INTENT does not block its own re-check" (Test-WalkStepGate $ownLines (Hb @{}) $now $own) ""
Check "without own marker it would" (Test-WalkStepGate $ownLines (Hb @{}) $now 0) "not written"
# Other line kinds are not walk clicks.
$battle = @("$($now - 1000) INTENT click first_click=False x=700 y=640 label=c reason=z", "$($now - 900) DONE click label=c", "$($now - 800) OTHER_INTENT since=1 x=1 y=2 label=d reason=z")
Check "battle and other helper lines do not count as walk clicks" (Test-WalkStepGate $battle (Hb @{}) $now 0) ""

# 4. Clearing the table closes the gate again.
$WalkTargets.Clear()
Check "closed again" (Test-WalkStepGate $none (Hb @{}) $now 0) "no verified walk target point"
exit $fail
