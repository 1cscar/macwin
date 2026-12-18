# Screenshot end-to-end test (needs MacWin running with MACWIN_TEST_INJECTED=1).
# Takes real screenshots of your screen and leaves them on the Desktop:
# delete the "截圖 …" files afterwards.
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class S {
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(int f, int x, int y, int d, int e);
  [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
}
'@
function Tap([int[]]$keys) { foreach ($k in $keys) { [S]::keybd_event($k,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 20 }; [array]::Reverse($keys); foreach ($k in $keys) { [S]::keybd_event($k,0,2,[UIntPtr]::Zero); Start-Sleep -Milliseconds 20 } }
function Drag { [S]::SetCursorPos(500,300) | Out-Null; Start-Sleep -Milliseconds 100; [S]::mouse_event(2,0,0,0,0); for ($i=1; $i -le 20; $i++) { [S]::SetCursorPos(500+$i*15, 300+$i*10) | Out-Null; Start-Sleep -Milliseconds 15 }; [S]::mouse_event(4,0,0,0,0) }
$desk = [Environment]::GetFolderPath('Desktop')
$shotDir = [Environment]::ExpandEnvironmentVariables((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders').'{B7BEDE81-DF94-4682-A7D8-57A52620B86F}')
function Snap { @{ desk = @(Get-ChildItem $desk -File -Filter "截圖*" | ForEach-Object Name); shots = @(Get-ChildItem $shotDir -File | ForEach-Object Name) } }
function ShowDiff($a, $b) { "desktop+[" + (($b.desk | Where-Object { $a.desk -notcontains $_ }) -join ", ") + "] screenshots+[" + (($b.shots | Where-Object { $a.shots -notcontains $_ }) -join ", ") + "]" }
$ALT=0xA4; $SHIFT=0xA0; $CTRL=0xA2
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class FW { [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); }
"@
$dir = Split-Path $MyInvocation.MyCommand.Path
$exe = Join-Path $dir "e2ehost.exe"
if (-not (Test-Path $exe)) { Copy-Item "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" $exe }
$hostp = Start-Process $exe -ArgumentList "-NoProfile","-STA","-WindowStyle","Hidden","-File",(Join-Path $dir "host.ps1") -PassThru; Start-Sleep 3
function Focus { [FW]::SetForegroundWindow([FW]::FindWindow([NullString]::Value, "MacWin E2E")) | Out-Null; Start-Sleep -Milliseconds 300 }

Focus; $a = Snap; $sw=[Diagnostics.Stopwatch]::StartNew(); Tap @($ALT, $SHIFT, 0x33); while ((Snap).desk.Count -eq $a.desk.Count -and $sw.ElapsedMilliseconds -lt 8000) { Start-Sleep -Milliseconds 50 }; "Cmd+Shift+3 ($($sw.ElapsedMilliseconds) ms) → " + (ShowDiff $a (Snap))
Focus; $a = Snap; Tap @($ALT, $SHIFT, 0x34); Start-Sleep 2; Drag; Start-Sleep 5; "Cmd+Shift+4 drag   → " + (ShowDiff $a (Snap))
Focus; $a = Snap; Tap @($ALT, $SHIFT, 0x34); Start-Sleep 2; Tap @(0x1B); Start-Sleep 4; "Cmd+Shift+4 Esc    → " + (ShowDiff $a (Snap))
Focus; $a = Snap; $seq = [S]::GetClipboardSequenceNumber(); Tap @($CTRL, $ALT, $SHIFT, 0x34); Start-Sleep 2; Drag; Start-Sleep 5
"Ctrl+Cmd+Shift+4   → " + (ShowDiff $a (Snap)) + " clipboard changed=" + ([S]::GetClipboardSequenceNumber() -ne $seq) + " image=" + [Windows.Forms.Clipboard]::ContainsImage()


Stop-Process -Id $hostp.Id

