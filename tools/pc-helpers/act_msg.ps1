# EXPERIMENT (D-063): one click on Darkest Dungeon per call, sent as window
# messages (PostMessage WM_MOUSEMOVE / WM_LBUTTONDOWN / WM_LBUTTONUP) to the
# verified game window, so the user can keep using the PC (the game in the
# background or on another virtual desktop). No keyboard messages, no
# injected input of any other kind, no cursor movement, no focus change.
# This is the ONLY place allowed to call PostMessage.
#
# Gates, unchanged from act2.ps1 (right before each message):
#  * STOP file %USERPROFILE%\dd-watch\STOP; a meaningful reason, not a
#    repeat of the last 10; 5 s spacing; 150 actions in 3 h; logging before
#    and after (nothing sent if the log cannot be written; an open action
#    blocks the next call);
#  * exactly one Darkest process whose image is the detected install's
#    _windows\win64\Darkest.exe, 1280x720 client, the target hwnd is that
#    process's verified main window (owner pid and class re-checked);
#  * a battle played in the watched spare slot: the advisor heartbeat
#    (<= 5 s, profile != 0, screen combat, slot_live, agree within 10 s, a
#    raid write after our previous action, a running dd-advisor whose image
#    is a verified build and whose log was written within 5 s). D-064 (until
#    2026-12-26): only the first action of the advisor run's first battle
#    may use first_click_ok in place of slot_live and agree (see act2.ps1). With the
#    game in the background the advisor needs --capture-in-background,
#    otherwise the heartbeat has no screen and every click is refused.
# Changed for this experiment (D-063): no "game in front" and no "window
# under the point" (there is no cursor; the messages go to the game window
# only). The user-idle rule applies only while the game is in front.
param(
  [ValidateSet("click", "shot")][string]$a = "shot",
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
public class DdMsg {
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
 [DllImport("kernel32.dll")] static extern uint GetTickCount();
 [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb; public uint t; }
 // Milliseconds since the last input (unsigned, wrap-safe); -1 if unknown.
 public static long IdleMs() { var l = new LII(); l.cb = 8; if (!GetLastInputInfo(ref l)) { return -1; } unchecked { return (long)(uint)(GetTickCount() - l.t); } }
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
 public struct RECT { public int L, T, R, B; }
 public struct PT { public int X, Y; }
}
"@
[DdMsg]::SetProcessDPIAware() | Out-Null
$watch = Join-Path $env:USERPROFILE "dd-watch"
$actLog = Join-Path $watch "actions.log"
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "firstclick.ps1")
$script:procStartMs = [int64]0
# D-081: the F10 press this call acts on (0 = none) and the advisor's last F10 key time.
$script:f10Press = [int64]0
$script:f10KeyMs = $null
function NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
$script:intent = $false
function Fail($why) {
  # An action stopped after its INTENT line is closed in the log, so the
  # log never shows an open action that was not sent.
  if ($script:intent) { try { Log "ABORTED $why" } catch { } }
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
  $r = New-Object DdMsg+RECT; [DdMsg]::GetClientRect($h, [ref]$r) | Out-Null
  if ($r.R -ne 1280 -or $r.B -ne 720) { Fail "client area is $($r.R)x$($r.B), need 1280x720" }
  VerifyTarget $h $p.Id
  return $h
}
# The target is the verified game window: owned by the verified process, and
# the game's SDL window class.
function VerifyTarget([IntPtr]$h, [int]$gamePid) {
  $owner = [uint32]0
  [DdMsg]::GetWindowThreadProcessId($h, [ref]$owner) | Out-Null
  if ([int]$owner -ne $gamePid) { Fail "the target window does not belong to the verified Darkest process" }
  $cls = New-Object System.Text.StringBuilder 64
  [DdMsg]::GetClassName($h, $cls, 64) | Out-Null
  if ($cls.ToString() -ne "SDL_app") { Fail "the target window class is '$cls', not the game's SDL_app" }
}

