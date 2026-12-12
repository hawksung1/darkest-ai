# Read-only analysis of our own advice log (no game access).
# For each pair of consecutive clicks in agreement.jsonl (the second click's
# hero is the hero who really acted next, confirmed on a screenshot):
#   save sees    = raid-file mtime of the first save-decided record naming it;
#   screen sees  = first screen_actor decision naming its rank (3 equal reads);
#   turn start   = the earlier of the two;
#   advice       = first advice record naming it (written at its HUD frame);
#   saves between click and turn start = turns that wrote a save meanwhile.
# Correct-hero rate per record: records between the first correct one and the
# next click that name another hero are wrong.
param([string]$log = "advice-v7")
$dir = Join-Path $env:USERPROFILE ("dd-watch\" + $log)
$all = Get-Content (Join-Path $dir "advice.jsonl") | ForEach-Object { $_ | ConvertFrom-Json }
$clicks = @(Get-Content (Join-Path $dir "agreement.jsonl") | ForEach-Object { $_ | ConvertFrom-Json })
$rows = @(); $okRecs = 0; $badRecs = 0
for ($k = 0; $k + 1 -lt $clicks.Count; $k++) {
  $t0 = [int64]$clicks[$k].click_unix_ms
  $t1 = [int64]$clicks[$k + 1].click_unix_ms
  $next = $clicks[$k + 1].actor
  if (-not $next -or ($t1 - $t0) -gt 120000) { continue }
  $win = $all | Where-Object { [int64]$_.unix_ms -gt ($t0 + 1000) -and [int64]$_.unix_ms -lt $t1 }
  $adv = $win | Where-Object { $_.kind -eq "advice" -and $_.status -eq "advised" }
  $firstOk = $adv | Where-Object { $_.actor.class -eq $next } | Select-Object -First 1
  if (-not $firstOk) { continue }
  $rank = ($firstOk.observation.heroes | Where-Object { $_.id -eq $next } | Select-Object -First 1).rank
  $saveRec = $adv | Where-Object { $_.actor.class -eq $next -and $_.actor_source -in @("none", "save", "no_save", "unsure_conflict", "unsure_stale") } | Select-Object -First 1
  $tSave = if ($saveRec) { [int64]$saveRec.raid_mtime_ms } else { $null }
  $scr = $win | Where-Object { $_.kind -eq "screen_actor" -and $_.rank -eq $rank } | Select-Object -First 1
  $tScr = if ($scr) { [int64]$scr.unix_ms } else { $null }
  $cands = @($tSave, $tScr) | Where-Object { $_ }
  $tStart = [int64](($cands | Measure-Object -Minimum).Minimum)
  $tAdv = [int64]$firstOk.unix_ms
  $later = $adv | Where-Object { [int64]$_.unix_ms -ge $tAdv }
  $okRecs += @($later | Where-Object { $_.actor.class -eq $next }).Count
  $badRecs += @($later | Where-Object { $_.actor.class -ne $next }).Count
  $between = @($win | Where-Object { $_.kind -eq "advice" -and [int64]$_.raid_mtime_ms -gt $t0 -and [int64]$_.raid_mtime_ms -lt $tStart } | Select-Object -ExpandProperty raid_mtime_ms -Unique).Count
  $rows += [pscustomobject]@{ acted = $clicks[$k].actor; next = $next; click_to_turn = $tStart - $t0
    turn_from = $(if ($tScr -and $tStart -eq $tScr) { "screen" } else { "save" }); saves_between = $between
    turn_to_advice = $tAdv - $tStart; screen_minus_save = $(if ($tScr -and $tSave) { $tScr - $tSave } else { $null })
    source = $firstOk.actor_source; pre = $firstOk.precomputed }
}
$rows | ForEach-Object { $_ | ConvertTo-Json -Compress }
function Pct($v, $p) { $s = @($v | Sort-Object); if ($s.Count -eq 0) { return $null }; $s[[Math]::Min($s.Count - 1, [int][Math]::Ceiling($p * $s.Count) - 1)] }
$ta = $rows | ForEach-Object { $_.turn_to_advice }
$ct = $rows | ForEach-Object { $_.click_to_turn }
"n=$($rows.Count) turn_to_advice median=$(Pct $ta 0.5) p95=$(Pct $ta 0.95) max=$(($ta | Measure-Object -Maximum).Maximum) within700=$(@($ta | Where-Object { $_ -le 700 }).Count)"
"click_to_turn median=$(Pct $ct 0.5) p95=$(Pct $ct 0.95)"
"turn start from screen: $(@($rows | Where-Object { $_.turn_from -eq 'screen' }).Count) of $($rows.Count); precomputed hits: $(@($rows | Where-Object { $_.pre }).Count)"
"records after the correct hero: ok=$okRecs wrong=$badRecs rate=$(if ($okRecs + $badRecs) { [Math]::Round(100.0 * $okRecs / ($okRecs + $badRecs), 1) })%"
