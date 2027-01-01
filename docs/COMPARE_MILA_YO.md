# Сравнение: `4nba/Mila-YO` (другой ПК) vs `Mila` (этот проект)

Дата: 2026-12-28. Источник: GitHub API/raw `4nba/Mila-YO` (main, 2 коммита,
релизы v0.1.0/v0.2.0 от 28.12.2026, zip v0.2.0 скачан и распакован).

## Что такое Mila-YO

Полноценный Rust-workspace, максимально близкий к оригинальному VelaMirel:

- `crates/milayo-core` (107 КБ): `MilaEngine` — оркестратор Vela-ядра.
  `vela-proto/dpi/dns/awg/tun/autopilot` подключаются как upstream-крейты
  (`upstream/VelaMirel`, в репо не хранятся — клонируются скриптом
  `scripts/update-upstreams.ps1`), плюс `FireMasterK/usque-rs` (MASQUE H3/H2,
  крейты `usque-config/crypto/cloudflare-api/masque/tunnel-core/virtual-net/proxy-socks`)
  и `valnesfjord/tg-ws-proxy-rs` (Telegram-прокси как библиотека).
- `patches/vela-windows-protect.patch`: Windows-протектор сокетов
  `IP_UNICAST_IF`/`IPV6_UNICAST_IF` для `vela-awg` (enroll/tunnel), чтобы
  исходящие сокеты не зацикливались в туннеле; h3-патч `CF_CONNECT_IP`.
- `tun_win.rs`: **Wintun L3 TUN-роутер** (`wintun-bindings 0.7`, `vela_tun::
  run_tun_packet_router`, адреса 10.10.10.1/30, gateway 10.10.10.2, режимы
  `dpi | hybrid | warp`, `store=active` split-default маршруты, loop-protection
  через `GetBestInterface` + `IP_UNICAST_IF`).
- `masque.rs`: встроенный MASQUE SOCKS5 (`:10809`, QUIC/H3 или `--masque-http2`),
  `--masque-auto-register`.
- `tg_proxy.rs`: встроенный Telegram WS-прокси (`:1443`) + SOCKS5-вход.
- `dns_server.rs`: локальный Smart-DNS (`:1053`, `vela-dns`: AI Smart-DNS,
  Game Smart-DNS, YouTube EU no-ECS, verified YouTube proxy).
- `api.rs`: HTTP Control API (`127.0.0.1:17890`): `/health`, `/status`,
  `/telemetry`, `/autopilot/rescan`, `/dpi/dsl`.
- `milayo-cli`: `doctor`, `run` (с `--tun [--tun-mode]`, `--awg-conf`, `--masque`),
  `presets`, `dsl-test`, `awg-enroll`, `awg-probe`, `masque-register`, `tg-proxy`.
- `milayo-desktop`: Tauri 2 GUI (`MilaYO.exe`) + React/TS UI (~51 КБ `App.tsx`,
  13 КБ CSS), трей, close-to-tray, `relaunch_as_admin`, doctor, кастомный DSL,
  логи.
- CI: `.github/workflows/release.yml` (tag `v*` → upstream bootstrap → npm build →
  clippy `-D warnings` → `cargo test --workspace` → release build → zip).

### Что реально лежит в релизе `milayo-v0.2.0-windows-x86_64.zip` (9.0 МБ)

| Файл | Размер |
|---|---|
| `MilaYO.exe` | 24 805 888 Б |
| `README.md`, `LICENSE` | 4 000 / 1 098 Б |
| `start-milayo.cmd`, `start-milayo-tun-admin.cmd` | 332 / 475 Б |

**Найденные проблемы релиза Mila-YO:**
1. В zip **нет `milayo.exe`** (CLI), хотя README и оба `.cmd`-файла его вызывают
   (`milayo.exe run ...`) — оба cmd-скрипта в релизе нерабочие; CLI есть в
   workflow и исходниках, но в ассет не попал.
2. В zip **нет `wintun.dll`** — системный TUN не заработает без ручного поиска
   подписанной DLL (README: положить рядом с exe из wintun.net/WireGuard/
   AmneziaVPN/Tailscale) и перезапуска GUI от администратора.
3. `upstream/` не хранится в репо: `update-upstreams.ps1` делает
   `git clone --depth 1` веток VelaMirel/usque-rs/tg-ws-proxy-rs без пиннинга
   коммитов + применяет патчи + качает h3-0.0.8 с crates.io — сборка не
   воспроизводима один-в-один и зависит от стабильности патчей к upstream.
4. Зрелость: 2 коммита, 0★, один интеграционный тест-файл (6 КБ), нет
   ревью-документа; TUN/Smart-DNS/AI в бою внешними пользователями не проверены.

## Сильные стороны Mila-YO (где он лучше)

- **Нативное ядро VelaMirel**: vela-dpi + vela-autopilot (canary-скрининг,
  ISP/ASN-кэш, YouTube-proxy verification, diagnosis callbacks) + vela-dns
  (Smart-DNS: AI/Game/YouTube EU no-ECS) — это буквально архитектура
  VelaMirel, а не обвязка вокруг mihomo/winws.
