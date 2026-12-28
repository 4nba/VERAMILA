//! Windows system proxy (HKCU Internet Settings) with backup/restore.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct ProxyBackup {
    pub proxy_enable: u32,
    pub proxy_server: String,
    pub proxy_override: String,
}

fn backup_path(data_dir: &Path) -> PathBuf {
    crate::paths::run_dir(data_dir).join("sysproxy.backup.json")
}

/// True when a previous session left the system proxy enabled (crash-recovery marker).
pub fn backup_exists(data_dir: &Path) -> bool {
    backup_path(data_dir).is_file()
}

fn disabled_by_env() -> bool {
    matches!(std::env::var("MILA_DISABLE_SYSPROXY").as_deref(), Ok("1"))
}

#[cfg(windows)]
mod imp {
    use super::*;

    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    use windows_sys::Win32::Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
    };

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    const OVERRIDE: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

    fn notify_wininet() {
        // SAFETY: pure WinINet refresh notification, null handles are allowed by the API.
        unsafe {
            InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null_mut(), 0);
            InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_REFRESH, std::ptr::null_mut(), 0);
        }
    }

    pub fn read_state() -> Result<ProxyBackup, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey(KEY).map_err(|e| e.to_string())?;
        let en: u32 = key.get_value("ProxyEnable").unwrap_or(0);
        let server: String = key.get_value("ProxyServer").unwrap_or_default();
        let ovr: String = key.get_value("ProxyOverride").unwrap_or_default();
        Ok(ProxyBackup { proxy_enable: en, proxy_server: server, proxy_override: ovr })
    }

    fn write(enable: u32, server: &str, override_val: &str) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey(KEY).map_err(|e| e.to_string())?;
        key.set_value("ProxyEnable", &enable).map_err(|e| e.to_string())?;
        if !server.is_empty() {
            key.set_value("ProxyServer", &server.to_string()).map_err(|e| e.to_string())?;
        }
        key.set_value("ProxyOverride", &override_val.to_string()).map_err(|e| e.to_string())?;
        notify_wininet();
        Ok(())
    }

    pub fn enable(data_dir: &Path, port: u16) -> Result<(), String> {
        let bp = backup_path(data_dir);
        if !bp.is_file() {
            let cur = read_state()?;
            if let Some(parent) = bp.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&bp, serde_json::to_string(&cur).unwrap()).map_err(|e| e.to_string())?;
        }
        write(1, &format!("127.0.0.1:{port}"), OVERRIDE)
    }

    pub fn disable(data_dir: &Path) -> Result<(), String> {
        let bp = backup_path(data_dir);
        if bp.is_file() {
            let bak: ProxyBackup = std::fs::read_to_string(&bp)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            let _ = std::fs::remove_file(&bp);
            write(bak.proxy_enable, &bak.proxy_server, &bak.proxy_override)
        } else {
            let cur = read_state()?;
            write(0, &cur.proxy_server, &cur.proxy_override)
        }
    }

    pub fn is_enabled() -> bool {
        read_state().map(|s| s.proxy_enable != 0).unwrap_or(false)
    }
}

#[cfg(windows)]
pub fn is_enabled() -> bool {
    imp::is_enabled()
}

#[cfg(windows)]
pub fn restore_if_backup_exists(data_dir: &Path) -> Result<bool, String> {
    if disabled_by_env() {
        return Ok(false);
    }
    if backup_path(data_dir).is_file() {
        disable(data_dir)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

#[cfg(windows)]
pub fn enable(data_dir: &Path, port: u16) -> Result<(), String> {
    if disabled_by_env() {
        return Ok(());
    }
    imp::enable(data_dir, port)
}

#[cfg(windows)]
pub fn disable(data_dir: &Path) -> Result<(), String> {
    if disabled_by_env() {
        return Ok(());
    }
    imp::disable(data_dir)
}

#[cfg(not(windows))]
pub fn enable(_data_dir: &Path, _port: u16) -> Result<(), String> {
    Ok(())
}
#[cfg(not(windows))]
pub fn disable(_data_dir: &Path) -> Result<(), String> {
    Ok(())
}
#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}
#[cfg(not(windows))]
pub fn restore_if_backup_exists(_data_dir: &Path) -> Result<bool, String> {
    Ok(false)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn enable_then_disable_restores_registry() {
        if disabled_by_env() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-sysproxy-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let before = imp::read_state().expect("read registry");
        assert!(!backup_path(&dir).exists());

        enable(&dir, 17897).expect("enable");
        assert!(backup_path(&dir).is_file());
        let mid = imp::read_state().unwrap();
        assert_eq!(mid.proxy_enable, 1);
        assert_eq!(mid.proxy_server, "127.0.0.1:17897");

        disable(&dir).expect("disable");
        assert!(!backup_path(&dir).exists());
        let after = imp::read_state().unwrap();
        assert_eq!(after.proxy_enable, before.proxy_enable);
        assert_eq!(after.proxy_server, before.proxy_server);
        assert_eq!(after.proxy_override, before.proxy_override);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_if_backup_exists_is_noop_without_backup() {
        let dir = std::env::temp_dir().join("mila-sysproxy-empty-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(restore_if_backup_exists(&dir).unwrap(), false);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
