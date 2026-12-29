param(
  [int]$Monitor = 2,
  [switch]$Maximized,
  [string]$Url = ""
)
# Launch Waterwolf directly on the chosen display (no moving afterwards).
$exe = Join-Path $env:USERPROFILE "Downloads\wolfity\servo\target\release\waterwolf.exe"
if (-not (Test-Path $exe)) { Write-Output "missing binary: $exe"; exit 1 }
$argList = @("--monitor", "$Monitor")
if ($Maximized) { $argList += "--maximized" }
if ($Url) { $argList += $Url }
Start-Process -FilePath $exe -ArgumentList $argList -WorkingDirectory (Split-Path $exe)
Write-Output ("launched waterwolf on monitor " + $Monitor + $(if ($Maximized) { " (maximized)" } else { "" }))
