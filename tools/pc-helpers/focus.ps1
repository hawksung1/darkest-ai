# The ONLY place that brings Darkest Dungeon to the front (D-062). No key or
# mouse input of any kind; it never moves or resizes the window. It only
# restores the game window if minimized (ShowWindow SW_RESTORE) and asks
# Windows to make it the foreground window (SetForegroundWindow).
#
# Preconditions, checked right before the calls:
#  * no STOP file (%USERPROFILE%\dd-watch\STOP);
#  * exactly one Darkest process whose image is the detected Steam install's
#    steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe;
#  * the user has been idle for at least 120 s (no keyboard/mouse input);
#  * at most once per 10 minutes (from the actions log);
#  * a meaningful reason (12+ characters, 3+ words), logged before the call;
#    if the log cannot be written, nothing is done.
# Windows may refuse a foreground change requested by a background process
# (foreground lock); the result is reported and logged, never forced.
# act2.ps1 is unchanged: it still refuses input unless the game is in front.
param([string]$reason = "")
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Runtime.InteropServices;
public class DdFocus {
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
 [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
 [DllImport("kernel32.dll")] static extern uint GetTickCount();
 [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb; public uint t; }
 // Milliseconds since the last input, unsigned 32-bit (safe across wrap);
 // -1 when Windows cannot tell (the caller then refuses: fail closed).
 public static long IdleMs() { var l = new LII(); l.cb = 8; if (!GetLastInputInfo(ref l)) { return -1; } unchecked { return (long)(uint)(GetTickCount() - l.t); } }
}
"@
$watch = Join-Path $env:USERPROFILE "dd-watch"
$actLog = Join-Path $watch "actions.log"
function NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function Fail($why) { "ABORT: $why"; exit 2 }
function Log($m) { Add-Content -Path $actLog -Value ("{0} {1}" -f (NowMs), $m) -ErrorAction Stop }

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

$r = $reason.Trim()
if ($r.Length -lt 12 -or @($r -split '\s+' | Where-Object { $_ }).Count -lt 3) { Fail "give a meaningful reason (12+ characters, 3+ words)" }
if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
$exe = ExpectedGameExe
if (-not $exe) { Fail "Darkest Dungeon install not found in the Steam libraries (or found twice)" }
$procs = @(Get-Process -Name Darkest -ErrorAction SilentlyContinue)
if ($procs.Count -ne 1) { Fail "expected exactly one Darkest process, found $($procs.Count)" }
if (-not $procs[0].Path -or $procs[0].Path.ToLowerInvariant() -ne $exe) { Fail "Darkest process image is not the detected install" }
$h = $procs[0].MainWindowHandle
if ($h -eq [IntPtr]::Zero) { Fail "the game has no main window" }
if ([DdFocus]::GetForegroundWindow() -eq $h) { "already in front; nothing done"; exit 0 }
function CheckIdle {
  $idle = [DdFocus]::IdleMs()
  if ($idle -lt 0) { Fail "cannot read the last input time (GetLastInputInfo failed)" }
  if ($idle -lt 120000) { Fail "user input $idle ms ago (need 120 s idle)" }
}
CheckIdle
# The 10-minute limit uses a dedicated state file (time of the last use),
# not a tail of the actions log; an unreadable state file refuses.
$state = Join-Path $watch "focus.last"
if (Test-Path $state) {
  $lastUse = 0L
  if (-not [int64]::TryParse((Get-Content $state -Raw -ErrorAction SilentlyContinue).Trim(), [ref]$lastUse)) { Fail "cannot read $state" }
  if ((NowMs) - $lastUse -lt 600000) { Fail "focus was used less than 10 minutes ago" }
}
try {
  Set-Content -Path $state -Value (NowMs) -ErrorAction Stop
  Log "FOCUS reason=$($r -replace '[\r\n]', ' ')"
} catch { Fail "cannot write $state or $actLog; nothing done" }
# SW_RESTORE (9) only when minimized: restores the previous size/position.
if ([DdFocus]::IsIconic($h)) {
  if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
  CheckIdle
  [DdFocus]::ShowWindow($h, 9) | Out-Null; Start-Sleep -Milliseconds 400
}
# Right before the call: STOP and the idle gate again.
if (Test-Path (Join-Path $watch "STOP")) { Fail "STOP file present" }
CheckIdle
[DdFocus]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 300
$ok = [DdFocus]::GetForegroundWindow() -eq $h
try { Log "FOCUS_RESULT in_front=$ok" } catch { }
"in_front=$ok"
if (-not $ok) { exit 3 }
