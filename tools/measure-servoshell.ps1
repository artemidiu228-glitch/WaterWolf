param(
  [string]$Exe = "C:\Users\degradant\Downloads\wolfity\servo\target\release\servoshell.exe",
  [string]$Url = "https://example.com",
  [int]$SettleSeconds = 8,
  [string]$OutJson = "C:\Users\degradant\Documents\wolfity\benchmarks\baseline-servoshell.json"
)
$ErrorActionPreference = "Stop"
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -ArgumentList $Url -PassThru
$windowMs = $null
while ($sw.ElapsedMilliseconds -lt 60000) {
  $p.Refresh()
  if ($p.HasExited) { break }
  if ($p.MainWindowHandle -ne 0) { $windowMs = $sw.ElapsedMilliseconds; break }
  Start-Sleep -Milliseconds 50
}
if ($p.HasExited) {
  Write-Output ("servoshell exited early with code " + $p.ExitCode)
  exit 1
}
$sw2 = [System.Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $SettleSeconds
$p.Refresh()
$procs = Get-Process servoshell -ErrorAction SilentlyContinue
$ramMb = [math]::Round((($procs | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
$privateMb = [math]::Round((($procs | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
$result = [ordered]@{
  url = $Url
  pid = $p.Id
  window_appear_ms = $windowMs
  settle_seconds = $SettleSeconds
  process_count = @($procs).Count
  working_set_mb = $ramMb
  private_mb = $privateMb
  measured_at = (Get-Date).ToString("o")
}
$result | ConvertTo-Json | Set-Content -Path $OutJson -Encoding UTF8
$result | ConvertTo-Json
