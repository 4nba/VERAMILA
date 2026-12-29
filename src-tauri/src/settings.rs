//! Persistent app settings (settings.json in the data dir).

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Last chosen mode: "dpi" | "awg" | "hybrid" | "masque".
    pub mode: String,
    /// DPI strategy preset id (file name in runtime/zapret/strategies without .json).
    pub dpi_strategy: String,
    /// mihomo mixed port (HTTP/SOCKS) — system proxy points here.
    pub mihomo_port: u16,
    /// mihomo external controller port.
    pub controller_port: u16,
    /// SNI presented to Cloudflare MASQUE endpoints (www.apple.com works well through RU DPI).
    pub masque_sni: String,
    /// User domains forced through the tunnel (DOMAIN-SUFFIX,<d>,<main group>).
    #[serde(default)]
    pub proxy_domains: Vec<String>,
    /// User domains forced DIRECT (DOMAIN-SUFFIX,<d>,DIRECT).
    #[serde(default)]
    pub direct_domains: Vec<String>,
    /// Launch Mila at Windows logon (HKCU\...\Run value "Mila").
    #[serde(default)]
    pub autostart: bool,
    /// User processes forced through the tunnel (PROCESS-NAME,<exe>,<main group>).
    #[serde(default)]
    pub proxy_processes: Vec<String>,
    /// User processes forced DIRECT (PROCESS-NAME,<exe>,DIRECT).
    #[serde(default)]
    pub direct_processes: Vec<String>,
    /// System-wide TUN (Wintun) for awg/masque/hybrid instead of the system proxy.
    /// Needs Wintun + a UAC prompt (mihomo runs from the elevated helper).
    #[serde(default)]
    pub tun: bool,
}

pub const DEFAULT_MASQUE_SNI: &str = "www.apple.com";
/// Mila's own default ports. Chosen away from the popular 7897/9097/9099 ranges so a
/// running Clash Verge (mixed-port 7897 by default) does not collide on first launch.
pub const DEFAULT_MIHOMO_PORT: u16 = 17897;
pub const DEFAULT_CONTROLLER_PORT: u16 = 19099;

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: "awg".to_string(),
            dpi_strategy: "default".to_string(),
            mihomo_port: DEFAULT_MIHOMO_PORT,
            controller_port: DEFAULT_CONTROLLER_PORT,
            masque_sni: DEFAULT_MASQUE_SNI.to_string(),
            proxy_domains: Vec::new(),
            direct_domains: Vec::new(),
            autostart: false,
            proxy_processes: Vec::new(),
            direct_processes: Vec::new(),
            tun: false,
        }
    }
}

/// Normalizes process names for mihomo `PROCESS-NAME` rules: strips folders/quotes,
/// appends `.exe` when missing, rejects commas/control chars and non-`.exe` names,
/// deduplicates case-insensitively and caps at 100 entries.
pub fn sanitize_processes(input: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input {
        let mut s = raw.trim().trim_matches('"').to_string();
        if s.is_empty() {
            continue;
        }
        if let Some(idx) = s.rfind(['\\', '/']) {
            s = s[idx + 1..].to_string();
        }
        if s.is_empty() || s.len() > 120 || s.chars().any(|c| c == ',' || c.is_control()) {
            continue;
        }
        if !s.contains('.') {
            s.push_str(".exe");
        }
        if !s.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            out.push(s);
            if out.len() >= 100 {
                break;
            }
        }
    }
    out
}

/// Normalizes a user domain list: lowercase, strips wildcards/schemes/paths, validates charset,
/// deduplicates and caps at 200 entries.
pub fn sanitize_domains(input: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input {
        let mut d = raw.trim().to_ascii_lowercase();
        for prefix in ["http://", "https://"] {
            if let Some(rest) = d.strip_prefix(prefix) {
                d = rest.to_string();
            }
        }
        if let Some(pos) = d.find('/') {
            d.truncate(pos);
        }
        // Strip an explicit port ("example.com:8443").
        if let Some((host, port)) = d.rsplit_once(':')
            && !port.is_empty()
            && port.chars().all(|c| c.is_ascii_digit())
        {
            d = host.to_string();
        }
        if let Some(rest) = d.strip_prefix("*.") {
            d = rest.to_string();
        }
        while d.starts_with('.') {
            d.remove(0);
        }
        while d.ends_with('.') {
            d.pop();
        }
        let valid = d.len() >= 3
            && d.len() <= 253
            && d.contains('.')
            && !d.contains("..")
            && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_');
        if valid && !out.contains(&d) {
            out.push(d);
            if out.len() >= 200 {
                break;
            }
        }
    }
    out
}

