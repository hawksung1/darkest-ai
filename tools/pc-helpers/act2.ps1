# The ONLY input gate of the PC play-test helpers (D-052, D-060): one plain
# mouse action (one click, or skill-then-target) on Darkest Dungeon per call,
# decided by the agent,
# with every safety check done here, right before each input:
#
#  * STOP file:   %USERPROFILE%\dd-watch\STOP halts every helper (the user
#                 can create it at any time; delete it to allow input again).
#  * reason:      a meaningful reason is mandatory for every input action,
#                 and may not repeat one of the last 10 actions' reasons.
#  * the game:    exactly one Darkest process, and its image is
#                 <detected Steam library>\steamapps\common\DarkestDungeon\
#                 _windows\win64\Darkest.exe; its window is already in front
#                 (never focused by us) with a 1280x720 client area.
#  * a battle played in the watched spare slot: the newest `heartbeat` line
#                 of the advisor log (-log) is at most 5 s old, names a
#                 profile other than 0 and the battle screen (the dungeon,
#                 title and profile screens are refused), has `slot_live`
#                 (the slot's save says a battle is running and its raid
#                 file was written since this battle appeared on screen),
#                 a raid write after our previous action (each hero action
#                 writes one), and `agree` (the party on screen is that
#                 slot's party, checked within 10 s); its process is a
#                 running dd-advisor whose image is a verified build under
#                 dd-watch\bin-* (SHA-256 in dd-watch\verified-builds.txt)
#                 and the log file itself was written within 5 s.
#                 D-064 (until 2026-12-26): when the advisor started in a
#                 battle already running, `slot_live` waits for a raid
#                 write the game makes only after a hero acts; then ONLY the
#                 first action of the advisor run's first battle may use
#                 the advisor's `first_click_ok` in place of `slot_live` and
#                 `agree`, and only if no INTENT/STEP/DONE/ABORTED line is
#                 at or after that battle's start. After it, the rules
#                 above apply again.
#  * user away:   the last input on the PC was ours (within 700 ms after our
#                 last action) or at least 60 s ago.
#  * human pace:  at least 5 s since our previous action; at most 150 actions
#                 in 3 hours.
#  * the point:   inside the client area, and the window under it (root
#                 ancestor) is the game's window, checked right before the
#                 mouse button goes down.
#  * no keys:     keyboard input was removed (input is battle-only, where
#                 the game needs none).
#  * logging:     the intent is logged before and the result after each
#                 action; if the log cannot be written, nothing is sent.
# A second click (-x2/-y2, e.g. skill then target) re-runs the checks first.
# The screenshot afterwards uses PrintWindow on the game's window only.
param(
  [ValidateSet("click", "shot", "popup-dismiss")][string]$a = "shot",
  [int]$x = -1, [int]$y = -1, [int]$x2 = -1, [int]$y2 = -1,
  [string]$reason = "",
  [string]$log = "advice-v7",
  [string]$name = "x",
  [int]$wait = 1500
)
$ErrorActionPreference = "Stop"
# The label goes into the actions log before the free-text reason; it is
# restricted so it cannot carry fields or line breaks (D-066 review).
$name = $name -replace '[\r\n]', ''
if ($name -notmatch '^[A-Za-z0-9_-]{1,32}$') { "ABORT: -name must match ^[A-Za-z0-9_-]{1,32}$"; exit 2 }
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public class DdInput {
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref PT p);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(PT p);
 [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
 [DllImport("kernel32.dll")] static extern uint GetTickCount();
 [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb; public uint t; }
 public struct RECT { public int L, T, R, B; }
 public struct PT { public int X, Y; }
 // Milliseconds since the last input, in unsigned 32-bit arithmetic so the
 // 49.7-day wrap of the tick counter cannot give a negative idle time.
 public static long IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); unchecked { return (long)(uint)(GetTickCount() - l.t); } }
}
"@
[DdInput]::SetProcessDPIAware() | Out-Null
$watch = Join-Path $env:USERPROFILE "dd-watch"
$actLog = Join-Path $watch "actions.log"
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "firstclick.ps1")
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "noop.ps1")
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "popup.ps1")
$script:popup = ($a -eq "popup-dismiss")
$script:popupPt = $null
$script:popupSince = [int64]0
$script:popupKind = ""
$script:noopRetry = $false
# D-081: the F10 press this call acts on (0 = none) and the advisor's last
# F10 key time; the F10 press itself is not "the user using the PC".
$script:f10Press = [int64]0
$script:f10KeyMs = $null
$script:hb = $null
$script:procStartMs = [int64]0
function NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
$script:intent = $false
function Fail($why) {
  # An action stopped after its INTENT line is closed in the log, so the
  # log never shows an open action that was not sent.
  if ($script:intent) { try { Log ($(if ($script:popup) { "POPUP_ABORTED" } else { "ABORTED" }) + " $why") } catch { } }
  "ABORT: $why"; exit 2
}
function Log($m) {
  # Throws (and so stops the action before any input) when the log cannot be written.
  Add-Content -Path $actLog -Value ("{0} {1}" -f (NowMs), $m) -ErrorAction Stop
}

