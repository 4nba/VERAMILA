# prepare-runtime.ps1 — раскладывает движки в .\runtime (или -RuntimeDir) из локальных источников.
# PS 5.1-совместим. Поддерживает оба поколения zapret:
#   * 1.x — bin\winws.exe   (Flowseal 1.10.x, стратегии без Lua)
#   * 2.x — bin\winws2.exe  (Flowseal 2.x / zapret2: cygwin1.dll, lua\, --lua-init/--lua-desync)
[CmdletBinding()]
param(
  [string]$MihomoSrc   = 'C:\projects\WARPSCOUT\mihomo-lab\mihomo.exe',
  [string]$WarpscoutSrc = 'C:\projects\WARPSCOUT\warpscout.exe',
  [string]$ZapretSrc   = 'C:\Zapret',
  [string]$RuntimeDir  = ''
)

$ErrorActionPreference = 'Stop'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$root = Split-Path -Parent $PSScriptRoot
$rt = if ($RuntimeDir -ne '') { $RuntimeDir } else { Join-Path $root 'runtime' }
New-Item -ItemType Directory -Force -Path $rt | Out-Null

function Copy-IfExists([string]$src, [string]$dst) {
  if (-not (Test-Path -LiteralPath $src)) { Write-Host "SKIP (missing): $src"; return }
  $dir = Split-Path -Parent $dst
  if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
  Copy-Item -LiteralPath $src -Destination $dst -Force
  Write-Host "ok: $dst"
}

# Splits a Windows command line into argv, honoring "quoted values with spaces" and
# keeping flag=value as one token (--name="Domain Quic" -> --name=Domain Quic).
function Split-Args([string]$s) {
  $tokens = New-Object System.Collections.ArrayList
  $cur = New-Object System.Text.StringBuilder
  $inQ = $false
  foreach ($ch in $s.ToCharArray()) {
    if ($ch -eq '"') { $inQ = -not $inQ; continue }
    if (-not $inQ -and [char]::IsWhiteSpace($ch)) {
      if ($cur.Length -gt 0) { [void]$tokens.Add($cur.ToString()); $cur.Clear() | Out-Null }
    } else {
      [void]$cur.Append($ch)
    }
  }
  if ($cur.Length -gt 0) { [void]$tokens.Add($cur.ToString()) }
  return @($tokens.ToArray())
}

