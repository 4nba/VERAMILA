//! Path resolution for engines (runtime/) and user data (%APPDATA%/Mila).

use std::path::PathBuf;

/// Directory with engine binaries (mihomo, zapret, warpscout, tgws).
pub fn runtime_dir() -> PathBuf {
    if let Ok(p) = std::env::var("MILA_RUNTIME") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let mut anc = dir.to_path_buf();
            for _ in 0..5 {
                let cand = anc.join("runtime");
                if cand.is_dir() {
                    return cand;
                }
                if !anc.pop() {
                    break;
                }
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("runtime")
}

/// User data directory: %APPDATA%/Mila (override with MILA_DATA_DIR).
pub fn data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("MILA_DATA_DIR") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("mila"));
    base.join("Mila")
}

pub fn run_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("run")
}

pub fn logs_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("logs")
}

pub fn cache_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("cache")
}

pub fn relays_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("relays")
}

pub fn ensure_data_dirs(data_dir: &std::path::Path) -> std::io::Result<()> {
    for d in [data_dir.to_path_buf(), run_dir(data_dir), logs_dir(data_dir), cache_dir(data_dir), relays_dir(data_dir)] {
        std::fs::create_dir_all(d)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_dir_points_to_project_runtime() {
        let rt = runtime_dir();
        assert!(rt.join("mihomo").join("mihomo.exe").is_file(), "mihomo missing in {rt:?}");
        assert!(rt.join("zapret").join("winws.exe").is_file(), "winws missing in {rt:?}");
    }

    #[test]
    fn data_dir_env_override() {
        // SAFETY: single-threaded test mutation of an env var unique to this test binary run.
        unsafe { std::env::set_var("MILA_DATA_DIR", r"C:\tmp\mila-test-dir") };
        assert_eq!(data_dir(), PathBuf::from(r"C:\tmp\mila-test-dir"));
        unsafe { std::env::remove_var("MILA_DATA_DIR") };
    }
}
