param(
  [Parameter(Mandatory=$true)][string]$Out,
  [Parameter(Mandatory=$true)][string]$Pngs
)
Add-Type -AssemblyName System.Drawing
$images = @()
foreach ($p in ($Pngs -split ',')) {
  $path = (Resolve-Path $p.Trim()).Path
  $bytes = [System.IO.File]::ReadAllBytes($path)
  $img = [System.Drawing.Image]::FromFile($path)
  $images += [pscustomobject]@{ W = $img.Width; H = $img.Height; Bytes = $bytes }
  $img.Dispose()
}
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms)
$bw.Write([uint16]0)
$bw.Write([uint16]1)
$bw.Write([uint16]$images.Count)
$offset = 6 + 16 * $images.Count
foreach ($im in $images) {
  $bw.Write([byte]($(if ($im.W -ge 256) { 0 } else { $im.W })))
  $bw.Write([byte]($(if ($im.H -ge 256) { 0 } else { $im.H })))
  $bw.Write([byte]0)
  $bw.Write([byte]0)
  $bw.Write([uint16]1)
  $bw.Write([uint16]32)
  $bw.Write([uint32]$im.Bytes.Length)
  $bw.Write([uint32]$offset)
  $offset += $im.Bytes.Length
}
foreach ($im in $images) { $bw.Write($im.Bytes) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path (Get-Location) $Out), $ms.ToArray())
$bw.Dispose()
$ms.Dispose()
Write-Output ("wrote " + $Out + " (" + $images.Count + " sizes)")
