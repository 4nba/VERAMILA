# VERAMILA (Mila) — Windows-клиент для обхода DPI и цензуры

Репозиторий: **https://github.com/4nba/VERAMILA** · лицензия MIT (см. [LICENSE](LICENSE)) ·
финальное ревью: [docs/FINAL_REVIEW.md](docs/FINAL_REVIEW.md).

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

## MVP-1.5 (28.12.2026, после ревью)

- **Автопилот DPI**: кнопка «Автопилот DPI» — один UAC-запрос, elevated-хелпер
  перебирает все стратегии из `runtime/zapret/strategies/*.json`, прогоняет прямые
  канарейки YouTube / Discord / GitHub, оставляет лучшую (score, затем меньше
  суммарное время), сохраняет её в настройках и переводит клиент в режим DPI.
  Подробности скоринга — в `src-tauri/src/bin/mila-dpi.rs`.
- **Telegram-прокси**: sidecar `tg-ws-proxy-rs` v2.9.1 (MIT, Rust, sha256 закреплён
  в `scripts/prepare-runtime.ps1`) — кнопка «Включить» в блоке «Telegram-прокси»,
  ссылка `tg://proxy?...` показывается в UI, секрет хранится в `%APPDATA%\Mila\tg.json`.
  Работает независимо от режима VPN/DPI.
- **AI-EXIT fallback**: группа `AI-EXIT` (`fallback`: `RELAY-EXIT` → `WARP-AUTO`,
  health-check `api.openai.com/v1/models` → 401). Исправлены фильтр `RELAY-EXIT`
  (`🌍`, без `🇷🇺|TEL`) и DNS (`proxy-server-nameserver: [system]` и др.).
  Сейчас релеи `*.llimonix.pw` недоступны с этой сети (TCP 443 закрыт) — канарейки
  Gemini/OpenAI честно показывают ✗; см. `docs/REVIEW-2026-12-28.md`.
- **Безопасность elevated-хелпера**: `mila-dpi.exe` больше не доверяет `exe/cwd/run_dir`
  из job-файла — движок закреплён за `<runtime>/zapret/winws.exe` рядом с exe,
  каталог состояния берётся из `--run-dir` командной строки.
- **Проверка**: `cargo test -- --test-threads=1` — **26 passed**;
  `cargo clippy --all-targets` — чисто; GUI проверен скриншотом.
- **Ревью**: [docs/REVIEW-2026-12-28.md](docs/REVIEW-2026-12-28.md).

## MVP-2 (частично, 28.12.2026)

- **Режим WARP MASQUE (H3 + H2)** — теперь полноценная 4-я кнопка, не заглушка:
  - MASQUE-аккаунт импортируется из `C:\projects\WARPSCOUT\warpscout-account-new.json`
    (секция `masque`) в `%APPDATA%\Mila\masque-account.json` (ключи в git не попадают);
  - mihomo получает 8 `type: masque` outbound'ов: 4 × QUIC (H3, без `network`) и
    4 × TCP (`network: h2`) на anycast-адресах Cloudflare, SNI настраивается в UI
    (`MASQUE SNI`, по умолчанию `www.apple.com`), группа `MASQUE-AUTO` (url-test,
    timeout 8 с);
  - правила: RU/private → DIRECT, AI → `AI-EXIT`/`MASQUE-AUTO`, остальное → `MASQUE-AUTO`.
  - Живой smoke (`smoke_masque_connect_canaries_disconnect`): YouTube 200 (0.5 с),
    Discord 200 (0.48 с), GitHub 200 (0.44 с), egress `loc=RU colo=ARN warp=on`;
    Gemini/OpenAI ✗ (мёртвые upc-релеи + RU-выход WARP).
  - Полигон (mihomo `/group/.../delay`): H3 `162.159.198.2:443` — 1.7 с,
    H2 `162.159.198.2:1701` — 3.6 с, H2 `162.159.199.70:443` — 3.6 с.
