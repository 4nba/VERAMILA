# Финальное ревью VERAMILA (Mila) — 29.12.2026

Репозиторий: **https://github.com/4nba/VERAMILA** (публичный, MIT).
Ветка: `main`. Приложение: Tauri 2 + Rust, Windows 10/11 x64.

## 1. Что проверено

### Сборка и тесты
- `cargo clippy --all-targets` — без предупреждений (CI: `-D warnings`).
- `cargo test -- --test-threads=1` — **59 passed, 0 failed** (последний полный
  прогон 01.01.2027, включая живые smoke-тесты AWG с занятым портом (fallback),
  MASQUE / AI SNI-exit / Telegram WS / one-click обновления движков, проверки
  тела/16-КБ обрезки и пер-доменный резолв Antigravity SNI-прокси).
- `node --check ui/app.js` — ок; все 35 id из JS присутствуют в HTML.
- Release-сборка: `mila.exe` ~12.4 МБ, `mila-dpi.exe` ~2.6 МБ; портативный
  `dist/Mila-0.1.0-win64.zip` — 58.2 МБ (в git не входит, собирается
  `scripts/make-dist.ps1`).
- CI (`.github/workflows/ci.yml`): Windows runner, `node --check` + clippy.

### Функциональность (подтверждено живыми прогонами)
| Блок | Статус | Доказательство |
|---|---|---|
| **DPI** (zapret 1.10.4, winws + WinDivert) | работает | 22 стратегии разобраны из `general*.bat`; DPI-режим и Автопилот проверялись ранее живыми прогонами; канарейки YouTube/Discord/GitHub |
| **zapret2 / winws2 2.0.0** | поддержка готова, живой DPI ждёт UAC-клика | 24/24 стратегии разобраны в temp-runtime (57–84 args), хелпер выбирает `winws.exe`/`winws2.exe`; переключение `fetch-runtime.ps1 -ZapretVersion 2.0.0` |
| **WARP AWG** (mihomo 1.19.36, AmneziaWG 3.1) | работает | живой smoke: YouTube 200, Discord 200, GitHub 200, Gemini 302, OpenAI 401; egress RU/ARN, warp=on |
| **WARP MASQUE** (8 эндпоинтов H3/H2, SNI) | работает | живой smoke: YouTube/Discord/GitHub 200, Gemini 302, OpenAI 401 |
| **Системный TUN (Wintun 0.14.1)** | работает (живые тесты 29.12, включая 21:33 на сборке с авто-портом и фиксом гонки) | адаптер `Meta`, маршрут `0.0.0.0/0 → 198.18.0.2`; UAC-клик → `mihomo TUN готов (Wintun): mixed :7898` → **автоматические канарейки 5/5 зелёные** (Gemini 302, OpenAI 401, YouTube/Discord/GitHub 200, egress RU/ARN warp=on); curl напрямую через TUN — те же коды; трафик процессов в логе `WARP-AUTO[WARP-AWG-*]`, `vk.ru → DIRECT` |
| **AI-выход SNI-proxy** | работает | webshift `31.31.207.68` DoT-discovery + обязательный WebPKI TLS-probe, fallback bezmezhau; `hosts: '+.domain'` + `DIRECT`; кэш `ai-exit.json` 30 мин; Gemini 302, OpenAI 401 при egress RU |
| **Telegram-прокси** (tg-ws-proxy-rs 2.9.1) | работает | запуск/остановка, `tg://proxy` ссылка с кнопкой «Копировать» |
| **Per-app / per-domain** | работает | `PROCESS-NAME,<exe>,<group|DIRECT>`, `DOMAIN-SUFFIX`, `find-process-mode: strict`, санитайзеры (100 процессов / 200 доменов) |
| **TUN + per-app** | работает | `PROCESS-NAME` в TUN-режиме (find-process-mode strict), подтверждено логом mihomo |
| **Трей / close-to-tray / single-instance** | проверено вживую | `WM_CLOSE` скрывает окно, процесс жив; второй запуск показывает окно первого |
| **Установщик** | проверен в temp-каталоге | `install.ps1` / `uninstall.ps1`: файлы, ярлыки, автозапуск, чистое удаление |
| **Обновления движков** | проверено | `engines.json`, GitHub latest check, суточная фоновая проверка, one-click `update_engines` (`fetch-runtime.ps1 -Latest`) |
| **Автопилот DPI** | проверено логикой/UI/живыми пробами | порядок `default → alt6 → alt → alt2..N → ...`, 4 пробы (YouTube, Discord, GitHub, YouTube CDN 16 КБ), чтение тела ответа, подтверждение победителя после переключения (иначе перебор продолжается), дедлайн 420 с |
| **UX** | проверено | однопанельный дашборд 1040×760 без прокрутки; метрики 1024×665: `appScroll 665/665`; реальный скриншот WebView2 `docs/screenshots/ui-live-1040.png` |

