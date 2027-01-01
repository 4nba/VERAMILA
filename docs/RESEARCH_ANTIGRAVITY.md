# Antigravity (Google) — гайды, нужные IP/адреса, маршрутизация и правила (01.01.2027)

## Что такое Antigravity и почему не работает из РФ

Google Antigravity (IDE / desktop / CLI `agy` / расширения VS Code-Cursor-Windsurf)
— AI-агент и редактор поверх Gemini / Google Code Assist. Backend-хосты Google
(`cloudcode-pa.googleapis.com`, `daily-cloudcode-pa.googleapis.com`,
`aicode.googleapis.com`, `antigravity-pa.googleapis.com`, …) **геоблокируются по IP**
(ошибки `User location is not supported`, `403 Forbidden`, `Not Eligible`,
`Failed to exchange authorization code for token`). Обычный RU-IP (и WARP с
egress `RU`) не подходит — нужен зарубежный выход именно для этих доменов, а
логин `accounts.google.com` лучше не гонять через общие SNI-прокси (капча Google).

## Источники (свежие, декабрь 2026 — январь 2027)

GitHub-поиск (`gh search repos/code`) и raw-файлы; обычные поисковики из этой сети
недоступны (HTTP 403), Reddit — капча.

| Источник | Что взято |
|---|---|
| **RixyPow/netzapret** — `config/lists/antigravity.txt`, `config/catalog.zapret.yaml` | Список доменов Antigravity: `antigravity.google`, `cloudcode-pa`, `daily-cloudcode-pa`, `cloudaicompanion`, `antigravity-pa`, `antigravity.googleapis.com`, `antigravity-unleash.goog`; каталог Zapret-DNS (`Gemini AI — GeoHide/Zapret DNS/Malw.link`) с адресами DNS-посредников (`37.221.93.128`, `45.131.64.204`, `142.251.14.95`, …) и `www.antigravity.google → 34.111.134.1` |
| **vezlin1/antigravity-bypass-russia** (обновлён 01.01.2027, MIT) | `configs/xray_routing_rules.json` — 50+ доменов для proxy-outbound (Antigravity API, Gemini, OAuth: `www.googleapis.com`, `oauth2.googleapis.com`, `accounts.google.com`, `signin.google.com`, `identitytoolkit`, `securetoken`, `sts`, `aiplatform`, …). DoH-провайдеры по умолчанию: `free.pereval.top` (bootstrap `153.80.200.170`), `dns.magicdns.ru` (`217.144.190.216` DE, `109.120.187.249` FI; альтернативы `dns.magicdns.ru:8443`, `api.magicinfo.art`). Метод: локальный DNS-релей + NRPT-правила Windows + патч проверки региона в ядре; резервный endpoint `daily-cloudcode-pa.googleapis.com` |
| **lobzik645/antigravity-bypass-all-in-one** (LunaPatcher, Rust+Tauri, 31.12.2026) | `src-tauri/src/network.rs`: `TARGET_DOMAINS` (Antigravity 2.0/IDE/CLI + Gemini + OAuth + OpenAI), комментарий: **`accounts.google.com` намеренно исключён** (капча Google на общих IP); `FALLBACK_SNI_PROXY_IPS` (14 проверенных SNI-прокси IP), `OAUTH_SNI_FALLBACK_IPS` (`142.250.74.10`, `142.250.185.10`, `172.217.16.10`); Smart DNS (`bezmezhau`, `dns-ai`, `magicdns`) + WARP MASQUE; чистит зависший `127.0.0.1:53129` |
| **Wasyliy/gemini-antigravity-bypass-guide** (26.11.2026) | Схема VPS (EU) + 3X-UI: точечный роутинг `gemini.google.com`, `daily-cloudcode-pa.googleapis.com`, `aicode.googleapis.com` через прокси страны аккаунта; VLESS-Reality/xhttp против ТСПУ; датацентровые IP не подходят для Gemini/Antigravity |
| **dalroot/antigravity-cleaner** (v5.8.0, 01.01.2027) | Регион-фиксер/патчер, «Direct No-TUN Proxy Injector», скан 1.9 ГБ/с; полезен как список ошибок (лицензия `#3501`, verification, quota — не сеть) |
| **yuaotian/antigravity-proxy** (01.01.2027) | DLL-инъекция прокси в процессы Antigravity IDE/desktop/CLI (SOCKS5/HTTP, без TUN и админа); подтверждает, что Antigravity не всегда следует системному прокси — для TUN-режима VERAMILA это плюс |
| **itdoginfo/allow-domains** `Services/google_ai.lst`, **Dushnilin/tachyon-lists** `release/domains/google_ai.lst` (70 доменов Google AI), **v2fly/domain-list-community** `google-deepmind`, **JagKubarev/vpn-tethering-ultra** | Готовые списки доменов Google AI/Antigravity для маршрутизации в proxy/VPN (геоблок по IP) |