impl Settings {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("settings.json");
        let Some(parsed) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        else {
            return Self::default();
        };
        // One-time migration from the old defaults (7897/9099, collided with Clash Verge)
        // and from the auto-fallback pair (7898/9099) saved by the previous build. Custom
        // port pairs chosen by the user are kept as-is.
        let legacy_defaults = parsed.controller_port == 9099 && matches!(parsed.mihomo_port, 7897 | 7898);
        let mut s = parsed.sanitize();
        if legacy_defaults {
            s.mihomo_port = DEFAULT_MIHOMO_PORT;
            s.controller_port = DEFAULT_CONTROLLER_PORT;
            let _ = s.save(data_dir);
        }
        s
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let path = data_dir.join("settings.json");
        let body = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, body)
    }

    pub fn sanitize(mut self) -> Self {
        if !matches!(self.mode.as_str(), "dpi" | "awg" | "hybrid" | "masque") {
            self.mode = "awg".to_string();
        }
        if self.dpi_strategy.trim().is_empty() || self.dpi_strategy.contains(['/', '\\', '.']) {
            self.dpi_strategy = "default".to_string();
        }
        if self.mihomo_port == 0 {
            self.mihomo_port = DEFAULT_MIHOMO_PORT;
        }
        if self.controller_port == 0 {
            self.controller_port = DEFAULT_CONTROLLER_PORT;
        }
        if self.mihomo_port == self.controller_port {
            self.controller_port = if self.mihomo_port == DEFAULT_CONTROLLER_PORT {
                DEFAULT_CONTROLLER_PORT + 1
            } else {
                DEFAULT_CONTROLLER_PORT
            };
        }
        let sni = self.masque_sni.trim().to_ascii_lowercase();
        if sni.is_empty()
            || !sni.contains('.')
            || !sni.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            self.masque_sni = DEFAULT_MASQUE_SNI.to_string();
        } else {
            self.masque_sni = sni;
        }
        self.proxy_domains = sanitize_domains(&self.proxy_domains);
        self.direct_domains = sanitize_domains(&self.direct_domains);
        self.proxy_processes = sanitize_processes(&self.proxy_processes);
        self.direct_processes = sanitize_processes(&self.direct_processes);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_process_lists() {
        let got = sanitize_processes(&[
            "  \"C:\\Program Files\\Telegram Desktop\\Telegram.exe\" ".into(),
            "chrome".into(),
            "Telegram.exe".into(),
            "bad,name.exe".into(),
            "notexe.txt".into(),
            "  ".into(),
            "my app".into(),
            "TELEGRAM.EXE".into(),
        ]);
        assert_eq!(got, vec!["Telegram.exe", "chrome.exe", "my app.exe"]);
        let many: Vec<String> = (0..150).map(|i| format!("app{i}")).collect();
        assert_eq!(sanitize_processes(&many).len(), 100);
    }

    #[test]
    fn sanitize_domain_lists() {
        let got = sanitize_domains(&[
            "  https://Example.COM/path ".into(),
            "*.sub.example.com".into(),
            ".ru".into(),
            "bad domain!".into(),
            "example.com".into(),
            "a.b".into(),
            "nodot".into(),
            "*.Example.com".into(),
            "port.example:8443".into(),
            "https://path.example:443/x".into(),
        ]);
        assert_eq!(got, vec!["example.com", "sub.example.com", "a.b", "port.example", "path.example"]);
        let many: Vec<String> = (0..250).map(|i| format!("d{i}.example.com")).collect();
        assert_eq!(sanitize_domains(&many).len(), 200);
    }

    #[test]
    fn defaults_and_sanitize() {
        let d = Settings::default();
        assert_eq!(d.mihomo_port, DEFAULT_MIHOMO_PORT);
        assert_eq!(d.controller_port, DEFAULT_CONTROLLER_PORT);
        assert_eq!(d.mihomo_port, 17897);
        assert_eq!(d.controller_port, 19099);
        assert_eq!(d.masque_sni, "www.apple.com");
        assert!(d.proxy_domains.is_empty() && d.direct_domains.is_empty());
        let bad = Settings {
            mode: "hack".into(),
            dpi_strategy: "../x".into(),
            mihomo_port: 0,
            controller_port: 9099,
            masque_sni: "bad sni!".into(),
            proxy_domains: vec!["*.Foo.com".into(), "bad!".into()],
            direct_domains: vec!["https://Bar.org/x".into()],
            autostart: true,
            proxy_processes: vec!["Telegram".into(), "C:\\Apps\\chrome.exe".into()],
            direct_processes: vec!["qBitTorrent".into()],
            tun: true,
        };
        let fixed = bad.sanitize();
        assert_eq!(fixed.mode, "awg");
        assert_eq!(fixed.dpi_strategy, "default");
        assert_eq!(fixed.mihomo_port, DEFAULT_MIHOMO_PORT);
        assert_eq!(fixed.controller_port, 9099, "non-zero custom controller port is kept");
        let eq = Settings { mihomo_port: DEFAULT_MIHOMO_PORT, controller_port: DEFAULT_MIHOMO_PORT, ..Settings::default() }.sanitize();
        assert_ne!(eq.mihomo_port, eq.controller_port, "equal ports must be separated");
        assert_eq!(eq.mihomo_port, DEFAULT_MIHOMO_PORT);
        assert_eq!(eq.controller_port, DEFAULT_CONTROLLER_PORT);
        assert_eq!(fixed.masque_sni, "www.apple.com");
        assert_eq!(fixed.proxy_domains, vec!["foo.com"]);
        assert_eq!(fixed.direct_domains, vec!["bar.org"]);
        assert_eq!(fixed.proxy_processes, vec!["Telegram.exe", "chrome.exe"]);
        assert_eq!(fixed.direct_processes, vec!["qBitTorrent.exe"]);
        assert!(fixed.tun, "tun flag must survive sanitize");
        assert!(!Settings::default().tun);
        let good = Settings { masque_sni: " 4PDA.to ".into(), ..Settings::default() }.sanitize();
        assert_eq!(good.masque_sni, "4pda.to");
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mila-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings {
            mode: "hybrid".into(),
            dpi_strategy: "alt6".into(),
            mihomo_port: 17898,
            controller_port: 19100,
            masque_sni: "www.apple.com".into(),
            proxy_domains: vec!["example.com".into()],
            direct_domains: vec!["direct.example".into()],
            autostart: true,
            proxy_processes: vec!["Telegram.exe".into()],
            direct_processes: vec!["qbittorrent.exe".into()],
            tun: true,
        };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_default_ports_migrate_to_new_defaults() {
        let dir = std::env::temp_dir().join(format!("mila-settings-migrate-{}", std::process::id()));
        // Old defaults (7897/9099) and the auto-fallback pair saved by the previous build (7898/9099).
        for (mixed, ctrl) in [(7897u16, 9099u16), (7898, 9099)] {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let body = serde_json::json!({ "mihomo_port": mixed, "controller_port": ctrl, "mode": "awg" }).to_string();
            std::fs::write(dir.join("settings.json"), body).unwrap();
            let s = Settings::load(&dir);
            assert_eq!(s.mihomo_port, DEFAULT_MIHOMO_PORT, "legacy {mixed}/{ctrl} must migrate");
            assert_eq!(s.controller_port, DEFAULT_CONTROLLER_PORT);
            let on_disk: Settings = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
            assert_eq!(on_disk.mihomo_port, DEFAULT_MIHOMO_PORT, "migration must be persisted");
            assert_eq!(on_disk.controller_port, DEFAULT_CONTROLLER_PORT);
        }
        // A custom pair (even with mixed 7897, but a non-default controller) stays untouched.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let body = serde_json::json!({ "mihomo_port": 7897, "controller_port": 9100 }).to_string();
        std::fs::write(dir.join("settings.json"), body).unwrap();
        let custom = Settings::load(&dir);
        assert_eq!(custom.mihomo_port, 7897);
        assert_eq!(custom.controller_port, 9100);
        // Fresh data dir → new defaults.
        let _ = std::fs::remove_dir_all(&dir);
        let fresh = Settings::load(&dir);
        assert_eq!(fresh.mihomo_port, DEFAULT_MIHOMO_PORT);
        assert_eq!(fresh.controller_port, DEFAULT_CONTROLLER_PORT);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
