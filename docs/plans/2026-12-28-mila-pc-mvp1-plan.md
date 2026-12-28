# Mila PC MVP-1 — план реализации

> Исполнение: в этой же сессии, по задачам, с проверкой после каждой.

**Цель:** рабочий Windows-клиент «как VelaMirel» в минимальном объёме: 3 режима, канарейки, системный прокси, UAC-helper для DPI, GUI.

**Стек:** Rust 1.92 (edition 2024), Tauri 2, ureq 2 (rustls), serde/serde_yaml, winreg, windows-sys; движки: mihomo 1.19.35, zapret winws 1.10.4, warpscout 0.19.0.

## Задачи

### 1. Каркас репозитория и runtime
- `git init`, `.gitignore` (`target/`, `runtime/`, `*.log`, `dist/`), `README.md`.
- `scripts/prepare-runtime.ps1`: копирует из `C:\projects\WARPSCOUT` и `C:\Zapret`:
  `mihomo.exe`, `warpscout.exe`, `TgWsProxy.exe`, zapret (`winws.exe`, `WinDivert.*`, `bin/*.bin`, `lists/*`), парсит `general.bat` и `general (ALT6).bat` в `runtime/zapret/strategies/{default,alt6}.json` (плейсхолдеры `{BIN}`, `{LISTS}`; игровые и `*-user.txt` клозы выкидываются).
- Проверка: `runtime/mihomo/mihomo.exe -v`, `runtime/warpscout/warpscout.exe version`, наличие JSON-стратегий.

### 2. `src-tauri` каркас + ядро (модули)
- `Cargo.toml`, `build.rs`, `tauri.conf.json` (`frontendDist: ../ui`, `withGlobalTauri: true`, окно `main`), `capabilities/default.json`, `icons/icon.ico`.
- `src/paths.rs` — `runtime_dir()` (env `MILA_RUNTIME` → exe_dir/runtime → `../runtime`), `data_dir()` (env `MILA_DATA_DIR` → `%APPDATA%\Mila`).
- `src/settings.rs` — `Settings { mode, dpi_strategy, mihomo_port=7897, controller_port=9099, ... }`, load/save.
- `src/profile.rs` — импорт `proxies` (wireguard/AWG) из `C:\projects\WARPSCOUT\config-warp-auto.yaml` → `data/warp-awg.yaml`; импорт `proxy-providers/upc-openai.yaml` → `data/relays/upc-openai.yaml`.
- Тесты: paths, settings roundtrip, profile import (на локальном файле, если есть; иначе синтетика).

### 3. mihomo: генерация конфига и управление процессом
- `src/mihomo.rs`: `generate_config(...) -> String` (mixed-port, external-controller, secret, dns fake-ip/DoH, proxies, proxy-groups WARP-AUTO/RELAY-EXIT/AI-EXIT/AUTO, rules RU/private→DIRECT, AI→AI-EXIT, MATCH→WARP-AUTO); `start`, `wait_ready`, `stop`.
- Тест: сгенерированный YAML проходит `mihomo -t -f` (реальный бинарь runtime).

### 4. sysproxy (Windows)
- `src/sysproxy.rs`: `enable(port)` (бэкап → ProxyEnable=1, ProxyServer=127.0.0.1:port, ProxyOverride, WinINet refresh), `disable()` (восстановление бэкапа), `is_enabled()`. Env `MILA_DISABLE_SYSPROXY=1` — no-op (для автотестов).
- Тест: enable → реестр изменён → disable → восстановлено.

### 5. canary
- `src/canary.rs`: пробы `gemini`, `openai` (401/200 ok, 403 fail), `youtube`, `discord`, `github`; egress `cloudflare.com/cdn-cgi/trace` (`loc=`, `colo=`, `ip=`). Прокси-режим: `ureq::Proxy::new("http://127.0.0.1:<port>")`.
- Тест: direct-проба `github.com` (если сеть есть), парсер trace.

### 6. DPI: стратегии + helper `mila-dpi.exe`
- `src/dpi.rs`: `load_strategy`, `build_job` (exe, cwd, args с `{BIN}`/`{LISTS}` → `bin\`/`lists\`), `launch_elevated` (ShellExecuteW `runas`), `request_stop`, `status(run_dir)`.
- `src/bin/mila-dpi.rs`: `--parent <pid> --job <path>`; пишет `run/dpi.pid`, `run/dpi.status.json`; спавнит winws (CREATE_NO_WINDOW); цикл 200 мс: выход winws / `run/dpi.stop` / смерть родителя → убить winws, прибрать файлы, статус stopped.
- Тесты: `build_job` (стратегия `default`/`alt6`, нет `%GameFilter`/`user.txt`), парсинг статуса; запуск helper — вручную (нужен UAC).

### 7. orchestrator
- `src/orchestrator.rs`: `RuntimeState` (status, mode, detail, proxy_port, system_proxy, egress, canaries, logs, runtime_issues, dpi), `connect(mode)`, `disconnect()`, `run_canaries()`, `shutdown()`; логи в ring buffer + `logs/mila.log`.
- Smoke-тест (env `MILA_DATA_DIR` temp, `MILA_DISABLE_SYSPROXY=1`): `connect("awg")` → connected → `run_canaries()` → есть ok-пробы → `disconnect()` → stopped.

### 8. Tauri-команды и lifecycle
- `src/lib.rs` + `src/main.rs`: `AppState(Mutex<Orchestrator>)`; команды `get_state`, `connect`, `disconnect`, `run_canaries`, `save_settings`; `RunEvent::Exit` → `shutdown()` (снять прокси/движки).

### 9. UI
- `ui/index.html`, `styles.css`, `app.js`: тёмная тема, орб-кнопка, пилюли режимов (MASQUE disabled), карточки статуса/egress, сетка канареек, лог, настройки (стратегия DPI, порт).
- Опрос `get_state` каждые 1.5 с; `connect` → `run_canaries`.

### 10. Сборка и приёмка
- `cargo test` (зелёный), `cargo build` (`mila.exe`, `mila-dpi.exe`), запуск GUI, smoke AWG, README с инструкцией.