# --- live session on a spare slot --------------------------------------------------
function Heartbeat {
  $f = Join-Path (Join-Path $watch $log) "advice.jsonl"
  if (-not (Test-Path $f)) { Fail "no advisor log at $f" }
  $hb = Get-Content $f -Tail 200 | Where-Object { $_ -like '*"kind":"heartbeat"*' } | Select-Object -Last 1
  if (-not $hb) { Fail "no advisor heartbeat (is dd-advisor running on the spare slot?)" }
  $j = $hb | ConvertFrom-Json
  $age = (NowMs) - [int64]$j.unix_ms
  if ($age -gt 5000) { Fail "advisor heartbeat is $age ms old" }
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
  if ($j.screen -ne "combat") { Fail "screen is '$($j.screen)': input only in a battle" }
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
    Fail "no raid write of the watched slot since our previous action"
  }
  if (-not $firstClick -and ($j.agree -ne $true -or $null -eq $j.agree_age_ms -or [int64]$j.agree_age_ms -gt 10000)) { Fail "the party on screen does not match the watched slot (agree false or older than 10 s)" }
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
# The act2.ps1 idle rule applies whenever the game IS in front (the user may
# be playing it): refuse unless the user has been idle 60 s or the last input
# was ours. With the game in the background the user's own activity does not
# block (D-063: the user keeps using the PC).
function UserAwayIfGameInFront([IntPtr]$h, [int64]$ourLast) {
  if ([DdMsg]::GetForegroundWindow() -ne $h) { return }
  $idle = [DdMsg]::IdleMs()
  if ($idle -lt 0) { Fail "cannot read the last input time (GetLastInputInfo failed)" }
  if ($idle -ge 60000) { return }
  $lastInput = (NowMs) - $idle
  if ($ourLast -gt 0 -and $lastInput -le $ourLast + 700) { return }
  # D-081: the user's own F10 press (the consent) is the last input.
  if ($script:f10Press -gt 0 -and (Test-F10Idle $idle (NowMs) $script:f10KeyMs)) { return }
  Fail "the game is in front and the user's input was $idle ms ago"
}
function Checks([IntPtr]$h, [bool]$first) {
  if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
  Heartbeat
  $last = LastDone
  UserAwayIfGameInFront $h $last
  if ($first) {
    $tail = Get-Content $actLog -Tail 1 -ErrorAction SilentlyContinue
    if ($tail -match '^\d+ (INTENT|STEP|POPUP_INTENT)') { Fail "the previous action has no DONE line in $actLog (check what happened before going on)" }
    if ((NowMs) - $last -lt 5000) { Fail "previous action $((NowMs) - $last) ms ago (< 5000)" }
    $since = (NowMs) - 3 * 3600 * 1000
    $n = @(ActLines | Where-Object { $_ -match '^(\d+) (DONE|STEP|ABORTED|POPUP_DONE|POPUP_ABORTED)\b' -and [int64]$Matches[1] -ge $since }).Count
    if ($n -ge 150) { Fail "action cap reached (150 actions, steps and aborted tries in 3 h)" }
  }
}
function CheckPoint([int]$cx, [int]$cy) {
  if ($cx -lt 0 -or $cy -lt 0 -or $cx -ge 1280 -or $cy -ge 720) { Fail "point $cx,$cy outside the 1280x720 client" }
}
# Right before EACH message: no STOP, still exactly one verified game window.
function PreSend([IntPtr]$h) {
  if (Test-Path (Join-Path $watch "STOP")) { return "STOP file present" }
  $procs = @(Get-Process -Name Darkest -ErrorAction SilentlyContinue)
  if ($procs.Count -ne 1 -or $procs[0].MainWindowHandle -ne $h) { return "the game window changed" }
  VerifyTarget $h $procs[0].Id
  return $null
}
function Click([IntPtr]$h, [int]$cx, [int]$cy) {
  CheckPoint $cx $cy
  # lParam = client y << 16 | client x; wParam MK_LBUTTON while down.
  $lp = [IntPtr](($cy -shl 16) -bor $cx)
  $why = PreSend $h; if ($why) { Fail $why }
  [DdMsg]::PostMessage($h, 0x0200, [IntPtr]::Zero, $lp) | Out-Null   # WM_MOUSEMOVE
  Start-Sleep -Milliseconds 60
  $why = PreSend $h; if ($why) { Fail $why }
  $down = $false
  $stopped = $null
  try {
    [DdMsg]::PostMessage($h, 0x0201, [IntPtr]1, $lp) | Out-Null      # WM_LBUTTONDOWN
    $down = $true
    Start-Sleep -Milliseconds 90
    $stopped = PreSend $h
  }
  finally {
    # A button that went down always goes up (also on STOP or an error),
    # unless the window is no longer the verified game window.
    if ($down) {
      $procs = @(Get-Process -Name Darkest -ErrorAction SilentlyContinue)
      if ($procs.Count -eq 1 -and $procs[0].MainWindowHandle -eq $h) {
        [DdMsg]::PostMessage($h, 0x0202, [IntPtr]::Zero, $lp) | Out-Null   # WM_LBUTTONUP
      }
    }
  }
  if ($stopped) { Fail "button released early: $stopped" }
}

