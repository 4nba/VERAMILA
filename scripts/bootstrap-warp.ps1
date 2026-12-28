# bootstrap-warp.ps1 — первичная настройка WARP на чистой машине (без WARPSCOUT):
#   1) регистрирует WARP-аккаунт (AmneziaWG + MASQUE-устройство) через warpscout;
#   2) сканирует awg31-эндпоинты и пишет %APPDATA%\Mila\warp-awg.yaml (формат mihomo).
# После этого перезапустите Mila — режимы WARP AWG и MASQUE подхватят профиль сами.
[CmdletBinding()]
param(
  [string]$DataDir = (Join-Path $env:APPDATA 'Mila'),
  [string]$Proto = 'awg31',
  [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$ws = Join-Path $root 'runtime\warpscout\warpscout.exe'
if (-not (Test-Path -LiteralPath $ws)) {
  throw "warpscout.exe не найден: $ws. Сначала: powershell -ExecutionPolicy Bypass -File scripts\fetch-runtime.ps1"
}
New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
$account = Join-Path $DataDir 'warpscout-account.json'
$profile = Join-Path $DataDir 'warp-awg.yaml'

if ($Force -or -not (Test-Path -LiteralPath $account)) {
  Write-Host '== warpscout register (WARP + MASQUE device) =='
  & $ws register -a $account -plain
  if ($LASTEXITCODE -ne 0) { throw "warpscout register завершился с кодом $LASTEXITCODE" }
} else {
  Write-Host "аккаунт уже есть: $account (пересоздать: -Force)"
}

if ($Force -or -not (Test-Path -LiteralPath $profile)) {
  Write-Host "== warpscout scan -p $Proto (поиск эндпоинтов и выходов) =="
  & $ws scan -a $account -p $Proto -plain -no-report -conf $profile -conf-type mihomo
  if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $profile)) {
    throw "warpscout scan не создал профиль (код $LASTEXITCODE). Попробуйте ещё раз или другой -Proto (awg31|awg|wg)"
  }
} else {
  Write-Host "профиль уже есть: $profile (пересоздать: -Force)"
}

Write-Host ''
Write-Host "Готово. Файлы в ${DataDir}:"
Write-Host '  warpscout-account.json — аккаунт WARP + MASQUE-устройство'
Write-Host "  warp-awg.yaml          — эндпоинты $Proto для mihomo"
Write-Host 'Перезапустите Mila: WARP AWG и MASQUE подхватят профиль автоматически.'
