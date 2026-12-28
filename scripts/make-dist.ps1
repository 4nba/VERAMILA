# make-dist.ps1 — собирает переносимую сборку Mila (dist\Mila + zip).
# Требует: собранные release-бинарники (cargo build --release) и заполненный runtime\.
[CmdletBinding()]
param(
  [string]$Version = '0.1.0'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$rel  = Join-Path $root 'src-tauri\target\release'

foreach ($f in 'mila.exe', 'mila-dpi.exe') {
  if (-not (Test-Path -LiteralPath (Join-Path $rel $f))) {
    throw "нет $f в $rel — сначала выполните: cd src-tauri; cargo build --release"
  }
}
$runtime = Join-Path $root 'runtime'
foreach ($f in 'mihomo\mihomo.exe', 'mihomo\wintun.dll', 'warpscout\warpscout.exe', 'zapret\winws.exe', 'tgws\tg-ws-proxy.exe') {
  if (-not (Test-Path -LiteralPath (Join-Path $runtime $f))) {
    throw "нет runtime\$f — выполните scripts\prepare-runtime.ps1 или scripts\fetch-runtime.ps1"
  }
}

$dist = Join-Path $root 'dist\Mila'
if (Test-Path -LiteralPath $dist) { Remove-Item -Recurse -Force -LiteralPath $dist }
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Copy-Item -LiteralPath (Join-Path $rel 'mila.exe') -Destination $dist -Force
Copy-Item -LiteralPath (Join-Path $rel 'mila-dpi.exe') -Destination $dist -Force
Copy-Item -LiteralPath $runtime -Destination (Join-Path $dist 'runtime') -Recurse -Force
New-Item -ItemType Directory -Force -Path (Join-Path $dist 'scripts') | Out-Null
foreach ($s in 'prepare-runtime.ps1', 'fetch-runtime.ps1', 'bootstrap-warp.ps1', 'make-dist.ps1', 'install.ps1', 'uninstall.ps1') {
  Copy-Item -LiteralPath (Join-Path $root "scripts\$s") -Destination (Join-Path $dist 'scripts') -Force
}
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $dist -Force

$install = @"
Mila $Version — портативная сборка для Windows 10/11 x64
========================================================

Запуск: mila.exe (установка не требуется). Для режима DPI Windows покажет один
запрос UAC (WinDivert требует прав администратора). Кнопка «X» сворачивает окно в
трей (выход — правый клик по иконке в трее -> «Выход»).

Системный TUN (Wintun): в настройках включите «Системный TUN (Wintun) вместо
системного прокси» — тогда для WARP AWG / MASQUE / Гибрида весь трафик (TCP/UDP/DNS)
идёт через TUN-адаптер, а системный прокси не меняется. TUN требует UAC: mihomo
запускает привилегированный хелпер mila-dpi.exe (Wintun 0.14.1 уже в runtime).
В гибриде с включённым TUN будет два запроса UAC (TUN и DPI).

Установка в пользовательский каталог (необязательно, без прав администратора):
  powershell -ExecutionPolicy Bypass -File scripts\install.ps1
  (копирует в %LOCALAPPDATA%\Programs\Mila, создаёт ярлык в меню «Пуск»;
   -DesktopDir "$env:USERPROFILE\Desktop" — ещё и ярлык на рабочем столе;
   -Autostart — автозапуск при входе в Windows. Удаление: scripts\uninstall.ps1)

Что работает сразу:
  * DPI (zapret winws + WinDivert) и «Автопилот DPI»;
  * Telegram-прокси (tg-ws-proxy-rs) — кнопка «Включить» в блоке Telegram-прокси;
  * канарейки (Gemini, OpenAI, YouTube, Discord, GitHub), egress, журнал, настройки.

Для режимов WARP AWG и WARP MASQUE нужен WARP-профиль (один на устройство):
  Вариант 1: скопировать с другого ПК папку %APPDATA%\Mila (warp-awg.yaml,
             masque-account.json, при желании cache\providers\upc-openai.yaml).
  Вариант 2: выполнить в этой папке:
             powershell -ExecutionPolicy Bypass -File scripts\bootstrap-warp.ps1
             (регистрирует WARP-аккаунт и генерирует warp-awg.yaml), затем
             перезапустить mila.exe.

Данные и логи: %APPDATA%\Mila  (settings.json, logs\mila.log, cache\...).
Antivirus/SmartScreen: сборка не подписана — при предупреждении «Запустить в любом случае».

Обновления: кнопка «Проверить обновления движков» и «Обновить движки» в настройках
(плюс фоновая проверка раз в сутки — результат в журнале). Обновление движков вручную:
scripts\fetch-runtime.ps1. Self-update самого приложения пока нет —
см. docs\PORTABILITY_AND_UPDATES.md.
"@
[System.IO.File]::WriteAllText((Join-Path $dist 'INSTALL.txt'), $install, (New-Object System.Text.UTF8Encoding($false)))

$zip = Join-Path $root "dist\Mila-$Version-win64.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -Force -LiteralPath $zip }
Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zip -CompressionLevel Optimal
$mb = [math]::Round((Get-Item -LiteralPath $zip).Length / 1MB, 1)
Write-Host "dist: $dist"
Write-Host "zip : $zip ($mb MB)"
