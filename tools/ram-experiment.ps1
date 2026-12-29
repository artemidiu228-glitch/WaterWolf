param(
  [string]$Exe = "C:\Users\degradant\Downloads\wolfity\servo\target\release\waterwolf.exe",
  [string]$Url = "",
  [int]$Monitor = 2,
  [int]$SettleSeconds = 12,
  [switch]$Trim
)
# RAM experiment: launch Waterwolf, report WorkingSet / PrivateWorkingSet / Commit
# (Task Manager-style numbers), optionally call SetProcessWorkingSetSize(-1,-1)
# on the process and report again to see how much the OS can page out to disk.
$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinTrim {
  [DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32.dll")] public static extern bool SetProcessWorkingSetSize(IntPtr hProcess, IntPtr min, IntPtr max);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
}
"@
function Get-Ram {
  param([int]$ProcId)
  $rows = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter ("IDProcess=" + $ProcId)
  $ws = 0.0; $pws = 0.0; $pb = 0.0
  foreach ($r in $rows) {
    $ws += [double]$r.WorkingSet
    $pws += [double]$r.WorkingSetPrivate
    $pb += [double]$r.PrivateBytes
  }
  return [ordered]@{
    working_set_mb = [math]::Round($ws / 1MB, 1)
    private_ws_mb = [math]::Round($pws / 1MB, 1)
    commit_mb = [math]::Round($pb / 1MB, 1)
  }
}
$argList = @("--monitor", "$Monitor")
if ($Url) { $argList += $Url }
$p = Start-Process -FilePath $Exe -ArgumentList $argList -PassThru
Start-Sleep -Seconds $SettleSeconds
$p.Refresh()
$before = Get-Ram -ProcId $p.Id
Write-Output ("before: " + ($before | ConvertTo-Json -Compress))
if ($Trim) {
  $h = [WinTrim]::OpenProcess(0x1F0FFF, $false, $p.Id)
  $ok = [WinTrim]::SetProcessWorkingSetSize($h, [IntPtr](-1), [IntPtr](-1))
  [WinTrim]::CloseHandle($h) | Out-Null
  Write-Output ("trim called: " + $ok)
  Start-Sleep -Seconds 2
  $after = Get-Ram -ProcId $p.Id
  Write-Output ("after 2s: " + ($after | ConvertTo-Json -Compress))
  Start-Sleep -Seconds 5
  $after2 = Get-Ram -ProcId $p.Id
  Write-Output ("after 7s: " + ($after2 | ConvertTo-Json -Compress))
}
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