# --- main ----------------------------------------------------------------------------
$h = Game
$t0 = (Get-Date).ToUniversalTime().ToString("HH:mm:ss.fff")
if ($a -ne "shot") {
  $r = $reason.Trim()
  if ($r.Length -lt 12 -or @($r -split '\s+' | Where-Object { $_ }).Count -lt 3 -or $r -match '^(x+|test|same|ok|advice|advised|follow|auto|hud|top)\b') {
    Fail "give a meaningful reason (12+ characters, 3+ words, the agent's own judgement)"
  }
  $recent = @(Get-Content $actLog -Tail 200 -ErrorAction SilentlyContinue | Where-Object { $_ -match '^\d+ (INTENT|POPUP_INTENT) .* reason=(.*)$' } |
      ForEach-Object { if ($_ -match ' reason=(.*)$') { $Matches[1].Trim().ToLowerInvariant() } } | Select-Object -Last 10)
  if ($recent -contains $r.ToLowerInvariant()) { Fail "the same reason was used for one of the last 10 actions; give this action's own reason" }
  if ($a -eq "click") {
    CheckPoint $x $y
    if ($x2 -ge 0 -or $y2 -ge 0) { CheckPoint $x2 $y2 }
  }
  Checks $h $true
  $script:callStartMs = NowMs
  try { Log "INTENT msg_$a first_click=$([bool]$script:firstClickUsed) f10=$($script:f10Press) x=$x y=$y x2=$x2 y2=$y2 label=$name reason=$($r -replace '[\r\n]', ' ')" }
  catch { Fail "cannot write $actLog; nothing sent" }
  $script:intent = $true
  switch ($a) {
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
  try { Log "DONE msg_$a label=$name" } catch { "WARNING: action sent but DONE not logged; the next call refuses until the log is fixed"; exit 3 }
  $script:intent = $false
}
Start-Sleep -Milliseconds $wait
# Screenshot of the game's own client area (PrintWindow, PW_CLIENTONLY |
# PW_RENDERFULLCONTENT): never the screen, so no other window is captured.
$bmp = New-Object System.Drawing.Bitmap 1280, 720
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [DdMsg]::PrintWindow($h, $hdc, 3)
$g.ReleaseHdc($hdc); $g.Dispose()
$path = Join-Path $env:TEMP ("dd_" + $name + ".png")
if ($ok) { $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png) } else { $path = "(PrintWindow failed; no screenshot)" }
$bmp.Dispose()
"action=$a utc_start=$t0 utc_shot=$((Get-Date).ToUniversalTime().ToString('HH:mm:ss.fff')) file=$path"
