//! DPI engine control: strategy presets, job file, elevated helper launch, status.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Strategy {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub source: String,
    pub args: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DpiJob {
    pub exe: String,
    pub cwd: String,
    pub args: Vec<String>,
    pub run_dir: String,
    pub strategy_id: String,
    pub strategy_name: String,
    pub log_path: String,
    /// Non-empty => autopick mode: helper screens all candidates (one UAC prompt),
    /// keeps the best strategy running and reports results in `DpiStatus.autopick`.
    #[serde(default)]
    pub autopick: Vec<DpiCandidate>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DpiCandidate {
    pub id: String,
    pub name: String,
    pub args: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AutopickResult {
    pub id: String,
    pub name: String,
    pub score: u32,
    pub max_score: u32,
    pub total_ms: u64,
    pub ok: Vec<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DpiStatus {
    pub state: String,
    pub helper_pid: Option<u32>,
    pub winws_pid: Option<u32>,
    pub strategy: Option<String>,
    pub started_at: Option<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub autopick: Vec<AutopickResult>,
}

pub fn strategies_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("zapret").join("strategies")
}

pub fn load_strategies(runtime_dir: &Path) -> Vec<Strategy> {
    let dir = strategies_dir(runtime_dir);
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let text = text.trim_start_matches('\u{feff}');
            if let Ok(s) = serde_json::from_str::<Strategy>(text)
                && !s.args.is_empty() {
                    out.push(s);
                }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn load_strategy(runtime_dir: &Path, id: &str) -> Result<Strategy, String> {
    let strategies = load_strategies(runtime_dir);
    if strategies.is_empty() {
        return Err("не найдены стратегии DPI (runtime/zapret/strategies/*.json)".into());
    }
    if let Some(s) = strategies.iter().find(|s| s.id == id) {
        return Ok(s.clone());
    }
    Ok(strategies[0].clone())
}

/// Replaces `{BIN}` / `{LISTS}` / `{LUA}` placeholders with paths relative to the zapret runtime dir.
pub fn resolve_args(args: &[String]) -> Vec<String> {
    args.iter()
        .map(|a| {
            a.replace("{BIN}", "bin\\")
                .replace("{LISTS}", "lists\\")
                .replace("{LUA}", "lua\\")
        })
        .collect()
}

/// DPI engine executable present in `runtime/zapret`: `winws.exe` (zapret 1.x) or
/// `winws2.exe` (zapret2 / Flowseal 2.x). Defaults to `winws.exe` when neither exists
/// (the elevated helper independently pins the real engine next to itself).
pub fn engine_exe(runtime_dir: &Path) -> PathBuf {
    let zdir = runtime_dir.join("zapret");
    let w1 = zdir.join("winws.exe");
    let w2 = zdir.join("winws2.exe");
    if !w1.is_file() && w2.is_file() { w2 } else { w1 }
}

pub fn build_job(runtime_dir: &Path, data_dir: &Path, strategy: &Strategy) -> DpiJob {
    let zdir = runtime_dir.join("zapret");
    DpiJob {
        exe: engine_exe(runtime_dir).to_string_lossy().to_string(),
        cwd: zdir.to_string_lossy().to_string(),
        args: resolve_args(&strategy.args),
        run_dir: crate::paths::run_dir(data_dir).to_string_lossy().to_string(),
        strategy_id: strategy.id.clone(),
        strategy_name: strategy.name.clone(),
        log_path: crate::paths::logs_dir(data_dir).join("winws.log").to_string_lossy().to_string(),
        autopick: Vec::new(),
    }
}

/// Screening order for DPI Autopilot: proven presets first (`default`, `alt6`), then
/// `alt`, `alt2`, `alt3`, … in numeric order, then the remaining variants alphabetically.
/// The helper stops at the first strategy that passes all canaries, so the common case
/// (default works) costs a single screening round even with 20+ staged presets.
pub fn autopick_rank(id: &str) -> (u8, u32, String) {
    let lower = id.to_ascii_lowercase();
    if lower == "default" {
        return (0, 0, String::new());
    }
    if lower == "alt6" {
        return (1, 0, String::new());
    }
    if let Some(rest) = lower.strip_prefix("alt") {
        if rest.is_empty() {
            return (2, 0, String::new());
        }
        if rest.chars().all(|c| c.is_ascii_digit()) {
            return (2, rest.parse::<u32>().unwrap_or(u32::MAX), String::new());
        }
    }
    (3, 0, lower)
}

/// Strategies sorted in Autopilot screening order.
pub fn autopick_candidates(strategies: &[Strategy]) -> Vec<Strategy> {
    let mut out = strategies.to_vec();
    out.sort_by(|a, b| autopick_rank(&a.id).cmp(&autopick_rank(&b.id)).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Job that asks the helper to screen every strategy (DPI Autopilot) and keep the best one.
pub fn build_autopick_job(runtime_dir: &Path, data_dir: &Path, strategies: &[Strategy]) -> DpiJob {
    let zdir = runtime_dir.join("zapret");
    DpiJob {
        exe: engine_exe(runtime_dir).to_string_lossy().to_string(),
        cwd: zdir.to_string_lossy().to_string(),
        args: Vec::new(),
        run_dir: crate::paths::run_dir(data_dir).to_string_lossy().to_string(),
        strategy_id: "autopick".into(),
        strategy_name: "Автопилот DPI".into(),
        log_path: crate::paths::logs_dir(data_dir).join("winws.log").to_string_lossy().to_string(),
        autopick: autopick_candidates(strategies)
            .iter()
            .map(|s| DpiCandidate { id: s.id.clone(), name: s.name.clone(), args: resolve_args(&s.args) })
            .collect(),
    }
}

pub fn job_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("dpi-job.json")
}

pub fn write_job(data_dir: &Path, job: &DpiJob) -> Result<PathBuf, String> {
    let run_dir = crate::paths::run_dir(data_dir);
    std::fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(stop_path(data_dir));
    let path = job_path(data_dir);
    std::fs::write(&path, serde_json::to_string_pretty(job).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn status_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("dpi.status.json")
}

pub fn pid_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("dpi.pid")
}

pub fn stop_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("dpi.stop")
}

pub fn read_status(data_dir: &Path) -> DpiStatus {
    let mut st: DpiStatus = std::fs::read_to_string(status_path(data_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    if st.state.is_empty() {
        st.state = "stopped".into();
    }
    // If the pid file disappeared while the status file still claims running, the helper is gone.
    if st.state == "running" && !pid_path(data_dir).is_file() {
        st.state = "stopped".into();
        st.helper_pid = None;
        st.winws_pid = None;
    }
    st
}

/// Asks the helper to stop (it polls this file every 200 ms).
pub fn request_stop(data_dir: &Path) {
    let _ = std::fs::create_dir_all(crate::paths::run_dir(data_dir));
    let _ = std::fs::write(stop_path(data_dir), b"stop");
}

pub fn clear_run_files(data_dir: &Path) {
    let _ = std::fs::remove_file(stop_path(data_dir));
    let _ = std::fs::remove_file(pid_path(data_dir));
    let _ = std::fs::remove_file(status_path(data_dir));
}

/// Launches `mila-dpi.exe --parent <pid> --job <job> --run-dir <dir>` elevated via UAC (`runas`).
///
/// The helper treats the job file as untrusted (same-user writable): it pins the
/// executable to `<runtime>/zapret/winws.exe` and the state dir to `--run-dir`, so a
/// tampered job file cannot redirect the elevated process to an arbitrary binary/path.
#[cfg(windows)]
pub fn launch_elevated(helper_exe: &Path, job_path: &Path, parent_pid: u32, run_dir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    if !helper_exe.is_file() {
        return Err(format!("mila-dpi.exe не найден: {}", helper_exe.display()));
    }
    let exe_w: Vec<u16> = helper_exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let verb_w: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let params = format!("--parent {parent_pid} --job \"{}\" --run-dir \"{}\"", job_path.display(), run_dir.display());
    let params_w: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();
    let rc = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb_w.as_ptr(), exe_w.as_ptr(), params_w.as_ptr(), std::ptr::null(), SW_HIDE)
    };
    if (rc as isize) <= 32 {
        Err(format!("UAC-запуск mila-dpi не удался (код {})", rc as isize))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn launch_elevated(_helper_exe: &Path, _job_path: &Path, _parent_pid: u32, _run_dir: &Path) -> Result<(), String> {
    Err("DPI-режим поддерживается только на Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strategies_are_staged_and_clean() {
        let rt = crate::paths::runtime_dir();
        let strategies = load_strategies(&rt);
        let ids: Vec<&str> = strategies.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"default"), "ids: {ids:?}");
        assert!(ids.contains(&"alt6"), "ids: {ids:?}");
        for s in &strategies {
            assert!(s.args.iter().all(|a| !a.contains('%') && !a.contains("-user.txt")));
            // 1.x uses --wf-tcp=, 2.x (winws2) uses --wf-tcp-out=
            assert!(s.args.iter().any(|a| a.starts_with("--wf-tcp")));
            assert!(s.args.iter().any(|a| a == "--new"));
        }
        let df = load_strategy(&rt, "default").unwrap();
        assert_eq!(df.id, "default");
        // unknown id falls back to the first available strategy
        assert!(load_strategy(&rt, "nope").is_ok());
    }

    #[test]
    fn job_resolves_placeholders() {
        let rt = crate::paths::runtime_dir();
        let data = std::env::temp_dir().join(format!("mila-dpi-job-test-{}", std::process::id()));
        let st = load_strategy(&rt, "default").unwrap();
        let job = build_job(&rt, &data, &st);
        let exe_name = Path::new(&job.exe).file_name().and_then(|n| n.to_str()).unwrap_or("");
        assert!(exe_name == "winws.exe" || exe_name == "winws2.exe", "unexpected engine: {exe_name}");
        assert_eq!(Path::new(&job.exe).to_string_lossy(), engine_exe(&rt).to_string_lossy());
        assert!(job.cwd.ends_with("zapret"));
        assert!(job.args.iter().all(|a| !a.contains('{') && !a.contains('}')));
        assert!(job.args.iter().any(|a| a.contains("lists\\list-general.txt")));
        assert!(job.args.iter().any(|a| a.starts_with("--wf-udp")));
        assert!(job.autopick.is_empty());
        // placeholder resolution: all three placeholders map to relative runtime subdirs
        let resolved = resolve_args(&[
            "{BIN}a.bin".into(),
            "{LISTS}l.txt".into(),
            "--lua-init=@{LUA}blobs.lua".into(),
        ]);
        assert_eq!(resolved, vec!["bin\\a.bin", "lists\\l.txt", "--lua-init=@lua\\blobs.lua"]);
        let p = write_job(&data, &job).unwrap();
        let back: DpiJob = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(back.args, job.args);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn autopick_job_lists_all_staged_strategies() {
        let rt = crate::paths::runtime_dir();
        let data = std::env::temp_dir().join(format!("mila-dpi-autopick-test-{}", std::process::id()));
        let strategies = load_strategies(&rt);
        let job = build_autopick_job(&rt, &data, &strategies);
        assert_eq!(job.strategy_id, "autopick");
        assert_eq!(job.autopick.len(), strategies.len());
        assert!(job.autopick.iter().any(|c| c.id == "default"));
        assert!(job.autopick.iter().any(|c| c.id == "alt6"));
        for c in &job.autopick {
            assert!(!c.args.is_empty());
            assert!(c.args.iter().all(|a| !a.contains("{BIN}") && !a.contains("{LISTS}")));
        }
        // Screening order: default first, then alt6, then alt/alt2../altN numerically.
        assert_eq!(job.autopick[0].id, "default", "default must be screened first");
        assert_eq!(job.autopick[1].id, "alt6", "alt6 must be second");
        let ranks: Vec<(u8, u32, String)> = job.autopick.iter().map(|c| autopick_rank(&c.id)).collect();
        let mut sorted = ranks.clone();
        sorted.sort();
        assert_eq!(ranks, sorted, "autopick order must follow autopick_rank");
        let p = write_job(&data, &job).unwrap();
        let back: DpiJob = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(back.autopick.len(), strategies.len());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn autopick_rank_orders_presets_naturally() {
        assert_eq!(autopick_rank("default").0, 0);
        assert_eq!(autopick_rank("alt6").0, 1);
        assert_eq!(autopick_rank("alt"), (2, 0, String::new()));
        assert_eq!(autopick_rank("alt2"), (2, 2, String::new()));
        assert_eq!(autopick_rank("alt10"), (2, 10, String::new()));
        assert_eq!(autopick_rank("exp").0, 3);
        assert!(autopick_rank("alt2") < autopick_rank("alt10"));
        assert!(autopick_rank("alt10") < autopick_rank("exp"));
    }

    #[test]
    fn status_defaults_to_stopped_and_tracks_stop_request() {
        let data = std::env::temp_dir().join(format!("mila-dpi-status-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let st = read_status(&data);
        assert_eq!(st.state, "stopped");
        assert_eq!(st.winws_pid, None);

        // fake a running helper + pid file
        std::fs::create_dir_all(crate::paths::run_dir(&data)).unwrap();
        std::fs::write(
            status_path(&data),
            r#"{"state":"running","helper_pid":111,"winws_pid":222,"strategy":"default","started_at":"12:00:00","error":null}"#,
        )
        .unwrap();
        assert_eq!(read_status(&data).state, "stopped", "no pid file => helper is gone");
        std::fs::write(pid_path(&data), "111").unwrap();
        assert_eq!(read_status(&data).state, "running");

        request_stop(&data);
        assert!(stop_path(&data).is_file());
        clear_run_files(&data);
        assert!(!stop_path(&data).exists() && !pid_path(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
