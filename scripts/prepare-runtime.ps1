# prepare-runtime.ps1 — раскладывает движки в .\runtime из локальных источников.
# PS 5.1-совместим. Исходники можно переопределить параметрами.
[CmdletBinding()]
param(
  [string]$MihomoSrc   = 'C:\projects\WARPSCOUT\mihomo-lab\mihomo.exe',
  [string]$WarpscoutSrc = 'C:\projects\WARPSCOUT\warpscout.exe',
  [string]$ZapretSrc   = 'C:\Zapret'
)

$ErrorActionPreference = 'Stop'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$root = Split-Path -Parent $PSScriptRoot

function Copy-IfExists([string]$src, [string]$dst) {
  if (-not (Test-Path -LiteralPath $src)) { Write-Host "SKIP (missing): $src"; return }
  $dir = Split-Path -Parent $dst
  if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
  Copy-Item -LiteralPath $src -Destination $dst -Force
  Write-Host "ok: $dst"
}

function Convert-BatToStrategy([string]$batPath, [string]$id, [string]$name) {
  $lines = Get-Content -LiteralPath $batPath -Encoding UTF8
  $cmd = ''
  $acc = $null
  foreach ($line in $lines) {
    $t = $line.TrimEnd()
    if ($null -eq $acc) {
      if ($t -match 'winws\.exe') {
        if ($t.EndsWith('^')) { $acc = $t.Substring(0, $t.Length - 1).Trim() } else { $cmd = $t }
      }
    } else {
      if ($t.EndsWith('^')) { $acc = $acc + ' ' + $t.Substring(0, $t.Length - 1).Trim() }
      else { $acc = $acc + ' ' + $t; $cmd = $acc }
    }
    if ($cmd -ne '') { break }
  }
  if ($cmd -eq '') { throw "winws.exe line not found in $batPath" }

  $idx = $cmd.IndexOf('winws.exe')
  $rest = $cmd.Substring($idx + 'winws.exe'.Length).Trim()
  $rest = $rest.Trim('"').Trim()
  $rest = $rest.Replace('"', '')
  $tokens = @($rest -split '\s+' | Where-Object { $_ -ne '' })

  # split into clauses by --new, drop game-filter clauses and user-list tokens
  $clauses = @(); $cur = New-Object System.Collections.ArrayList
  foreach ($tok in $tokens) {
    if ($tok -eq '--new') {
      $clauses += ,@($cur.ToArray()); $cur.Clear() | Out-Null
    } else { [void]$cur.Add($tok) }
  }
  if ($cur.Count -gt 0) { $clauses += ,@($cur.ToArray()) }

  $outArgs = New-Object System.Collections.ArrayList
  $kept = 0
  foreach ($cl in $clauses) {
    $clean = @(); $drop = $false
    foreach ($tok in $cl) {
      # клауза целиком про игровой фильтр (--filter-tcp=%GameFilterTCP%) — выкидываем всю клаузу
      if ($tok -match '=%GameFilter\w+%?$') { $drop = $true; break }
      $t = $tok
      # хвост ,%GameFilterTCP%/%GameFilterUDP% в списке портов --wf-tcp/--wf-udp — отрезаем
      if ($t -match ',%GameFilter\w+%?$') { $t = $t -replace ',%GameFilter\w+%?$', '' }
      if ($t -match '-user\.txt$') { continue }
      $t = $t.Replace('%BIN%', '{BIN}').Replace('%LISTS%', '{LISTS}')
      $clean += $t
    }
    if ($drop -or $clean.Count -eq 0) { continue }
    if ($kept -gt 0) { [void]$outArgs.Add('--new') }
    foreach ($t in $clean) { [void]$outArgs.Add($t) }
    $kept++
  }
  if ($kept -eq 0) { throw "no clauses left after filtering in $batPath" }

  return [ordered]@{
    id     = $id
    name   = $name
    source = (Split-Path -Leaf $batPath)
    args   = @($outArgs.ToArray())
  }
}

