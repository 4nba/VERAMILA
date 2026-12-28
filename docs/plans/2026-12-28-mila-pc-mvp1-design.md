# Mila — MVP-1 дизайн (PC-клиент в духе Vela Mirel)

Дата: 2026-12-28
Статус: согласовано с пользователем (старт MVP-1).

## Цель

Один Windows-клиент с одним экраном и одной кнопкой: режимы **DPI**, **Гибрид**,
**WARP AWG** (MASQUE — заглушка до MVP-2), канарейки доступности (Gemini,
OpenAI, YouTube, Discord, GitHub) и egress-регион. Без PowerShell-задач,
без двух ядер и без синхронизации профилей.

## Границы MVP-1

Входит:
- Tauri 2 (Rust + web-UI без сборщика), проект в `C:\projects\Mila YO`.
- Режимы: `dpi` (winws.exe + WinDivert), `awg` (mihomo + AWG 3.1 из импортированного
  WARP-профиля), `hybrid` (mihomo на системном прокси + winws для прямого трафика).
- Канарейки + egress (`cloudflare.com/cdn-cgi/trace`), лог, настройки (стратегия DPI,
  порт, ID профиля).
- Импорт WARP-профиля и upc-релеев (AI-EXIT) из `C:\projects\WARPSCOUT` при первом
  запуске в `%APPDATA%\Mila` (секреты не коммитятся).
- `mila-dpi.exe` — UAC-helper для winws (запуск через `runas`, остановка файлом
  `run/dpi.stop`, слежение за родителем).

Не входит (MVP-2/3):
- TUN/Wintun и per-app/per-domain маршрутизация на уровне пакетов.
- MASQUE (usque), Telegram-прокси (кнопка-заглушка).
- Автоподбор стратегий и эндпоинтов, установщик, служба, автообновление.
- Нативное ядро VelaMirel (vela-tun/vela-awg/vela-dpi/vela-dns) — MVP-3.

## Архитектура

```
ui/ (HTML/CSS/JS)  ──invoke──►  src-tauri (Tauri 2)
                                   │
                                   ├─ orchestrator (state machine, logs)
                                   ├─ profile/settings (serde, %APPDATA%\Mila)
                                   ├─ mihomo (YAML generation, child process, :9099 API)
                                   ├─ dpi (job JSON → ShellExecuteW runas → mila-dpi.exe)
                                   ├─ sysproxy (HKCU Internet Settings + WinINet refresh)
                                   └─ canary (ureq: direct / via mihomo mixed-port)
runtime/
  mihomo/mihomo.exe          1.19.35
  zapret/winws.exe + WinDivert*.{dll,sys} + bin/*.bin + lists/* + strategies/*.json
  warpscout/warpscout.exe    0.19.0 (резерв на MVP-2)
  tgws/TgWsProxy.exe         (MVP-2)
```

Данные: `%APPDATA%\Mila\` — `settings.json`, `warp-awg.yaml`, `relays/upc-openai.yaml`,
`strategies/`, `cache/`, `logs/`, `run/`.

## Потоки

- **DPI**: остановить mihomo, выключить системный прокси → `dpi::launch` (UAC) →
  helper запускает `winws.exe` с аргументами из `strategies/<id>.json`
  (плейсхолдеры `{BIN}`→`bin\`, `{LISTS}`→`lists\`, cwd = `runtime/zapret`) →
  канарейки напрямую.
- **AWG**: остановить DPI → сгенерировать `cache/mihomo-awg.yaml` (proxies из
  `warp-awg.yaml`, группы `WARP-AUTO`/`RELAY-EXIT`/`AI-EXIT`, DNS fake-ip + DoH,
  rules: RU/private → DIRECT, AI → AI-EXIT/RELAY-EXIT, остальное → WARP-AUTO) →
  запустить `mihomo.exe -f` → ждать `/version` на `127.0.0.1:9099` → включить
  системный прокси на `127.0.0.1:7897` → канарейки через прокси.
- **Гибрид**: AWG + DPI одновременно; канарейки `youtube`/`discord` — напрямую
  (проверяют DPI), `gemini`/`openai`/`github` — через прокси.
- **Стоп/выход**: остановить DPI (stop-файл + ожидание), остановить mihomo,
  выключить/восстановить системный прокси.

## Безопасность и устойчивость

- Ключи WARP и провайдер релеев — только в `%APPDATA%\Mila`, не в git.
- Перед включением системного прокси сохраняется бэкап `run/sysproxy.backup.json`;
  при старте приложения и при выходе — восстановление.
- Занятые порты (7897/9099 и др.) проверяются до старта, ошибка понятная.
- Если helper/winws умер — статус в UI обновляется из `run/dpi.status.json`.
- `runtime/` не коммитится (крупные бинарники), поднимается скриптом
  `scripts/prepare-runtime.ps1` из локальных источников.

## Критерии приёмки MVP-1

1. `cargo test` в `src-tauri` — зелёный (config gen, profile import, canary, dpi args).
2. `cargo build` собирает `mila.exe` и `mila-dpi.exe`.
3. Smoke: `Orchestrator::connect("awg")` поднимает mihomo, `/version` отвечает,
   канарейки через прокси проходят (YouTube/GitHub/Gemini — по факту), `disconnect`
   всё останавливает и возвращает системный прокси.
4. GUI открывается, показывает статус, переключает режимы, рисует канарейки и лог.
