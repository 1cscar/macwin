# MacWin end-to-end test: drives the engine with synthetic *physical-like* keys
# against a RichTextBox test window (never touches your own documents).
#
#   $env:MACWIN_TEST_INJECTED = "1"; Start-Process target\debug\macwin-app.exe
#   powershell -NoProfile -STA -ExecutionPolicy Bypass -File tools\e2e\run.ps1
#
# MACWIN_TEST_INJECTED=1 makes the engine treat SendInput keys like real ones.
# The test window runs from a renamed copy of powershell.exe so it is not
# classified as a terminal (terminals get Ctrl+Shift+C/V).
# -Remote: same checks with the Mac layout of a remote session (Win = Cmd, Alt =
# Option); start MacWin with MACWIN_TEST_REMOTE=1 as well (0 pins it to local).
param([switch]$Remote)
$ErrorActionPreference = "Stop"
$dir = $PSScriptRoot
$out = Join-Path $dir "out.txt"
Add-Type -AssemblyName System.Windows.Forms, UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class K {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, IN[] i, int cb);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern short GetKeyState(int vk);
  [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int vk);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  static bool Ext(ushort vk) { return vk==0x25||vk==0x26||vk==0x27||vk==0x28||vk==0x24||vk==0x23||vk==0x2E||vk==0x5B||vk==0x5C; }
  public static void Key(ushort vk, bool up) { var i = new IN[1]; i[0].type=1; i[0].ki.vk=vk; i[0].ki.flags=(up?2u:0u)|(Ext(vk)?1u:0u); SendInput(1,i,40); }
  public static void Text(string s) { foreach (char c in s) { var i = new IN[2]; i[0].type=1; i[0].ki.scan=c; i[0].ki.flags=4; i[1].type=1; i[1].ki.scan=c; i[1].ki.flags=6; SendInput(2,i,40); } }
}
'@
function Tap([int[]]$keys) { foreach ($k in $keys) { [K]::Key($k, $false); Start-Sleep -Milliseconds 15 }; [array]::Reverse($keys); foreach ($k in $keys) { [K]::Key($k, $true); Start-Sleep -Milliseconds 15 }; Start-Sleep -Milliseconds 120 }
function Text($s) { [K]::Text($s); Start-Sleep -Milliseconds 150 }
function CapsOn { Start-Sleep -Milliseconds 150; (Read-Shared (Join-Path $dir "caps.txt")).Trim() }
# The test window may be writing the file right now: share it, and retry.
function Read-Shared($path) {
  for ($i = 0; ; $i++) {
    try { $f = [IO.File]::Open($path, "Open", "Read", "ReadWrite"); try { return (New-Object IO.StreamReader($f)).ReadToEnd() } finally { $f.Dispose() } }
    catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 25 }
  }
}
function Box { Start-Sleep -Milliseconds 150; Read-Shared $out }
$ALT=0xA4; $WIN=0x5B; if ($Remote) { $ALT, $WIN = $WIN, $ALT }; $CTRL=0xA2; $SHIFT=0xA0
$results = @()
function Check($name, $got, $want) { $ok = $got -ceq $want; $script:results += [pscustomobject]@{ Test=$name; OK=$ok; Got=$got; Want=$want } }

$exe = Join-Path $dir "e2ehost.exe"
if (-not (Test-Path $exe)) { Copy-Item "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" $exe }
$host_ = Start-Process $exe -ArgumentList "-NoProfile","-STA","-WindowStyle","Hidden","-File",(Join-Path $dir "host.ps1") -PassThru
trap { Stop-Process -Id $host_.Id -ErrorAction SilentlyContinue; break }
Start-Sleep 3
$h = [K]::FindWindow([NullString]::Value, "MacWin E2E"); [K]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400
Set-Content $out ""

# Release anything left pressed by earlier runs.
foreach ($m in 0x5B,0x5C,0xA0,0xA1,0xA2,0xA3,0xA4,0xA5) { [K]::Key($m, $true) }; Start-Sleep -Milliseconds 200
if ((CapsOn) -eq 'True') { Tap @(0x14); Start-Sleep -Milliseconds 200 }
Check "caps off at start" (CapsOn) "False"
function ClearBox { Tap @($ALT, 0x41); Tap @(0x2E); Tap @($ALT, 0x41); Tap @(0x08); Start-Sleep -Milliseconds 150 }

