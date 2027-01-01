//! mila-dpi — elevated helper that owns `winws.exe` (WinDivert) and/or mihomo TUN (Wintun).
//!
//! Launched by the GUI via `ShellExecuteW("runas")` in one of two modes:
//!   mila-dpi.exe --parent <gui_pid> --job <dpi-job.json> --run-dir <state dir>
//!   mila-dpi.exe --parent <gui_pid> --tun-job <tun-job.json> --run-dir <state dir>
//!
//! TUN mode pins `<runtime>/mihomo/mihomo.exe` + `wintun.dll` relative to this helper,
//! accepts only a YAML profile inside `<data>/cache` (TunJob untrusted), redirects
//! logs to `<data>/logs/mihomo-tun.log`, tracks `run/tun.pid` + `run/tun.status.json`
//! and kills mihomo (removing the Wintun adapter/routes) on `run/tun.stop`, parent
//! death or its own termination (kill-on-close job object).
//!
//! Security: the job file lives in a user-writable directory, so the helper treats
//! it as untrusted data. It never executes `job.exe` / `job.cwd` / `job.log_path`:
//! the engine is pinned to `<runtime>/zapret/winws.exe` found relative to this
//! executable, and the state directory comes from the command line (`--run-dir`).
//! The job file only supplies winws argument lists (`args` / `autopick[].args`).
//!
//! Job modes:
//! - normal: `args` + `strategy_id` — start winws and keep it alive;
//! - autopick (`autopick` non-empty): screen every candidate strategy with direct
//!   canary probes (YouTube/Discord/GitHub), then start the best one and keep it alive.
//!
//! Lifecycle: writes run/dpi.pid + run/dpi.status.json; exits (killing winws) on
//! `run/dpi.stop`, parent death or winws exit.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mila::dpi::{AutopickResult, DpiJob, DpiStatus};
use mila::tun::{TunJob, TunStatus};

/// Direct probes used to score a DPI strategy (all are blocked/throttled without DPI).
/// `youtube_cdn` downloads a >16 KiB image to catch DPI boxes that cut TLS streams at 16 KiB
/// (same idea as portmaster-rust's probe_16kb_cap).
const PROBE_IDS: [&str; 4] = ["youtube", "discord", "github", "youtube_cdn"];
const SETTLE_BEFORE_PROBE_MS: u64 = 1800;
/// Give WinDivert a moment to release the driver between candidate restarts.
const WINWS_RESTART_PAUSE_MS: u64 = 350;

fn log(run_dir: &Path, msg: &str) {
    let line = format!("[{}] {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    let path = run_dir.join("dpi-helper.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn write_status(run_dir: &Path, st: &DpiStatus) {
    if let Ok(body) = serde_json::to_string(st) {
        let _ = std::fs::write(run_dir.join("dpi.status.json"), body);
    }
}

fn cleanup_run_files(run_dir: &Path) {
    let _ = std::fs::remove_file(run_dir.join("dpi.pid"));
    let _ = std::fs::remove_file(run_dir.join("dpi.stop"));
}

fn parse_args() -> (u32, PathBuf, PathBuf, PathBuf) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut parent = 0u32;
    let mut job = PathBuf::new();
    let mut tun_job = PathBuf::new();
    let mut run_dir = PathBuf::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--parent" if i + 1 < args.len() => {
                parent = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--job" if i + 1 < args.len() => {
                job = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--tun-job" if i + 1 < args.len() => {
                tun_job = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--run-dir" if i + 1 < args.len() => {
                run_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => i += 1,
        }
    }
    (parent, job, tun_job, run_dir)
}

fn has_engine(dir: &Path) -> bool {
    dir.join("winws.exe").is_file() || dir.join("winws2.exe").is_file()
}

/// Locates `<runtime>/zapret` (zapret 1.x `winws.exe` or zapret2 `winws2.exe`) relative to
/// this executable (never via environment variables).
fn find_zapret_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or_else(|| "cannot resolve helper directory".to_string())?;
    let mut anc = dir.to_path_buf();
    for _ in 0..6 {
        let cand = anc.join("runtime").join("zapret");
        if has_engine(&cand) {
            return Ok(cand);
        }
        if !anc.pop() {
            break;
        }
    }
    let direct = dir.join("zapret");
    if has_engine(&direct) {
        return Ok(direct);
    }
    Err(format!("winws.exe/winws2.exe не найдены рядом с helper (искал runtime\\zapret от {})", dir.display()))
}

