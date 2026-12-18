# Test target: a RichTextBox whose text is mirrored to out.txt.
Add-Type -AssemblyName System.Windows.Forms
$out = Join-Path $PSScriptRoot "out.txt"
$f = New-Object Windows.Forms.Form
$f.Text = "MacWin E2E"; $f.Width = 600; $f.Height = 300; $f.StartPosition = "CenterScreen"; $f.TopMost = $true
$t = New-Object Windows.Forms.RichTextBox; $t.Dock = "Fill"; $t.Font = New-Object Drawing.Font("Segoe UI", 14)
$f.Controls.Add($t)
$timer = New-Object Windows.Forms.Timer; $timer.Interval = 50
$caps = Join-Path $PSScriptRoot "caps.txt"
$timer.Add_Tick({ [IO.File]::WriteAllText($out, $t.Text); [IO.File]::WriteAllText($caps, [string][Windows.Forms.Control]::IsKeyLocked([Windows.Forms.Keys]::CapsLock)) })
$timer.Start()
$f.Add_Shown({ $f.Activate(); $t.Focus() })
[Windows.Forms.Application]::Run($f)