function Convert-BatToStrategy([string]$batPath, [string]$id, [string]$name, [string]$engineExe) {
  $lines = Get-Content -LiteralPath $batPath -Encoding UTF8
  $cmd = ''
  $acc = $null
  foreach ($line in $lines) {
    $t = $line.TrimEnd()
    if ($null -eq $acc) {
      if ($t -match [regex]::Escape($engineExe)) {
        if ($t.EndsWith('^')) { $acc = $t.Substring(0, $t.Length - 1).Trim() } else { $cmd = $t }
      }
    } else {
      # пустые строки внутри многострочного переноса (^) — встречаются в .bat 2.0.0
      if ($t.Trim() -eq '') { continue }
      if ($t.EndsWith('^')) { $acc = $acc + ' ' + $t.Substring(0, $t.Length - 1).Trim() }
      else { $acc = $acc + ' ' + $t; $cmd = $acc }
    }
    if ($cmd -ne '') { break }
  }
  if ($cmd -eq '') { throw "$engineExe line not found in $batPath" }

  $idx = $cmd.IndexOf($engineExe)
  $rest = $cmd.Substring($idx + $engineExe.Length).Trim()
  # за закрывающей кавычкой пути к exe ("%BIN%winws2.exe") может остаться лишняя кавычка
  $rest = $rest.TrimStart('"').Trim()
  $tokens = Split-Args $rest

  # split into clauses by --new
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
      # самостоятельные переменные батника (%YoutubeWSOptions%, %YoutubeWSProfile% и т.п.) — пустые по умолчанию
      if ($t -match '^%[A-Za-z0-9_]+%$') { continue }
      if ($t -match '-user\.txt$') { continue }
      $t = $t.Replace('%BIN%', '{BIN}').Replace('%LISTS%', '{LISTS}').Replace('%LUA%', '{LUA}')
      if ($t.Contains('%')) { throw "unresolved batch variable in $batPath : $t" }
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
Copy-IfExists $MihomoSrc (Join-Path $rt 'mihomo\mihomo.exe')
# 1b. Wintun (signed driver DLL for mihomo TUN mode) — wintun 0.14.1, sha256 pinned
$wintunDst = Join-Path $rt 'mihomo\wintun.dll'
if (Test-Path -LiteralPath $wintunDst) {
  Write-Host "ok: $wintunDst (already present)"
} else {
  $wz = Join-Path $env:TEMP 'wintun-0.14.1.zip'
  $wd = Join-Path $env:TEMP 'wintun-0.14.1'
  if (-not (Test-Path -LiteralPath $wz)) {
    Write-Host 'downloading wintun 0.14.1 (wintun.net)...'
    Invoke-WebRequest -Uri 'https://www.wintun.net/builds/wintun-0.14.1.zip' -OutFile $wz -UseBasicParsing
  }
  $wsha = (Get-FileHash -LiteralPath $wz -Algorithm SHA256).Hash.ToLower()
  if ($wsha -ne '07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51') {
    throw "wintun zip sha256 mismatch: $wsha"
  }
  if (Test-Path -LiteralPath $wd) { Remove-Item -Recurse -Force -LiteralPath $wd }
  Expand-Archive -LiteralPath $wz -DestinationPath $wd
  $wdll = Join-Path $wd 'wintun\bin\amd64\wintun.dll'
  $dsha = (Get-FileHash -LiteralPath $wdll -Algorithm SHA256).Hash.ToLower()
  if ($dsha -ne 'e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce') {
    throw "wintun.dll sha256 mismatch: $dsha"
  }
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $wintunDst) | Out-Null
  Copy-Item -LiteralPath $wdll -Destination $wintunDst -Force
  Write-Host "ok: $wintunDst (wintun 0.14.1)"
}
# 2. warpscout
Copy-IfExists $WarpscoutSrc (Join-Path $rt 'warpscout\warpscout.exe')
# 3. Telegram proxy: tg-ws-proxy-rs (MIT, Rust) — single exe, release v2.9.1, sha256 pinned
$tgwsDst = Join-Path $rt 'tgws\tg-ws-proxy.exe'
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
  Expand-Archive -LiteralPath $tgwsZip -DestinationPath $tgwsEx
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $tgwsDst) | Out-Null
  Copy-Item -LiteralPath (Join-Path $tgwsEx 'tg-ws-proxy.exe') -Destination $tgwsDst -Force
  Write-Host "ok: $tgwsDst"
}

# 4. zapret: определяем поколение (winws.exe 1.x или winws2.exe 2.x)
$zr = Join-Path $rt 'zapret'
$binDir = Join-Path $ZapretSrc 'bin'
$hasW1 = Test-Path -LiteralPath (Join-Path $binDir 'winws.exe')
$hasW2 = Test-Path -LiteralPath (Join-Path $binDir 'winws2.exe')
if ($hasW1) {
  $engineExe = 'winws.exe'; $zapretGen = 'zapret 1.x (winws.exe)'
} elseif ($hasW2) {
  $engineExe = 'winws2.exe'; $zapretGen = 'zapret2 (winws2.exe)'
} else {
  throw "в $binDir нет ни winws.exe, ни winws2.exe"
}
Write-Host "zapret source: $ZapretSrc -> $zapretGen"