### Безопасность и гигиена репозитория
- Секретов в git нет: `git grep` по ключам/токенам — только тестовые заглушки
  (`AAAA…=`, `"PK"`), реальные `warp-awg.yaml`, `masque-account.json`,
  `tg.json`, `ai-exit.json` живут только в `%APPDATA%\Mila`.
- `.gitignore`: `runtime/`, `dist/`, `target/`, `*.log`, `.env`, `/secrets/`.
- Привилегированный хелпер `mila-dpi.exe`: закрепляет движки относительно
  своего exe, игнорирует env/job exe/cwd; TUN-конфиг — только `*.yaml` внутри
  `<data>\cache`; Job Object `KILL_ON_JOB_CLOSE` для mihomo/winws; GUI не
  требует прав администратора.
- DoT-discovery для webshift (просроченный сертификат) принимается только для
  получения IP, каждый IP обязан пройти TLS-handshake с WebPKI-валидацией;
  приватные/служебные/Google-диапазоны отбрасываются.
- Системный прокси: бэкап перед изменением и восстановление при отключении,
  а также при следующем запуске после краша (`restore_if_backup_exists`).
- Лицензия: MIT (`LICENSE`); в README перечислены сторонние движки и их
  лицензии (скачиваются скриптами, в репозитории не хранятся).

### Найдено и исправлено за время итераций (сводка)
1. **TUN-гонка старта** (живой тест 29.12): контроллер/mixed-порт открываются
   на ~3 с раньше Wintun-адаптера; канарейки падали с `os error 10053`.
   Исправлено: хелпер пишет `state=starting` до маркера `Tun adapter
   listening at:` (fallback 12 с), GUI ждёт `running` + контроллер.
2. **mihomo не падает при ошибке TUN** — хелпер ловит `Start TUN listening
   error` / `configure tun interface` в логе, убивает mihomo и отдаёт ошибку.
3. **DNS-петля TUN**: `direct-nameserver` в TUN-режиме заменён с `system` на
   DoH IP (`1.1.1.1`/`8.8.8.8`).
4. **AI hosts**: `openai.com` → `+.openai.com` (покрытие `api.openai.com`).
5. **Автопилот**: алфавитная сортировка ID ставила `alt10` раньше `alt2`, а
   `default` — в середину; введён явный ранг + ранняя остановка на 3/3.
6. **UX**: настройки уезжали под сгиб (колонка 280px, >900px высоты);
   переверстано в однопанельный дашборд (см. `docs/UX_RESEARCH.md`).
7. **Job Object** для дочерних движков — падение хелпера снимает TUN/маршруты.
8. **Порт 7897 занят Clash Verge → «не включается»** (живой случай 29.12, 21:01):
   Mila падала с «порт 7897 (mixed-port) занят». Исправлено: `ensure_free_ports()`
   при подключении автоматически выбирает следующий свободный mixed/controller
   порт, логирует WARN, сохраняет в `settings.json`, UI обновляет поле порта;
   ошибка подключения теперь дублируется toast-сообщением. Проверено unit-тестом
   и живым smoke_awg с принудительно занятым портом (канарейки 5/5 зелёные).