# 1. Typing passes through; Cmd+A selects, Cmd+X cuts, Cmd+V pastes
Text "hello"; Check "typing" (Box) "hello"
Tap @($ALT, 0x41); Tap @($ALT, 0x58); Check "Cmd+A, Cmd+X" (Box) ""
Check "clipboard" ([Windows.Forms.Clipboard]::GetText()) "hello"
Tap @($ALT, 0x56); Check "Cmd+V" ((Box).TrimEnd()) "hello"
ClearBox
# 2. Cmd+Z undo / Cmd+Shift+Z redo
Text "ab"; Text "c"; Tap @($ALT, 0x5A); $u = Box; Tap @($ALT, $SHIFT, 0x5A); Check "Cmd+Z / Cmd+Shift+Z" "$u|$(Box)" "|abc"
ClearBox
# 3. Cmd+Left / Cmd+Right line start / end
Text "mid"; Tap @($ALT, 0x25); Text "["; Tap @($ALT, 0x27); Text "]"; Check "Cmd+←/→" (Box) "[mid]"
# 4. Option+Backspace deletes a word; Option+← moves by word
Text " one two"; Tap @($WIN, 0x08); Check "Option+Backspace" (Box) "[mid] one "
Tap @($WIN, 0x25); Text "^"; Check "Option+←" (Box) "[mid] ^one "
# 5. Cmd+Backspace deletes to line start
Tap @($ALT, 0x27); Tap @($ALT, 0x08); Check "Cmd+Backspace" (Box) ""
# 6. Option+letter types Mac symbols; Option+Shift+A = Å
Tap @($WIN, 0x43); Tap @($WIN, 0x32); Tap @($WIN, $SHIFT, 0x41); Check "Option symbols" (Box) "ç™Å"
# 7. Physical Ctrl+A / Ctrl+E (Emacs line start / end)
Tap @($CTRL, 0x41); Text "<"; Tap @($CTRL, 0x45); Text ">"; Check "Ctrl+A / Ctrl+E" (Box) "<ç™Å>"
# 8. Lone Cmd tap does nothing
Tap @($ALT); Text "x"; Check "lone Cmd tap" (Box) "<ç™Å>x"
ClearBox
# 9. Caps Lock tap: OSD appears right away, language flips; caps stays off
$osd = [K]::FindWindow("MacWinOsd", [NullString]::Value)
$sw = [Diagnostics.Stopwatch]::StartNew()
[K]::Key(0x14, $false)
while (-not [K]::IsWindowVisible($osd) -and $sw.ElapsedMilliseconds -lt 1000) { Start-Sleep -Milliseconds 2 }
$osdMs = $sw.ElapsedMilliseconds
[K]::Key(0x14, $true); Start-Sleep -Milliseconds 200
Check "Caps tap → OSD (ms)" ([string]([K]::IsWindowVisible($osd) -and $osdMs -lt 150)) "True"
Check "Caps tap keeps caps off" (CapsOn) "False"
# 10. Caps long press → Caps Lock on; tap again → off
[K]::Key(0x14, $false); Start-Sleep -Milliseconds 500; [K]::Key(0x14, $true); Start-Sleep -Milliseconds 200
Check "Caps hold → caps on" (CapsOn) "True"
Tap @(0x14); Check "Caps tap → caps off" (CapsOn) "False"
# put the language back (we toggled it twice net: tap, hold(toggle+revert) → one flip)
Tap @($CTRL, 0x20); Start-Sleep -Milliseconds 300

# 10b. Cmd+Tab switches to another window
Tap @($ALT, 0x09); Start-Sleep -Milliseconds 500
Check "Cmd+Tab switches window" ([string]([K]::GetForegroundWindow() -ne $h)) "True"
[K]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400

# 11. Cmd+Shift+4 → Windows' snipping overlay; Space → window mode; Esc closes
$A = [System.Windows.Automation.AutomationElement]
Tap @($ALT, $SHIFT, 0x34)
$deadline = (Get-Date).AddSeconds(3); $overlay = $null
while (-not $overlay -and (Get-Date) -lt $deadline) {
  $overlay = $A::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition($A::ClassNameProperty, "XamlWindow")))
  Start-Sleep -Milliseconds 50
}
function Mode { $c = $overlay.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition($A::AutomationIdProperty, "SnippingModeComboBox"))); ($c.GetCurrentPattern([System.Windows.Automation.SelectionPattern]::Pattern).Current.GetSelection() | ForEach-Object { $_.Current.Name }) }
Tap @(0x20); Start-Sleep -Milliseconds 600
Check "Cmd+Shift+4 + Space at once → window" ([string]($overlay -ne $null) + "/" + (Mode)) "True/視窗"
Tap @(0x20); Start-Sleep -Milliseconds 400
Check "Space again → rectangle" (Mode) "矩形"
Tap @(0x1B); Start-Sleep -Milliseconds 500

# 12. Remote session: Ctrl+Shift+4 as well (a Mac keeps Cmd+Shift+4 for itself)
if ($Remote) {
  [K]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400
  Tap @($CTRL, $SHIFT, 0x34)
  $deadline = (Get-Date).AddSeconds(3); $overlay = $null
  while (-not $overlay -and (Get-Date) -lt $deadline) {
    $overlay = $A::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition($A::ClassNameProperty, "XamlWindow")))
    Start-Sleep -Milliseconds 50
  }
  Check "remote Ctrl+Shift+4 → overlay" ([string]($overlay -ne $null)) "True"
  Start-Sleep -Milliseconds 600; Tap @(0x1B); Start-Sleep -Milliseconds 500
}

Stop-Process -Id $host_.Id -ErrorAction SilentlyContinue
Check "no stuck modifiers" ([string](@(0x5B,0x12,0x11,0x10) | Where-Object { [K]::GetAsyncKeyState($_) -lt 0 }).Count) "0"
$results | ForEach-Object { "{0,-36} {1,-5} got=[{2}] want=[{3}]" -f $_.Test, $_.OK, ($_.Got -replace "`n","\n"), $_.Want }
"PASSED $(($results | Where-Object OK).Count) / $($results.Count)"


