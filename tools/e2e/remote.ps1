# Screenshots and recording as a browser-based remote tool triggers them: untagged
# scan-code SendInput, against a running MacWin (no test variables needed, but a
# program from `remote_apps`, e.g. TailRemote.exe, must be running).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\e2e\remote.ps1 [-Record] [-Keep]
#
# Files it creates on the Desktop are removed again unless -Keep. -Record needs a
# MacWin that is not elevated (Windows blocks clicks into elevated windows).
param([switch]$Record, [switch]$Keep, [string]$Folder = [Environment]::GetFolderPath("Desktop"))
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class R {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; [FieldOffset(8)] public MI mi; }
  [StructLayout(LayoutKind.Sequential)] public struct RC { public int l, t, r, b; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, IN[] i, int cb);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RC r);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  public static uint FrontPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  public static void Key(ushort scan, bool ext, bool up) { var i = new IN[1]; i[0].type=1; i[0].ki.scan=scan; i[0].ki.flags=8u|(up?2u:0u)|(ext?1u:0u); SendInput(1,i,40); }
  public static void Mouse(int x, int y, uint f) { var i = new IN[1]; i[0].mi.dx=(int)((x*65535L)/(GetSystemMetrics(0)-1)); i[0].mi.dy=(int)((y*65535L)/(GetSystemMetrics(1)-1)); i[0].mi.flags=0x8001u|f; SendInput(1,i,40); }
  public static IntPtr Overlay() { IntPtr h=IntPtr.Zero; while ((h=FindWindowEx(IntPtr.Zero,h,"XamlWindow",null))!=IntPtr.Zero) { RC r; GetWindowRect(h,out r); if (IsWindowVisible(h)&&r.r-r.l>=400) return h; } return IntPtr.Zero; }
}
'@
[void][R]::SetProcessDPIAware()
$CTRL = 0x1D, $false; $SHIFT = 0x2A, $false; $WIN = 0x5B, $true
$results = @()
function Check($n, $ok, $info = "") { $script:results += [bool]$ok; "{0,-44} {1} {2}" -f $n, $(if ($ok) { "ok  " } else { "FAIL" }), $info }
function Wait-For([scriptblock]$f, $sec = 5) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $sec) { $x = & $f; if ($x) { return $x }; Start-Sleep -Milliseconds 40 } }
function Chord($mods, $scan) { foreach ($m in $mods) { [R]::Key($m[0], $m[1], $false); Start-Sleep -Milliseconds 40 }; [R]::Key($scan, $false, $false); Start-Sleep -Milliseconds 90; [R]::Key($scan, $false, $true); foreach ($m in $mods) { Start-Sleep -Milliseconds 30; [R]::Key($m[0], $m[1], $true) } }
function Click($x, $y) { [R]::Mouse($x, $y, 0); Start-Sleep -Milliseconds 120; [R]::Mouse($x, $y, 2); Start-Sleep -Milliseconds 80; [R]::Mouse($x, $y, 4) }
function Files($ext) { @(Get-ChildItem $Folder -Filter "*.$ext" | ForEach-Object FullName) }
function New-File($before, $ext, $sec = 8) { Wait-For { Files $ext | Where-Object { $_ -notin $before } | Select-Object -First 1 } $sec }
function Forget($f) { if ($f -and -not $Keep) { Remove-Item -LiteralPath $f } }
function Esc { [R]::Key(1, $false, $false); [R]::Key(1, $false, $true) }

