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
}

pub const DEFAULT_MASQUE_SNI: &str = "www.apple.com";

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: "awg".to_string(),
            dpi_strategy: "default".to_string(),
            mihomo_port: 7897,
            controller_port: 9099,
            masque_sni: DEFAULT_MASQUE_SNI.to_string(),
            proxy_domains: Vec::new(),
            direct_domains: Vec::new(),
            autostart: false,
        }
    }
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
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .map(Self::sanitize)
            .unwrap_or_default()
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
        if self.mihomo_port == 0 || self.mihomo_port == self.controller_port {
            self.mihomo_port = 7897;
        }
        if self.controller_port == 0 {
            self.controller_port = 9099;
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
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(d.mihomo_port, 7897);
        assert_eq!(d.controller_port, 9099);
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
        };
        let fixed = bad.sanitize();
        assert_eq!(fixed.mode, "awg");
        assert_eq!(fixed.dpi_strategy, "default");
        assert_eq!(fixed.mihomo_port, 7897);
        assert_eq!(fixed.masque_sni, "www.apple.com");
        assert_eq!(fixed.proxy_domains, vec!["foo.com"]);
        assert_eq!(fixed.direct_domains, vec!["bar.org"]);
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
            mihomo_port: 7898,
            controller_port: 9100,
            masque_sni: "www.apple.com".into(),
            proxy_domains: vec!["example.com".into()],
            direct_domains: vec!["direct.example".into()],
            autostart: true,
        };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