# --- the game --------------------------------------------------------------------
function ExpectedGameExe {
  $steam = (Get-ItemProperty -Path "HKCU:\Software\Valve\Steam" -Name SteamPath -ErrorAction SilentlyContinue).SteamPath
  if (-not $steam) { return $null }
  $libs = @($steam)
  $vdf = Join-Path $steam "steamapps\libraryfolders.vdf"
  if (Test-Path $vdf) {
    foreach ($m in [regex]::Matches((Get-Content $vdf -Raw), '"path"\s+"([^"]+)"')) { $libs += ($m.Groups[1].Value -replace '\\\\', '\') }
  }
  $found = @($libs | ForEach-Object { Join-Path $_ "steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe" } |
      Where-Object { Test-Path $_ } | ForEach-Object { (Resolve-Path $_).Path.ToLowerInvariant() } | Select-Object -Unique)
  if ($found.Count -ne 1) { return $null }
  return $found[0]
}
function Game {
  $exe = ExpectedGameExe
  if (-not $exe) { Fail "Darkest Dungeon install not found in the Steam libraries (or found twice)" }
  $procs = @(Get-Process -Name Darkest -ErrorAction SilentlyContinue)
  if ($procs.Count -ne 1) { Fail "expected exactly one Darkest process, found $($procs.Count)" }
  $p = $procs[0]
  if (-not $p.Path -or $p.Path.ToLowerInvariant() -ne $exe) { Fail "Darkest process image is not the detected install" }
  $h = $p.MainWindowHandle
  if ($h -eq [IntPtr]::Zero) { Fail "the game has no main window" }
  $r = New-Object DdInput+RECT; [DdInput]::GetClientRect($h, [ref]$r) | Out-Null
  if ($r.R -ne 1280 -or $r.B -ne 720) { Fail "client area is $($r.R)x$($r.B), need 1280x720" }
  return $h
}
function Origin($h) { $pt = New-Object DdInput+PT; [DdInput]::ClientToScreen($h, [ref]$pt) | Out-Null; return $pt }

# --- live session on a spare slot --------------------------------------------------
function Heartbeat {
  $f = Join-Path (Join-Path $watch $log) "advice.jsonl"
  if (-not (Test-Path $f)) { Fail "no advisor log at $f" }
  $hb = Get-Content $f -Tail 200 | Where-Object { $_ -like '*"kind":"heartbeat"*' } | Select-Object -Last 1
  if (-not $hb) { Fail "no advisor heartbeat (is dd-advisor running on the spare slot?)" }
  $j = $hb | ConvertFrom-Json
  $age = (NowMs) - [int64]$j.unix_ms
  if ($age -gt 5000) { Fail "advisor heartbeat is $age ms old" }
  # popup-dismiss reads the screen itself: a tighter bound (advisory 8).
  if ($script:popup -and $age -gt 2500) { Fail "advisor heartbeat is $age ms old (popup-dismiss needs <= 2500)" }
  if ($null -eq $j.profile -or [int]$j.profile -eq 0) { Fail "advisor is not watching a spare slot" }
  # Single clicker (review B1 of PR #86): while the advisor's own Actuator is
  # live (--act), no helper path may click, whatever slot_live/agree say.
  $actWhy = Test-ActLive $j
  if ($actWhy) { Fail $actWhy }
  # One advisor (review F1 of PR #86): exactly one dd-advisor process, the one the heartbeat names.
  $oneWhy = Test-SingleAdvisor @(Get-Process -Name "dd-advisor" -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) $j.pid
  if ($oneWhy) { Fail $oneWhy }
  # Battles only: the dungeon screen has no signal tied to the watched save
  # strong enough to rule out another profile (review P15), so it is refused.
  if ($script:popup) {
    # D-073 (accepted): popup-dismiss replaces "battle screen only" by "popup
    # screen" and the slot-identity rules by the advisor's popup gate
    # (a battle proven in the watched slot within 10 min, other slots quiet).
    $own = if ($script:intent) { [int64]$script:callStartMs } else { [int64]0 }
    $gp = @(Get-Process -Name Darkest -ErrorAction SilentlyContinue)
    if ($gp.Count -ne 1) { Fail "popup-dismiss: expected exactly one Darkest process" }
    $gpStart = [DateTimeOffset]::new($gp[0].StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
    # D-076: the advisor process's OS start time (not the heartbeat's claim)
    # bounds the one-click-per-run rule of the process_save path.
    $advP0 = Get-Process -Id ([int]$j.pid) -ErrorAction SilentlyContinue
    if (-not $advP0 -or $advP0.Name -ne "dd-advisor") { Fail "popup-dismiss: heartbeat process is not a running dd-advisor" }
    $advStart = [DateTimeOffset]::new($advP0.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
    $why = Test-PopupDismissGate (ActLines) $j (NowMs) $own ([int]$gp[0].Id) ([int64]$gpStart) ([int64]$advStart)
    if ($why) { Fail "popup-dismiss refused: $why" }
    $pt = Get-PopupPoint $j
    if ($script:intent) {
      # The re-check right before the click: the button and the popup
      # episode must be exactly what POPUP_INTENT logged (M1).
      $why = Test-PopupRecheck $j $script:popupPt $script:popupSince ([int]$gp[0].Id) ([int64]$gpStart) $script:popupKind ([int64]$script:f10Press)
      if ($why) { Fail "popup-dismiss: $why" }
    } else {
      $script:popupPt = $pt
      $script:popupSince = [int64]$j.popup_since_ms
      $script:popupKind = Get-PopupAnchorKind $j
      if ($script:popupKind -eq "f10") { $script:f10Press = [int64]$j.f10_press_ms }
    }
    if ($script:popupKind -eq "f10" -or (Get-PopupAnchorKind $j) -eq "f10") { $script:f10KeyMs = $j.f10_last_key_ms }
    $script:hb = $j
  }
  if (-not $script:popup -and $j.screen -ne "combat") { Fail "screen is '$($j.screen)': input only in a battle" }
  # The game must be playing the watched slot (review P15-B3): the slot's
  # raid file was written during this expedition, and the party on screen
  # (hero count, HP, the acting hero's learned portrait in a battle) is that
  # slot's party, checked within the last 10 s.
  # D-064 (expires 2026-12-26): when the advisor started in a battle that
  # was already running, slot_live waits for a raid write that the game
  # makes only after a hero acts. Only the FIRST action of the FIRST battle
  # this advisor run saw may then use the advisor's first_click_ok
  # (profile_1 under the detected save folder, advisor up >= 30 s, battle
  # screen in 5 heartbeats in a row, strict party check against the save
  # incl. the acting hero, save in battle and predating it, raid file
  # <= 6 h old (D-065), the strict check stable for 5 heartbeats and
  # profile_1 itself idle since the advisor started, ALL other slots quiet: no raid file, no folder or entry
  # changed). "First" = no INTENT/STEP/DONE/ABORTED line at or after that
  # battle's start, except this call's own lines (skill then target).
  # After it, slot_live and agree apply as before.
  # (battle rules; popup-dismiss skips them, its gate ran above)
  if (-not $script:popup) {
  $firstClick = $false
  if ($j.slot_live -ne $true) {
    # D-064/D-067: the advisor process's OS start time bounds both the
    # first-click consumption and the raid-write scoping (review of #36).
    $advP = Get-Process -Id ([int]$j.pid) -ErrorAction SilentlyContinue
    if (-not $advP -or $advP.Name -ne "dd-advisor") { Fail "heartbeat process is not a running dd-advisor" }
    $script:procStartMs = [DateTimeOffset]::new($advP.StartTime.ToUniversalTime()).ToUnixTimeMilliseconds()
    $own = if ($script:intent -and $script:firstClickUsed) { [int64]$script:callStartMs } else { [int64]0 }
    $rec = Get-Content $f -Tail 400 | Where-Object { $_ -like '{"decision_id":*' } | Select-Object -Last 1
    $recMs = $null
    if ($rec -match '^\{"decision_id":\d+,"unix_ms":(\d+),') { $recMs = [int64]$Matches[1] }
    $why = Test-FirstClickGate (ActLines) $j (NowMs) ([int64]$script:procStartMs) $own $recMs
    if ($why) { Fail "the watched slot is not the one being played (slot_live false; first click refused: $why)" }
    $firstClick = $true
    $script:firstClickUsed = $true
    # D-081: the grant the gate just verified (Test-FirstClickGate).
    if ($j.first_click_needs_f10 -eq $true) {
      $script:f10Press = [int64]$j.f10_press_ms
      $script:f10KeyMs = $j.f10_last_key_ms
    }
  }
  # Every hero action writes the raid file: after our previous action the
  # slot must have been written again, else the game is not playing it.
  # D-067: on the first-click path only this advisor process's actions count.
  $prevDone = Get-LastDoneForRaidCheck (ActLines) $firstClick ([int64]$script:procStartMs)
  if ($prevDone -gt 0 -and ($null -eq $j.raid_mtime_ms -or [int64]$j.raid_mtime_ms -le $prevDone)) {
    # D-066 (expires 2026-12-26): ONE retry after a click the game ignored
    # (noop.ps1 lists the conditions). Granted once per call: this call's
    # own second click re-checks without asking again.
    $pts = @(, @($x, $y))
    if ($x2 -ge 0) { $pts += , @($x2, $y2) }
    $res = Resolve-NoopRetry ([bool]$script:noopRetry) $firstClick (ActLines) $j (NowMs) $pts (LatestRecord $f)
    if (-not $res.ok) { Fail "no raid write of the watched slot since our previous action (D-066 retry refused: $($res.why))" }
    $script:noopRetry = $res.granted
  }
  $script:hb = $j
  if (-not $firstClick -and ($j.agree -ne $true -or $null -eq $j.agree_age_ms -or [int64]$j.agree_age_ms -gt 10000)) { Fail "the party on screen does not match the watched slot (agree false or older than 10 s)" }
  }
  $adv = Get-Process -Id ([int]$j.pid) -ErrorAction SilentlyContinue
  if (-not $adv -or $adv.Name -ne "dd-advisor") { Fail "heartbeat process is not a running dd-advisor" }
  # Residual risk, not enforced beyond this (README): anything that can
  # write the log could forge a heartbeat. These checks only make the log
  # file fresh and its writer a dd-advisor build the agent verified against
  # the CI log (SHA-256 listed in dd-watch\verified-builds.txt).
  $hbAge = (NowMs) - [DateTimeOffset]::new((Get-Item $f).LastWriteTimeUtc).ToUnixTimeMilliseconds()
  if ($hbAge -gt 5000) { Fail "advisor log not written for $hbAge ms" }
  $img = $adv.Path
  if (-not $img -or -not $img.ToLowerInvariant().StartsWith((Join-Path $watch "bin-").ToLowerInvariant())) { Fail "dd-advisor does not run from a verified build folder under dd-watch" }
  $list = Join-Path $watch "verified-builds.txt"
  if (-not (Test-Path $list)) { Fail "no verified-builds.txt" }
  $hash = (Get-FileHash $img -Algorithm SHA256).Hash.ToLowerInvariant()
  $ok = @(Get-Content $list | ForEach-Object { $_.Trim().ToLowerInvariant() }) -contains $hash
  if (-not $ok) { Fail "the running dd-advisor is not a verified build" }
}

# The advisor's latest advised decision record (D-066 retry points), or $null.
function LatestRecord([string]$f) {
  $l = Get-Content $f -Tail 400 | Where-Object { $_ -like '{"decision_id":*' -and $_ -like '*"status":"advised"*' } | Select-Object -Last 1
  if (-not $l) { return $null }
  try { return $l | ConvertFrom-Json } catch { return $null }
}

# --- user away, pace, cap -----------------------------------------------------------
# The whole actions log (not a tail): an unreadable log refuses.
function ActLines {
  if (-not (Test-Path $actLog)) { return @() }
  try { return @(Get-Content $actLog -ErrorAction Stop) } catch { Fail "cannot read $actLog" }
}
function LastOf([string]$kinds) {
  $l = ActLines | Where-Object { $_ -match "^\d+ ($kinds)\b" } | Select-Object -Last 1
  if (-not $l) { return [int64]0 }
  return [int64]($l -split ' ')[0]
}
function LastDone { return LastOf "DONE|STEP|POPUP_DONE" }
function UserAway([int64]$ourLast) {
  $idle = [DdInput]::IdleMs()
  $lastInput = (NowMs) - $idle
  if ($idle -ge 60000) { return }
  if ($ourLast -gt 0 -and $lastInput -le $ourLast + 700) { return }
  # D-081: the user's own F10 press (the consent) is the last input.
  if ($script:f10Press -gt 0 -and (Test-F10Idle $idle (NowMs) $script:f10KeyMs)) { return }
  Fail "user input $idle ms ago that was not ours"
}
function Checks([IntPtr]$h, [bool]$first) {
  if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
  if ([DdInput]::GetForegroundWindow() -ne $h) { Fail "the game is not the foreground window (focus is never taken)" }
  Heartbeat
  $last = LastDone
  UserAway $last
  if ($first) {
    $tail = Get-Content $actLog -Tail 1 -ErrorAction SilentlyContinue
    if ($tail -match '^\d+ (INTENT|STEP|POPUP_INTENT)') { Fail "the previous action has no DONE line in $actLog (check what happened before going on)" }
    if ((NowMs) - $last -lt 5000) { Fail "previous action $((NowMs) - $last) ms ago (< 5000)" }
    $since = (NowMs) - 3 * 3600 * 1000
    $n = @(ActLines | Where-Object { $_ -match '^(\d+) (DONE|STEP|ABORTED|POPUP_DONE|POPUP_ABORTED)\b' -and [int64]$Matches[1] -ge $since }).Count
    if ($n -ge 150) { Fail "action cap reached (150 actions, steps and aborted tries in 3 h)" }
  }
}
function CheckPoint([IntPtr]$h, [int]$cx, [int]$cy) {
  if ($cx -lt 0 -or $cy -lt 0 -or $cx -ge 1280 -or $cy -ge 720) { Fail "point $cx,$cy outside the 1280x720 client" }
  $o = Origin $h
  $pt = New-Object DdInput+PT; $pt.X = $o.X + $cx; $pt.Y = $o.Y + $cy
  $w = [DdInput]::WindowFromPoint($pt)
  if ([DdInput]::GetAncestor($w, 2) -ne $h) { Fail "the window at $cx,$cy is not the game's window" }
  return $pt
}
function Click([IntPtr]$h, [int]$cx, [int]$cy) {
  $pt = CheckPoint $h $cx $cy
  [DdInput]::SetCursorPos($pt.X, $pt.Y) | Out-Null
  Start-Sleep -Milliseconds 150
  # Right before the button goes down: no STOP, still in front, still the game's window.
  if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
  if ([DdInput]::GetForegroundWindow() -ne $h) { Fail "the game lost the foreground" }
  CheckPoint $h $cx $cy | Out-Null
  # The button is always released on every exit path (finally).
  $down = $false
  try {
    [DdInput]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero); $down = $true
    Start-Sleep -Milliseconds 90
  } finally {
    if ($down) { [DdInput]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero) }
  }
}

# --- main ----------------------------------------------------------------------------
$h = Game
$t0 = (Get-Date).ToUniversalTime().ToString("HH:mm:ss.fff")
if ($a -ne "shot") {
  if ($script:popup -and ($x -ne -1 -or $y -ne -1 -or $x2 -ne -1 -or $y2 -ne -1)) { Fail "popup-dismiss takes no coordinates: its one point comes from the known button table" }
  $r = $reason.Trim()
  if ($r.Length -lt 12 -or @($r -split '\s+' | Where-Object { $_ }).Count -lt 3 -or $r -match '^(x+|test|same|ok|advice|advised|follow|auto|hud|top)\b') {
    Fail "give a meaningful reason (12+ characters, 3+ words, the agent's own judgement)"
  }
  $recent = @(Get-Content $actLog -Tail 200 -ErrorAction SilentlyContinue | Where-Object { $_ -match '^\d+ (INTENT|POPUP_INTENT) .* reason=(.*)$' } |
      ForEach-Object { if ($_ -match ' reason=(.*)$') { $Matches[1].Trim().ToLowerInvariant() } } | Select-Object -Last 10)
  if ($recent -contains $r.ToLowerInvariant()) { Fail "the same reason was used for one of the last 10 actions; give this action's own reason" }
  Checks $h $true
  $script:callStartMs = NowMs
  # slot_live, agree and the battle-state signature at send time, and
  # whether this call is a D-066 retry (noop.ps1 reads them back).
  $sig = if ($script:hb -and $script:hb.state_sig) { $script:hb.state_sig } else { "none" }
  if ($script:popup) {
    $intentLine = "POPUP_INTENT popup_since=$($script:popupSince) anchor=$($script:popupKind) x=$($script:popupPt[0]) y=$($script:popupPt[1]) f10=$($script:f10Press) label=$name reason=$($r -replace '[\r\n]', ' ')"
  } else {
  $intentLine = "INTENT $a first_click=$([bool]$script:firstClickUsed) f10=$($script:f10Press) x=$x y=$y x2=$x2 y2=$y2 slot_live=$([bool]($script:hb.slot_live -eq $true)) agree=$([bool]($script:hb.agree -eq $true)) sig=$sig retry=$([int]$script:noopRetry) label=$name reason=$($r -replace '[\r\n]', ' ')"
  }
  try { Log $intentLine }
  catch { Fail "cannot write $actLog; nothing sent" }
  $script:intent = $true
  switch ($a) {
    "popup-dismiss" {
      # Fresh heartbeat and gate right before the one click (the popup may
      # have gone), then exactly one click on the known point.
      # Any exception after POPUP_INTENT closes the log with POPUP_ABORTED.
      try {
        Checks $h $false
        Click $h ([int]$script:popupPt[0]) ([int]$script:popupPt[1])
      } catch {
        Fail "popup-dismiss: exception after POPUP_INTENT: $($_.Exception.Message)"
      }
    }
    "click" {
      Click $h $x $y
      if ($x2 -ge 0) {
        Start-Sleep -Milliseconds 350
        try { Log "STEP first click done label=$name" } catch { Fail "cannot write $actLog; second click not sent" }
        Checks $h $false
        Click $h $x2 $y2
      }
    }
  }
  try { Log ($(if ($script:popup) { "POPUP_DONE popup-dismiss" } else { "DONE $a" }) + " label=$name") } catch { "WARNING: action sent but DONE not logged; the next call refuses until the log is fixed"; exit 3 }
  $script:intent = $false
}
Start-Sleep -Milliseconds $wait
# Screenshot of the game's own client area (PrintWindow, PW_CLIENTONLY |
# PW_RENDERFULLCONTENT): never the screen, so no other window is captured.
$bmp = New-Object System.Drawing.Bitmap 1280, 720
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [DdInput]::PrintWindow($h, $hdc, 3)
$g.ReleaseHdc($hdc); $g.Dispose()
$path = Join-Path $env:TEMP ("dd_" + $name + ".png")
if ($ok) { $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png) } else { $path = "(PrintWindow failed; no screenshot)" }
$bmp.Dispose()
"action=$a utc_start=$t0 utc_shot=$((Get-Date).ToUniversalTime().ToString('HH:mm:ss.fff')) file=$path"
