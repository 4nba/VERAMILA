//! Orchestrator: single state machine for DPI / WARP AWG / Hybrid modes.

use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::canary::{self, CanaryResult, Egress};
use crate::dpi::{self, DpiStatus};
use crate::paths;
use crate::profile;
use crate::settings::Settings;
use crate::{mihomo, sysproxy};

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
    mihomo_child: Option<Child>,
    dpi_expected: bool,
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
            mihomo_child: None,
            dpi_expected: false,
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
            Err(e) => self.runtime_issues.push(e),
        }
        match profile::ensure_relay_provider(&self.data_dir) {
            Some(p) => self.log("INFO", &format!("AI-релеи (RELAY-EXIT): {}", p.display())),
            None => self.log("WARN", "AI-релеи (upc-openai.yaml) не найдены — AI-домены пойдут через WARP-AUTO"),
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

    fn start_mihomo(&mut self) -> Result<(), String> {
        let port = self.settings.mihomo_port;
        let cport = self.settings.controller_port;
        if !port_free(port) {
            return Err(format!("порт {port} (mixed-port) занят — закройте Clash Verge/другой mihomo или смените порт в настройках"));
        }
        if !port_free(cport) {
            return Err(format!("порт {cport} (controller) занят — смените порт в настройках"));
        }
        let n = profile::ensure_warp_profile(&self.data_dir)?;
        let proxies = profile::load_proxies(&self.data_dir)?;
        let relay = profile::ensure_relay_provider(&self.data_dir);
        let cfg = mihomo::write_config(&self.data_dir, &self.settings, &proxies, relay.as_deref())?;
        let log_path = paths::logs_dir(&self.data_dir).join("mihomo.log");
        let mut child = mihomo::spawn(&cfg, &self.runtime_dir, &log_path)?;
        self.log(
            "INFO",
            &format!("mihomo запущен (pid {}, AWG-прокси: {n}, AI-релеи: {})", child.id(), if relay.is_some() { "да" } else { "нет" }),
        );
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
        let helper = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .map(|p| p.join("mila-dpi.exe"))
            .ok_or_else(|| "не удалось определить путь к mila-dpi.exe".to_string())?;
        dpi::launch_elevated(&helper, &job_path, std::process::id())?;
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

        // 2. mihomo
        if let Some(mut child) = self.mihomo_child.take() {
            self.log("INFO", "остановка mihomo…");
            mihomo::stop_child(&mut child);
        }

        // 3. system proxy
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
        if mode == "masque" {
            return Err("Режим MASQUE появится в MVP-2 (usque / mihomo masque).".into());
        }
        if !matches!(mode.as_str(), "dpi" | "awg" | "hybrid") {
            return Err(format!("неизвестный режим: {mode}"));
        }
        if self.status == "connected" || self.status == "error" || self.mihomo_child.is_some() || self.dpi_expected {
            self.stop_engines();
        }
        self.status = "starting".into();
        self.error = None;
        self.canaries.clear();
        self.canaries_at = None;
        self.egress = None;
        self.active_mode = mode.clone();
        self.detail = "Запуск…".into();
        self.log("INFO", &format!("подключение: режим {mode}"));

        let res = match mode.as_str() {
            "dpi" => self.start_dpi_helper(),
            "awg" => self.start_mihomo(),
            "hybrid" => self.start_mihomo().and_then(|_| self.start_dpi_helper()),
            _ => unreachable!(),
        };

        match res {
            Ok(()) => {
                self.settings.mode = mode.clone();
                let _ = self.settings.save(&self.data_dir);
                self.status = "connected".into();
                self.detail = match mode.as_str() {
                    "dpi" => "DPI · zapret (winws + WinDivert)".to_string(),
                    "awg" => format!("WARP AWG · mihomo :{}{}", self.settings.mihomo_port, self.egress_suffix()),
                    _ => format!("Гибрид · mihomo :{} + zapret DPI", self.settings.mihomo_port),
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

    fn egress_suffix(&self) -> String {
        String::new()
    }

    pub fn disconnect(&mut self) {
        if self.status == "stopped" && self.mihomo_child.is_none() && !self.dpi_expected {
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

    pub fn run_canaries(&mut self) -> Result<(), String> {
        self.refresh_dpi_status();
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
        self.settings = new_settings.sanitize();
        self.settings.save(&self.data_dir).map_err(|e| e.to_string())?;
        self.log("INFO", &format!("настройки сохранены (стратегия DPI: {}, порт: {})", self.settings.dpi_strategy, self.settings.mihomo_port));
        Ok(())
    }

    pub fn shutdown(&mut self) {
        self.stop_engines();
        self.status = "stopped".into();
        self.active_mode.clear();
    }

    pub fn snapshot(&mut self) -> RuntimeState {
        self.refresh_dpi_status();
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
    fn masque_is_not_available_in_mvp1() {
        let dir = std::env::temp_dir().join(format!("mila-orch-masque-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        let err = o.connect("masque").unwrap_err();
        assert!(err.contains("MVP-2"), "{err}");
        assert_eq!(o.status, "stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn canaries_require_connection() {
        let dir = std::env::temp_dir().join(format!("mila-orch-noc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
        assert!(o.run_canaries().is_err());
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
        let s = Settings { mode: "awg".into(), dpi_strategy: "default".into(), mihomo_port: free_port(), controller_port: free_port() };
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
        assert!(o.proxy_port == Some(s.mihomo_port));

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

        o.disconnect();
        assert_eq!(o.status, "stopped");
        assert!(o.mihomo_child.is_none());
        assert!(o.proxy_port.is_none());
        assert_eq!(o.active_mode, "");

        let _ = std::fs::remove_dir_all(&dir);
        unsafe { std::env::remove_var("MILA_DISABLE_SYSPROXY") };
    }
}