# 1. mihomo
Copy-IfExists $MihomoSrc (Join-Path $root 'runtime\mihomo\mihomo.exe')
# 2. warpscout
Copy-IfExists $WarpscoutSrc (Join-Path $root 'runtime\warpscout\warpscout.exe')
# 3. Telegram proxy: tg-ws-proxy-rs (MIT, Rust) — single exe, release v2.9.1, sha256 pinned
$tgwsDst = Join-Path $root 'runtime\tgws\tg-ws-proxy.exe'
if (Test-Path -LiteralPath $tgwsDst) {
  Write-Host "ok: $tgwsDst (already present)"
} else {
  $tgwsZip = Join-Path $env:TEMP 'tg-ws-proxy-rs-2.9.1.zip'
  $tgwsEx  = Join-Path $env:TEMP 'tg-ws-proxy-rs-2.9.1'
  Write-Host 'downloading tg-ws-proxy-rs v2.9.1 (GitHub release)...'
  Invoke-WebRequest -Uri 'https://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/v2.9.1/tg-ws-proxy-x86_64-pc-windows-gnu.zip' -OutFile $tgwsZip -UseBasicParsing
  $sha = (Get-FileHash -LiteralPath $tgwsZip -Algorithm SHA256).Hash.ToLower()
  if ($sha -ne '294af48cfa451cc6a422285c4046506ae3be3eea7995f1f946878269faf29947') {
    throw "tg-ws-proxy-rs sha256 mismatch: $sha"
  }
  if (Test-Path -LiteralPath $tgwsEx) { Remove-Item -Recurse -Force -LiteralPath $tgwsEx }
  Expand-Archive -LiteralPath $tgwsZip -DestinationPath $tgwsEx -Force
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $tgwsDst) | Out-Null
  Copy-Item -LiteralPath (Join-Path $tgwsEx 'tg-ws-proxy.exe') -Destination $tgwsDst -Force
  Write-Host "ok: $tgwsDst"
}

# 4. zapret: winws + WinDivert + fakes + lists
$zr = Join-Path $root 'runtime\zapret'
New-Item -ItemType Directory -Force -Path (Join-Path $zr 'bin'), (Join-Path $zr 'lists'), (Join-Path $zr 'strategies') | Out-Null
foreach ($f in 'winws.exe', 'WinDivert.dll', 'WinDivert64.sys') {
  Copy-IfExists (Join-Path $ZapretSrc "bin\$f") (Join-Path $zr $f)
}
Get-ChildItem -LiteralPath (Join-Path $ZapretSrc 'bin') -Filter '*.bin' | ForEach-Object {
  Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $zr 'bin') -Force
}
Write-Host "ok: zapret/bin/*.bin copied"
foreach ($f in 'list-general.txt', 'list-google.txt', 'list-exclude.txt', 'ipset-exclude.txt') {
  Copy-IfExists (Join-Path $ZapretSrc "lists\$f") (Join-Path $zr "lists\$f")
}
# полный ipset лежит в .backup (рабочий ipset-all.txt в C:\Zapret урезан до одного IP)
$ipsetFull = Join-Path $ZapretSrc 'lists\ipset-all.txt.backup'
if (Test-Path -LiteralPath $ipsetFull) {
  Copy-IfExists $ipsetFull (Join-Path $zr 'lists\ipset-all.txt')
} else {
  Copy-IfExists (Join-Path $ZapretSrc 'lists\ipset-all.txt') (Join-Path $zr 'lists\ipset-all.txt')
}

# 5. strategy presets
$presets = @(
  @{ id = 'default'; name = 'Zapret default (fake + multisplit)'; bat = (Join-Path $ZapretSrc 'general.bat') },
  @{ id = 'alt6';    name = 'Zapret ALT6';                       bat = (Join-Path $ZapretSrc 'general (ALT6).bat') }
)
foreach ($p in $presets) {
  $s = Convert-BatToStrategy -batPath $p.bat -id $p.id -name $p.name
  $json = $s | ConvertTo-Json -Depth 6
  $out = Join-Path $zr "strategies\$($p.id).json"
  [System.IO.File]::WriteAllText($out, $json, $utf8NoBom)
  Write-Host "ok: strategy $($p.id) -> $($s.args.Count) args"
}

Write-Host ''
Write-Host '--- runtime summary ---'
& (Join-Path $root 'runtime\mihomo\mihomo.exe') -v 2>&1 | Select-Object -First 1
& (Join-Path $root 'runtime\warpscout\warpscout.exe') version 2>&1 | Select-Object -First 1
