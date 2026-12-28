# Поиск свежих гайдов и практик (28.12.2026)

Цель: найти актуальные (конец 2026) открытые руководства, форумы и обсуждения по
обходу DPI / WARP / AI-доступу и сверить с ними решения Mila.

## Что удалось получить

| Источник | Доступ | Что взято |
|---|---|---|
| **GitHub API search + raw README** | работает | `Michi-Mochirellune/my-guides` (111★, обновлён 24.12.2026): гайды по Zapret (Windows/Linux/Android, авто-запуск через `service.bat`), AmneziaWG/AmneziaVPN, TG WS Proxy, **«ДНС-сервера для нейросетей»** (Comss DNS `dns.comss.one` и др.). Автор сворачивает репозиторий — учитываем как «народную» практику, не истину |
| **GitHub**: `capysta2016/amneziawg-setup-guide` | работает | AmneziaWG 2026: ТСПУ режет обычный WireGuard по 148-байтному handshake; параметры `Jc/Jmin/Jmax/S1/H2..H4`, TCP/443-режим для мобильных операторов (МТС/МегаФон/Билайн/Tele2) |
| **GitHub**: `FershAni/VelaMirel` (исходники) | работает (клон) | `vela-dns/src/resolver.rs`: точные DoT/DoH-эндпоинты AI-выхода — webshift `d.webshiftvpn.ru` 31.31.207.68:853, magicdns, bezmezhau `dns.bezmezhau.com` 143.20.64.55:853 (валидный сертификат), Comss, DoH wlrus/zapret.moe; логика `AiSmartDns` (SNI-proxy IP → прямой TLS с исходным SNI) |
| **GitHub**: `Flowseal/zapret-discord-youtube` (релизы 1.10.4 и 2.0.0) | работает | 2.0.0 = zapret2 (`winws2.exe`, Lua-шаблоны `--lua-init`, `--template=i/h`, `--payload`, `--lua-desync`); `service.bat` вычисляет `YoutubeWSOptions/Profile` (по умолчанию пустые) |
| **GitHub**: `valnesfjord/tg-ws-proxy-rs` v2.9.1, `vernette/warpscout` 0.19.0, `MetaCubeX/mihomo` 1.19.36 | работает | уже используются в Mila (Telegram sidecar, регистрация/скан WARP, ядро AWG/MASQUE) |
| **Habr RSS** (`habr.com/ru/rss/articles/?fl=ru`, `/rss/hub/infosecurity/?fl=ru`) | работает | 40 свежих статей на ленту; в текущих лентах нет DPI/VPN-тем (поиск Habr без JS не отдаёт результаты, `kek/v2` — HTTP 400) |
| **DuckDuckGo HTML** | капча (бот-защита) | — |
| **Reddit** (`reddit.com/...json`, `old.reddit.com/search`) | HTTP 403 | — |
| **r.jina.ai** (прокси для Reddit) | HTTP 451 (legal block) | — |
| **ntc.party** (форум сообщества GoodbyeDPI/zapret) | транспортная ошибка / ECONNRESET с этой сети | — |
| **redlib-зеркала Reddit** | таймаут | — |

## Что из этого применено в Mila (сверка)

- **AI-доступ без VPN** — по образцу `AiSmartDns` VelaMirel: DoT-резолв через
  webshift (сертификат просрочен → discovery без проверки, но каждый IP проходит
  настоящий TLS-handshake с WebPKI), fallback — bezmezhau (валидный сертификат),
  кэш `ai-exit.json` 30 мин. Реализовано в `src-tauri/src/ai_exit.rs`; mihomo
  получает `hosts: '+.domain'` + `DIRECT`-правила. Живой результат: Gemini 302,
  OpenAI 401 — зелёные.
- **zapret 1.x и 2.x** — оба поколения поддержаны (`prepare-runtime.ps1`:
  `winws.exe` / `winws2.exe` + `lua\` + `cygwin1.dll`, парсер Lua-аргументов).
- **AmneziaWG 3.1** — уже используется (mihomo `amnezia-wg-option.version: 3`,
  `jmin/jmax/jc/h1..h4/i1/content-padding-addition/random-trailers`).
- **Telegram WS-прокси** — `tg-ws-proxy-rs` v2.9.1 (MIT, Rust) с проверкой sha256.
- **DNS для AI** — Comss DoT/DoH проверен как резервный (возвращает настоящие
  адреса Google/Cloudflare, не SNI-proxy → для гео-блока не подходит, оставлен
  только как обычный DoT-источник).

## Ограничения исследования

- Reddit/форумы (ntc.party, Habr-поиск) недоступны из этой сети или требуют
  браузера/JS; актуальность народных гайдов проверялась только на GitHub-репозиториях.
- Все спорные утверждения из гайдов проверялись локально: живые пробы TLS/DoT,
  `mihomo -t`, smoke-тесты AWG/MASQUE/DPI-парсеров (см. `README.md`,
  `docs/REVIEW-2026-12-28.md`).