New-Item -ItemType Directory -Force -Path $zr, (Join-Path $zr 'bin'), (Join-Path $zr 'lists'), (Join-Path $zr 'strategies') | Out-Null
# чистим remnants прошлого поколения, чтобы не смешивать движок и стратегии
Get-ChildItem -LiteralPath $zr -Filter 'winws*.exe' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem -LiteralPath (Join-Path $zr 'strategies') -Filter '*.json' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
if (Test-Path -LiteralPath (Join-Path $zr 'lua')) { Remove-Item -Recurse -Force -LiteralPath (Join-Path $zr 'lua') }
$cyg = Join-Path $zr 'cygwin1.dll'
if (Test-Path -LiteralPath $cyg) { Remove-Item -Force -LiteralPath $cyg }

foreach ($f in $engineExe, 'WinDivert.dll', 'WinDivert64.sys', 'cygwin1.dll') {
  Copy-IfExists (Join-Path $binDir $f) (Join-Path $zr $f)
}
$bins = @(Get-ChildItem -LiteralPath $binDir -Filter '*.bin' -ErrorAction SilentlyContinue)
foreach ($b in $bins) { Copy-Item -LiteralPath $b.FullName -Destination (Join-Path $zr 'bin') -Force }
Write-Host "ok: zapret/bin/*.bin copied ($($bins.Count))"
if ($engineExe -eq 'winws2.exe') {
  $luaSrc = Join-Path $ZapretSrc 'lua'
  if (-not (Test-Path -LiteralPath $luaSrc)) { throw "в $ZapretSrc нет каталога lua (нужен для winws2)" }
  Copy-Item -LiteralPath $luaSrc -Destination (Join-Path $zr 'lua') -Recurse -Force
  Write-Host "ok: zapret/lua copied ($((Get-ChildItem -LiteralPath (Join-Path $zr 'lua') -File).Count) files)"
}
foreach ($f in 'list-general.txt', 'list-google.txt', 'list-exclude.txt', 'ipset-exclude.txt') {
  Copy-IfExists (Join-Path $ZapretSrc "lists\$f") (Join-Path $zr "lists\$f")
}
# полный ipset лежит в .backup (рабочий ipset-all.txt бывает урезан до одного IP)
$ipsetFull = Join-Path $ZapretSrc 'lists\ipset-all.txt.backup'
if (Test-Path -LiteralPath $ipsetFull) {
  Copy-IfExists $ipsetFull (Join-Path $zr 'lists\ipset-all.txt')
} else {
  Copy-IfExists (Join-Path $ZapretSrc 'lists\ipset-all.txt') (Join-Path $zr 'lists\ipset-all.txt')
}

# 5. strategy presets: все general*.bat из комплекта zapret (default, ALT, ALT2..ALT13,
#    EXP, FAKE TLS AUTO, SIMPLE FAKE ...). Неподходящие .bat пропускаются с предупреждением;
#    default обязателен. Формат аргументов зависит от поколения движка.
function Get-StrategyLabel([string]$batName) {
  $leaf = [System.IO.Path]::GetFileNameWithoutExtension($batName)
  if ($leaf -ieq 'general') { return 'Default' }
  $l = $leaf -replace '^general\s*', ''
  return $l.Trim().Trim('(', ')').Trim()
}
function Get-StrategyId([string]$batName) {
  $label = Get-StrategyLabel $batName
  if ($label -ieq 'Default') { return 'default' }
  $id = ($label.ToLower() -replace '[^a-z0-9]+', '_').Trim('_')
  return $id
}
$bats = @(Get-ChildItem -LiteralPath $ZapretSrc -Filter 'general*.bat' -File -ErrorAction SilentlyContinue)
$ordered = @()
$defBat = $bats | Where-Object { $_.Name -ieq 'general.bat' } | Select-Object -First 1
$alt6Bat = $bats | Where-Object { $_.Name -ieq 'general (ALT6).bat' } | Select-Object -First 1
if ($defBat) { $ordered += $defBat }
if ($alt6Bat) { $ordered += $alt6Bat }
$ordered += @($bats | Where-Object {
    ($null -eq $defBat -or $_.FullName -ne $defBat.FullName) -and
    ($null -eq $alt6Bat -or $_.FullName -ne $alt6Bat.FullName)
  } | Sort-Object Name)
