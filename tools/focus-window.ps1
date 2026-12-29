param(
  [Parameter(Mandatory=$true)][string]$ProcessName,
  [switch]$VerifyOnly
)
if (-not $env:WATERWOLF_ALLOW_SYNTHETIC_INPUT) {
  Write-Output "disabled: synthetic keyboard/mouse input is off. Set WATERWOLF_ALLOW_SYNTHETIC_INPUT=1 only with explicit user consent."
  exit 4
}
# Bring a process' main window to the foreground reliably on Windows.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinFocus {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
}
"@
$p = Get-Process $ProcessName -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no window for process $ProcessName"; exit 1 }
$hwnd = $p.MainWindowHandle

if ($VerifyOnly) {
  $fg = [WinFocus]::GetForegroundWindow()
  Write-Output ("foreground is " + $fg + " target " + $hwnd + " match=" + ($fg -eq $hwnd))
  exit 0
}

# 1. Classic Alt-key unlock so SetForegroundWindow is allowed.
[WinFocus]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
[WinFocus]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 50

# 2. Attach to the current foreground thread, bring our window to top, set foreground.
$fg = [WinFocus]::GetForegroundWindow()
$fgPid = 0
$fgThread = [WinFocus]::GetWindowThreadProcessId($fg, [ref]$fgPid)
$curThread = [WinFocus]::GetCurrentThreadId()
[WinFocus]::AttachThreadInput($curThread, $fgThread, $true) | Out-Null
if ([WinFocus]::IsIconic($hwnd)) { [WinFocus]::ShowWindow($hwnd, 9) | Out-Null }  # SW_RESTORE only if minimized
[WinFocus]::BringWindowToTop($hwnd) | Out-Null
[WinFocus]::SetForegroundWindow($hwnd) | Out-Null
[WinFocus]::AttachThreadInput($curThread, $fgThread, $false) | Out-Null
Start-Sleep -Milliseconds 150

$now = [WinFocus]::GetForegroundWindow()
if ($now -ne $hwnd) {
  # Fallback: minimize + restore grants foreground rights to the restored window.
  # (Do not use this on a maximized window: SW_RESTORE would un-maximize it.)
  [WinFocus]::ShowWindow($hwnd, 6) | Out-Null
  Start-Sleep -Milliseconds 120
  [WinFocus]::ShowWindow($hwnd, 9) | Out-Null
  Start-Sleep -Milliseconds 200
  [WinFocus]::SetForegroundWindow($hwnd) | Out-Null
  Start-Sleep -Milliseconds 100
  $now = [WinFocus]::GetForegroundWindow()
}
Write-Output ("focus " + $p.ProcessName + " (" + $p.Id + ") hwnd=" + $hwnd + " foreground=" + $now + " ok=" + ($now -eq $hwnd))
if ($now -ne $hwnd) { exit 2 }
