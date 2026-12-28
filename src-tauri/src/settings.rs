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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: "awg".to_string(),
            dpi_strategy: "default".to_string(),
            mihomo_port: 7897,
            controller_port: 9099,
        }
    }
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
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_sanitize() {
        let d = Settings::default();
        assert_eq!(d.mihomo_port, 7897);
        assert_eq!(d.controller_port, 9099);
        let bad = Settings { mode: "hack".into(), dpi_strategy: "../x".into(), mihomo_port: 0, controller_port: 9099 };
        let fixed = bad.sanitize();
        assert_eq!(fixed.mode, "awg");
        assert_eq!(fixed.dpi_strategy, "default");
        assert_eq!(fixed.mihomo_port, 7897);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mila-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Settings { mode: "hybrid".into(), dpi_strategy: "alt6".into(), mihomo_port: 7898, controller_port: 9100 };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
