param(
  [Parameter(Mandatory=$true)][string]$ProcessName,
  [int]$MonitorIndex = 1,
  [int]$Width = 1600,
  [int]$Height = 900,
  [switch]$Maximize
)
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinMove {
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
}
"@
$screens = [System.Windows.Forms.Screen]::AllScreens
if ($MonitorIndex -ge $screens.Count) { Write-Output "monitor $MonitorIndex not found"; exit 1 }
$b = $screens[$MonitorIndex].Bounds
$procs = Get-Process $ProcessName -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 }
if (-not $procs) { Write-Output "no window for process $ProcessName"; exit 1 }
foreach ($p in $procs) {
  $h = $p.MainWindowHandle
  if ($Maximize) {
    [WinMove]::ShowWindow($h, 3) | Out-Null
    [WinMove]::SetWindowPos($h, [IntPtr]::Zero, $b.X, $b.Y, $b.Width, $b.Height, 0x0044) | Out-Null
  } else {
    $x = $b.X + [int](($b.Width - $Width) / 2)
    $y = $b.Y + [int](($b.Height - $Height) / 2)
    [WinMove]::ShowWindow($h, 9) | Out-Null
    [WinMove]::SetWindowPos($h, [IntPtr]::Zero, $x, $y, $Width, $Height, 0x0044) | Out-Null
  }
  [WinMove]::SetForegroundWindow($h) | Out-Null
  Write-Output ("moved " + $p.ProcessName + " (" + $p.Id + ") to monitor " + $MonitorIndex + " at " + $b.X + "," + $b.Y)
}
