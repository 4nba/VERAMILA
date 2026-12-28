# fetch-runtime.ps1 — скачивает движки из апстрим-релизов GitHub и раскладывает их
# в .\runtime (через prepare-runtime.ps1). Нужен на чистой машине, где нет локальных
# C:\Zapret и C:\projects\WARPSCOUT. Версии закреплены; при желании обновите параметры.
[CmdletBinding()]
param(
  [string]$MihomoVersion   = 'v1.19.36',
  [string]$ZapretVersion   = '1.10.4',
  [string]$WarpscoutVersion = '0.19.0',
  # -Latest: узнать последние релизы mihomo / warpscout на GitHub (zapret остаётся закреплённым:
  # 2.x перешёл на winws2/zapret2, парсер стратегий Mila его пока не поддерживает).
  [switch]$Latest
)

$ErrorActionPreference = 'Stop'
$root  = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $env:TEMP 'mila-runtime-fetch'
New-Item -ItemType Directory -Force -Path $cache | Out-Null

function Get-LatestTag([string]$repo) {
  try {
    $headers = @{ 'User-Agent' = 'Mila-Updater'; 'Accept' = 'application/vnd.github+json' }
    $r = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers $headers -TimeoutSec 12
    if ($r.tag_name) { return [string]$r.tag_name }
  } catch {
    Write-Host "WARN: не удалось узнать последнюю версию $repo ($($_.Exception.Message)) — использую закреплённую"
  }
  return $null
}

if ($Latest) {
  $t = Get-LatestTag 'MetaCubeX/mihomo'
  if ($t) { if ($t -notmatch '^v') { $t = "v$t" }; $MihomoVersion = $t }
  $t = Get-LatestTag 'vernette/warpscout'
  if ($t) { $WarpscoutVersion = $t.TrimStart('v') }
  Write-Host "zapret остаётся на закреплённой $ZapretVersion (2.x/winws2 пока не поддерживается парсером)"
  Write-Host "выбраны версии: mihomo $MihomoVersion, warpscout $WarpscoutVersion, zapret $ZapretVersion"
}

function Get-RemoteFile([string]$url, [string]$dest) {
  if (Test-Path -LiteralPath $dest) { Write-Host "cached: $dest"; return }
  Write-Host "download: $url"
  Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing
}

function Expand-Clean([string]$zip, [string]$dir) {
  if (Test-Path -LiteralPath $dir) { Remove-Item -Recurse -Force -LiteralPath $dir }
  # No -Force here: the target is removed above, and the 2-arg ExtractToDirectory
  # overload works on every .NET Framework (some host environments break the 3-arg one).
  Expand-Archive -LiteralPath $zip -DestinationPath $dir
}

# --- 1. mihomo (compatible build: без требования AVX) ---
$mz = Join-Path $cache "mihomo-$MihomoVersion.zip"
Get-RemoteFile "https://github.com/MetaCubeX/mihomo/releases/download/$MihomoVersion/mihomo-windows-amd64-compatible-$MihomoVersion.zip" $mz
$md = Join-Path $cache "mihomo-$MihomoVersion"
Expand-Clean $mz $md
$mexe = Get-ChildItem -LiteralPath $md -Recurse -Filter 'mihomo*.exe' | Select-Object -First 1
if (-not $mexe) { throw "mihomo.exe не найден в архиве $mz" }
$msrc = Join-Path $md 'mihomo.exe'
Copy-Item -LiteralPath $mexe.FullName -Destination $msrc -Force

# --- 2. zapret bundle (Flowseal, поколение winws.exe 1.10.4 — формат стратегий, который парсит prepare-runtime.ps1) ---
$zz = Join-Path $cache "zapret-$ZapretVersion.zip"
Get-RemoteFile "https://github.com/Flowseal/zapret-discord-youtube/releases/download/$ZapretVersion/zapret-discord-youtube-$ZapretVersion.zip" $zz
$zd = Join-Path $cache "zapret-$ZapretVersion"
Expand-Clean $zz $zd
$zsrc = $null
if (Test-Path -LiteralPath (Join-Path $zd 'general.bat')) { $zsrc = $zd }
else {
  $hit = Get-ChildItem -LiteralPath $zd -Directory | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'general.bat') } | Select-Object -First 1
  if ($hit) { $zsrc = $hit.FullName }
}
if (-not $zsrc) { throw "в архиве zapret не найден general.bat" }
if (-not (Test-Path -LiteralPath (Join-Path $zsrc 'bin\winws.exe')) -and -not (Test-Path -LiteralPath (Join-Path $zsrc 'bin\winws2.exe'))) {
  throw "в $zsrc нет ни bin\winws.exe (1.x), ни bin\winws2.exe (2.x)"
}

# --- 3. warpscout ---
$wz = Join-Path $cache "warpscout-$WarpscoutVersion.zip"
Get-RemoteFile "https://github.com/vernette/warpscout/releases/download/v$WarpscoutVersion/warpscout_${WarpscoutVersion}_windows_amd64.zip" $wz
$wd = Join-Path $cache "warpscout-$WarpscoutVersion"
Expand-Clean $wz $wd
$wexe = Get-ChildItem -LiteralPath $wd -Recurse -Filter 'warpscout.exe' | Select-Object -First 1
if (-not $wexe) { throw "warpscout.exe не найден в архиве $wz" }

# prepare-runtime также скачает tg-ws-proxy-rs v2.9.1 (sha256 закреплён) и разложит стратегии.
& (Join-Path $PSScriptRoot 'prepare-runtime.ps1') -MihomoSrc $msrc -WarpscoutSrc $wexe.FullName -ZapretSrc $zsrc
Write-Host ''
Write-Host 'runtime обновлён из апстрим-релизов GitHub.'