- **Пользовательские списки доменов** (аналог фильтров VelaMirel): два поля в настройках —
  «Домены через туннель» (priority над AI/geo, идут в основную группу) и «Домены
  напрямую» (после AI, до `.ru/.su`). Ввод через пробел/запятую/перенос строки,
  нормализация (`https://`, `*.`, регистр), дедупликация, лимит 200 на список.
- **Настройка MASQUE SNI** в UI (валидируется, по умолчанию `www.apple.com`).
- **Проверка**: `cargo test -- --test-threads=1` — **33 passed**;
  `cargo clippy --all-targets` — чисто; GUI запущен (скриншот проверен).

### Что дальше (MVP-2 остаток)

Закрыто 29.12.2026: TUN-режим (Wintun) — см. раздел ниже; трей + close-to-tray;
установщик/деинсталлятор `scripts\install.ps1` / `uninstall.ps1`; суточная фоновая
проверка обновлений движков; per-app списки процессов (`PROCESS-NAME`).

Осталось:
- Живая проверка TUN и DPI на winws2 (нужен клик UAC; логика и конфиги проверены
  автотестами и не-elevated прогоном хелпера).
- Нативный per-flow TUN-роутер как в VelaMirel (smoltcp/vela-tun) — сейчас TUN
  работает через mihomo + Wintun, чего достаточно для системного перехвата и
  per-domain/per-app правил.
- Служба Windows (сейчас UAC-хелпер по требованию).
- Self-update приложения (после собственного релиз-канала/подписи; движки уже
  обновляются кнопкой).

## AI-выход через SNI-proxy (как AiSmartDns в VelaMirel) — 28.12.2026

Проблема: AI-сервисы (Gemini, OpenAI, Claude…) геоблокируют РФ, а WARP/MASQUE выходит
с `loc=RU`, плюс upc-релеи `*.llimonix.pw` сейчас недоступны (TCP 443 закрыт).
Решение — **SNI-proxy** (та же идея, что в `vela-dns` → `AiSmartDns`):

- Новый модуль `src-tauri/src/ai_exit.rs`: резолвит AI-домены через DNS-over-TLS:
  1. **webshift** `d.webshiftvpn.ru` (31.31.207.68:853) — один SNI-proxy IP на все
     AI-домены. Сертификат DoT у webshift просрочен, поэтому для discovery он
     принимается без проверки, но **каждый полученный IP обязан пройти настоящий
     TLS-handshake с WebPKI-проверкой** для `gemini.google.com` и `api.openai.com` —
     подмена DNS-ответа не пройдёт;
  2. fallback **bezmezhau** `dns.bezmezhau.com` (143.20.64.55:853, валидный сертификат) —
     по-доменный резолв + TLS-проба.
- Найденные пары `домен → IP` кэшируются в `%APPDATA%\Mila\ai-exit.json` (TTL 30 мин,
  при сбое сети используется устаревший кэш).
- mihomo-конфиг (AWG / MASQUE / Hybrid) получает:
  - `hosts: { '+.gemini.google.com': 31.31.207.68, '+.openai.com': 31.31.207.68, … }`
    (`+.domain` покрывает домен и поддомены — `api.openai.com` идёт через `+.openai.com`);
  - правила `DOMAIN-SUFFIX,<ai-домен>,DIRECT` **раньше** AI-EXIT/RELAY/MATCH: TCP идёт
    напрямую на SNI-proxy IP, TLS SNI остаётся исходным (`gemini.google.com`), прокси
    выходит из не-РФ страны.
- Канарейка Gemini проверяется без follow-redirect: `302` от `gemini.google.com` =
  маршрут жив (редирект ведёт на `google.com/sorry` — анти-бот Google, не геоблок);
  OpenAI — `401` (не `403`).
