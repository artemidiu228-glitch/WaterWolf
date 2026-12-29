param(
  [string]$Firefox = "C:\Program Files\Mozilla Firefox\firefox.exe",
  [string]$ProfileDir = "$PSScriptRoot\ff-bench-profile",
  [string]$OutFile = "$PSScriptRoot\baseline-firefox.json"
)
$ErrorActionPreference = "SilentlyContinue"

function Get-NewFirefoxPids([int[]]$before) {
  Get-Process firefox | Where-Object { $before -notcontains $_.Id } | ForEach-Object { $_.Id }
}

function Get-RamMb([int[]]$pids) {
  $sum = 0
  foreach ($id in $pids) {
    $p = Get-Process -Id $id
    if ($p) { $sum += $p.WorkingSet64 }
  }
  return [math]::Round($sum / 1MB, 1)
}

function Wait-MainWindow([int[]]$before, [int]$timeoutMs = 40000) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
    foreach ($p in (Get-Process firefox)) {
      if (($before -notcontains $p.Id) -and $p.MainWindowHandle -ne 0) {
        return $sw.ElapsedMilliseconds
      }
    }
    Start-Sleep -Milliseconds 25
  }
  return -1
}

function Stop-NewFirefox([int[]]$before) {
  foreach ($p in (Get-Process firefox)) {
    if ($before -notcontains $p.Id) {
      if ($p.MainWindowHandle -ne 0) { $p.CloseMainWindow() | Out-Null }
    }
  }
  Start-Sleep -Milliseconds 1500
  foreach ($p in (Get-Process firefox)) {
    if ($before -notcontains $p.Id) { Stop-Process -Id $p.Id -Force }
  }
  Start-Sleep -Milliseconds 800
}

function Launch-Firefox([string[]]$urls) {
  $args = @("-profile", "`"$ProfileDir`"", "-no-remote")
  if ($urls.Count -gt 0) { $args += $urls }
  Start-Process -FilePath $Firefox -ArgumentList $args | Out-Null
}

$version = (Get-Item $Firefox).VersionInfo.ProductVersion
$result = [ordered]@{ firefox_version = $version; measured_at = (Get-Date).ToString("s") }

# --- cold start (fresh profile) ---
if (Test-Path $ProfileDir) { Remove-Item -Recurse -Force $ProfileDir }
New-Item -ItemType Directory -Path $ProfileDir | Out-Null
$before = @(Get-Process firefox | ForEach-Object { $_.Id })
Launch-Firefox @("about:blank")
$cold = Wait-MainWindow $before
Start-Sleep -Seconds 4
$coldPids = @(Get-NewFirefoxPids $before)
$result.cold_start_ms = $cold
$result.idle_ram_mb = Get-RamMb $coldPids
$result.idle_processes = $coldPids.Count
Stop-NewFirefox $before

# --- warm start (same profile) ---
$before = @(Get-Process firefox | ForEach-Object { $_.Id })
Launch-Firefox @("about:blank")
$warm = Wait-MainWindow $before
Start-Sleep -Seconds 3
$result.warm_start_ms = $warm
Stop-NewFirefox $before

# --- 10 tabs ---
$urls = @(
  "https://example.com", "https://en.wikipedia.org/wiki/Wolf", "https://github.com/servo/servo",
  "https://www.youtube.com", "https://habr.com/ru/", "https://ya.ru",
  "https://www.google.com", "https://stackoverflow.com", "https://www.reddit.com", "https://duckduckgo.com"
)
$before = @(Get-Process firefox | ForEach-Object { $_.Id })
Launch-Firefox $urls
$tabsStart = Wait-MainWindow $before
Start-Sleep -Seconds 20
$tabPids = @(Get-NewFirefoxPids $before)
$result.tabs10_start_ms = $tabsStart
$result.tabs10_ram_mb = Get-RamMb $tabPids
$result.tabs10_processes = $tabPids.Count
Stop-NewFirefox $before

$result | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 $OutFile
$result | ConvertTo-Json -Depth 4
