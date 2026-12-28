# install.ps1 — установка Mila в пользовательский каталог (без прав администратора).
# Копирует портативную сборку (mila.exe, mila-dpi.exe, runtime\, scripts\), создаёт ярлыки
# в меню «Пуск» (и на рабочем столе по -Desktop), по желанию — автозапуск при входе.
[CmdletBinding()]
param(
  [string]$SourceDir = '',
  [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Mila'),
  [string]$StartMenuDir = (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'),
  [string]$DesktopDir = '',
  [switch]$Autostart
)

$ErrorActionPreference = 'Stop'

# --- locate source: dist layout (scripts next to mila.exe) or project layout (dist\Mila) ---
if ($SourceDir -eq '') {
  $cand = Split-Path -Parent $PSScriptRoot
  if (Test-Path -LiteralPath (Join-Path $cand 'mila.exe')) { $SourceDir = $cand }
  elseif (Test-Path -LiteralPath (Join-Path $cand 'dist\Mila\mila.exe')) { $SourceDir = Join-Path $cand 'dist\Mila' }
}
if ($SourceDir -eq '' -or -not (Test-Path -LiteralPath (Join-Path $SourceDir 'mila.exe'))) {
  throw 'Не найден mila.exe рядом со скриптом. Сначала: scripts\make-dist.ps1 (или укажите -SourceDir).'
}
foreach ($need in 'mila-dpi.exe', 'runtime\mihomo\mihomo.exe', 'runtime\zapret\strategies\default.json', 'runtime\tgws\tg-ws-proxy.exe') {
  if (-not (Test-Path -LiteralPath (Join-Path $SourceDir $need))) { throw "В $SourceDir нет $need — сборка неполная." }
}
$SourceDir = (Resolve-Path -LiteralPath $SourceDir).Path

# --- stop a running Mila from the target dir (if any) before replacing files ---
Get-Process mila -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($InstallDir, [System.StringComparison]::OrdinalIgnoreCase) } | ForEach-Object {
  Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 400

# --- copy ---
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -LiteralPath (Join-Path $SourceDir 'mila.exe') -Destination $InstallDir -Force
Copy-Item -LiteralPath (Join-Path $SourceDir 'mila-dpi.exe') -Destination $InstallDir -Force
foreach ($f in 'README.md', 'INSTALL.txt') {
  if (Test-Path -LiteralPath (Join-Path $SourceDir $f)) { Copy-Item -LiteralPath (Join-Path $SourceDir $f) -Destination $InstallDir -Force }
}
foreach ($d in 'runtime', 'scripts') {
  $dst = Join-Path $InstallDir $d
  if (Test-Path -LiteralPath $dst) { Remove-Item -Recurse -Force -LiteralPath $dst }
  Copy-Item -LiteralPath (Join-Path $SourceDir $d) -Destination $dst -Recurse -Force
}
Write-Host "установлено: $InstallDir"

# --- shortcuts (.lnk) ---
function New-Shortcut([string]$lnkPath, [string]$target, [string]$workDir, [string]$description) {
  $dir = Split-Path -Parent $lnkPath
  if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
  $shell = New-Object -ComObject WScript.Shell
  $sc = $shell.CreateShortcut($lnkPath)
  $sc.TargetPath = $target
  $sc.WorkingDirectory = $workDir
  $sc.IconLocation = "$target,0"
  $sc.Description = $description
  $sc.Save()
}
$exe = Join-Path $InstallDir 'mila.exe'
if ($StartMenuDir -ne '') {
  New-Shortcut (Join-Path $StartMenuDir 'Mila.lnk') $exe $InstallDir 'Mila — DPI · WARP AWG · MASQUE'
  Write-Host "ярлык: $(Join-Path $StartMenuDir 'Mila.lnk')"
}
if ($DesktopDir -ne '') {
  New-Shortcut (Join-Path $DesktopDir 'Mila.lnk') $exe $InstallDir 'Mila — DPI · WARP AWG · MASQUE'
  Write-Host "ярлык: $(Join-Path $DesktopDir 'Mila.lnk')"
}

# --- autostart (optional, same HKCU value the in-app checkbox manages) ---
if ($Autostart) {
  $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
  if (-not (Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null }
  Set-ItemProperty -Path $runKey -Name 'Mila' -Value ('"' + $exe + '"')
  Write-Host 'автозапуск при входе в Windows: включён'
}

Write-Host ''
Write-Host "Готово. Запуск: $exe"
Write-Host 'Удаление: scripts\uninstall.ps1'
