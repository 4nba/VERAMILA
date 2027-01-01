//! Orchestrator: single state machine for DPI / WARP AWG / Hybrid modes.

use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::canary::{self, CanaryResult, Egress};
use crate::dpi::{self, DpiStatus};
use crate::paths;
use crate::profile;
use crate::settings::Settings;
use crate::tgproxy::{self, TgStatus};
use crate::{mihomo, sysproxy, tun};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RuntimeState {
    /// stopped | starting | connected | stopping | error
    pub status: String,
    /// active mode: "dpi" | "awg" | "hybrid" | ""
    pub mode: String,
    pub detail: String,
    pub error: Option<String>,
    pub proxy_port: Option<u16>,
    pub system_proxy: bool,
    pub egress: Option<Egress>,
    pub canaries: Vec<CanaryResult>,
    pub canaries_at: Option<String>,
    pub logs: Vec<String>,
    pub runtime_issues: Vec<String>,
    pub dpi: DpiStatus,
    pub settings: Settings,
    /// Available DPI strategies (for the settings select).
    pub profiles: Vec<ProfileInfo>,
    /// Telegram MTProto WS proxy sidecar (independent from the tunnel mode).
    pub tg: TgStatus,
    pub tg_available: bool,
    /// True when the active tunnel runs as a system TUN (Wintun) instead of system proxy.
    pub tun_active: bool,
    /// True when `runtime/mihomo/wintun.dll` is staged.
    pub tun_available: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub source: String,
}

pub struct Orchestrator {
    pub data_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub settings: Settings,
    pub status: String,
    pub active_mode: String,
    pub detail: String,
    pub error: Option<String>,
    pub proxy_port: Option<u16>,
    pub egress: Option<Egress>,
    pub canaries: Vec<CanaryResult>,
    pub canaries_at: Option<String>,
    pub logs: VecDeque<String>,
    pub runtime_issues: Vec<String>,
    pub dpi: DpiStatus,
    pub sysproxy_on: bool,
    pub tg: TgStatus,
    pub tg_available: bool,
    pub tun_available: bool,
    mihomo_child: Option<Child>,
    dpi_expected: bool,
    tun_expected: bool,
    tg_child: Option<Child>,
}

fn port_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

impl Orchestrator {
    pub fn new(data_dir: PathBuf, runtime_dir: PathBuf) -> Self {
        let settings = Settings::load(&data_dir);
        let mut o = Self {
            data_dir,
            runtime_dir,
            settings,
            status: "stopped".into(),
            active_mode: String::new(),
            detail: "Отключено".into(),
            error: None,
            proxy_port: None,
            egress: None,
            canaries: Vec::new(),
            canaries_at: None,
            logs: VecDeque::new(),
            runtime_issues: Vec::new(),
            dpi: DpiStatus::default(),
            sysproxy_on: false,
            tg: TgStatus::default(),
            tg_available: false,
            tun_available: false,
            mihomo_child: None,
            dpi_expected: false,
            tun_expected: false,
            tg_child: None,
        };
        let _ = paths::ensure_data_dirs(&o.data_dir);
        // Crash recovery: if a previous session died while the system proxy was set, restore it.
        match sysproxy::restore_if_backup_exists(&o.data_dir) {
            Ok(true) => o.log("WARN", "обнаружен незакрытый системный прокси с прошлого запуска — восстановлено"),
            Ok(false) => {}
            Err(e) => o.log("WARN", &format!("не удалось проверить бэкап системного прокси: {e}")),
        }
        let _ = std::fs::remove_file(dpi::stop_path(&o.data_dir));
        o.check_runtime();
        o
    }