/// Kills the child if this helper dies unexpectedly (TerminateProcess, crash, logoff):
/// Windows closes the job handle and the `KILL_ON_JOB_CLOSE` limit terminates mihomo,
/// so the Wintun adapter and the default routes are removed instead of leaking.
#[cfg(windows)]
fn assign_kill_on_close_job(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set_ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set_ok == 0 || AssignProcessToJobObject(job, child.as_raw_handle() as _) == 0 {
            CloseHandle(job);
        }
        // The handle is intentionally kept open for the helper's lifetime (no CloseHandle):
        // closing it — even by process termination — is what kills the child.
    }
}

#[cfg(not(windows))]
fn assign_kill_on_close_job(_child: &Child) {}

#[cfg(windows)]
fn parent_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return true;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok != 0 && code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
fn parent_alive(_pid: u32) -> bool {
    true
}

fn stop_requested(run_dir: &Path, parent_pid: u32) -> bool {
    run_dir.join("dpi.stop").exists() || !parent_alive(parent_pid)
}

fn spawn_winws(job: &DpiJob, args: &[String]) -> std::io::Result<Child> {
    let out_log = OpenOptions::new().create(true).append(true).open(&job.log_path).ok();
    let err_log = out_log.as_ref().and_then(|f| f.try_clone().ok());
    let mut cmd = Command::new(&job.exe);
    cmd.args(args).current_dir(&job.cwd).stdin(Stdio::null());
    match (out_log, err_log) {
        (Some(o), Some(e)) => {
            cmd.stdout(Stdio::from(o)).stderr(Stdio::from(e));
        }
        _ => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn()?;
    assign_kill_on_close_job(&child);
    Ok(child)
}

/// Runs the direct canary probes for the ids in `PROBE_IDS` and scores them.
fn score_current_dpi() -> (u32, Vec<String>, u64, Option<String>) {
    match mila::canary::run_selected(None, &PROBE_IDS) {
        Ok(list) => {
            let mut score = 0u32;
            let mut ok = Vec::new();
            let mut total_ms = 0u64;
            for r in list {
                total_ms += r.ms;
                if r.ok {
                    score += 1;
                    ok.push(r.id);
                }
            }
            (score, ok, total_ms, None)
        }
        Err(e) => (0, Vec::new(), 0, Some(e)),
    }
}

/// Winner process plus `(strategy_id, strategy_name, all_results)`.
type AutopickOutcome = Option<(Child, String, String, Vec<AutopickResult>)>;

/// Screens every candidate strategy; returns the running child of the winner.
/// `Ok(None)` — stop was requested while screening. `Err` — autopick failed.
fn run_autopick(
    job: &DpiJob,
    run_dir: &Path,
    parent_pid: u32,
    my_pid: u32,
    started_at: &str,
) -> Result<AutopickOutcome, String> {
    let max_score = PROBE_IDS.len() as u32;
    let mut results: Vec<AutopickResult> = Vec::new();

    for cand in &job.autopick {
        if stop_requested(run_dir, parent_pid) {
            return Ok(None);
        }
        write_status(
            run_dir,
            &DpiStatus {
                state: "autopick".into(),
                helper_pid: Some(my_pid),
                winws_pid: None,
                strategy: Some(cand.id.clone()),
                started_at: Some(started_at.to_string()),
                error: None,
                autopick: results.clone(),
            },
        );
        log(run_dir, &format!("autopick: try {} ({})", cand.id, cand.name));

        let mut child = match spawn_winws(job, &cand.args) {
            Ok(c) => c,
            Err(e) => {
                results.push(AutopickResult {
                    id: cand.id.clone(),
                    name: cand.name.clone(),
                    score: 0,
                    max_score,
                    total_ms: 0,
                    ok: Vec::new(),
                    error: Some(format!("spawn: {e}")),
                });
                continue;
            }
        };

        std::thread::sleep(Duration::from_millis(SETTLE_BEFORE_PROBE_MS));
        if stop_requested(run_dir, parent_pid) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }

        let alive = matches!(child.try_wait(), Ok(None));
        let res = if alive {
            let (score, ok, total_ms, error) = score_current_dpi();
            AutopickResult { id: cand.id.clone(), name: cand.name.clone(), score, max_score, total_ms, ok, error }
        } else {
            AutopickResult {
                id: cand.id.clone(),
                name: cand.name.clone(),
                score: 0,
                max_score,
                total_ms: 0,
                ok: Vec::new(),
                error: Some("winws завершился до проверки".into()),
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        std::thread::sleep(Duration::from_millis(WINWS_RESTART_PAUSE_MS));
        log(
            run_dir,
            &format!(
                "autopick: {} -> score {}/{} ok={:?} {}ms err={:?}",
                res.id, res.score, res.max_score, res.ok, res.total_ms, res.error
            ),
        );
        let full_score = res.score == max_score;
        results.push(res);
        if full_score {
            // Post-switch confirmation (idea from portmaster-rust: "winner is checked again
            // after switching"): respawn the candidate and repeat every probe on the live
            // route. Only a repeated full score stops the screening; a flaky winner is killed
            // and the remaining candidates are still tried.
            log(run_dir, &format!("autopick: {} reached full score, confirming after switch", cand.id));
            let mut confirm_child = match spawn_winws(job, &cand.args) {
                Ok(c) => c,
                Err(e) => {
                    log(run_dir, &format!("autopick: confirm spawn failed for {}: {e}", cand.id));
                    continue;
                }
            };
            std::thread::sleep(Duration::from_millis(SETTLE_BEFORE_PROBE_MS));
            if stop_requested(run_dir, parent_pid) {
                let _ = confirm_child.kill();
                let _ = confirm_child.wait();
                return Ok(None);
            }
            let confirm_alive = matches!(confirm_child.try_wait(), Ok(None));
            let (c_score, c_ok, c_ms, c_err) = if confirm_alive {
                score_current_dpi()
            } else {
                (0, Vec::new(), 0, Some("winws завершился до подтверждения".to_string()))
            };
            log(
                run_dir,
                &format!(
                    "autopick: confirm {} -> score {}/{} ok={:?} {}ms err={:?}",
                    cand.id, c_score, max_score, c_ok, c_ms, c_err
                ),
            );
            if c_score == max_score {
                log(run_dir, &format!("autopick: confirmed winner {} ({})", cand.id, cand.name));
                return Ok(Some((confirm_child, cand.id.clone(), cand.name.clone(), results)));
            }
            let _ = confirm_child.kill();
            let _ = confirm_child.wait();
            std::thread::sleep(Duration::from_millis(WINWS_RESTART_PAUSE_MS));
            log(run_dir, "autopick: confirmation failed, продолжаю перебор");
        }
    }

    if stop_requested(run_dir, parent_pid) {
        return Ok(None);
    }
    if job.autopick.is_empty() {
        return Err("автопилот: нет стратегий-кандидатов".into());
    }
    // Best = highest score, then lowest probe time.
    let best_idx = results
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.score.cmp(&b.score).then(b.total_ms.cmp(&a.total_ms)))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let best_cand = &job.autopick[best_idx.min(job.autopick.len() - 1)];
    log(run_dir, &format!("autopick: winner {} ({})", best_cand.id, best_cand.name));

    let child = spawn_winws(job, &best_cand.args).map_err(|e| format!("не удалось запустить победителя {}: {e}", best_cand.id))?;
    Ok(Some((child, best_cand.id.clone(), best_cand.name.clone(), results)))
}

// ---------------------------------------------------------------------------
// TUN mode (mihomo + Wintun, elevated)
// ---------------------------------------------------------------------------

fn log_tun(run_dir: &Path, msg: &str) {
    let line = format!("[{}] {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    let path = run_dir.join("tun-helper.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn write_tun_status(run_dir: &Path, st: &TunStatus) {
    if let Ok(body) = serde_json::to_string(st) {
        let _ = std::fs::write(run_dir.join("tun.status.json"), body);
    }
}

/// Locates `<runtime>/mihomo` relative to this executable (never via environment).
fn find_mihomo_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or_else(|| "cannot resolve helper directory".to_string())?;
    let mut anc = dir.to_path_buf();
    for _ in 0..6 {
        let cand = anc.join("runtime").join("mihomo");
        if cand.join("mihomo.exe").is_file() {
            return Ok(cand);
        }
        if !anc.pop() {
            break;
        }
    }
    let direct = dir.join("mihomo");
    if direct.join("mihomo.exe").is_file() {
        return Ok(direct);
    }
    Err(format!("mihomo.exe не найден рядом с helper (искал runtime\\mihomo от {})", dir.display()))
}

fn spawn_mihomo_tun(exe: &Path, config: &Path, home: &Path, log_path: &Path) -> std::io::Result<Child> {
    let log = OpenOptions::new().create(true).write(true).truncate(true).open(log_path)?;
    let log_err = log.try_clone()?;
    let mut cmd = Command::new(exe);
    cmd.arg("-f").arg(config).arg("-d").arg(home);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log_err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn()?;
    assign_kill_on_close_job(&child);
    Ok(child)
}

/// Handles `--tun-job`: owns one elevated mihomo TUN process.
fn run_tun_mode(parent_pid: u32, job_path: &Path, cli_run_dir: &Path) -> i32 {
    let fail = |run_dir: &Path, msg: String| -> i32 {
        log_tun(run_dir, &format!("error: {msg}"));
        let _ = std::fs::remove_file(run_dir.join("tun.pid"));
        let _ = std::fs::remove_file(run_dir.join("tun.stop"));
        write_tun_status(
            run_dir,
            &TunStatus { state: "error".into(), helper_pid: None, mihomo_pid: None, started_at: None, error: Some(msg) },
        );
        1
    };
    if cli_run_dir.as_os_str().is_empty() {
        eprintln!("mila-dpi: --run-dir required for --tun-job");
        return 2;
    }
    let run_dir = cli_run_dir.to_path_buf();
    let _ = std::fs::create_dir_all(&run_dir);
    // Do not delete `tun.stop` here: the GUI clears run files before launching, and a stop
    // file written while the UAC prompt was pending means "cancel" (never start orphaned).
    let my_pid = std::process::id();
    let _ = std::fs::write(run_dir.join("tun.pid"), my_pid.to_string());
    let started_at = chrono::Local::now().format("%H:%M:%S").to_string();
    if run_dir.join("tun.stop").exists() || !parent_alive(parent_pid) {
        log_tun(&run_dir, "cancelled before start (stop file or parent gone)");
        let _ = std::fs::remove_file(run_dir.join("tun.pid"));
        let _ = std::fs::remove_file(run_dir.join("tun.stop"));
        write_tun_status(&run_dir, &TunStatus::default());
        return 0;
    }

    let raw_job: TunJob = match std::fs::read_to_string(job_path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(j) => j,
        None => return fail(&run_dir, format!("не удалось прочитать tun-job {}", job_path.display())),
    };
    log_tun(&run_dir, &format!("TUN helper start pid={my_pid} parent={parent_pid}"));

    // Data dir is `<data>/run` → parent; derive cache/log paths instead of trusting the job.
    let data_dir = match run_dir.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => return fail(&run_dir, "run-dir должен быть <data>\\run".into()),
    };
    let cache_dir = data_dir.join("cache");
    let logs_dir = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&logs_dir);

    // The profile must be a YAML file directly inside `<data>/cache`.
    let config = PathBuf::from(&raw_job.config);
    let (cfg_canon, cache_canon) = match (std::fs::canonicalize(&config), std::fs::canonicalize(&cache_dir)) {
        (Ok(c), Ok(d)) => (c, d),
        _ => return fail(&run_dir, format!("конфиг TUN не найден: {}", config.display())),
    };
    let ext_ok = matches!(cfg_canon.extension().and_then(|e| e.to_str()), Some("yaml") | Some("yml"));
    if !cfg_canon.is_file() || cfg_canon.parent() != Some(cache_canon.as_path()) || !ext_ok {
        return fail(&run_dir, "TUN-конфиг должен быть *.yaml внутри <data>\\cache".into());
    }

    let mihomo_dir = match find_mihomo_dir() {
        Ok(d) => d,
        Err(e) => return fail(&run_dir, e),
    };
    let exe = mihomo_dir.join("mihomo.exe");
    if !mihomo_dir.join("wintun.dll").is_file() {
        return fail(
            &run_dir,
            format!("нет wintun.dll рядом с {} (запустите scripts\\prepare-runtime.ps1)", exe.display()),
        );
    }
    log_tun(&run_dir, &format!("pinned engine: {} (wintun.dll present)", exe.display()));

    let log_path = logs_dir.join("mihomo-tun.log");
    let mut child = match spawn_mihomo_tun(&exe, &cfg_canon, &cache_dir, &log_path) {
        Ok(c) => c,
        Err(e) => return fail(&run_dir, format!("не удалось запустить mihomo (TUN): {e}")),
    };
    let mihomo_pid = child.id();
    let spawned_at = std::time::Instant::now();
    // `starting` until mihomo actually reports the Wintun adapter: the controller and
    // mixed port open ~3 s before the adapter/route is ready, and the GUI must not run
    // canaries (or declare "connected") during that window.
    write_tun_status(
        &run_dir,
        &TunStatus {
            state: "starting".into(),
            helper_pid: Some(my_pid),
            mihomo_pid: Some(mihomo_pid),
            started_at: Some(started_at.clone()),
            error: None,
        },
    );
    log_tun(&run_dir, &format!("mihomo TUN started pid={mihomo_pid} config={}", cfg_canon.display()));

    let mut error: Option<String> = None;
    let mut tun_up = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    error = Some(format!("mihomo TUN завершился: {status}"));
                }
                break;
            }
            Ok(None) => {}
            Err(e) => {
                error = Some(format!("try_wait: {e}"));
                break;
            }
        }
        // mihomo keeps running when the TUN adapter cannot be created (logs an error but
        // the controller/mixed port stay up), so watch its log and fail fast instead of
        // reporting a TUN connection that silently bypasses nothing.
        if let Ok(text) = std::fs::read_to_string(&log_path) {
            if text.contains("Start TUN listening error") || text.contains("configure tun interface") {
                let line = text
                    .lines()
                    .find(|l| l.contains("Start TUN listening error") || l.contains("configure tun interface"))
                    .unwrap_or("TUN error")
                    .trim();
                let short: String = line.chars().take(300).collect();
                error = Some(format!("mihomo не смог поднять TUN: {short}"));
                log_tun(&run_dir, &format!("TUN setup failed: {short}"));
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            if !tun_up && text.contains("Tun adapter listening at:") {
                tun_up = true;
                let line = text
                    .lines()
                    .find(|l| l.contains("Tun adapter listening at:"))
                    .unwrap_or("Tun adapter listening")
                    .trim();
                log_tun(&run_dir, &format!("TUN adapter is up (log marker): {}", line.chars().take(220).collect::<String>()));
                write_tun_status(
                    &run_dir,
                    &TunStatus {
                        state: "running".into(),
                        helper_pid: Some(my_pid),
                        mihomo_pid: Some(mihomo_pid),
                        started_at: Some(started_at.clone()),
                        error: None,
                    },
                );
            }
        }
        // Fallback for future mihomo builds that reword the success log line: if there is
        // no TUN error and mihomo is still alive after 12 s, treat the adapter as up.
        if !tun_up && spawned_at.elapsed() >= Duration::from_secs(12) {
            tun_up = true;
            log_tun(&run_dir, "no TUN log marker after 12 s, mihomo alive — treating TUN as running");
            write_tun_status(
                &run_dir,
                &TunStatus {
                    state: "running".into(),
                    helper_pid: Some(my_pid),
                    mihomo_pid: Some(mihomo_pid),
                    started_at: Some(started_at.clone()),
                    error: None,
                },
            );
        }
        if run_dir.join("tun.stop").exists() {
            log_tun(&run_dir, "stop requested by GUI");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        if !parent_alive(parent_pid) {
            log_tun(&run_dir, "parent process is gone, stopping");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    let _ = std::fs::remove_file(run_dir.join("tun.pid"));
    let _ = std::fs::remove_file(run_dir.join("tun.stop"));
    write_tun_status(
        &run_dir,
        &TunStatus { state: "stopped".into(), helper_pid: None, mihomo_pid: None, started_at: None, error: error.clone() },
    );
    log_tun(&run_dir, &format!("TUN helper exit (error={error:?})"));
    0
}

fn run() -> i32 {
    let (parent_pid, job_path, tun_job_path, cli_run_dir) = parse_args();
    if !tun_job_path.as_os_str().is_empty() {
        return run_tun_mode(parent_pid, &tun_job_path, &cli_run_dir);
    }
    if job_path.as_os_str().is_empty() {
        eprintln!("usage: mila-dpi.exe --parent <pid> --job <dpi-job.json> --run-dir <dir>");
        eprintln!("       mila-dpi.exe --parent <pid> --tun-job <tun-job.json> --run-dir <dir>");
        return 2;
    }
    let raw_job: DpiJob = match std::fs::read_to_string(&job_path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(j) => j,
        None => {
            eprintln!("mila-dpi: cannot read job {}", job_path.display());
            return 2;
        }
    };
    let run_dir = if cli_run_dir.as_os_str().is_empty() { PathBuf::from(&raw_job.run_dir) } else { cli_run_dir };
    let _ = std::fs::create_dir_all(&run_dir);
    let _ = std::fs::remove_file(run_dir.join("dpi.stop"));

    let my_pid = std::process::id();
    let _ = std::fs::write(run_dir.join("dpi.pid"), my_pid.to_string());
    let started_at = chrono::Local::now().format("%H:%M:%S").to_string();
    log(
        &run_dir,
        &format!(
            "helper start pid={my_pid} parent={parent_pid} mode={} job_strategy={}",
            if raw_job.autopick.is_empty() { "single" } else { "autopick" },
            raw_job.strategy_id
        ),
    );

    // Pin engine + working dir + winws log; only argument lists are taken from the job file.
    let zapret_dir = match find_zapret_dir() {
        Ok(d) => d,
        Err(e) => {
            write_status(
                &run_dir,
                &DpiStatus {
                    state: "error".into(),
                    error: Some(e.clone()),
                    started_at: Some(started_at),
                    autopick: Vec::new(),
                    ..Default::default()
                },
            );
            log(&run_dir, &format!("pinned engine lookup failed: {e}"));
            cleanup_run_files(&run_dir);
            return 1;
        }
    };
    // Pin whichever engine generation is staged: zapret 1.x (winws.exe) or zapret2 (winws2.exe).
    let engine = if zapret_dir.join("winws.exe").is_file() {
        zapret_dir.join("winws.exe")
    } else {
        zapret_dir.join("winws2.exe")
    };
    let job = DpiJob {
        exe: engine.to_string_lossy().to_string(),
        cwd: zapret_dir.to_string_lossy().to_string(),
        run_dir: run_dir.to_string_lossy().to_string(),
        log_path: run_dir.join("winws.log").to_string_lossy().to_string(),
        ..raw_job
    };
    log(&run_dir, &format!("pinned engine: {} (cwd {})", job.exe, job.cwd));

    let mut autopick_results: Vec<AutopickResult> = Vec::new();
    let (mut child, strat_id, strat_name) = if job.autopick.is_empty() {
        match spawn_winws(&job, &job.args) {
            Ok(c) => (c, job.strategy_id.clone(), job.strategy_name.clone()),
            Err(e) => {
                let msg = format!("не удалось запустить winws.exe: {e}");
                write_status(
                    &run_dir,
                    &DpiStatus {
                        state: "error".into(),
                        helper_pid: None,
                        winws_pid: None,
                        strategy: Some(job.strategy_id.clone()),
                        started_at: Some(started_at),
                        error: Some(msg.clone()),
                        autopick: Vec::new(),
                    },
                );
                log(&run_dir, &format!("spawn failed: {e}"));
                cleanup_run_files(&run_dir);
                return 1;
            }
        }
    } else {
        match run_autopick(&job, &run_dir, parent_pid, my_pid, &started_at) {
            Ok(Some((c, id, name, res))) => {
                autopick_results = res;
                (c, id, name)
            }
            Ok(None) => {
                log(&run_dir, "autopick aborted by stop/parent");
                cleanup_run_files(&run_dir);
                return 0;
            }
            Err(e) => {
                write_status(
                    &run_dir,
                    &DpiStatus {
                        state: "error".into(),
                        helper_pid: None,
                        winws_pid: None,
                        strategy: None,
                        started_at: Some(started_at),
                        error: Some(e.clone()),
                        autopick: autopick_results,
                    },
                );
                log(&run_dir, &format!("autopick failed: {e}"));
                cleanup_run_files(&run_dir);
                return 1;
            }
        }
    };

    let winws_pid = child.id();
    let make_status = |state: &str, error: Option<String>| DpiStatus {
        state: state.into(),
        helper_pid: if state == "running" { Some(my_pid) } else { None },
        winws_pid: if state == "running" { Some(winws_pid) } else { None },
        strategy: Some(strat_id.clone()),
        started_at: if state == "running" { Some(started_at.clone()) } else { None },
        error,
        autopick: autopick_results.clone(),
    };
    write_status(&run_dir, &make_status("running", None));
    log(&run_dir, &format!("winws started pid={winws_pid} strategy={strat_id} ({strat_name})"));

    let mut error: Option<String> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    error = Some(format!("winws завершился: {status}"));
                }
                break;
            }
            Ok(None) => {}
            Err(e) => {
                error = Some(format!("try_wait: {e}"));
                break;
            }
        }
        if run_dir.join("dpi.stop").exists() {
            log(&run_dir, "stop requested by GUI");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        if !parent_alive(parent_pid) {
            log(&run_dir, "parent process is gone, stopping");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    cleanup_run_files(&run_dir);
    write_status(&run_dir, &make_status("stopped", error.clone()));
    log(&run_dir, &format!("helper exit (error={error:?})"));
    0
}

fn main() {
    std::process::exit(run());
}
