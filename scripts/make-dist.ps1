# make-dist.ps1 — собирает переносимую сборку Mila (dist\Mila + zip).
# Требует: собранные release-бинарники (cargo build --release) и заполненный runtime\.
# Сборка идёт через staging-каталог: если dist\Mila занят (запущенная Mila или
# загруженный драйвер WinDivert64.sys), файлы синхронизируются поверх, а одинаковый
# заблокированный файл пропускается вместо порчи dist.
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

$dist  = Join-Path $root 'dist\Mila'
$stage = Join-Path $root 'dist\_stage'
if (Test-Path -LiteralPath $stage) { Remove-Item -Recurse -Force -LiteralPath $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item -LiteralPath (Join-Path $rel 'mila.exe') -Destination $stage -Force
Copy-Item -LiteralPath (Join-Path $rel 'mila-dpi.exe') -Destination $stage -Force
Copy-Item -LiteralPath $runtime -Destination (Join-Path $stage 'runtime') -Recurse -Force
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'scripts') | Out-Null
foreach ($s in 'prepare-runtime.ps1', 'fetch-runtime.ps1', 'bootstrap-warp.ps1', 'make-dist.ps1', 'install.ps1', 'uninstall.ps1') {
  Copy-Item -LiteralPath (Join-Path $root "scripts\$s") -Destination (Join-Path $stage 'scripts') -Force
}
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $stage -Force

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

Порты по умолчанию: 17897 (mixed) и 19099 (controller) — не конфликтуют с Clash
Verge (7897). Если порт занят, Mila при подключении сама выберет следующий свободный.

Установка в пользовательский каталог (необязательно, без прав администратора):
  powershell -ExecutionPolicy Bypass -File scripts\install.ps1
  (копирует в %LOCALAPPDATA%\Programs\Mila, создаёт ярлык в меню «Пуск»;
   -DesktopDir "$env:USERPROFILE\Desktop" — ещё и ярлык на рабочем столе;
   -Autostart — автозапуск при входе в Windows. Удаление: scripts\uninstall.ps1)

Что работает сразу:
  * DPI (zapret winws + WinDivert) и «Автопилот DPI» (22 стратегии Flowseal 1.10.4;
    для zapret2/winws2 2.0.0: scripts\fetch-runtime.ps1 -ZapretVersion 2.0.0);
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
[System.IO.File]::WriteAllText((Join-Path $stage 'INSTALL.txt'), $install, (New-Object System.Text.UTF8Encoding($false)))

function Test-SameFile([string]$a, [string]$b) {
  (Get-FileHash -LiteralPath $a -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $b -Algorithm SHA256).Hash
}
function Sync-Tree([string]$src, [string]$dst) {
  New-Item -ItemType Directory -Force -Path $dst | Out-Null
  foreach ($item in Get-ChildItem -LiteralPath $src -Force) {
    $target = Join-Path $dst $item.Name
    if ($item.PSIsContainer) {
      Sync-Tree $item.FullName $target
    } else {
      try {
        Copy-Item -LiteralPath $item.FullName -Destination $target -Force -ErrorAction Stop
      } catch {
        if ((Test-Path -LiteralPath $target) -and (Test-SameFile $item.FullName $target)) {
          Write-Host "skip (locked, identical): $target"
        } else {
          throw "не удалось обновить $target ($($_.Exception.Message)) — закрой Mila/winws или перезагрузи Windows"
        }
      }
    }
  }
}

if (Test-Path -LiteralPath $dist) {
  # Fast path: clean swap. If a file is locked (running app or loaded WinDivert driver),
  # remove everything removable and sync over the rest.
  try {
    Remove-Item -Recurse -Force -LiteralPath $dist -ErrorAction Stop
  } catch {
    Write-Host "WARN: dist\Mila занят ($($_.Exception.Message)) — синхронизация поверх"
  }
}
New-Item -ItemType Directory -Force -Path $dist | Out-Null
if (Test-Path -LiteralPath $dist) {
  foreach ($child in Get-ChildItem -LiteralPath $dist -Force) {
    try { Remove-Item -LiteralPath $child.FullName -Recurse -Force -ErrorAction Stop } catch { }
  }
}
Sync-Tree $stage $dist
Remove-Item -Recurse -Force -LiteralPath $stage -ErrorAction SilentlyContinue

# Sanity check: every staged file must exist in dist (identical bytes or newer).
foreach ($need in 'mila.exe', 'mila-dpi.exe', 'runtime\mihomo\mihomo.exe', 'runtime\mihomo\wintun.dll',
  'runtime\zapret\winws.exe', 'runtime\zapret\WinDivert64.sys', 'runtime\tgws\tg-ws-proxy.exe',
  'runtime\warpscout\warpscout.exe', 'runtime\engines.json', 'scripts\install.ps1', 'INSTALL.txt') {
  if (-not (Test-Path -LiteralPath (Join-Path $dist $need))) { throw "dist неполный: нет $need" }
}

$zip = Join-Path $root "dist\Mila-$Version-win64.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -Force -LiteralPath $zip }
Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zip -CompressionLevel Optimal
$mb = [math]::Round((Get-Item -LiteralPath $zip).Length / 1MB, 1)
Write-Host "dist: $dist"
Write-Host "zip : $zip ($mb MB)"