$engineLabel = $engineExe -replace '\.exe$', ''
$staged = 0
foreach ($b in $ordered) {
  $id = Get-StrategyId $b.Name
  if ($id -eq '') { Write-Host "SKIP strategy $($b.Name): empty id"; continue }
  $label = Get-StrategyLabel $b.Name
  try {
    $s = Convert-BatToStrategy -batPath $b.FullName -id $id -name "Zapret $label ($engineLabel)" -engineExe $engineExe
  } catch {
    Write-Host "SKIP strategy $($b.Name): $($_.Exception.Message)"
    continue
  }
  $json = $s | ConvertTo-Json -Depth 6
  $out = Join-Path $zr "strategies\$id.json"
  [System.IO.File]::WriteAllText($out, $json, $utf8NoBom)
  Write-Host "ok: strategy $id -> $($s.args.Count) args ($($b.Name))"
  $staged++
}
if (-not (Test-Path -LiteralPath (Join-Path $zr 'strategies\default.json'))) {
  throw "не удалось разобрать general.bat из $ZapretSrc (стратегия default обязательна)"
}
Write-Host "ok: strategies staged = $staged"

# 6. engines.json — установленные версии движков (читается Mila для проверки обновлений)
$mihomoLine = ((& (Join-Path $rt 'mihomo\mihomo.exe') -v 2>&1 | Select-Object -First 1) -join ' ')
$mihomoVer = if ($mihomoLine -match 'v(\d+\.\d+\.\d+)') { $Matches[1] } else { '' }
$warpscoutVer = (((& (Join-Path $rt 'warpscout\warpscout.exe') version 2>&1 | Select-Object -First 1) -join ' ').Trim() -replace '^v', '')
$tgwsRaw = (((& (Join-Path $rt 'tgws\tg-ws-proxy.exe') --version 2>&1 | Select-Object -First 1) -join ' ').Trim())
$tgwsVer = if ($tgwsRaw -match '(\d+\.\d+\.\d+)') { $Matches[1] } else { $tgwsRaw }
$zapretVer = ''
$zver = Join-Path $ZapretSrc 'version.txt'
if (Test-Path -LiteralPath $zver) {
  $zapretVer = (Get-Content -LiteralPath $zver -TotalCount 1 -Encoding UTF8).Trim()
} else {
  $zsvc = Join-Path $ZapretSrc 'service.bat'
  if (Test-Path -LiteralPath $zsvc) {
    $m = Select-String -LiteralPath $zsvc -Pattern 'LOCAL_VERSION=([0-9][0-9A-Za-z\.\-]*)' -Encoding UTF8 | Select-Object -First 1
    if ($m) { $zapretVer = $m.Matches[0].Groups[1].Value }
  }
  if ($zapretVer -eq '') {
    $leaf = Split-Path -Leaf (Resolve-Path -LiteralPath $ZapretSrc).Path
    if ($leaf -match '(\d+\.\d+\.\d+[0-9A-Za-z]*)') { $zapretVer = $Matches[1] }
  }
}
$engines = [ordered]@{ mihomo = $mihomoVer; zapret = $zapretVer; warpscout = $warpscoutVer; tgws = $tgwsVer }
[System.IO.File]::WriteAllText((Join-Path $rt 'engines.json'), ($engines | ConvertTo-Json), $utf8NoBom)

Write-Host ''
Write-Host '--- runtime summary ---'
Write-Host ("mihomo {0} · zapret {1} ({2}) · warpscout {3} · tg-ws-proxy {4}" -f $mihomoVer, $zapretVer, $engineExe, $warpscoutVer, $tgwsVer)