Отдельно: `kapacuk48/Antigravity-Bypass-Region-Fix` — платный приватный патчер
(не используем); `Wasyliy`/`vezlin1`/`LunaPatcher` сходятся в том, что одного
сетевого обхода мало, если аккаунт Google сам не имеет доступа (ошибки
`#3501`, `Verification Required`, `Quota exceeded` — не сетевые).

## Какие домены нужны Antigravity

- **Antigravity**: `antigravity.google`, `antigravity.google.com`,
  `antigravity.googleapis.com`, `antigravity-pa.googleapis.com`,
  `antigravity-unleash.goog`, `antigravity.static.usercontent.goog`.
- **Backend/API**: `cloudcode-pa.googleapis.com`, `daily-cloudcode-pa.googleapis.com`,
  `autopush-cloudcode-pa.googleapis.com`, `daily-cloudcode-pa.sandbox.googleapis.com`,
  `autopush-cloudcode-pa.sandbox.googleapis.com`, `cloudaicompanion.googleapis.com`,
  `cloudaicompanion.sandbox.googleapis.com`, `aicode.googleapis.com`,
  `businessaicode.googleapis.com`, `agentaicode.googleapis.com`,
  `autopush-aicode.sandbox.googleapis.com`, `aicode.clients.google.com`,
  `aicode.clients6.google.com`, `jetski-webchannel.googleapis.com`,
  `optimizationguide-pa.googleapis.com`, `developerprofiles-pa.googleapis.com`,
  `robinfrontend-pa.googleapis.com`, `aida.googleapis.com`,
  `content-push.googleapis.com`, `contribution.usercontent.google.com`.
- **OAuth/API (нужны для входа/токенов)**: `oauth2.googleapis.com`,
  `www.googleapis.com`, `aiplatform.googleapis.com`, `s-aiplatform.googleapis.com`,
  `speech.googleapis.com`, `speechs3proto2-pa.googleapis.com`,
  `firebaseinstallations.googleapis.com`, `firebaseremoteconfig.googleapis.com`,
  `identitytoolkit.googleapis.com`, `securetoken.googleapis.com` (два последних в
  VERAMILA пока не добавлены — вход идёт через `accounts.google.com` + OAuth).
- **Gemini/AI Studio/NotebookLM/Jules/Stitch/Flow/Opal** (соседние сервисы, уже
  покрыты в списке VERAMILA): `gemini.google.com`, `aistudio.google.com`,
  `generativelanguage.googleapis.com`, `alkali*`, `notebooklm.*`, `notebook.*`,
  `jules.google(.com)`, `stitch.*`, `flow.google(.com)`, `opal.*`, `labs.google(.com)`,
  `deepmind.*`, `ai.google.dev`, `ai.studio`, `codeassist.google.com`, …
- **НЕ добавлять в SNI-исключение**: `accounts.google.com` (капча Google на общих
  IP; остаётся на обычном маршруте WARP/DIRECT). Также не добавлять общие
  `clients6.google.com`, `googleapis.com`, `google.com` целиком.

