//! mila-dpi — elevated helper that owns `winws.exe` (WinDivert requires admin).
//!
//! Launched by the GUI via `ShellExecuteW("runas")`:
//!   mila-dpi.exe --parent <gui_pid> --job <path to dpi-job.json>
//!
//! Lifecycle: writes run/dpi.pid + run/dpi.status.json, spawns winws.exe, then exits
//! (killing winws) on `run/dpi.stop`, parent death or winws exit.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use mila::dpi::{DpiJob, DpiStatus};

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

fn parse_args() -> (u32, PathBuf) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut parent = 0u32;
    let mut job = PathBuf::new();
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
            _ => i += 1,
        }
    }
    (parent, job)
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

fn main() {
    let (parent_pid, job_path) = parse_args();
    if job_path.as_os_str().is_empty() {
        eprintln!("usage: mila-dpi.exe --parent <pid> --job <dpi-job.json>");
        std::process::exit(2);
    }
    let job: DpiJob = match std::fs::read_to_string(&job_path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(j) => j,
        None => {
            eprintln!("mila-dpi: cannot read job {}", job_path.display());
            std::process::exit(2);
        }
    };

    let run_dir = PathBuf::from(&job.run_dir);
    let _ = std::fs::create_dir_all(&run_dir);
    let _ = std::fs::remove_file(run_dir.join("dpi.stop"));

    let my_pid = std::process::id();
    let _ = std::fs::write(run_dir.join("dpi.pid"), my_pid.to_string());
    log(&run_dir, &format!("helper start pid={my_pid} parent={parent_pid} strategy={}", job.strategy_id));

    // Spawn winws.exe with engine logs redirected to logs/winws.log.
    let out_log = OpenOptions::new().create(true).append(true).open(&job.log_path).ok();
    let err_log = out_log.as_ref().and_then(|f| f.try_clone().ok());

    let mut cmd = Command::new(&job.exe);
    cmd.args(&job.args).current_dir(&job.cwd).stdin(Stdio::null());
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

    let started_at = chrono::Local::now().format("%H:%M:%S").to_string();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let st = DpiStatus {
                state: "error".into(),
                helper_pid: None,
                winws_pid: None,
                strategy: Some(job.strategy_id.clone()),
                started_at: Some(started_at),
                error: Some(format!("не удалось запустить winws.exe: {e}")),
            };
            write_status(&run_dir, &st);
            log(&run_dir, &format!("spawn failed: {e}"));
            let _ = std::fs::remove_file(run_dir.join("dpi.pid"));
            std::process::exit(1);
        }
    };

    let winws_pid = child.id();
    write_status(
        &run_dir,
        &DpiStatus {
            state: "running".into(),
            helper_pid: Some(my_pid),
            winws_pid: Some(winws_pid),
            strategy: Some(job.strategy_id.clone()),
            started_at: Some(started_at),
            error: None,
        },
    );
    log(&run_dir, &format!("winws started pid={winws_pid}"));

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

    let _ = std::fs::remove_file(run_dir.join("dpi.pid"));
    let _ = std::fs::remove_file(run_dir.join("dpi.stop"));
    write_status(
        &run_dir,
        &DpiStatus {
            state: "stopped".into(),
            helper_pid: None,
            winws_pid: None,
            strategy: Some(job.strategy_id.clone()),
            started_at: None,
            error: error.clone(),
        },
    );
    log(&run_dir, &format!("helper exit (error={error:?})"));
}