9. **Пробы стали строже (идеи из portmaster-rust, 01.01.2027)**:
   `canary.rs` читает тело ответа (8 КБ / 48 КБ для CDN) и валит пробу при обрыве
   потока; добавлена проба `youtube_cdn` (≥18 КБ, детект 16-КБ DPI-обрезки) в
   Автопилот (4/4); победитель Автопилота перепроверяется после переключения,
   при провале перебор продолжается. Разбор —
   `docs/RESEARCH_PORTMASTER_RUST.md`. Тесты: +2 (`probe_reads_body_and_detects_16k_cap`,
   `autopilot_selected_probes_include_youtube_cdn_16kb`).
10. **Дефолтные порты перенесены с 7897/9099 на 17897/19099** (29.12.2026):
   старый дефолт совпадал с Clash Verge. При запуске старые сохранённые пары
   7897/9099 и авто-пара 7898/9099 мигрируют на 17897/19099 и сохраняются;
   пользовательские пары (например, 7897/9100) не трогаются. Авто-fallback при
   занятости порта остаётся. Покрыто тестом
   `legacy_default_ports_migrate_to_new_defaults`.
11. **Antigravity и пер-доменный SNI-прокси (01.01.2027)**: по свежим гайдам
   (`RixyPow/netzapret`, `vezlin1/antigravity-bypass-russia`,
   `lobzik645/LunaPatcher`, `itdoginfo/allow-domains` и др.) `AI_DOMAINS`
   расширены с 45 до 106 доменов (Antigravity API + OAuth + Gemini-экосистема).
   Найдено и исправлено: единый IP webshift `31.31.207.68` не обслуживает
   `antigravity.googleapis.com`, `antigravity-pa`, `aicode`, `www.googleapis.com`,
   `oauth2.googleapis.com`, `jnn-pa`, `geller-pa` и др. — теперь каждый домен
   валидируется отдельным TLS-хендшейком по пулу из 6 SNI-прокси (104/106
   получили IP: webshift 39, pereval 48, bezmezhau 6, magicdns 11), кэш v2.
   `accounts.google.com` намеренно вне SNI-исключения (капча). Разбор —
   `docs/RESEARCH_ANTIGRAVITY.md`.
12. **make-dist.ps1**: staging + синхронизация поверх заблокированных файлов
   (running Mila/tg-ws-proxy, загруженный `WinDivert64.sys`) + проверка полноты
   dist; предотвращена порча `dist` при сборке на работающей Mila.

## 2. Известные ограничения (не блокируют релиз)

- **Живой DPI на winws2 2.0.0** не проверялся (нужен UAC-клик; парсер и
  хелпер готовы, `winws2.exe` имеет манифест requireAdministrator).
- **Self-update приложения** не реализован (движки обновляются; для
  self-update нужен собственный подписанный релизный канал; GitHub Release с
  zip не публиковался — `dist/` в `.gitignore`).
- **TUN-стек** — mihomo (sing-tun/Wintun), не нативный smoltcp-роутер
  VelaMirel; per-flow логика vela-tun не портирована.
- Сборка не подписана (SmartScreen предупредит при первом запуске).
- Локализация только русская.

## 3. Итог

Код готов к публикации в `4nba/VERAMILA`: чистая история коммитов, MIT,
CI, документация (README, REVIEW, UX_RESEARCH, GUIDES_RESEARCH,
COMPARE_MILA_YO, PORTABILITY_AND_UPDATES, FINAL_REVIEW), 54 зелёных теста,
clippy чист, живые проверки TUN/AWG/MASQUE/AI/Telegram/UX зафиксированы.