В VERAMILA список `AI_DOMAINS` расширен с **45 до 106 доменов** (объединение
`antigravity.txt`, `google_ai.lst`, `TARGET_DOMAINS`, `xray_routing_rules.json` с
исключением лишних общих и login-доменов).

## Какие IP/адреса использовать (SNI-прокси, DoT/DoH)

Проверено 01.01.2027 массовым TLS-хендшейком (`curl --resolve` + `tls_probe`):

| Адрес | Провайдер/назначение | Что обслуживает |
|---|---|---|
| `31.31.207.68` (`d.webshiftvpn.ru`) | webshift, NL (RU-entry foreign-egress), DoT с просроченным сертификатом | **только часть** доменов: `gemini.google.com`, `openai.com`, `cloudcode-pa`, `daily-cloudcode-pa`, `antigravity.google`, `aistudio`, `generativelanguage`, `cloudaicompanion`, `proactivebackend`, `robinfrontend`, `notebooklm.*`, `jules.google.com`, `flow.google.com`, `alkali*`, … **не обслуживает** `antigravity.googleapis.com`, `antigravity-pa`, `aicode`, `www.googleapis.com`, `oauth2.googleapis.com`, `gemini.gstatic.com`, `jnn-pa`, `geller-pa`, `signaler-pa`, `waa-pa`, `bard-pa`, … |
| `144.31.159.185` (и `.214`, `.229`) | pereval / free.pereval.top, DE; DoH `https://free.pereval.top/dns-query`, bootstrap `153.80.200.170` | быстрый (~170 мс TLS), 48 доменов: Antigravity core, Gemini, NotebookLM, `openaiapi-site.azureedge.net`, `deepmind`, `ai.google.dev`, … |
| `31.58.216.201` | bezmezhau, NL | Antigravity core, Gemini/AI Studio, sandbox-хосты, `optimizationguide-pa`, `stitch`, `firebase*`, `jetski` |
| `143.20.64.55` (`dns.bezmezhau.com`) | bezmezhau DoT, NL | `aicode`, `antigravity*`, `cloudcode-pa`, `daily-*`, `gemini`, `generativelanguage`, `jetski` |
| `109.120.187.249` | magicdns.ru, FI (DoT/DoH `dns.magicdns.ru`, bootstrap `217.144.190.216`, `109.120.187.249`) | **`www.googleapis.com`**, **`oauth2.googleapis.com`**, `play.googleapis.com`, `android.clients.google.com`, плюс почти весь Google AI/Antigravity |
| `179.254.186.80` (dagami), `91.218.247.249` (luma.dagami.ru) | US SNI-прокси | `www.googleapis.com`, `oauth2.googleapis.com`, `play`, Antigravity core |
| Резерв из гайдов (не в текущем пуле) | `147.45.157.50`, `191.217.212.117`, `46.183.16.7` (sync.bezmezhau), `152.228.98.30` (cf.dns-ai.ru), `188.130.251.99` | редко нужны; часть зарезервирована для OAuth/резерва |
| `142.250.74.10`, `142.250.185.10`, `172.217.16.10` | Google Global Frontend Anycast (direct TLS 1.3) | fallback для `www.googleapis.com`/`oauth2.googleapis.com` из LunaPatcher, если SNI-прокси недоступны |
| SmartDNS из гайдов: `api.magicinfo.art`, `dns.magicdns.ru:8443`, `free.pereval.top` (`153.80.200.170`) | альтернативные DoH | запасные DNS-источники, если ТСПУ режет стандартные |

**Важное открытие ревью:** старый код VERAMILA верифицировал только `gemini.google.com`
и `api.openai.com`, а затем раздавал этот один IP (`31.31.207.68`) **всем** 45
AI-доменам. Для доменов, которые webshift не обслуживает, это давало чужой
сертификат и ломало TLS (в т.ч. `antigravity.googleapis.com`, `aicode`, `jnn-pa`,
`signaler-pa`, `www.googleapis.com`, `oauth2.googleapis.com`, `gemini.gstatic.com`).
Теперь каждый домен проверяется отдельно и получает свой SNI-прокси IP из пула.

