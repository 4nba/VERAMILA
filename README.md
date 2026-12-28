# Mila — MVP-1 (PC-клиент в духе Vela Mirel)

Один Windows-клиент: режимы **DPI** (zapret/winws + WinDivert), **WARP AWG**
(mihomo + AmneziaWG 3.1), **Гибрид** (mihomo на системном прокси + zapret для
прямого трафика), канарейки доступности (Gemini, OpenAI, YouTube, Discord,
GitHub) и egress-регион.

- Дизайн: [docs/plans/2026-12-28-mila-pc-mvp1-design.md](docs/plans/2026-12-28-mila-pc-mvp1-design.md)
- План: [docs/plans/2026-12-28-mila-pc-mvp1-plan.md](docs/plans/2026-12-28-mila-pc-mvp1-plan.md)

## Быстрый старт

```powershell
# 1. Разложить движки в runtime/ (mihomo, warpscout, zapret, tgws, стратегии)
powershell -ExecutionPolicy Bypass -File .\scripts\prepare-runtime.ps1

# 2. Сборка
cd src-tauri
cargo build

# 3. Запуск
.\target\debug\mila.exe
```

При первом запуске WARP-профиль и AI-релеи импортируются из
`C:\projects\WARPSCOUT` в `%APPDATA%\Mila` (ключи в git не попадают).
Для DPI-режима Windows покажет UAC-запрос (WinDivert требует прав администратора).

## Статус MVP-1 (28.12.2026)

- [x] `scripts/prepare-runtime.ps1` — движки разложены в `runtime/`, стратегии `default` и `alt6` (57 args, без игровых и user-листов).
- [x] Rust-ядро: `mihomo` (генерация YAML + процесс + API), `dpi` (стратегии, job, UAC-helper `mila-dpi.exe`), `sysproxy` (HKCU + WinINet, бэкап/восстановление), `canary` (Gemini, OpenAI, YouTube, Discord, GitHub + egress), `orchestrator` (3 режима, откат при ошибке), `profile`/`settings`/`paths`.
- [x] Tauri 2 + UI (тёмная тема, орб-кнопка, режимы DPI/Гибрид/AWG/MASQUE, канарейки, egress, журнал, настройки).
- [x] `cargo test`: **21/21 passed** (включая реальный smoke: `connect("awg")` → mihomo :7897/:9099 → канарейки → `disconnect`).
- [x] `cargo build`: `mila.exe` + `mila-dpi.exe`; GUI запущен и отрисован (проверено скриншотом).

### Результат smoke-теста AWG (реальный трафик)

| Канарейка | via proxy | Результат |
|---|---|---|
| YouTube | proxy | 200 OK (6.6 с холодный) |
| Discord | proxy | 200 OK (290 мс) |
| GitHub | proxy | 200 OK (6.6 с холодный) |
| Gemini | proxy (RELAY-EXIT) | ✗ таймаут/EOF — нужно чинить AI-выход |
| OpenAI API | proxy (RELAY-EXIT) | ✗ таймаут/EOF — нужно чинить AI-выход |

Egress через WARP AWG: `ip=104.28.245.234 loc=RU colo=ARN warp=on` — поэтому AI-домены
и уходят в `RELAY-EXIT` (upc-релеи); в smoke-тесте они не ответили за 12 с — это
задача следующей итерации (проверить живость релеев/таймауты/цепочку AWG→релей).

### Что ещё не проверено вживую

- **DPI-режим (winws + WinDivert)**: стратегии и job-файл проверены тестами, но запуск
  `mila-dpi.exe` идёт через UAC-запрос (`runas`) — нужен клик пользователя в GUI.
- **Гибрид**: композиция AWG + DPI проверяется после живого запуска DPI.
