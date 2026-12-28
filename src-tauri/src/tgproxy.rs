//! Telegram MTProto WebSocket proxy sidecar: `tg-ws-proxy-rs` (MIT, Rust).
//!
//! The proxy runs independently from the VPN/DPI mode (like Vela Mirel): the user
//! enables it with one click and imports the printed `tg://proxy?...` link into Telegram.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 1443;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TgSettings {
    /// 32 hex chars (16 bytes) MTProto obfuscation secret.
    pub secret: String,
    pub port: u16,
}

impl Default for TgSettings {
    fn default() -> Self {
        Self { secret: String::new(), port: DEFAULT_PORT }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TgStatus {
    pub running: bool,
    pub port: u16,
    /// `tg://proxy?...` link (empty when stopped).
    pub link: String,
    /// Last 4 secret chars for identification (never store the full secret in UI state).
    pub secret_tail: String,
    pub last_error: Option<String>,
}

pub fn exe_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("tgws").join("tg-ws-proxy.exe")
}

pub fn available(runtime_dir: &Path) -> bool {
    exe_path(runtime_dir).is_file()
}

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("tg.json")
}

fn random_hex32() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut out = String::with_capacity(32);
    for i in 0..2u64 {
        let mut h = RandomState::new().build_hasher();
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        h.write_u64(nanos ^ i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

fn valid_secret(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Loads the persistent secret/port, creating a random secret on first use.
pub fn load_or_create_settings(data_dir: &Path) -> TgSettings {
    let path = settings_path(data_dir);
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(mut s) = serde_json::from_str::<TgSettings>(&text)
            && valid_secret(&s.secret) {
                if s.port == 0 {
                    s.port = DEFAULT_PORT;
                }
                return s;
            }
    let s = TgSettings { secret: random_hex32(), port: DEFAULT_PORT };
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(body) = serde_json::to_string_pretty(&s) {
        let _ = std::fs::write(&path, body);
    }
    s
}

/// Classic `dd<secret>` link accepted by Telegram Desktop ("Add proxy" / click to import).
pub fn link(port: u16, secret: &str) -> String {
    format!("tg://proxy?server=127.0.0.1&port={port}&secret=dd{secret}")
}

pub fn secret_tail(secret: &str) -> String {
    let n = secret.chars().count();
    secret.chars().skip(n.saturating_sub(4)).collect()
}

pub fn port_in_use(port: u16) -> bool {
    use std::net::{SocketAddr, TcpStream};
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

/// Spawns `tg-ws-proxy.exe --host 127.0.0.1 --port <p> --secret <hex> --log-file <path>`.
pub fn spawn(runtime_dir: &Path, data_dir: &Path, settings: &TgSettings) -> Result<Child, String> {
    let exe = exe_path(runtime_dir);
    if !exe.is_file() {
        return Err(format!(
            "tg-ws-proxy.exe не найден: {} (запустите scripts\\prepare-runtime.ps1)",
            exe.display()
        ));
    }
    let logs = crate::paths::logs_dir(data_dir);
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let app_log = logs.join("tgws.log");
    let out_path = logs.join("tgws.out.log");

    let out = std::fs::File::create(&out_path).map_err(|e| format!("{}: {e}", out_path.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = Command::new(&exe);
    cmd.arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(settings.port.to_string())
        .arg("--secret")
        .arg(&settings.secret)
        .arg("--log-file")
        .arg(&app_log)
        .arg("--quiet");
    cmd.stdin(Stdio::null()).stdout(Stdio::from(out)).stderr(Stdio::from(err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().map_err(|e| format!("не удалось запустить tg-ws-proxy: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_and_link_format() {
        let dir = std::env::temp_dir().join(format!("mila-tg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = load_or_create_settings(&dir);
        assert!(valid_secret(&s.secret), "secret: {}", s.secret);
        assert_eq!(s.port, DEFAULT_PORT);
        let l = link(s.port, &s.secret);
        assert!(l.starts_with("tg://proxy?server=127.0.0.1&port=1443&secret=dd"));
        assert_eq!(l.len(), "tg://proxy?server=127.0.0.1&port=1443&secret=dd".len() + 32);
        // persisted
        let s2 = load_or_create_settings(&dir);
        assert_eq!(s, s2);
        assert_eq!(secret_tail(&s.secret).len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spawn_proxy_listens_and_stops() {
        let rt = crate::paths::runtime_dir();
        if !available(&rt) {
            eprintln!("skip: tg-ws-proxy.exe not staged");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-tg-spawn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = load_or_create_settings(&dir);
        // pick a free high port to avoid clashing with a real instance on 1443
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        s.port = l.local_addr().unwrap().port();
        drop(l);

        let mut child = spawn(&rt, &dir, &s).expect("spawn tg-ws-proxy");
        let mut listening = false;
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(150));
            if port_in_use(s.port) {
                listening = true;
                break;
            }
            if let Ok(Some(st)) = child.try_wait() {
                panic!("tg-ws-proxy exited early: {st}");
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(listening, "tg-ws-proxy did not start listening on {}", s.port);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
