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

## Статус

MVP-1 в разработке (см. план).
