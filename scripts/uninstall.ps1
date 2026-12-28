# uninstall.ps1 — удаляет установленную Mila (программу, ярлыки, автозапуск).
# Данные пользователя (%APPDATA%\Mila: настройки, профили, кэш) сохраняются, если не указан -PurgeData.
[CmdletBinding()]
param(
  [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Mila'),
  [string]$StartMenuDir = (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'),
  [string]$DesktopDir = (Join-Path ([Environment]::GetFolderPath('Desktop')) ''),
  [switch]$PurgeData
)

$ErrorActionPreference = 'Stop'

Get-Process mila -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($InstallDir, [System.StringComparison]::OrdinalIgnoreCase) } | ForEach-Object {
  Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 500

foreach ($lnk in @((Join-Path $StartMenuDir 'Mila.lnk'), (Join-Path $DesktopDir 'Mila.lnk'))) {
  if (Test-Path -LiteralPath $lnk) { Remove-Item -Force -LiteralPath $lnk; Write-Host "удалён ярлык: $lnk" }
}

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Test-Path $runKey) {
  $val = (Get-ItemProperty -Path $runKey -Name 'Mila' -ErrorAction SilentlyContinue).Mila
  if ($val -and $val.ToLowerInvariant().Contains($InstallDir.ToLowerInvariant())) {
    Remove-ItemProperty -Path $runKey -Name 'Mila' -ErrorAction SilentlyContinue
    Write-Host 'автозапуск удалён'
  }
}

if (Test-Path -LiteralPath $InstallDir) {
  Remove-Item -Recurse -Force -LiteralPath $InstallDir
  Write-Host "удалён каталог: $InstallDir"
} else {
  Write-Host "каталог не найден (уже удалён?): $InstallDir"
}

if ($PurgeData) {
  $data = Join-Path $env:APPDATA 'Mila'
  if (Test-Path -LiteralPath $data) { Remove-Item -Recurse -Force -LiteralPath $data; Write-Host "удалены данные: $data" }
} else {
  Write-Host 'данные %APPDATA%\Mila сохранены (удалить: -PurgeData)'
}