    pub fn log(&mut self, level: &str, msg: &str) {
        let now = chrono::Local::now();
        let line = format!("[{}] {:<5} {}", now.format("%H:%M:%S"), level, msg);
        self.logs.push_back(line.clone());
        while self.logs.len() > 400 {
            self.logs.pop_front();
        }
        let path = paths::logs_dir(&self.data_dir).join("mila.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {}", now.format("%Y-%m-%d"), line);
        }
    }

    fn check_runtime(&mut self) {
        self.runtime_issues.clear();
        let mihomo_exe = self.runtime_dir.join("mihomo").join("mihomo.exe");
        let winws_exe = self.runtime_dir.join("zapret").join("winws.exe");
        if !mihomo_exe.is_file() {
            self.runtime_issues.push(format!("нет {} — запустите scripts/prepare-runtime.ps1", mihomo_exe.display()));
        }
        if !winws_exe.is_file() {
            self.runtime_issues.push(format!("нет {} — запустите scripts/prepare-runtime.ps1", winws_exe.display()));
        }
        let strategies = dpi::load_strategies(&self.runtime_dir);
        if strategies.is_empty() {
            self.runtime_issues.push("нет стратегий DPI в runtime/zapret/strategies/*.json".into());
        }
        match profile::ensure_warp_profile(&self.data_dir) {
            Ok(n) => self.log("INFO", &format!("WARP AWG профиль: {n} прокси ({})", profile::profile_path(&self.data_dir).display())),
            // Not a runtime issue: DPI / Telegram work without WARP; bootstrap-warp.ps1 creates the profile.
            Err(e) => self.log("WARN", &format!("WARP AWG недоступен: {e}")),
        }
        match profile::ensure_relay_provider(&self.data_dir) {
            Some(p) => self.log("INFO", &format!("AI-релеи (RELAY-EXIT): {}", p.display())),
            None => self.log("WARN", "AI-релеи (upc-openai.yaml) не найдены — AI-домены пойдут через WARP-AUTO"),
        }
        match profile::ensure_masque_account(&self.data_dir) {
            Ok(_) => self.log("INFO", &format!("MASQUE-аккаунт готов (SNI {})", self.settings.masque_sni)),
            Err(e) => self.log("WARN", &format!("MASQUE: {e}")),
        }
        self.tun_available = tun::available(&self.runtime_dir);
        if self.tun_available {
            self.log("INFO", "TUN-режим (Wintun) доступен: runtime\\mihomo\\wintun.dll на месте");
        } else {
            self.log("WARN", "TUN-режим недоступен: нет runtime\\mihomo\\wintun.dll (scripts\\prepare-runtime.ps1)");
        }
        self.tg_available = tgproxy::available(&self.runtime_dir);
        if self.tg_available {
            let tg = tgproxy::load_or_create_settings(&self.data_dir);
            self.tg = TgStatus {
                running: false,
                port: tg.port,
                link: String::new(),
                secret_tail: tgproxy::secret_tail(&tg.secret),
                last_error: None,
            };
            self.log("INFO", &format!("Telegram-прокси (tg-ws-proxy-rs) готов: порт {}", tg.port));
        } else {
            self.log("WARN", "tg-ws-proxy.exe не найден в runtime/tgws — Telegram-прокси недоступен");
        }
        self.log("INFO", &format!("runtime: {} · data: {}", self.runtime_dir.display(), self.data_dir.display()));
        let issues = self.runtime_issues.clone();
        for issue in &issues {
            self.log("WARN", issue);
        }
        if self.runtime_issues.is_empty() {
            self.log("OK", "движки на месте");
        }
    }

    fn helper_exe() -> Result<PathBuf, String> {
        std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .map(|p| p.join("mila-dpi.exe"))
            .ok_or_else(|| "не удалось определить путь к mila-dpi.exe".to_string())
    }

    /// If the configured mihomo ports are occupied (e.g. Clash Verge uses 7897 by
    /// default), picks the next free ports, logs a warning and persists them so the
    /// connect button just works instead of failing with a port error.
    fn ensure_free_ports(&mut self) {
        let old_mixed = self.settings.mihomo_port;
        let old_ctrl = self.settings.controller_port;
        let mut changed = false;
        if old_mixed == 0 || !port_free(old_mixed) {
            let base = if old_mixed == 0 { crate::settings::DEFAULT_MIHOMO_PORT } else { old_mixed };
            let chosen = (1..=50u16)
                .filter_map(|off| base.checked_add(off))
                .find(|&p| p != old_ctrl && port_free(p));
            if let Some(p) = chosen {
                self.settings.mihomo_port = p;
                changed = true;
                self.log("WARN", &format!("порт {old_mixed} (mixed-port) занят — выбран свободный {p}"));
            }
        }
        let mixed = self.settings.mihomo_port;
        if old_ctrl == 0 || old_ctrl == mixed || !port_free(old_ctrl) {
            let base = if old_ctrl == 0 { crate::settings::DEFAULT_CONTROLLER_PORT } else { old_ctrl };
            let chosen = (1..=50u16)
                .filter_map(|off| base.checked_add(off))
                .find(|&p| p != mixed && port_free(p));
            if let Some(p) = chosen {
                self.settings.controller_port = p;
                changed = true;
                self.log("WARN", &format!("порт {old_ctrl} (controller) занят — выбран свободный {p}"));
            }
        }
        if changed {
            let _ = self.settings.save(&self.data_dir);
        }
    }

    /// True while any engine/sidecar managed by this orchestrator is running.
    fn engines_active(&self) -> bool {
        self.mihomo_child.is_some()
            || self.dpi_expected
            || self.tun_expected
            || tun::pid_path(&self.data_dir).is_file()
            || dpi::pid_path(&self.data_dir).is_file()
    }

    /// Shared mihomo launcher.
    /// - normal: spawns mihomo as a child of the GUI, waits for the controller, enables the system proxy;
    /// - TUN (`use_tun`): launches the elevated helper (`--tun-job`) which owns mihomo + Wintun,
    ///   waits for the controller and a stable helper status; the system proxy is NOT touched.
    fn spawn_mihomo_with(&mut self, cfg: &Path, label: &str, use_tun: bool) -> Result<(), String> {
        let port = self.settings.mihomo_port;
        let cport = self.settings.controller_port;
        if !port_free(port) {
            return Err(format!("порт {port} (mixed-port) занят — закройте Clash Verge/другой mihomo или смените порт в настройках"));
        }
        if !port_free(cport) {
            return Err(format!("порт {cport} (controller) занят — смените порт в настройках"));
        }
        if use_tun {
            if !tun::available(&self.runtime_dir) {
                return Err("TUN-режим недоступен: нет runtime\\mihomo\\wintun.dll — выполните scripts\\prepare-runtime.ps1".into());
            }
            let log_path = paths::logs_dir(&self.data_dir).join("mihomo-tun.log");
            tun::clear_run_files(&self.data_dir);
            let job = tun::build_job(cfg, &self.data_dir);
            let job_path = tun::write_job(&self.data_dir, &job)?;
            let helper = Self::helper_exe()?;
            tun::launch_elevated(&helper, &job_path, std::process::id(), &paths::run_dir(&self.data_dir))?;
            self.log("INFO", &format!("запрошен UAC-запуск mila-dpi.exe (TUN Wintun, {label})"));
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut ready = false;
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(250));
                let st = tun::read_status(&self.data_dir);
                match st.state.as_str() {
                    // The helper reports `starting` until mihomo logs that the Wintun adapter
                    // is listening (controller/mixed port open ~3 s earlier). Only then is the
                    // route usable — canaries must not run during `starting`.
                    "running" => {
                        if mihomo::wait_ready(cport, Duration::from_millis(900)).is_ok() {
                            ready = true;
                            break;
                        }
                    }
                    "error" => {
                        tun::clear_run_files(&self.data_dir);
                        return Err(st.error.unwrap_or_else(|| "TUN-хелпер: ошибка запуска".into()));
                    }
                    "stopped" if st.error.is_some() => {
                        let tail = mihomo::tail_log(&log_path, 700);
                        return Err(format!("{}. Лог TUN: {tail}", st.error.unwrap_or_default()));
                    }
                    _ => {}
                }
            }
            if !ready {
                tun::request_stop(&self.data_dir);
                let tail = mihomo::tail_log(&log_path, 700);
                return Err(format!("TUN не поднялся за 30 с (UAC отклонён или mihomo не стартовал). Лог TUN: {tail}"));
            }
            self.tun_expected = true;
            self.log("OK", &format!("mihomo TUN готов (Wintun): mixed :{port}, controller :{cport}; системный прокси не используется"));
            return Ok(());
        }
        let log_path = paths::logs_dir(&self.data_dir).join("mihomo.log");
        let mut child = mihomo::spawn(cfg, &self.runtime_dir, &log_path)?;
        self.log("INFO", &format!("mihomo запущен ({label}, pid {})", child.id()));
        if let Err(e) = mihomo::wait_ready(cport, Duration::from_secs(25)) {
            mihomo::stop_child(&mut child);
            let tail = mihomo::tail_log(&log_path, 700);
            return Err(format!("{e}. Лог mihomo: {tail}"));
        }
        if let Err(e) = sysproxy::enable(&self.data_dir, port) {
            mihomo::stop_child(&mut child);
            return Err(format!("не удалось включить системный прокси: {e}"));
        }
        self.sysproxy_on = true;
        self.mihomo_child = Some(child);
        self.log("INFO", &format!("mihomo готов: mixed :{port}, controller :{cport}; системный прокси → 127.0.0.1:{port}"));
        Ok(())
    }

    /// Resolves AI SNI-proxy entries (cached, validated by TLS handshake) for mihomo `hosts:`.
    fn resolve_ai_sni(&mut self) -> Vec<(String, String)> {
        self.log("INFO", "AI SNI-proxy: проверяю выходы для AI-доменов…");
        let cache = crate::ai_exit::ensure_ai_exit(&self.data_dir, false);
        let pairs: Vec<(String, String)> = cache.entries.iter().map(|e| (e.domain.clone(), e.ip.clone())).collect();
        if let Some(first) = cache.entries.first() {
            let mut sources: Vec<&str> = cache.entries.iter().map(|e| e.source.as_str()).collect();
            sources.sort_unstable();
            sources.dedup();
            self.log(
                "OK",
                &format!(
                    "AI SNI-proxy: {} доменов → {} ({}){}",
                    cache.entries.len(),
                    first.ip,
                    sources.join("+"),
                    if cache.note.is_empty() { String::new() } else { format!(" · {}", cache.note) }
                ),
            );
        } else {
            self.log("WARN", &format!("AI SNI-proxy недоступен: {}", cache.note));
        }
        pairs
    }

    fn start_mihomo(&mut self) -> Result<(), String> {
        let n = profile::ensure_warp_profile(&self.data_dir)?;
        let proxies = profile::load_proxies(&self.data_dir)?;
        let relay = profile::ensure_relay_provider(&self.data_dir);
        let ai_sni = self.resolve_ai_sni();
        let use_tun = self.settings.tun && self.active_mode != "dpi";
        let cfg = mihomo::write_config(&self.data_dir, &self.settings, &proxies, relay.as_deref(), &ai_sni, use_tun)?;
        self.log(
            "INFO",
            &format!(
                "WARP AWG: {n} прокси, AI-релеи: {}, транспорт: {}",
                if relay.is_some() { "да" } else { "нет" },
                if use_tun { "TUN (Wintun)" } else { "системный прокси" }
            ),
        );
        self.spawn_mihomo_with(&cfg, "WARP AWG", use_tun)
    }

    fn start_masque(&mut self) -> Result<(), String> {
        let acct = profile::ensure_masque_account(&self.data_dir)?;
        let relay = profile::ensure_relay_provider(&self.data_dir);
        let ai_sni = self.resolve_ai_sni();
        let use_tun = self.settings.tun && self.active_mode != "dpi";
        let cfg = mihomo::write_masque_config(&self.data_dir, &self.settings, &acct, relay.as_deref(), &ai_sni, use_tun)?;
        self.log(
            "INFO",
            &format!(
                "WARP MASQUE: {} эндпоинтов, SNI {}, AI-релеи: {}, транспорт: {}",
                mihomo::MASQUE_ENDPOINTS.len(),
                self.settings.masque_sni,
                if relay.is_some() { "да" } else { "нет" },
                if use_tun { "TUN (Wintun)" } else { "системный прокси" }
            ),
        );
        self.spawn_mihomo_with(&cfg, "WARP MASQUE", use_tun)
    }

    fn start_dpi_helper(&mut self) -> Result<(), String> {
        let strat_id = self.settings.dpi_strategy.clone();
        let strategy = dpi::load_strategy(&self.runtime_dir, &strat_id)?;
        if strategy.id != strat_id {
            self.log("WARN", &format!("стратегия «{strat_id}» не найдена — используется «{}»", strategy.id));
        }
        let job = dpi::build_job(&self.runtime_dir, &self.data_dir, &strategy);
        if !Path::new(&job.exe).is_file() {
            return Err(format!("winws.exe не найден: {}", job.exe));
        }
        dpi::clear_run_files(&self.data_dir);
        let job_path = dpi::write_job(&self.data_dir, &job)?;
        let helper = Self::helper_exe()?;
        dpi::launch_elevated(&helper, &job_path, std::process::id(), &paths::run_dir(&self.data_dir))?;
        self.log("INFO", &format!("запрошен UAC-запуск mila-dpi.exe (стратегия «{}»)", strategy.name));

        let deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(250));
            let st = dpi::read_status(&self.data_dir);
            if st.state == "running" && st.winws_pid.is_some() {
                self.dpi_expected = true;
                self.dpi = st.clone();
                self.log("INFO", &format!("winws запущен (pid {:?}), стратегия «{}»", st.winws_pid, strategy.name));
                return Ok(());
            }
            if st.state == "error" {
                return Err(st.error.unwrap_or_else(|| "mila-dpi: ошибка запуска winws".into()));
            }
            if st.state == "stopped" && st.error.is_some() {
                return Err(st.error.unwrap_or_else(|| "winws завершился сразу после старта".into()));
            }
        }
        Err("DPI helper не стартовал за 25 с (UAC отклонён или mila-dpi.exe не найден рядом с mila.exe)".into())
    }

    fn stop_engines(&mut self) {
        // 1. DPI helper
        if self.dpi_expected || dpi::pid_path(&self.data_dir).is_file() {
            self.log("INFO", "остановка DPI (winws)…");
            dpi::request_stop(&self.data_dir);
            let deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < deadline && dpi::pid_path(&self.data_dir).is_file() {
                std::thread::sleep(Duration::from_millis(120));
            }
            if dpi::pid_path(&self.data_dir).is_file() {
                self.log("WARN", "DPI helper не ответил на stop за 6 с (завершится сам при потере родителя)");
            }
            dpi::clear_run_files(&self.data_dir);
        }
        self.dpi_expected = false;
        self.dpi = DpiStatus::default();

        // 2. TUN helper (elevated mihomo + Wintun)
        if self.tun_expected || tun::pid_path(&self.data_dir).is_file() {
            self.log("INFO", "остановка TUN (mihomo + Wintun)…");
            tun::request_stop(&self.data_dir);
            let deadline = Instant::now() + Duration::from_secs(7);
            while Instant::now() < deadline && tun::pid_path(&self.data_dir).is_file() {
                std::thread::sleep(Duration::from_millis(120));
            }
            if tun::pid_path(&self.data_dir).is_file() {
                self.log("WARN", "TUN-хелпер не ответил на stop за 7 с (завершится сам при потере родителя)");
            }
            tun::clear_run_files(&self.data_dir);
        }
        self.tun_expected = false;

        // 3. mihomo (non-TUN)
        if let Some(mut child) = self.mihomo_child.take() {
            self.log("INFO", "остановка mihomo…");
            mihomo::stop_child(&mut child);
        }

        // 4. system proxy
        if self.sysproxy_on || sysproxy::backup_exists(&self.data_dir) {
            match sysproxy::disable(&self.data_dir) {
                Ok(()) => self.log("INFO", "системный прокси восстановлен"),
                Err(e) => self.log("WARN", &format!("не удалось вернуть системный прокси: {e}")),
            }
            self.sysproxy_on = false;
        }
        self.proxy_port = None;
    }

    /// Connects the given mode ("dpi" | "awg" | "hybrid"). On failure everything is rolled back.
    pub fn connect(&mut self, mode: &str) -> Result<(), String> {
        let mode = mode.trim().to_ascii_lowercase();
        if !matches!(mode.as_str(), "dpi" | "awg" | "hybrid" | "masque") {
            return Err(format!("неизвестный режим: {mode}"));
        }
        if self.status == "connected" || self.status == "error" || self.engines_active() {
            self.stop_engines();
        }
        self.status = "starting".into();
        self.error = None;
        self.canaries.clear();
        self.canaries_at = None;
        self.egress = None;
        self.active_mode = mode.clone();
        self.detail = "Запуск…".into();
        let use_tun = self.settings.tun && mode != "dpi";
        if mode != "dpi" {
            // Clash Verge keeps 7897 busy by default — move to a free port automatically.
            self.ensure_free_ports();
        }
        self.log("INFO", &format!("подключение: режим {mode}, транспорт: {}", if mode == "dpi" { "DPI" } else if use_tun { "TUN (Wintun)" } else { "системный прокси" }));

        let res = match mode.as_str() {
            "dpi" => self.start_dpi_helper(),
            "awg" => self.start_mihomo(),
            "masque" => self.start_masque(),
            "hybrid" => self.start_mihomo().and_then(|_| self.start_dpi_helper()),
            _ => unreachable!(),
        };

        match res {
            Ok(()) => {
                self.settings.mode = mode.clone();
                let _ = self.settings.save(&self.data_dir);
                self.status = "connected".into();
                self.detail = match (mode.as_str(), use_tun) {
                    ("dpi", _) => "DPI · zapret (winws + WinDivert)".to_string(),
                    ("awg", true) => format!("WARP AWG · TUN (Wintun) · mihomo :{}", self.settings.mihomo_port),
                    ("awg", false) => format!("WARP AWG · mihomo :{}", self.settings.mihomo_port),
                    ("masque", true) => {
                        format!("WARP MASQUE · TUN (Wintun) · :{} (SNI {})", self.settings.mihomo_port, self.settings.masque_sni)
                    }
                    ("masque", false) => format!("WARP MASQUE · mihomo :{} (SNI {})", self.settings.mihomo_port, self.settings.masque_sni),
                    (_, true) => format!("Гибрид · TUN (mihomo :{}) + zapret DPI", self.settings.mihomo_port),
                    (_, false) => format!("Гибрид · mihomo :{} + zapret DPI", self.settings.mihomo_port),
                };
                self.proxy_port = if mode == "dpi" { None } else { Some(self.settings.mihomo_port) };
                self.log("OK", &format!("подключено: {}", self.detail));
                Ok(())
            }
            Err(e) => {
                self.stop_engines();
                self.status = "error".into();
                self.error = Some(e.clone());
                self.detail = "Ошибка запуска".into();
                self.log("ERROR", &e);
                Err(e)
            }
        }
    }

    pub fn disconnect(&mut self) {
        if self.status == "stopped" && !self.engines_active() {
            self.detail = "Отключено".into();
            return;
        }
        self.status = "stopping".into();
        self.detail = "Остановка…".into();
        self.log("INFO", "отключение…");
        self.stop_engines();
        self.active_mode.clear();
        self.status = "stopped".into();
        self.detail = "Отключено".into();
        self.error = None;
        self.canaries.clear();
        self.canaries_at = None;
        self.egress = None;
        self.log("INFO", "отключено");
    }

    /// Checks whether the DPI helper is still alive and reflects that in the state.
    fn refresh_dpi_status(&mut self) {
        let st = dpi::read_status(&self.data_dir);
        if self.dpi_expected && st.state != "running" {
            self.dpi_expected = false;
            let msg = st.error.clone().unwrap_or_else(|| "DPI helper завершился".to_string());
            self.log("WARN", &format!("DPI: {msg}"));
            if self.active_mode == "dpi" {
                self.status = "error".into();
                self.error = Some(msg);
                self.detail = "DPI остановлен".into();
            } else if self.active_mode == "hybrid" {
                self.detail = format!("Гибрид · mihomo :{} (DPI остановлен)", self.settings.mihomo_port);
            }
        }
        self.dpi = st;
    }

    /// Checks whether the elevated TUN helper is still alive and reflects that in the state.
    fn refresh_tun_status(&mut self) {
        if !self.tun_expected {
            return;
        }
        let st = tun::read_status(&self.data_dir);
        if st.state == "running" {
            return;
        }
        self.tun_expected = false;
        let msg = st.error.clone().unwrap_or_else(|| "TUN-хелпер завершился".to_string());
        self.log("WARN", &format!("TUN: {msg}"));
        if self.status == "connected" && self.active_mode != "dpi" {
            let other_alive = self.dpi_expected || self.mihomo_child.is_some();
            if self.active_mode == "hybrid" && other_alive {
                self.detail = format!("Гибрид · TUN остановлен (DPI активен) · mihomo :{}", self.settings.mihomo_port);
            } else {
                self.status = "error".into();
                self.error = Some(msg);
                self.detail = "TUN остановлен".into();
            }
        }
    }

    pub fn run_canaries(&mut self) -> Result<(), String> {
        self.refresh_dpi_status();
        self.refresh_tun_status();
        if self.status != "connected" {
            return Err("Сначала подключитесь".into());
        }
        let proxy_port = if self.active_mode == "dpi" { None } else { Some(self.settings.mihomo_port) };
        let mut direct_ids: Vec<String> = Vec::new();
        if self.active_mode == "hybrid" {
            direct_ids = vec!["youtube".into(), "discord".into()];
        }
        self.log(
            "INFO",
            &format!(
                "канарейки: режим={} proxy={:?} direct={:?}",
                self.active_mode, proxy_port, direct_ids
            ),
        );
        let results = canary::run_suite(proxy_port, &direct_ids)?;
        let eg = canary::check_egress(proxy_port);
        for r in &results {
            self.log(
                if r.ok { "OK" } else { "WARN" },
                &format!(
                    "канарейка {:<11} via {:<6} ok={} status={:?} {}ms{}",
                    r.name,
                    r.via,
                    r.ok,
                    r.status,
                    r.ms,
                    if r.note.is_empty() { String::new() } else { format!(" ({})", r.note) }
                ),
            );
        }
        if eg.error.is_empty() {
            self.log("INFO", &format!("egress: ip={} loc={} colo={} warp={}", eg.ip, eg.loc, eg.colo, eg.warp));
        } else {
            self.log("WARN", &format!("egress не определён: {}", eg.error));
        }
        self.canaries = results;
        self.egress = Some(eg);
        self.canaries_at = Some(chrono::Local::now().format("%H:%M:%S").to_string());
        Ok(())
    }

    pub fn save_settings(&mut self, new_settings: Settings) -> Result<(), String> {
        let old = self.settings.clone();
        self.settings = new_settings.sanitize();
        self.settings.save(&self.data_dir).map_err(|e| e.to_string())?;
        if old.autostart != self.settings.autostart || self.settings.autostart {
            match crate::autostart::apply(self.settings.autostart) {
                Ok(()) => self.log(
                    "INFO",
                    if self.settings.autostart {
                        "автозапуск при входе в Windows включён"
                    } else {
                        "автозапуск при входе в Windows выключен"
                    },
                ),
                Err(e) => self.log("WARN", &format!("не удалось изменить автозапуск: {e}")),
            }
        }
        self.log(
            "INFO",
            &format!(
                "настройки сохранены (стратегия DPI: {}, порт: {}, MASQUE SNI: {})",
                self.settings.dpi_strategy, self.settings.mihomo_port, self.settings.masque_sni
            ),
        );
        let routing_changed = old.mihomo_port != self.settings.mihomo_port
            || old.masque_sni != self.settings.masque_sni
            || old.proxy_domains != self.settings.proxy_domains
            || old.direct_domains != self.settings.direct_domains
            || old.proxy_processes != self.settings.proxy_processes
            || old.direct_processes != self.settings.direct_processes
            || old.tun != self.settings.tun
            || old.dpi_strategy != self.settings.dpi_strategy;
        if routing_changed && self.status == "connected" {
            self.log("INFO", "изменения применятся после переподключения (ВЫКЛ → ВКЛ)");
        }
        Ok(())
    }

    fn start_tg_inner(&mut self) -> Result<(), String> {
        if self.tg_child.is_some() {
            return Ok(());
        }
        if !tgproxy::available(&self.runtime_dir) {
            return Err("tg-ws-proxy.exe не найден в runtime/tgws (запустите scripts\\prepare-runtime.ps1)".into());
        }
        let s = tgproxy::load_or_create_settings(&self.data_dir);
        if tgproxy::port_in_use(s.port) {
            return Err(format!("порт {} уже занят (другой Telegram-прокси?)", s.port));
        }
        let child = tgproxy::spawn(&self.runtime_dir, &self.data_dir, &s)?;
        self.tg_child = Some(child);
        self.tg = TgStatus {
            running: true,
            port: s.port,
            link: tgproxy::link(s.port, &s.secret),
            secret_tail: tgproxy::secret_tail(&s.secret),
            last_error: None,
        };
        self.log("OK", &format!("Telegram-прокси запущен: 127.0.0.1:{} (ссылка tg:// в интерфейсе)", s.port));
        Ok(())
    }

    fn stop_tg_inner(&mut self) {
        if let Some(mut child) = self.tg_child.take() {
            mihomo::stop_child(&mut child);
            self.log("INFO", "Telegram-прокси остановлен");
        }
        if self.tg.running || !self.tg.link.is_empty() {
            self.tg.running = false;
            self.tg.link.clear();
        }
    }

    /// Enables/disables the Telegram proxy sidecar (independent from the tunnel mode).
    pub fn set_tg(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            self.start_tg_inner()
        } else {
            self.stop_tg_inner();
            Ok(())
        }
    }

    fn refresh_tg(&mut self) {
        let exited = match self.tg_child.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(Some(st)) => Some(Ok(st.to_string())),
                Ok(None) => None,
                Err(e) => Some(Err(e.to_string())),
            },
            None => None,
        };
        if let Some(res) = exited {
            self.tg_child = None;
            self.tg.running = false;
            self.tg.link.clear();
            let msg = match res {
                Ok(s) => format!("tg-ws-proxy завершился ({s})"),
                Err(e) => format!("tg-ws-proxy: {e}"),
            };
            self.tg.last_error = Some(msg.clone());
            self.log("WARN", &msg);
        }
    }

    /// DPI Autopilot: screens every staged strategy (one UAC prompt), keeps the best
    /// one running, saves it as the preferred strategy and switches to DPI mode.
    pub fn autopick_dpi(&mut self) -> Result<(), String> {
        if self.status == "connected" || self.status == "error" || self.engines_active() {
            self.stop_engines();
        }
        let strategies = dpi::load_strategies(&self.runtime_dir);
        if strategies.is_empty() {
            return Err("не найдены стратегии DPI (runtime/zapret/strategies/*.json)".into());
        }
        self.status = "starting".into();
        self.error = None;
        self.canaries.clear();
        self.canaries_at = None;
        self.egress = None;
        self.active_mode = "dpi".into();
        self.detail = "Автопилот DPI: подбор стратегии…".into();
        self.log(
            "INFO",
            &format!("автопилот DPI: проверяю {} стратегий (YouTube / Discord / GitHub напрямую)…", strategies.len()),
        );

        let job = dpi::build_autopick_job(&self.runtime_dir, &self.data_dir, &strategies);
        let res = (|| -> Result<(), String> {
            dpi::clear_run_files(&self.data_dir);
            let job_path = dpi::write_job(&self.data_dir, &job)?;
            let helper = Self::helper_exe()?;
            dpi::launch_elevated(&helper, &job_path, std::process::id(), &paths::run_dir(&self.data_dir))?;
            self.log("INFO", "запрошен UAC-запуск mila-dpi.exe (автопилот DPI)");
            // Early-stop at the first full-score strategy keeps the typical run short, but the
            // 20+ staged presets need a generous ceiling when every early candidate scores low.
            let deadline = Instant::now() + Duration::from_secs(420);
            let mut last_try = String::new();
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(350));
                let st = dpi::read_status(&self.data_dir);
                if st.state == "running" && st.winws_pid.is_some() {
                    self.dpi_expected = true;
                    self.dpi = st;
                    return Ok(());
                }
                if st.state == "error" {
                    self.dpi = st.clone();
                    return Err(st.error.unwrap_or_else(|| "ошибка автопилота DPI".into()));
                }
                if st.state == "stopped" && st.error.is_some() {
                    self.dpi = st.clone();
                    return Err(st.error.unwrap_or_default());
                }
                if st.state == "autopick"
                    && let Some(cur) = st.strategy.clone()
                        && cur != last_try {
                            self.log("INFO", &format!("автопилот DPI: проверяется стратегия «{cur}»…"));
                            last_try = cur;
                        }
            }
            Err("автопилот DPI не завершился за 420 с (UAC отклонён?)".into())
        })();

        match res {
            Ok(()) => {
                let st = self.dpi.clone();
                for r in &st.autopick {
                    let lvl = if r.score > 0 { "OK" } else { "WARN" };
                    self.log(
                        lvl,
                        &format!(
                            "автопилот: {:<42} {}/{} ok={:?} {}мс{}",
                            r.name,
                            r.score,
                            r.max_score,
                            r.ok,
                            r.total_ms,
                            r.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default()
                        ),
                    );
                }
                if let Some(best) = st.autopick.iter().max_by(|a, b| a.score.cmp(&b.score).then(b.total_ms.cmp(&a.total_ms))) {
                    self.settings.dpi_strategy = best.id.clone();
                    let _ = self.settings.save(&self.data_dir);
                    self.log("OK", &format!("автопилот выбрал стратегию: {} ({}/{})", best.name, best.score, best.max_score));
                }
                let name = st.strategy.clone().unwrap_or_else(|| self.settings.dpi_strategy.clone());
                self.status = "connected".into();
                self.proxy_port = None;
                self.detail = format!("DPI · zapret · автопилот: {name}");
                self.log("OK", &format!("подключено: {}", self.detail));
                Ok(())
            }
            Err(e) => {
                self.stop_engines();
                self.status = "error".into();
                self.active_mode.clear();
                self.error = Some(e.clone());
                self.detail = "Ошибка автопилота DPI".into();
                self.log("ERROR", &e);
                Err(e)
            }
        }
    }

    /// Asks GitHub for the latest upstream engine releases and logs the comparison.
    /// Read-only: actual updates are applied by `scripts/fetch-runtime.ps1`.
    pub fn check_engine_updates(&mut self) -> Result<(), String> {
        self.log("INFO", "проверка обновлений движков (GitHub API)…");
        let list = crate::engines::check_updates(&self.runtime_dir)?;
        for u in &list {
            if u.latest.is_empty() {
                self.log("WARN", &format!("обновления {}: {}", u.engine, u.note));
            } else if u.update_available && u.auto_capable {
                self.log(
                    "OK",
                    &format!(
                        "доступно обновление {}: {} → {} (кнопка «Обновить движки» / scripts\\fetch-runtime.ps1 -Latest): {}",
                        u.engine, u.installed, u.latest, u.asset_url
                    ),
                );
            } else if u.update_available {
                self.log(
                    "INFO",
                    &format!("обновление {}: {} → {} — {}: {}", u.engine, u.installed, u.latest, u.note, u.asset_url),
                );
            } else {
                self.log("OK", &format!("{} {} — актуально (последний релиз {})", u.engine, u.installed, u.latest));
            }
        }
        self.log("INFO", "проверка обновлений завершена (применение — вручную: scripts\\fetch-runtime.ps1)");
        Ok(())
    }

    /// One-click engine update: stops active engines/sidecars, then runs
    /// `scripts/fetch-runtime.ps1 -Latest` (latest compatible mihomo / warpscout / tg-ws-proxy-rs;
    /// zapret stays on the pinned winws.exe generation).
    pub fn update_engines_to_latest(&mut self) -> Result<(), String> {
        let exe_dir = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "не удалось определить каталог приложения".to_string())?;
        let script = crate::engines::find_fetch_script(&exe_dir)
            .ok_or_else(|| "не найден scripts\\fetch-runtime.ps1 рядом с приложением (запустите из папки проекта или распакованной сборки)".to_string())?;

        // Everything that locks files in runtime/ must be stopped before replacing them.
        if self.status == "connected" || self.status == "error" || self.engines_active() {
            self.stop_engines();
        }
        self.status = "stopped".into();
        self.active_mode.clear();
        self.proxy_port = None;
        self.stop_tg_inner();
        self.detail = "Обновление движков…".into();
        self.log("INFO", &format!("обновление движков: {} -Latest (может занять пару минут)…", script.display()));

        match crate::engines::run_fetch_latest(&script, Duration::from_secs(420)) {
            Ok(out) => {
                let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                for line in lines.iter().rev().take(14).collect::<Vec<_>>().into_iter().rev() {
                    self.log("INFO", &format!("updater: {line}"));
                }
                let v = crate::engines::installed(&self.runtime_dir);
                self.log(
                    "OK",
                    &format!(
                        "движки обновлены: mihomo {} · zapret {} · warpscout {} · tg-ws-proxy {}",
                        v.mihomo, v.zapret, v.warpscout, v.tgws
                    ),
                );
                self.detail = "Отключено".into();
                self.check_runtime();
                Ok(())
            }
            Err(e) => {
                self.detail = "Отключено".into();
                self.log("ERROR", &format!("обновление движков: {e}"));
                Err(e)
            }
        }
    }

    /// Background update check, at most once per 24 h (called from the startup thread).
    /// Returns true when a check was actually performed.
    pub fn auto_check_updates_if_due(&mut self) -> bool {
        const INTERVAL_SECS: u64 = 24 * 3600;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let path = paths::cache_dir(&self.data_dir).join("update-check.json");
        let last = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}').trim()).ok())
            .and_then(|v| v.get("checked_at").and_then(|x| x.as_u64()))
            .unwrap_or(0);
        if now.saturating_sub(last) < INTERVAL_SECS {
            return false;
        }
        let _ = std::fs::create_dir_all(paths::cache_dir(&self.data_dir));
        let _ = std::fs::write(&path, serde_json::json!({ "checked_at": now }).to_string());
        match crate::engines::check_updates(&self.runtime_dir) {
            Ok(list) => {
                let avail: Vec<String> = list
                    .iter()
                    .filter(|u| u.update_available)
                    .map(|u| format!("{} {}→{}", u.engine, u.installed, u.latest))
                    .collect();
                if avail.is_empty() {
                    self.log("INFO", "автопроверка обновлений (раз в сутки): движки актуальны");
                } else {
                    self.log("OK", &format!("автопроверка обновлений (раз в сутки): доступны {}", avail.join(", ")));
                }
            }
            Err(e) => self.log("WARN", &format!("автопроверка обновлений не удалась: {e}")),
        }
        true
    }

    pub fn shutdown(&mut self) {
        self.stop_tg_inner();
        self.stop_engines();
        self.status = "stopped".into();
        self.active_mode.clear();
    }

    pub fn snapshot(&mut self) -> RuntimeState {
        self.refresh_dpi_status();
        self.refresh_tun_status();
        self.refresh_tg();
        RuntimeState {
            status: self.status.clone(),
            mode: self.active_mode.clone(),
            detail: self.detail.clone(),
            error: self.error.clone(),
            proxy_port: self.proxy_port,
            system_proxy: self.sysproxy_on || sysproxy::backup_exists(&self.data_dir),
            egress: self.egress.clone(),
            canaries: self.canaries.clone(),
            canaries_at: self.canaries_at.clone(),
            logs: self.logs.iter().cloned().collect(),
            runtime_issues: self.runtime_issues.clone(),
            dpi: self.dpi.clone(),
            settings: self.settings.clone(),
            profiles: dpi::load_strategies(&self.runtime_dir)
                .into_iter()
                .map(|s| ProfileInfo { id: s.id, name: s.name, source: s.source })
                .collect(),
            tg: self.tg.clone(),
            tg_available: self.tg_available,
            tun_active: self.tun_expected,
            tun_available: self.tun_available,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free_port() -> u16 {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    }

    #[test]
    fn auto_update_check_runs_once_per_day() {
        let dir = std::env::temp_dir().join(format!("mila-orch-autoupd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        // First call in a fresh data dir performs the check (live GitHub API; logged either way).
        assert!(o.auto_check_updates_if_due(), "first check must run");
        assert!(
            o.logs.iter().any(|l| l.contains("автопроверка обновлений")),
            "logs: {:?}",
            o.logs.iter().rev().take(5).collect::<Vec<_>>()
        );
        // Second call within 24h is a no-op.
        assert!(!o.auto_check_updates_if_due(), "second check within a day must be skipped");
        // Backdate the marker → check runs again.
        let marker = paths::cache_dir(&dir).join("update-check.json");
        std::fs::write(&marker, "{\"checked_at\":1}").unwrap();
        assert!(o.auto_check_updates_if_due(), "stale marker must trigger a new check");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_mode_is_rejected() {
        let dir = std::env::temp_dir().join(format!("mila-orch-bogus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        let err = o.connect("bogus").unwrap_err();
        assert!(err.contains("неизвестный режим"), "{err}");
        assert_eq!(o.status, "stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bind_in_range(lo: u16, hi: u16) -> (TcpListener, u16) {
        for p in lo..hi {
            if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) {
                let port = l.local_addr().unwrap().port();
                return (l, port);
            }
        }
        panic!("no free test port in {lo}..{hi}");
    }

    #[test]
    fn busy_ports_fall_back_to_free_ones_and_persist() {
        // Clash Verge keeps 7897 busy by default — Mila must move to a free port by itself.
        let dir = std::env::temp_dir().join(format!("mila-orch-ports-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (busy_mixed, busy_port) = bind_in_range(41000, 41500);
        let (free_ctrl_guard, free_ctrl) = bind_in_range(42500, 43000);
        drop(free_ctrl_guard); // controller port is free but must not be used as mixed
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        o.settings.mihomo_port = busy_port;
        o.settings.controller_port = free_ctrl;
        o.ensure_free_ports();
        assert_ne!(o.settings.mihomo_port, busy_port, "busy mixed port must be replaced");
        assert_ne!(o.settings.mihomo_port, free_ctrl, "replacement must avoid controller port");
        assert!(port_free(o.settings.mihomo_port), "new mixed port must be free");
        assert_eq!(o.settings.controller_port, free_ctrl, "free controller port stays unchanged");
        assert!(
            o.logs.iter().any(|l| l.contains("занят") && l.contains(&busy_port.to_string())),
            "fallback must be logged: {:?}",
            o.logs.iter().rev().take(4).collect::<Vec<_>>()
        );
        assert_eq!(Settings::load(&dir).mihomo_port, o.settings.mihomo_port, "new port must be persisted");
        drop(busy_mixed);

        // Busy controller port is also replaced, and never collides with the mixed port.
        let dir2 = std::env::temp_dir().join(format!("mila-orch-ports2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir2);
        let (mixed_guard, mixed_port) = bind_in_range(43000, 43500);
        drop(mixed_guard);
        let (busy_ctrl, busy_ctrl_port) = bind_in_range(43500, 44000);
        let mut o2 = Orchestrator::new(dir2.clone(), paths::runtime_dir());
        o2.settings.mihomo_port = mixed_port;
        o2.settings.controller_port = busy_ctrl_port;
        o2.ensure_free_ports();
        assert_eq!(o2.settings.mihomo_port, mixed_port, "free mixed port must stay as configured");
        assert_ne!(o2.settings.controller_port, busy_ctrl_port, "busy controller port must be replaced");
        assert_ne!(o2.settings.controller_port, mixed_port);
        assert!(port_free(o2.settings.controller_port));
        drop(busy_ctrl);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// Real smoke test for WARP MASQUE mode (mihomo `type: masque` outbounds, H3 + H2).
    #[test]
    fn smoke_masque_connect_canaries_disconnect() {
        let ws = std::path::Path::new(r"C:\projects\WARPSCOUT");
        if !ws.join("warpscout-account-new.json").is_file() && !ws.join("warpscout-account.json").is_file() {
            eprintln!("skip: local WARPSCOUT masque account not found");
            return;
        }
        if !paths::runtime_dir().join("mihomo").join("mihomo.exe").is_file() {
            eprintln!("skip: mihomo.exe not staged");
            return;
        }
        // SAFETY: same convention as the AWG smoke test — system proxy stays untouched.
        unsafe { std::env::set_var("MILA_DISABLE_SYSPROXY", "1") };

        let dir = std::env::temp_dir().join(format!("mila-orch-masque-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings {
            mode: "masque".into(),
            dpi_strategy: "default".into(),
            mihomo_port: free_port(),
            controller_port: free_port(),
            masque_sni: "www.apple.com".into(),
            ..Settings::default()
        };
        s.save(&dir).unwrap();

        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        assert!(o.runtime_issues.is_empty(), "runtime issues: {:?}", o.runtime_issues);

        if let Err(e) = o.connect("masque") {
            eprintln!("connect masque failed: {e}");
            let _ = std::fs::remove_dir_all(&dir);
            unsafe { std::env::remove_var("MILA_DISABLE_SYSPROXY") };
            panic!("connect masque failed");
        }
        assert_eq!(o.status, "connected");
        assert_eq!(o.active_mode, "masque");
        assert!(o.mihomo_child.is_some());
        assert!(o.proxy_port == Some(s.mihomo_port));

        o.run_canaries().expect("canaries via masque");
        let snap = o.snapshot();
        assert_eq!(snap.canaries.len(), 5);
        println!("--- canaries (masque) ---");
        for c in &snap.canaries {
            println!("{} via {} -> ok={} status={:?} {}ms {}", c.name, c.via, c.ok, c.status, c.ms, c.note);
        }
        println!("egress: {:?}", snap.egress);
        assert!(snap.egress.as_ref().map(|e| !e.error.is_empty() || !e.loc.is_empty()).unwrap_or(false));
        assert!(snap.canaries.iter().any(|c| c.ok), "at least one MASQUE canary must pass: {:?}", snap.canaries);
        assert!(snap.logs.iter().any(|l| l.contains("WARP MASQUE")));
        let gem = snap.canaries.iter().find(|c| c.id == "gemini").expect("gemini canary");
        let oai = snap.canaries.iter().find(|c| c.id == "openai").expect("openai canary");
        assert!(gem.ok, "gemini must pass via AI SNI-proxy (masque): {gem:?}");
        assert!(oai.ok, "openai must pass via AI SNI-proxy (masque): {oai:?}");

        o.disconnect();
        assert_eq!(o.status, "stopped");
        assert!(o.mihomo_child.is_none());
        assert_eq!(o.active_mode, "");

        let _ = std::fs::remove_dir_all(&dir);
        unsafe { std::env::remove_var("MILA_DISABLE_SYSPROXY") };
    }

    #[test]
    fn canaries_require_connection() {
        let dir = std::env::temp_dir().join(format!("mila-orch-noc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        assert!(o.run_canaries().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Telegram sidecar toggles independently from the tunnel mode.
    #[test]
    fn smoke_tg_start_stop() {
        if !crate::tgproxy::available(&paths::runtime_dir()) {
            eprintln!("skip: tg-ws-proxy.exe not staged");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-orch-tg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings {
            mode: "awg".into(),
            dpi_strategy: "default".into(),
            mihomo_port: free_port(),
            controller_port: free_port(),
            masque_sni: "www.apple.com".into(),
            ..Settings::default()
        };
        s.save(&dir).unwrap();
        // Use an ephemeral port: a running Mila instance may already hold 1443.
        let tg_port = free_port();
        std::fs::write(
            dir.join("tg.json"),
            serde_json::json!({ "secret": "00112233445566778899aabbccddeeff", "port": tg_port }).to_string(),
        )
        .unwrap();

        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        assert!(o.tg_available);
        assert!(!o.snapshot().tg.running);
        assert_eq!(o.tg.port, tg_port, "tg.json port must be honoured");

        o.set_tg(true).expect("start tg proxy");
        let mut snap = o.snapshot();
        assert!(snap.tg.running, "tg must be running after set_tg(true)");
        assert!(snap.tg.link.starts_with("tg://proxy?server=127.0.0.1&port="));
        assert!(snap.tg.link.contains("&secret=dd"));
        let port = snap.tg.port;
        let mut listening = false;
        for _ in 0..30 {
            if crate::tgproxy::port_in_use(port) {
                listening = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        assert!(listening, "tg-ws-proxy did not listen on {port}");
        // idempotent enable
        o.set_tg(true).expect("second enable is a no-op");
        snap = o.snapshot();
        assert!(snap.tg.running);

        o.set_tg(false).expect("stop tg proxy");
        snap = o.snapshot();
        assert!(!snap.tg.running);
        assert!(snap.tg.link.is_empty());
        assert!(snap.logs.iter().any(|l| l.contains("Telegram-прокси запущен")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One-click engine update: runs scripts/fetch-runtime.ps1 -Latest through Rust.
    #[test]
    fn smoke_update_engines_to_latest() {
        let dir = std::env::temp_dir().join(format!("mila-orch-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings {
            mode: "awg".into(),
            dpi_strategy: "default".into(),
            mihomo_port: free_port(),
            controller_port: free_port(),
            ..Settings::default()
        };
        s.save(&dir).unwrap();
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        o.update_engines_to_latest().expect("update engines to latest");
        let snap = o.snapshot();
        assert!(
            snap.logs.iter().any(|l| l.contains("движки обновлены")),
            "logs: {:?}",
            snap.logs.iter().rev().take(14).collect::<Vec<_>>()
        );
        let v = crate::engines::installed(&paths::runtime_dir());
        assert!(
            !v.mihomo.is_empty() && !v.warpscout.is_empty() && !v.tgws.is_empty() && !v.zapret.is_empty(),
            "engines.json manifest incomplete: {v:?}"
        );
        assert_eq!(snap.status, "stopped");
        assert!(snap.runtime_issues.is_empty(), "issues: {:?}", snap.runtime_issues);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real smoke test: starts mihomo with the imported WARP AWG profile, checks the API,
    /// runs canaries through the proxy, then disconnects and checks cleanup.
    /// System proxy is disabled in this test via MILA_DISABLE_SYSPROXY=1.
    #[test]
    fn smoke_awg_connect_canaries_disconnect() {
        if !std::path::Path::new(r"C:\projects\WARPSCOUT\config-warp-auto.yaml").is_file() {
            eprintln!("skip: local WARPSCOUT config not found");
            return;
        }
        if !paths::runtime_dir().join("mihomo").join("mihomo.exe").is_file() {
            eprintln!("skip: mihomo.exe not staged");
            return;
        }
        // SAFETY: only this test relies on the var; sysproxy tests early-return when it is set.
        unsafe { std::env::set_var("MILA_DISABLE_SYSPROXY", "1") };

        let dir = std::env::temp_dir().join(format!("mila-orch-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Occupy the configured mixed port (like Clash Verge does with 7897): connect() must
        // move to the next free port by itself and run canaries through that new port.
        let busy_port = free_port();
        let _busy_listener = TcpListener::bind(("127.0.0.1", busy_port)).expect("occupy busy port");
        let ctrl_port = free_port();
        let s = Settings {
            mode: "awg".into(),
            dpi_strategy: "default".into(),
            mihomo_port: busy_port,
            controller_port: ctrl_port,
            masque_sni: "www.apple.com".into(),
            ..Settings::default()
        };
        s.save(&dir).unwrap();

        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        assert!(o.runtime_issues.is_empty(), "runtime issues: {:?}", o.runtime_issues);

        let res = o.connect("awg");
        if let Err(e) = &res {
            eprintln!("connect awg failed: {e}");
        }
        res.expect("connect awg");
        assert_eq!(o.status, "connected");
        assert_eq!(o.active_mode, "awg");
        assert!(o.mihomo_child.is_some());
        assert_ne!(o.settings.mihomo_port, busy_port, "busy configured port must be replaced automatically");
        assert!(o.settings.mihomo_port > busy_port, "fallback scans upward from the busy port");
        assert_eq!(o.settings.controller_port, ctrl_port, "free controller port stays as configured");
        assert_ne!(o.settings.mihomo_port, ctrl_port, "fallback never collides with the controller port");
        assert!(o.logs.iter().any(|l| l.contains("занят") && l.contains(&busy_port.to_string())), "fallback must be logged");
        assert!(o.proxy_port == Some(o.settings.mihomo_port));
        let active_port = o.settings.mihomo_port;
        assert_eq!(Settings::load(&dir).mihomo_port, active_port, "fallback port must be persisted");

        o.run_canaries().expect("canaries");
        let snap = o.snapshot();
        assert_eq!(snap.canaries.len(), 5);
        println!("--- canaries (awg) ---");
        for c in &snap.canaries {
            println!("{} via {} -> ok={} status={:?} {}ms {}", c.name, c.via, c.ok, c.status, c.ms, c.note);
        }
        println!("egress: {:?}", snap.egress);
        assert!(snap.egress.as_ref().map(|e| !e.error.is_empty() || !e.loc.is_empty()).unwrap_or(false));
        assert!(snap.logs.iter().any(|l| l.contains("канарейка")));
        // AI SNI-proxy end-to-end: Gemini (302, no redirect follow) and OpenAI (401) must pass
        // through mihomo hosts overrides, despite WARP egress = RU.
        let gem = snap.canaries.iter().find(|c| c.id == "gemini").expect("gemini canary");
        let oai = snap.canaries.iter().find(|c| c.id == "openai").expect("openai canary");
        assert!(gem.ok, "gemini must pass via AI SNI-proxy: {gem:?}");
        assert!(oai.ok, "openai must pass via AI SNI-proxy: {oai:?}");
        assert!(snap.logs.iter().any(|l| l.contains("AI SNI-proxy")), "AI SNI-proxy log line expected");

        o.disconnect();
        assert_eq!(o.status, "stopped");
        assert!(o.mihomo_child.is_none());
        assert!(o.proxy_port.is_none());
        assert_eq!(o.active_mode, "");

        let _ = std::fs::remove_dir_all(&dir);
        unsafe { std::env::remove_var("MILA_DISABLE_SYSPROXY") };
    }
}
