//! mila-dpi — elevated helper that owns `winws.exe` (WinDivert requires admin).
//!
//! Launched by the GUI via `ShellExecuteW("runas")`:
//!   mila-dpi.exe --parent <gui_pid> --job <dpi-job.json> --run-dir <state dir>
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

/// Direct probes used to score a DPI strategy (all three are blocked/throttled without DPI).
const PROBE_IDS: [&str; 3] = ["youtube", "discord", "github"];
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

fn parse_args() -> (u32, PathBuf, PathBuf) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut parent = 0u32;
    let mut job = PathBuf::new();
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
            "--run-dir" if i + 1 < args.len() => {
                run_dir = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => i += 1,
        }
    }
    (parent, job, run_dir)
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
    cmd.spawn()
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
        results.push(res);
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

fn run() -> i32 {
    let (parent_pid, job_path, cli_run_dir) = parse_args();
    if job_path.as_os_str().is_empty() {
        eprintln!("usage: mila-dpi.exe --parent <pid> --job <dpi-job.json> --run-dir <dir>");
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
