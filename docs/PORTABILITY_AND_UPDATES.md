# Mila: переносимость, установка на другой ПК, обновления

Дата: 2026-12-28. Короткий ответ на вопросы «можно ли поставить на другой ПК» и
«будет ли автообновление».

## 1. Какие практики и свежие проекты изучены

| Источник | Что взято в Mila |
|---|---|
| **VelaMirel** (Rust+Compose, MIT) | идея единого клиента и режимов DPI / Гибрид / AWG / MASQUE; Smart-DNS для AI-доменов (список `is_ai_geo_restricted_domain`, каскад DoT); формат стратегий ByeDPI/Flowseal |
| **Mirrly-TG-Proxy** (GPL-3.0, Rust) | подтверждено происхождение `libmirrlyengine.so`/`libmasquevpn.so`; в Mila **не берётся** (GPL + Android NDK), вместо этого MIT-компоненты |
| **mihomo 1.19.36** (GPL-3.0) | движок AWG 3.1 / MASQUE (H3+H2) / правил / DNS; конфиг генерируется в `%APPDATA%\Mila\cache`; `-t`-валидация в тестах |
| **warpscout 0.19.0** (MIT) | сканирование/регистрация WARP; `scan -p awg31 -conf -conf-type mihomo` даёт профиль, совместимый с `warp-awg.yaml` (проверено) |
| **Flowseal/zapret-discord-youtube 1.10.4** | DPI-стратегии (`general.bat`, `general (ALT6).bat`) → `runtime/zapret/strategies/*.json`; winws.exe + WinDivert |
| **tg-ws-proxy-rs v2.9.1** (MIT, Rust) | Telegram MTProto WS-прокси; sha256 закреплён в `prepare-runtime.ps1` |
| **usque / usque-app, wgtunnel/desktop, AmneziaVPN** | рассмотрены как альтернативы MASQUE/AWG; в Mila MASQUE реализован через mihomo (меньше сущностей), usque остаётся запасным вариантом |
| **Практики безопасности** | pinned-версии и sha256 для tg-ws-proxy-rs; elevated-хелпер не доверяет пользовательскому job-файлу (см. `docs/REVIEW-2026-12-28.md`); секреты только в `%APPDATA%\Mila`, не в git; системный прокси с бэкапом/восстановлением; сингл-инстанс (Tauri plugin) |

## 2. Установка на другой ПК

### Вариант A — портативная сборка (рекомендуется)

```powershell
cd C:\projects\Mila YO
powershell -ExecutionPolicy Bypass -File .\scripts\make-dist.ps1
# → dist\Mila-0.1.0-win64.zip (~портативный комплект)
```

На другом ПК: распаковать zip в любую папку (например `C:\Mila`) и запустить
`mila.exe`. Внутри уже лежит `runtime\`:

- `mihomo\mihomo.exe` (1.19.36, compatible-сборка без AVX);
- `zapret\` (winws.exe 1.10.4 + WinDivert + списки + `strategies\{default,alt6}.json`);
- `warpscout\warpscout.exe` 0.19.0;
- `tgws\tg-ws-proxy.exe` 2.9.1.

Что работает сразу: **DPI** (нужен один UAC-запрос), **Telegram-прокси**,
канарейки/логи/настройки, «Автопилот DPI».
Что нужно для **WARP AWG / MASQUE** (у аккаунта WARP есть привязка к устройству):

- либо скопировать `%APPDATA%\Mila\{warp-awg.yaml, masque-account.json}` (и при
  желании `cache\providers\upc-openai.yaml`) со старого ПК;
- либо на новом ПК выполнить `powershell -ExecutionPolicy Bypass -File scripts\bootstrap-warp.ps1` —
  скрипт сам вызовет `warpscout register` (WARP + MASQUE-устройство) и
  `warpscout scan -p awg31 -conf %APPDATA%\Mila\warp-awg.yaml -conf-type mihomo`,
  после чего перезапустить Mila. Формат вывода проверен и совместим с Mila.

Требования: Windows 10/11 x64, WebView2 (в Win11 уже есть), права администратора
для DPI-режима (UAC), интернет.

### Вариант B — из исходников / онлайн-загрузка движков

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\fetch-runtime.ps1   # качает движки из релизов GitHub в runtime\
cd src-tauri; cargo build --release                                     # mila.exe + mila-dpi.exe в target\release
```

`fetch-runtime.ps1` не требует локальных `C:\Zapret` и `C:\projects\WARPSCOUT`
(версии закреплены параметрами: mihomo v1.19.36, Flowseal 1.10.4, warpscout 0.19.0,
tg-ws-proxy-rs v2.9.1 со сверкой sha256).

## 3. Автообновление — честно

**Сейчас автоматического обновления нет** (ни приложения, ни движков «на лету»).
Mila пока локальный проект без собственного GitHub-репозитория и релиз-канала,
поэтому «само подтягиваться» из чужих репозиториев не может. Есть ручные
механизмы:

- `scripts\fetch-runtime.ps1` — перекачать/обновить движки из апстрим-релизов
  (чтобы обновить, поднимите версии в параметрах скрипта; асаеты проверяются на
  наличие/структуру, для tg-ws-proxy-rs — sha256);
- `scripts\prepare-runtime.ps1` — разложить движки из локальных источников;
- `scripts\make-dist.ps1` — пересобрать портативный zip.

В приложении есть **read-only проверка обновлений**: кнопка «Проверить обновления
движков» в настройках (`engines.rs` + `runtime\engines.json`) опрашивает
`releases/latest` GitHub по mihomo / Flowseal zapret / warpscout / tg-ws-proxy-rs
и пишет в журнал, что установлено и что вышло. Ничего не скачивает и не заменяет.
Живой прогон 28.12.2026: mihomo 1.19.36, warpscout 0.19.0, tg-ws-proxy-rs 2.9.1 —
актуальны; zapret 1.10.4 → доступен 2.0.0, но помечен «не поддерживается
парсером (winws2), остаёмся на 1.10.4».

**Обновление движков в один клик**: кнопка «Обновить движки» в настройках
останавливает активный режим и Telegram-прокси и запускает
`scripts\fetch-runtime.ps1 -Latest` (скрипт сам узнаёт последние релизы mihomo и
warpscout через GitHub API, tg-ws-proxy-rs скачивается по закреплённой версии
со сверкой sha256, zapret остаётся 1.10.4). Результат и новые версии пишутся в
журнал, `runtime\engines.json` обновляется. Это обновление **по кнопке**, не
фоновое; приложение по-прежнему не подменяет себя самого (для этого нужен
собственный релиз-канал и подпись — см. план ниже).

Почему движки не обновляются «сами» без оглядки:

1. **Безопасность**: автоскачивание и запуск бинарников без подписи/контрольной
   суммы — классический вектор подмены; сначала нужен собственный подписанный
   канал релизов.
2. **Совместимость**: Flowseal 2.0.0 (03.12.2026) перешёл на `winws2.exe`/zapret2
   с Lua-шаблонами (`--lua-init`, `%YoutubeWSProfile%`). Mila уже умеет ставить и
   запускать оба поколения (`prepare-runtime.ps1` определяет `winws.exe`/`winws2.exe`,
   парсер выдаёт корректные 57 args для 2.0.0), но смена поколения DPI — ручной шаг
   (`fetch-runtime.ps1 -ZapretVersion 2.0.0`), потому что живой DPI-прогон на winws2
   требует UAC-клика; `-Latest` и кнопка «Обновить движки» zapret не меняют.
   Для mihomo новые версии (1.19.36) проверяются прогоном тестов.

Что нужно, чтобы автообновление появилось (план):

1. Опубликовать Mila на GitHub: релизы `Mila-<ver>-win64.zip`, `SHA256SUMS`, подпись.
2. Модуль `update.rs`: проверка `releases/latest` (таймаут, кэш ответа),
   скачивание во временный файл, сверка sha256/подписи, атомарная замена
   (`rename`) с откатом при ошибке, запуск только после подтверждения пользователя.
3. Манифест движков `engines.json` (установленные версии) + проверка релизов
   mihomo/tg-ws-proxy-rs/warpscout/Flowseal; обновление по кнопке «Проверить
   обновления» и опционально по расписанию.
4. Подпись кода (Authenticode), иначе SmartScreen будет ругаться на новые версии.

## 4. Чек-лист «что соблюдено»

- [x] pinned-версии движков, sha256 для tg-ws-proxy-rs
- [x] секреты не в git (`%APPDATA%\Mila`), в репозитории только код и скрипты
- [x] elevated-хелпер с закреплённым движком и state-каталогом
- [x] бэкап/восстановление системного прокси, откат при ошибках подключения
- [x] сингл-инстанс приложения
- [x] канарейки (Gemini, OpenAI, YouTube, Discord, GitHub) + egress
- [x] переносимая сборка + онлайн-скрипт загрузки движков + bootstrap WARP
- [ ] автообновление приложения и движков (нужен релиз-канал + подпись)
- [ ] TUN/Wintun, per-app маршрутизация
- [x] поддержка zapret2/winws2 (Flowseal 2.x): парсер + рантайм + хелпер (по умолчанию
      комплект на 1.10.4; переключение `-ZapretVersion 2.0.0`, живой DPI-тест — за пользователем)
- [x] обновление движков по кнопке до последних совместимых версий (`fetch-runtime.ps1 -Latest`)
- [x] живой AI-выход без VPN: SNI-proxy через DoT (webshift + fallback bezmezhau),
      mihomo `hosts` `+.domain` + `DIRECT`, TLS-валидация прокси, кэш `ai-exit.json`;
      канарейки Gemini 302 / OpenAI 401 — зелёные