- **Живой результат** (`smoke_awg` / `smoke_masque`, 28.12.2026):
  Gemini **302** (0.84 с) ✓, OpenAI **401** (0.90 с) ✓, YouTube/Discord/GitHub ✓ —
  все 5 канареек зелёные при egress WARP `loc=RU`.
- Из зависимостей добавлены `rustls` (ring) и `webpki-roots` — используются для
  DoT-клиента и TLS-валидации SNI-proxy.
- Замечание: общий IP webshift иногда получает у Google капчу «unusual traffic»
  (302 → `/sorry`, после перехода 429) — это анти-бот, не геоблок; API-хосты
  (`generativelanguage.googleapis.com`, `api.openai.com`) и остальные AI-домены
  работают через тот же hosts-override.

## Поддержка zapret2 / winws2 (Flowseal 2.x) — 28.12.2026

- `prepare-runtime.ps1` сам определяет поколение zapret по `bin\winws.exe` (1.x) или
  `bin\winws2.exe` (2.x). Для 2.x копируются `winws2.exe`, `cygwin1.dll`,
  `lua\*`, `bin\*.bin`, `lists\*`; парсер .bat понимает `--lua-init=@"%LUA%..."`,
  значения в кавычках с пробелами (`--name="Domain Quic"`), пустые строки внутри
  переносов `^`, выбрасывает `%YoutubeWS*%`/`%GameFilter*%`/`*-user.txt`.
  Плейсхолдеры: `{BIN}`→`bin\`, `{LISTS}`→`lists\`, `{LUA}`→`lua\`.
- `dpi.rs`: `engine_exe()` и `mila-dpi.exe` используют `winws.exe` или `winws2.exe`
  (что лежит в `runtime\zapret`), `resolve_args` разворачивает `{LUA}`.
- Проверено на Flowseal 2.0.0 (сборка в temp-runtime): **все 24** стратегии
  (`default`, `ALT`, `ALT2..ALT14`, `EXP`, `FAKE TLS AUTO*`, `SIMPLE FAKE*`)
  разобраны без `%`-остатков (57–84 args: `--wf-tcp-out=...`,
  `--lua-init=@{LUA}blobs.lua`, `--name=Domain Quic`,
  `--lua-desync=fake:blob=quic_google:repeats=6` и т.д.).
- По умолчанию комплект остаётся на zapret **1.10.4** (winws.exe, живой DPI на нём
  уже проверялся). Переключение на 2.0.0:
  `scripts\fetch-runtime.ps1 -ZapretVersion 2.0.0` (обратно — `-ZapretVersion 1.10.4`).
  `winws2.exe` требует elevation (манифест requireAdministrator) — запускается
  через тот же UAC-хелпер `mila-dpi.exe`; живой DPI-прогон на winws2 требует
  UAC-клика пользователя.
- Проверка обновлений: zapret 2.0.0 показывается с пометкой «смена поколения DPI
  вручную» (кнопка «Обновить движки» `-Latest` zapret не меняет).

## Переносимость, установка на другой ПК, обновления (28.12.2026)

Подробно: [docs/PORTABILITY_AND_UPDATES.md](docs/PORTABILITY_AND_UPDATES.md).

- **Портативная сборка**: `scripts\make-dist.ps1` → `dist\Mila-0.1.0-win64.zip` (~57 МБ):
  `mila.exe`, `mila-dpi.exe`, `runtime\` (mihomo 1.19.36, zapret winws 1.10.4 + стратегии,
  warpscout 0.19.0, tg-ws-proxy-rs 2.9.1), `scripts\`, `INSTALL.txt`.
  На другом ПК: распаковать и запустить `mila.exe` — DPI, Telegram-прокси и канарейки
  работают сразу; для WARP AWG/MASQUE — скопировать `%APPDATA%\Mila` со старого ПК
  или выполнить `scripts\bootstrap-warp.ps1` (регистрирует WARP-аккаунт через
  `warpscout register` и генерирует `warp-awg.yaml` через
  `warpscout scan -p awg31 -conf ... -conf-type mihomo`; формат проверен).
- **Онлайн-загрузка движков на чистой машине**: `scripts\fetch-runtime.ps1` качает
  закреплённые релизы (mihomo v1.19.36 compatible, Flowseal 1.10.4, warpscout 0.19.0,
  tg-ws-proxy-rs v2.9.1 с sha256) и раскладывает `runtime\` (проверено: обновило
  mihomo 1.19.35 → 1.19.36, тесты 35/35 зелёные).
- **Автозапуск при входе в Windows** — галочка в настройках (HKCU\...\Run, значение
  `Mila`), юнит-тест реестра; **сингл-инстанс** (повторный запуск фокусирует окно).
- **Автообновление**: встроенного фонового автообновления пока **нет** (нет
  собственного релиз-канала/подписи; движки обновляются скриптом
  `fetch-runtime.ps1` вручную). План внедрения и риски — в
  `docs/PORTABILITY_AND_UPDATES.md`.
- **Проверка обновлений движков в приложении**: кнопка «Проверить обновления
  движков» в настройках — `engines.rs` читает `runtime\engines.json` (пишется
  `prepare-runtime.ps1`) и сравнивает с `releases/latest` GitHub (mihomo,
  Flowseal zapret, warpscout, tg-ws-proxy-rs); результат — в журнале. Проверка
  только читает и сообщает; zapret 2.0.0 (winws2) показывается с пометкой «не
  поддерживается парсером, остаёмся на 1.10.4» и не применяется. Живой тест:
  mihomo 1.19.36 / warpscout 0.19.0 / tg-ws-proxy-rs 2.9.1 — актуальны,
  zapret 1.10.4 → 2.0.0 (не auto).
- **Обновление движков в один клик**: кнопка «Обновить движки» — приложение
  останавливает активный режим и Telegram-прокси и запускает
  `scripts\fetch-runtime.ps1 -Latest` (последние совместимые релизы mihomo /
  warpscout / tg-ws-proxy-rs; zapret закреплён на 1.10.4), затем перечитывает
  `engines.json` и проверяет окружение. Проверено smoke-тестом
  `smoke_update_engines_to_latest` (Rust → PowerShell → runtime → engines.json).
  Попутно исправлено: дочерний `powershell.exe` получает очищенный
  `PSModulePath` (иначе из pwsh 7 наследуются несовместимые модули) и
  `Expand-Archive` без `-Force` (2-аргументная перегрузка работает везде).
- **Проверка**: `cargo test` — **35 passed**, clippy чисто, release-сборка собрана,
  портативный комплект проверен запуском из `dist\Mila` с чистыми `%APPDATA%`
  (в т.ч. сценарий без WARPSCOUT — приложение стартует, пишет понятные WARN в лог).

## TUN-режим (Wintun) и закрытие бэклога — 29.12.2026

- **Системный TUN (Wintun)** для режимов WARP AWG / MASQUE / Гибрид — галочка
  «Системный TUN (Wintun) вместо системного прокси» в настройках:
  - `mihomo` получает `tun: { enable: true, stack: mixed, auto-route: true,
    auto-detect-interface: true, mtu: 1500, dns-hijack: [any:53, tcp://any:53] }`;
    системный прокси не включается, весь трафик (TCP/UDP/DNS) идёт через Wintun,
    per-domain/per-app правила (`DOMAIN-SUFFIX`, `PROCESS-NAME`) работают как раньше;
  - **Wintun 0.14.1** (`wintun.dll`, SHA-256 закреплён) кладётся рядом с
    `runtime\mihomo\mihomo.exe` скриптом `prepare-runtime.ps1`; `make-dist.ps1`
    требует его в сборке;
  - mihomo с TUN требует прав администратора, поэтому его запускает тот же узкий
    UAC-хелпер `mila-dpi.exe --tun-job ...` (GUI остаётся без админа):
    хелпер сам находит `runtime\mihomo\mihomo.exe` и `wintun.dll` относительно
    своего exe, принимает только `*.yaml` внутри `%APPDATA%\Mila\cache`, пишет
    `run\tun.pid`/`run\tun.status.json`, ведёт `logs\mihomo-tun.log`, а дочерний
    mihomo привязан к Job Object с `KILL_ON_JOB_CLOSE` (падение/убийство хелпера
    снимает адаптер и маршруты, а не оставляет систему без сети);
  - в TUN-конфиге `direct-nameserver` заменён с `[system]` на DoH IP
    (`https://1.1.1.1/dns-query`, `https://8.8.8.8/dns-query`), иначе системный
    резолвер указывает на TUN-DNS-перехват mihomo и получается петля;
  - **важная находка**: при ошибке создания TUN-адаптера mihomo не завершается,
    а продолжает работать с контроллером и mixed-портом (в логе
    `Start TUN listening error: configure tun interface: Access is denied.`).
    Хелпер теперь читает лог mihomo, ловит эту строку, убивает mihomo и отдаёт
    `state=stopped` с текстом ошибки — GUI не покажет «подключено» без TUN;
  - **гонка старта (найдена на живом тесте 29.12)**: контроллер и mixed-порт
    открываются на ~3 с раньше Wintun-адаптера; канарейки, запущенные в это
    окно, падали с `os error 10053`. Теперь хелпер пишет `state=starting` до
    маркера `[TUN] Tun adapter listening at:` в логе mihomo (fallback — 12 с без
    ошибок), а GUI ждёт `running` и только потом запускает канарейки;
  - **живой тест 29.12 (WARP AWG + TUN, UAC)**: адаптер `Meta` поднят, маршрут
    `0.0.0.0/0 → 198.18.0.2`, трафик `browser.exe`/`Telegram.exe` идёт через
    `WARP-AUTO[WARP-AWG-5]`, `vk.ru` — `DIRECT`; curl напрямую (через TUN, без
    прокси): YouTube 200, GitHub 200, Gemini 302, OpenAI 401, egress
    `loc=RU colo=ARN warp=on`;
  - в гибриде с TUN будет два запроса UAC (TUN-хелпер и DPI-хелпер).
- **Трей и close-to-tray**: иконка в трее («Открыть Mila» / «Выход»), двойной
  клик открывает окно; крестик сворачивает в трей (проверено `WM_CLOSE`:
  процесс жив, окно скрыто; повторный запуск показывает окно первого экземпляра).
- **Установщик без админа**: `scripts\install.ps1` копирует `mila.exe`,
  `mila-dpi.exe`, `runtime\`, `scripts\` в `%LOCALAPPDATA%\Programs\Mila`,
  создаёт ярлык в меню «Пуск» (и на рабочем столе с `-DesktopDir`), по желанию
  `-Autostart`; `scripts\uninstall.ps1` удаляет всё (данные — только с `-PurgeData`).
  Проверено в temp-каталоге: установка → ярлыки → удаление.
- **Per-app маршрутизация**: поля «Приложения через туннель» / «Приложения
  напрямую» → `PROCESS-NAME,<exe>,<group>` / `DIRECT` сразу после `warpscout.exe`
  и до IP/доменных правил; `find-process-mode: strict`; нормализация имён
  (пути/кавычки/.exe, до 100 записей). Для PROCESS-NAME в TUN нужен
  `find-process-mode: strict` (уже включён).
- **Фоновая проверка обновлений движков** раз в сутки (маркер
  `cache\update-check.json`), результат в журнале; в один клик — «Обновить движки».
- **Исследование гайдов**: [docs/GUIDES_RESEARCH.md](docs/GUIDES_RESEARCH.md),
  сравнение с `4nba/Mila-YO` — [docs/COMPARE_MILA_YO.md](docs/COMPARE_MILA_YO.md).

### Все стратегии DPI + умный Автопилот (29.12.2026)

- `prepare-runtime.ps1` теперь разбирает **все** `general*.bat` из комплекта zapret
  (Flowseal 1.10.4 — 22 стратегии: `default`, `alt`, `alt2..alt13`, `alt6`, `exp`,
  `fake_tls_auto*`, `simple_fake*`; Flowseal 2.0.0 — 24, добавляется `alt14` и
  `fake_tls_auto_alt4`). Неподходящий `.bat` пропускается с `SKIP`-предупреждением,
  `default` обязателен. ID и имена нормализуются (`general (FAKE TLS AUTO).bat` →
  `fake_tls_auto`), выбор стратегии в настройках показывает все.
- **Порядок Автопилота**: `default` → `alt6` → `alt`, `alt2`, `alt3`, … (числовой
  порядок, не алфавитный) → остальные по алфавиту.
- **Пробы Автопилота (4/4)**: YouTube, Discord, GitHub и **YouTube CDN 16 КБ**
  (`i.ytimg.com`, минимум 18 000 байт — ловит DPI-обрезку TLS на 16 КБ); каждый
  проб теперь реально читает тело ответа (до 8 КБ, CDN — до 48 КБ), а не только
  HTTP-заголовки. При рабочем `default` кандидат подтверждается после
  переключения (повторный запуск + повторные пробы), и только тогда перебор
  останавливается; при провале подтверждения перебор продолжается. Общий дедлайн
  420 с на случай слабых кандидатов. Идеи — из `portmaster-rust` (см.
  [docs/RESEARCH_PORTMASTER_RUST.md](docs/RESEARCH_PORTMASTER_RUST.md)).
- Проверено: оба комплекта (1.10.4 в `runtime\`, 2.0.0 в temp-runtime) разобраны
  полностью, `dpi::tests::*` (включая `autopick_rank_orders_presets_naturally`),
  `canary::tests::probe_reads_body_and_detects_16k_cap` (локальный сервер: 20 КБ
  проходит, 4 КБ и обрезанный поток — нет) и
  `autopilot_selected_probes_include_youtube_cdn_16kb` зелёные.
- **Порты по умолчанию — 17897 (mixed) и 19099 (controller)** (29.12.2026):
  старые дефолты 7897/9099 совпадали с Clash Verge. При запуске сохранённые
  пары 7897/9099 и 7898/9099 (авто-fallback прошлой сборки) автоматически
  мигрируют на 17897/19099; пользовательские пары (например, 7897/9100) не
  трогаются.
- **Автовыбор свободного порта**: если `mixed-port` или `controller` занят
  другим приложением, Mila при нажатии ВКЛ сама берёт следующий свободный
  порт, пишет `WARN` в журнал и сохраняет его в `settings.json`; порт в поле
  настроек обновляется. Ошибка подключения дублируется toast-сообщением.
  Проверено: `busy_ports_fall_back_to_free_ones_and_persist`,
  `legacy_default_ports_migrate_to_new_defaults` и живой `smoke_awg` с занятым
  настроенным портом (fallback на следующий, канарейки зелёные).
- **Живой TUN 21:33** (сборка с авто-портом и фиксом гонки старта): UAC-клик →
  `mihomo TUN готов (Wintun): mixed :7898` → **автоматические канарейки 5/5
  зелёные** (Gemini 302, OpenAI 401, YouTube/Discord/GitHub 200, egress
  RU/ARN warp=on) без ручного «Проверить снова».
- **Проверка**: `cargo test -- --test-threads=1` — **59 passed, 0 failed**
  (новые: `tun_config_enables_tun_and_avoids_dns_loop`,
  `tun_configs_pass_mihomo_dash_t` — `mihomo -t` с TUN, `tun::tests::*`,
  `settings::*`), clippy чисто; не-elevated прогон `mila-dpi.exe --tun-job`:
  ошибка TUN в логе поймана, mihomo убит, статус `stopped` с ошибкой, `tun.pid`
  удалён; job-файл с конфигом вне `cache` отвергнут (`state=error`).
  Живой TUN с кликом UAC пользователь выполнил 29.12: адаптер поднят, трафик идёт
  через Wintun (см. выше); найденная при этом гонка старта исправлена.

## UX-редизайн: компактный интерфейс в одно окно (29.12.2026)

Подробно: [docs/UX_RESEARCH.md](docs/UX_RESEARCH.md) (метод `ui-ux-pro-max`,
аудит по скриншотам, DOM-метрики до/после). Скриншоты: `docs/screenshots/`.

- **Проблема «до»**: настройки стояли узкой колонкой 280px в правом нижнем углу
  (12 контролов в столбик → высота > 900px), при 1040×760 было видно только
  «Стратегия DPI» и часть «Порт»; остальное (SNI, домены, приложения, TUN,
  автозапуск, кнопки) уезжало под сгиб, страница скроллилась. Слева при этом
  пустовало место под карточкой «Управление».
- **Новая раскладка** (`ui/index.html`, `ui/styles.css`, `ui/app.js`):
  - topbar: бренд + чипы `TUN · Wintun` (только при активном TUN), egress, статус;
  - строка 1: «Управление» (296px: орб 106px, 4 пилюли режимов в одну линию,
    «Проверить снова» / «Автопилот DPI») + «Канарейки» (строки 28px, имя и домен
    в одну строку, эгресс полосой из 3 ячеек, Telegram-прокси с кнопкой
    **«Копировать»** для `tg://`-ссылки);
  - строка 2: «Настройки» (~62% ширины) в **3 колонки** — подключение (стратегия
    DPI, порт, MASQUE SNI, TUN, автозапуск) · домены · приложения; кнопки
    «Проверить обновления» / «Обновить движки» / «Сохранить» справа внизу;
    «Журнал» (~38% ширины) с внутренним скроллом;
  - всё помещается в 1040×760 без прокрутки страницы; на совсем низком окне —
    fallback-скролл, внутренние области (журнал, textarea) тянутся по высоте.
- **Иерархия и обратная связь**: градиент — только у подключённого орба и
  «Сохранить»; активный режим — тонированная пилюля; статус-чипы спокойные
  тонированные; канарейки показывают `✓/✕` (не только цвет); «Сохранить»
  disabled без изменений + индикатор «есть изменения / нет изменений»;
  «Обновить движки» — подтверждение вторым нажатием (5 с); ошибки/успех — toast
  вместо `alert()`; IP в эгрессе копируется кликом; футер убран.
- **Доступность/качество**: `:focus-visible` кольца, `aria-live` у статуса,
  `aria-label` орбы, `aria-pressed` у режимов, `role=alert` у баннеров,
  `role=log` + `tabindex` у журнала, `prefers-reduced-motion`, контраст
  `--muted` поднят до `#9aa3bf`, убрано дублирование «Отключено», `select`
  стратегий показывает имя без дублирующего id (id — в tooltip).
- **Проверка**: headless Chrome (viewport 1024×665 — жёстче реального 1040×760):
  `app.scrollHeight = clientHeight = 665`, горизонтального скролла нет;
  карточки control 296×304, canary 686×304, settings 636×294, logs 346×294;
  состояние с включённой Telegram-ссылкой +6px только на 665px viewport
  (в окне 760 — без скролла); `node --check ui/app.js` ок; все 35 id из
  `app.js` есть в `index.html`. Реальный скриншот окна WebView2:
  `docs/screenshots/ui-live-1040.png`.

## Antigravity (Google): домены, SNI-пул и маршрутизация (01.01.2027)

Подробный разбор гайдов и таблиц IP — [docs/RESEARCH_ANTIGRAVITY.md](docs/RESEARCH_ANTIGRAVITY.md).

- **Что нужно Antigravity**: backend-хосты `cloudcode-pa.googleapis.com`,
  `daily-cloudcode-pa.googleapis.com`, `antigravity*.googleapis.com`,
  `aicode*.googleapis.com`, `cloudaicompanion*`, `jetski-webchannel`, а также
  OAuth `www.googleapis.com` / `oauth2.googleapis.com` — они геоблокируются по IP.
  `accounts.google.com` намеренно **не** идёт через SNI-прокси (капча Google на
  общих IP).
- **`AI_DOMAINS` расширены с 45 до 106 суффиксов** (Antigravity IDE/desktop/CLI,
  Code Assist, Gemini/AI Studio/NotebookLM/Jules/Stitch/Flow/Opal + OAuth).
- **Исправлено скрытое окно регрессии**: раньше один IP webshift `31.31.207.68`
  раздавался всем AI-доменам, хотя webshift обслуживает только их часть (39 из
  106). Теперь `ai_exit.rs` (схема кэша v2) проверяет **каждый домен отдельным
  WebPKI TLS-хендшейком** по пулу из 6 проверенных SNI-прокси (pereval
  `144.31.159.185`, bezmezhau `31.58.216.201`/`143.20.64.55`, magicdns
  `109.120.187.249`, dagami `179.254.186.80`, luma `91.218.247.249`) + webshift
  discovery; 16 потоков, таймаут 1 с/кандидат. Итог: **104 из 106** доменов
  получили персональный SNI-IP (webshift 39, pereval 48, bezmezhau 6, magicdns 11),
  холодный резолв ~8 с, кэш 30 мин. Для `openai.com` / `oaistatic.com` /
  `oaiusercontent.com` TLS проверяется по реальным хостам (`api.openai.com`,
  `cdn.oaistatic.com`, `files.oaiusercontent.com`).
- **Правила mihomo**: `hosts: '+.domain': ip` + `DOMAIN-SUFFIX,<domain>,DIRECT`
  до AI-правил; остальные AI-домены → `AI-EXIT` (relay/WARP); `www.googleapis.com`
  и `oauth2.googleapis.com` идут через SNI-прокси (magicdns), а не с RU-WARP.
  Для Antigravity рекомендуется **TUN-режим**: Go `language_server`/CLI `agy` не
  всегда используют системный прокси.
- **Проверка**: `entries=104`, `sources webshift 39 / pereval 48 / bezmezhau 6 /
  magicdns 11`, TLS-пробы 10 ключевых доменов (Gemini, OpenAI, `daily-cloudcode-pa`,
  `cloudcode-pa`, `antigravity*`, `aicode`, `www.googleapis.com`,
  `oauth2.googleapis.com`) зелёные; `cargo test` — **59 passed**; clippy чисто.
- `make-dist.ps1` теперь собирает через staging и синхронизирует поверх занятых
  файлов (не ломает `dist`, если Mila/Telegram-прокси запущены или драйвер
  `WinDivert64.sys` загружен); при сборке был именно такой случай — dist
  восстановлен, zip 58.2 МБ, Mila запущена.

## Репозиторий, лицензия и сторонние компоненты

- **GitHub**: https://github.com/4nba/VERAMILA (публичный репозиторий, ветка `main`).
- **Лицензия**: MIT — см. [LICENSE](LICENSE) (код Mila/VERAMILA).
- **Сторонние движки** (в репозиторий не входят; скачиваются
  `scripts\prepare-runtime.ps1` / `scripts\fetch-runtime.ps1` в `runtime\`):
  - mihomo (MetaCubeX) — GPL-3.0;
  - zapret / zapret2 (bol-van, сборки Flowseal) — MIT/GPL по апстриму;
  - warpscout (vernette) — MIT;
  - tg-ws-proxy-rs (valnesfjord) — MIT (v2.9.1, sha256 закреплён);
  - Wintun 0.14.1 (WireGuard) — GPL-2.0 (wintun.dll, sha256 закреплён; для TUN).
- **Финальное ревью**: [docs/FINAL_REVIEW.md](docs/FINAL_REVIEW.md).
