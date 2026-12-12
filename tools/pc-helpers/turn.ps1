# ONE observed battle action chosen by the agent (D-060 pending: no loops, no
# auto-follow). The agent decides the action after looking at the screen and
# gives its own reason. All input and all safety checks go through act2.ps1
# (the single input gate); this wrapper only maps a skill slot and a target to
# client coordinates and records the advice that was on screen just BEFORE
# the click next to what the agent took and why.
#   -slot 1-5 (5 = move; 0 = keep the selected skill)
#   -target enemy1..4 | ally1..4 | rank1..4
param(
  [int]$slot = 0,
  [Parameter(Mandatory = $true)][string]$target,
  [Parameter(Mandatory = $true)][string]$taken,
  [Parameter(Mandatory = $true)][string]$reason,
  [string]$log = "advice-v7",
  [int]$wait = 2500,
  [string]$name = "turn"
)
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$act = Join-Path $here "act2.ps1"
$slotX = @{ 1 = 370; 2 = 420; 3 = 471; 4 = 521; 5 = 572 }
$enemyX = @{ 1 = 760; 2 = 865; 3 = 965; 4 = 1070 }
$heroX = @{ 1 = 515; 2 = 415; 3 = 310; 4 = 205 }
if ($target -match '^enemy([1-4])$') { $tx = $enemyX[[int]$Matches[1]] }
elseif ($target -match '^(ally|rank)([1-4])$') { $tx = $heroX[[int]$Matches[2]] }
else { "ABORT: bad -target $target"; exit 5 }
if ($slot -lt 0 -or $slot -gt 5) { "ABORT: bad -slot $slot"; exit 5 }
$dir = Join-Path $env:USERPROFILE ("dd-watch\" + $log)
$click = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
if ($slot -gt 0) {
  $out = powershell -ExecutionPolicy Bypass -File $act -a click -x $slotX[$slot] -y 527 -x2 $tx -y2 330 -reason $reason -log $log -name $name -wait $wait
} else {
  $out = powershell -ExecutionPolicy Bypass -File $act -a click -x $tx -y 330 -reason $reason -log $log -name $name -wait $wait
}
$code = $LASTEXITCODE
$out
if ($code -ne 0) { "turn not recorded (act2 exit $code)"; exit $code }
$last = Get-Content (Join-Path $dir "advice.jsonl") -Tail 400 | ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object { $_.kind -eq "advice" -and $_.status -eq "advised" -and [int64]$_.unix_ms -lt $click } | Select-Object -Last 1
$top = $last.ranked[0].action
$line = [ordered]@{ decision_id = $last.decision_id; click_unix_ms = $click; actor = $last.actor.class; actor_source = $last.actor_source
  advised_top = $top; advised_step = $last.step; saturated = $last.saturated; taken = $taken; agree = ($top -eq $taken); reason = $reason }
($line | ConvertTo-Json -Compress) | Add-Content (Join-Path $dir "agreement.jsonl")
"decision=$($last.decision_id) actor=$($last.actor.class) advised=$top taken=$taken agree=$($top -eq $taken)"