- **Wintun L3 TUN** (dpi/hybrid/warp) — системный перехват всего трафика без
  системного прокси; per-flow логика vela-tun. У Mila (этот проект) с 29.12.2026
  тоже есть системный TUN (mihomo + Wintun 0.14.1 через UAC-хелпер, см. README),
  но стек mihomo/sing-tun, а не нативный smoltcp-роутер Vela.
- **MASQUE на Rust** (usque-rs: H3 QUIC + H2 TCP, auto-register) — без Go/mihomo.
- **Telegram-прокси в процессе** (tg-ws-proxy-rs как библиотека) + авто-обновление
  Cloudflare-доменов.
- **Компактность**: 1 бинарь 24.8 МБ / zip 9 МБ (всё статически, нет внешних
  mihomo/zapret/Go/Python-движков).
- **CLI + HTTP Control API + CI-релизы на GitHub** (zip на другой ПК без сборки),
  скрипт синхронизации upstream.

## Сильные стороны Mila (этот проект, `C:\projects\Mila YO`)

- **Портативность «из коробки»**: zip 58 МБ уже содержит проверенный рантайм
  (mihomo 1.19.36, zapret winws 1.10.4 + парсер winws2 2.0.0, warpscout 0.19.0,
  tg-ws-proxy-rs 2.9.1, WinDivert) — скачал/распаковал/запустил; плюс
  `install.ps1`/`uninstall.ps1` (ярлыки, автозапуск), `fetch-runtime.ps1`
  (онлайн-загрузка движков), `bootstrap-warp.ps1` (регистрация WARP на чистом ПК).
- **Работает без админа**: WARP AWG (mihomo, 6 эндпоинтов) и WARP MASQUE
  (8 эндпоинтов H3/H2) — проверены живыми smoke-тестами (YouTube/Discord/GitHub
  200, MASQUE ~0.44–0.5 с); системный прокси включается/восстанавливается
  автоматически с бэкапом. Опционально — **системный TUN** (Wintun 0.14.1
  в комплекте, mihomo запускает UAC-хелпер `mila-dpi.exe --tun-job`; живой тест
  29.12: адаптер Meta поднят, прямой трафик через TUN — YouTube 200, GitHub 200,
  Gemini 302, OpenAI 401, egress `RU/ARN warp=on`).
- **AI-выход проверен вживую**: SNI-proxy (webshift/bezmezhau DoT + TLS-проба +
  `hosts: '+.domain'` + DIRECT) — Gemini 302, OpenAI 401 при egress WARP `RU`.
- **Обновления**: `engines.json` + проверка последних релизов GitHub + фоновый
  чек раз в сутки + кнопка «Обновить движки» (`fetch-runtime.ps1 -Latest`).
- **Зрелость/проверка**: 59 тестов (unit + живые smoke AWG/MASQUE/AI/TG/updater),
  clippy чисто, ревью и доки (`REVIEW-2026-12-28.md`, `PORTABILITY_AND_UPDATES.md`,
  `GUIDES_RESEARCH.md`), elevated-хелпер с закреплённым движком (без запуска
  всего GUI от админа), Job Object kill-on-close для TUN/DPI движков.
- **Пользовательская маршрутизация**: списки доменов и процессов (через туннель /
  напрямую), MASQUE SNI, автозапуск, суточная автопроверка обновлений движков,
  single-instance, трей, close-to-tray, установщик `install.ps1`/`uninstall.ps1`.

## Вывод

- **Mila-YO архитектурно глубже и ближе к VelaMirel** (нативное Vela-ядро,
  Wintun L3 TUN, Smart-DNS, usque-rs MASQUE, компактность, CI). Это следующий
  уровень по «нативности».
- **Mila (этот проект) практичнее как готовый продукт сегодня**: портативный
  комплект с движками, установщик, проверенные живьём AWG/MASQUE/AI-выход,
  системный TUN (mihomo + Wintun, 29.12), все 22/24 стратегии zapret с ранней
  остановкой Автопилота, подтверждением победителя после переключения, 104 Antigravity/AI SNI-маршрута, обновления, 59 тестов, ревью и
  понятная безопасность (узкий UAC-хелпер).
- Что стоит взять из Mila-YO в этот проект: нативный per-flow TUN-роутер
  (`tun_win.rs` + патч `vela-windows-protect` с `IP_UNICAST_IF`) как замену
  mihomo-TUN, локальный Smart-DNS-сервер (`:1053`, AI/Game/YouTube no-ECS),
  vela-autopilot, CI-workflow и HTTP API.
- Что стоит поправить в Mila-YO: положить `milayo.exe` в релизный zip (иначе
  cmd-скрипты и CLI из README не работают), добавить wintun.dll или его
  авто-загрузку/проверку, запинить коммиты upstream и патчи, расширить тесты
  и добавить ревью-документ.