# An ordinary window in front: while an elevated one is, Windows hides keys from
# programs that are not elevated.
$exe = Join-Path $PSScriptRoot "e2ehost.exe"
if (-not (Test-Path $exe)) { Copy-Item "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" $exe }
$host_ = Start-Process $exe -ArgumentList "-NoProfile", "-STA", "-WindowStyle", "Hidden", "-File", (Join-Path $PSScriptRoot "host.ps1") -PassThru
trap { Stop-Process -Id $host_.Id -ErrorAction SilentlyContinue; break }
$hw = Wait-For { $h = [R]::FindWindow([NullString]::Value, "MacWin E2E"); if ($h -ne [IntPtr]::Zero) { $h } } 15
function Front {
  $ok = Wait-For { if ([R]::FrontPid() -eq $host_.Id) { return $true }; [R]::Key(0x77, $false, $false); [R]::Key(0x77, $false, $true); [void][R]::SetForegroundWindow($hw); Start-Sleep -Milliseconds 100 } 5
  if (-not $ok) { "!! in front: $((Get-Process -Id ([R]::FrontPid())).Name)" }
}

foreach ($c in @(@{ n = "Ctrl+Shift+4"; m = $CTRL, $SHIFT }, @{ n = "Cmd+Shift+4"; m = $WIN, $SHIFT })) {
  $before = Files "png"
  Front
  Chord $c.m 0x05
  $o = Wait-For { $h = [R]::Overlay(); if ($h -ne [IntPtr]::Zero) { $h } } 4
  Check "$($c.n): selection overlay" $o
  if ($o) {
    Start-Sleep -Milliseconds 700
    [R]::Mouse(500, 400, 0); Start-Sleep -Milliseconds 100; [R]::Mouse(500, 400, 2)
    foreach ($i in 1..10) { [R]::Mouse(500 + 30 * $i, 400 + 20 * $i, 0); Start-Sleep -Milliseconds 25 }
    [R]::Mouse(800, 600, 4)
    $f = New-File $before "png"
    Check "$($c.n): file on the Desktop" $f $(if ($f) { Split-Path $f -Leaf })
    Forget $f
    if ([R]::Overlay() -ne [IntPtr]::Zero) { Esc }
    [void](Wait-For { [R]::Overlay() -eq [IntPtr]::Zero } 3)
  }
}
$before = Files "png"
Front
Chord @($CTRL, $SHIFT) 0x04
$f = New-File $before "png"
Check "Ctrl+Shift+3: file on the Desktop" $f $(if ($f) { Split-Path $f -Leaf })
Forget $f

function Win($title) { $h = [R]::FindWindow([NullString]::Value, $title); if ($h -ne [IntPtr]::Zero -and [R]::IsWindowVisible($h)) { $h } }
$BAR = "MacWin 截圖與錄影"; $PILL = "MacWin 錄影中"
Front
Chord @($CTRL, $SHIFT) 0x06
$bar = Wait-For { Win $BAR } 6
Check "Ctrl+Shift+5: toolbar" $bar
if ($bar -and $Record) {
  $before = Files "mp4"
  Start-Sleep -Milliseconds 900 # its page loads
  $r = New-Object R+RC; [void][R]::GetWindowRect($bar, [ref]$r)
  $k = ($r.r - $r.l) / 566.0
  Click ([int]($r.l + 280 * $k)) ([int](($r.t + $r.b) / 2)) # 錄製螢幕
  $pill = Wait-For { Win $PILL } 8
  Check "record button starts recording" $pill
  Start-Sleep -Seconds 3 # something to record
  Front
  Chord @($CTRL, $SHIFT) 0x06
  $f = New-File $before "mp4" 12
  Check "Ctrl+Shift+5 again: stopped, file saved" $f $(if ($f) { "$(Split-Path $f -Leaf) $((Get-Item -LiteralPath $f).Length) bytes" })
  [void](Wait-For { -not (Win $PILL) } 5)
  Forget $f
} elseif ($bar) {
  Chord @($CTRL, $SHIFT) 0x06
  Check "Ctrl+Shift+5 again: toolbar closes" (Wait-For { -not (Win $BAR) } 4)
}
Stop-Process -Id $host_.Id -ErrorAction SilentlyContinue
"PASSED $(@($results | Where-Object { $_ }).Count) / $($results.Count)"