## Правила маршрутизации в VERAMILA (итог)

1. `AI_DOMAINS` (106 суффиксов) расширены Antigravity/OAuth-хостами.
2. `ai_exit.rs` (схема кэша `version: 2`, TTL 30 мин):
   - webshift DoT discovery → кандидаты `webshift`;
   - пул из 6 проверенных SNI-прокси (порядок: pereval → bezmezhau → bezmezhau-dns → magicdns → dagami → luma);
   - **16 потоков** валидируют каждый домен отдельным WebPKI TLS-хендшейком (таймаут 1 с на кандидата); для суффиксов без годного apex проверяется реальный хост (`openai.com → api.openai.com`, `oaistatic.com → cdn.oaistatic.com`, `oaiusercontent.com → files.oaiusercontent.com`);
   - результат: **104 из 106 доменов** получили SNI-прокси IP (39 webshift, 48 pereval, 6 bezmezhau, 11 magicdns); без прокси остались `antigravity-unleash.goog` и `alkalimakersuiteapplets.pa.clients.google.com` — они идут обычным AI-правилом через WARP-AUTO;
   - холодный резолв ~8 с (один раз, потом кэш 30 мин); старый кэш без `version: 2` автоматически перерезолвивается.
3. mihomo:
   - `hosts: { '+.<domain>': '<ip>' }` для каждого проверенного домена + правило
     `DOMAIN-SUFFIX,<domain>,DIRECT` **до** AI-правил → TLS с настоящим SNI уходит
     на зарубежный SNI-прокси, минуя WARP с egress RU;
   - оставшиеся AI-домены → `AI-EXIT` (RELAY-EXIT → WARP-AUTO);
   - `accounts.google.com` **не** в SNI-исключении (обычный маршрут) — чтобы не
     провоцировать капчу Google на общем IP;
   - `www.googleapis.com` и `oauth2.googleapis.com` — в SNI-исключении (через
     magicdns), чтобы OAuth-обмен токенами не шёл с RU-адреса;
   - порядок правил: private CIDR → user-process → private IP → AI SNI DIRECT →
     user proxy domains → AI domains → user direct domains → `.ru/.su` → MATCH.
4. **Для Antigravity рекомендуется TUN-режим** (Wintun): Electron-клиент, Go
   `language_server` и CLI `agy` не всегда используют системный прокси, а TUN
   заворачивает весь их трафик в mihomo, где и срабатывают hosts/правила.
5. Ограничения: сеть не обходит проверку аккаунта Google (`#3501`,
   `Verification Required`, `Quota exceeded`) и не меняет регион аккаунта; при
   смене пула провайдеров часть IP может отвалиться — TLS-валидация просто
   исключит домен из SNI-списка (останется WARP-маршрут).

## Проверка

- `ai_exit::tests::live_resolve_returns_gemini_and_openai_entries`:
  `entries=104`, источники `webshift 39 / pereval 48 / bezmezhau 6 / magicdns 11`,
  пропущено 2; проверены TLS-хендшейки для `gemini.google.com`, `openai.com`
  (`api.openai.com`), `daily-cloudcode-pa`, `cloudcode-pa`,
  `antigravity.googleapis.com`, `antigravity-pa`, `aicode`, `antigravity.google`,
  `www.googleapis.com`, `oauth2.googleapis.com`.
- `probe_host_maps_openai_apexes` — маппинг apex-хостов, наличие ключевых доменов
  в `AI_DOMAINS`, отсутствие `accounts.google.com`.
- `cargo test -- --test-threads=1` — **59 passed, 0 failed** (включая
  `live_resolve_returns_gemini_and_openai_entries`, `probe_host_maps_openai_apexes`,
  `ensure_ai_exit_uses_cache_and_falls_back_to_stale` и 5 живых smoke-тестов);
  `cargo clippy --all-targets` — чисто.
