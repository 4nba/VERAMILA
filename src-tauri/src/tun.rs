//! System TUN (Wintun) mode: launches mihomo with the `tun:` inbound through the
//! elevated `mila-dpi.exe` helper so the GUI itself never needs administrator rights.
//!
//! Unlike the system-proxy path (mihomo spawned as an ordinary child of the GUI),
//! TUN requires administrator privileges to create the Wintun adapter and install
//! routes. The helper pins `<runtime>/mihomo/mihomo.exe` + `wintun.dll` relative to
//! its own location, accepts only a config inside `<data>/cache`, and kills mihomo
//! on `run/tun.stop`, parent exit or job-object close (crash-safe route cleanup).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Job file for the elevated helper (`--tun-job`). Only paths inside the Mila data
/// dir are honoured by the helper; everything else is derived from `--run-dir`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TunJob {
    /// Path to the generated mihomo YAML profile (`<data>/cache/mihomo-*.yaml`).
    pub config: String,
    /// mihomo home (`-d`): the cache dir with file providers and fake-ip cache.
    pub home: String,
    /// Log file for mihomo stdout/stderr (helper redirects to `<data>/logs/mihomo-tun.log`).
    pub log_path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TunStatus {
    /// starting (mihomo spawned, Wintun adapter not up yet) | running | stopped | error
    pub state: String,
    pub helper_pid: Option<u32>,
    pub mihomo_pid: Option<u32>,
    pub started_at: Option<String>,
    pub error: Option<String>,
}

/// TUN needs the signed Wintun driver DLL next to mihomo.exe.
pub fn available(runtime_dir: &Path) -> bool {
    runtime_dir.join("mihomo").join("wintun.dll").is_file()
        && runtime_dir.join("mihomo").join("mihomo.exe").is_file()
}

pub fn build_job(config_path: &Path, data_dir: &Path) -> TunJob {
    let home = config_path.parent().map(Path::to_path_buf).unwrap_or_else(|| crate::paths::cache_dir(data_dir));
    TunJob {
        config: config_path.to_string_lossy().to_string(),
        home: home.to_string_lossy().to_string(),
        log_path: crate::paths::logs_dir(data_dir).join("mihomo-tun.log").to_string_lossy().to_string(),
    }
}

pub fn job_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("tun-job.json")
}

pub fn status_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("tun.status.json")
}

pub fn pid_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("tun.pid")
}

pub fn stop_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("tun.stop")
}

pub fn write_job(data_dir: &Path, job: &TunJob) -> Result<PathBuf, String> {
    let run_dir = crate::paths::run_dir(data_dir);
    std::fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(stop_path(data_dir));
    let path = job_path(data_dir);
    std::fs::write(&path, serde_json::to_string_pretty(job).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn read_status(data_dir: &Path) -> TunStatus {
    let mut st: TunStatus = std::fs::read_to_string(status_path(data_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    if st.state.is_empty() {
        st.state = "stopped".into();
    }
    // Same convention as the DPI helper: a missing pid file means the helper is gone.
    if (st.state == "running" || st.state == "starting") && !pid_path(data_dir).is_file() {
        st.state = "stopped".into();
        st.helper_pid = None;
        st.mihomo_pid = None;
    }
    st
}

/// Asks the helper to stop (it polls `run/tun.stop` every 200 ms and kills mihomo,
/// which removes the Wintun adapter and routes).
pub fn request_stop(data_dir: &Path) {
    let _ = std::fs::create_dir_all(crate::paths::run_dir(data_dir));
    let _ = std::fs::write(stop_path(data_dir), b"stop");
}

pub fn clear_run_files(data_dir: &Path) {
    let _ = std::fs::remove_file(stop_path(data_dir));
    let _ = std::fs::remove_file(pid_path(data_dir));
    let _ = std::fs::remove_file(status_path(data_dir));
}

/// Launches `mila-dpi.exe --parent <pid> --tun-job <job> --run-dir <dir>` elevated via UAC.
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
    let params = format!("--parent {parent_pid} --tun-job \"{}\" --run-dir \"{}\"", job_path.display(), run_dir.display());
    let params_w: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();
    let rc = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb_w.as_ptr(), exe_w.as_ptr(), params_w.as_ptr(), std::ptr::null(), SW_HIDE)
    };
    if (rc as isize) <= 32 {
        Err(format!("UAC-запуск TUN-хелпера не удался (код {})", rc as isize))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn launch_elevated(_helper_exe: &Path, _job_path: &Path, _parent_pid: u32, _run_dir: &Path) -> Result<(), String> {
    Err("TUN-режим поддерживается только на Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_and_status_roundtrip() {
        let data = std::env::temp_dir().join(format!("mila-tun-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        crate::paths::ensure_data_dirs(&data).unwrap();
        let cfg = crate::paths::cache_dir(&data).join("mihomo-awg.yaml");
        std::fs::write(&cfg, "mixed-port: 7897\n").unwrap();
        let job = build_job(&cfg, &data);
        assert_eq!(PathBuf::from(&job.home), crate::paths::cache_dir(&data));
        assert!(job.log_path.ends_with("mihomo-tun.log"));
        let p = write_job(&data, &job).unwrap();
        let back: TunJob = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(back, job);

        let st = read_status(&data);
        assert_eq!(st.state, "stopped");
        std::fs::write(
            status_path(&data),
            r#"{"state":"running","helper_pid":11,"mihomo_pid":22,"started_at":"12:00:00","error":null}"#,
        )
        .unwrap();
        assert_eq!(read_status(&data).state, "stopped", "no pid file => helper is gone");
        std::fs::write(pid_path(&data), "11").unwrap();
        assert_eq!(read_status(&data).state, "running");
        assert_eq!(read_status(&data).mihomo_pid, Some(22));
        // `starting` (adapter not up yet) is also invalidated when the helper disappears.
        std::fs::write(
            status_path(&data),
            r#"{"state":"starting","helper_pid":11,"mihomo_pid":22,"started_at":"12:00:00","error":null}"#,
        )
        .unwrap();
        assert_eq!(read_status(&data).state, "starting");
        std::fs::remove_file(pid_path(&data)).unwrap();
        assert_eq!(read_status(&data).state, "stopped", "starting without pid => helper gone");
        std::fs::write(pid_path(&data), "11").unwrap();

        request_stop(&data);
        assert!(stop_path(&data).is_file());
        clear_run_files(&data);
        assert!(!stop_path(&data).exists() && !pid_path(&data).exists() && !status_path(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn availability_requires_wintun_and_mihomo() {
        let rt = crate::paths::runtime_dir();
        // The staged runtime ships wintun.dll for mihomo.
        assert!(available(&rt), "wintun.dll missing in {}", rt.join("mihomo").display());
        let empty = std::env::temp_dir().join(format!("mila-tun-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&empty);
        assert!(!available(&empty));
    }
}
