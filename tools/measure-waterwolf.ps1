param(
  [string]$Exe = "C:\Users\degradant\Downloads\wolfity\servo\target\release\waterwolf.exe",
  [string]$Url = "",
  [int]$Monitor = 2,
  [int]$SettleSeconds = 8,
  [string]$OutJson = "C:\Users\degradant\Documents\wolfity\benchmarks\baseline-waterwolf.json",
  [switch]$KeepOpen
)
# Measures time from process start until the real Waterwolf window (the one
# titled "... Waterwolf") becomes visible, plus WorkingSet / Private bytes after
# $SettleSeconds. The window opens on $Monitor (default 2) so the measurement
# never covers the primary display.
$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class WolfWin {
  public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
  public static bool HasVisibleMain(uint targetPid) {
    bool found = false;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == targetPid && IsWindowVisible(h)) {
        var txt = new StringBuilder(256); GetWindowText(h, txt, 256);
        if (txt.ToString().Contains("Waterwolf")) { found = true; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$argList = @("--monitor", "$Monitor")
if ($Url) { $argList += $Url }
$p = Start-Process -FilePath $Exe -ArgumentList $argList -PassThru
$windowMs = $null
while ($sw.ElapsedMilliseconds -lt 60000) {
  $p.Refresh()
  if ($p.HasExited) { break }
  if ([WolfWin]::HasVisibleMain([uint32]$p.Id)) {
    $windowMs = $sw.ElapsedMilliseconds
    break
  }
  Start-Sleep -Milliseconds 10
}
if ($p.HasExited) {
  Write-Output ("waterwolf exited early with code " + $p.ExitCode)
  exit 1
}
Start-Sleep -Seconds $SettleSeconds
$p.Refresh()
$procs = Get-Process waterwolf -ErrorAction SilentlyContinue
$ramMb = [math]::Round((($procs | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
$privateMb = [math]::Round((($procs | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
$result = [ordered]@{
  url = $Url
  monitor = $Monitor
  pid = $p.Id
  window_visible_ms = $windowMs
  settle_seconds = $SettleSeconds
  process_count = @($procs).Count
  working_set_mb = $ramMb
  private_mb = $privateMb
  measured_at = (Get-Date).ToString("o")
}
$result | ConvertTo-Json | Set-Content -Path $OutJson -Encoding UTF8
if (-not $KeepOpen) {
  Get-Process waterwolf -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
$result | ConvertTo-Json
