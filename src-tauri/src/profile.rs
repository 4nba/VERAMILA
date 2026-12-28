//! WARP profile import from the existing WARPSCOUT setup.
//!
//! On first run we copy only the proxy definitions (AmneziaWG/SOCKS relays) into
//! `%APPDATA%/Mila/warp-awg.yaml` and the AI relay provider into `relays/`.
//! Secrets never live in the git repository.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_yaml::Value;

fn default_warpscout_dir() -> PathBuf {
    if let Ok(p) = std::env::var("MILA_WARPSCOUT_DIR")
        && !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    PathBuf::from(r"C:\projects\WARPSCOUT")
}

fn extract_wireguard_proxies(doc: &Value) -> Vec<Value> {
    doc.get("proxies")
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter(|p| {
                    let ty = p.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    let has_name = p.get("name").and_then(|n| n.as_str()).is_some();
                    let has_peers = p.get("peers").map(|v| v.is_sequence()).unwrap_or(false);
                    ty.eq_ignore_ascii_case("wireguard") && has_name && has_peers
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

pub fn profile_path(data_dir: &Path) -> PathBuf {
    data_dir.join("warp-awg.yaml")
}

/// Ensures `data_dir/warp-awg.yaml` exists (importing from WARPSCOUT on first run).
/// Returns the number of imported proxy entries.
pub fn ensure_warp_profile(data_dir: &Path) -> Result<usize, String> {
    ensure_warp_profile_from(data_dir, &default_warpscout_dir())
}

pub fn ensure_warp_profile_from(data_dir: &Path, ws_dir: &Path) -> Result<usize, String> {
    let target = profile_path(data_dir);
    if target.is_file() {
        let n = load_proxies(data_dir)?.len();
        if n > 0 {
            return Ok(n);
        }
    }
    let candidates = [
        ws_dir.join("config-warp-auto.yaml"),
        ws_dir.join("config-warp-auto.yaml.bak-20261223-preawg31"),
        ws_dir.join("config-warp-auto.yaml.bak-20261106-180938"),
    ];
    let mut tried = Vec::new();
    for src in candidates {
        tried.push(src.display().to_string());
        let Ok(text) = std::fs::read_to_string(&src) else { continue };
        let Ok(doc) = serde_yaml::from_str::<Value>(&text) else { continue };
        let proxies = extract_wireguard_proxies(&doc);
        if proxies.is_empty() {
            continue;
        }
        let mut root = serde_yaml::Mapping::new();
        root.insert(Value::String("source".into()), Value::String(src.display().to_string()));
        root.insert(Value::String("proxies".into()), Value::Sequence(proxies.clone()));
        let body = serde_yaml::to_string(&Value::Mapping(root)).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        std::fs::write(&target, body).map_err(|e| e.to_string())?;
        return Ok(proxies.len());
    }
    Err(format!(
        "Не найден WARP AWG-профиль. Искал конфиг в: {}. Положите warp-awg.yaml в {}",
        tried.join("; "),
        data_dir.display()
    ))
}

/// Loads imported proxy entries (AWG endpoints) from `warp-awg.yaml`.
pub fn load_proxies(data_dir: &Path) -> Result<Vec<Value>, String> {
    let path = profile_path(data_dir);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc: Value = serde_yaml::from_str(&text).map_err(|e| format!("warp-awg.yaml: {e}"))?;
    let proxies = extract_wireguard_proxies(&doc);
    if proxies.is_empty() {
        return Err("warp-awg.yaml не содержит wireguard-прокси".into());
    }
    Ok(proxies)
}

pub fn proxy_names(proxies: &[Value]) -> Vec<String> {
    proxies
        .iter()
        .filter_map(|p| p.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .collect()
}

/// Ensures the AI relay provider (upc-openai.yaml) is present in `data_dir/relays`.
/// Returns its absolute path when available.
pub fn ensure_relay_provider(data_dir: &Path) -> Option<PathBuf> {
    ensure_relay_provider_from(data_dir, &default_warpscout_dir())
}

pub fn ensure_relay_provider_from(data_dir: &Path, ws_dir: &Path) -> Option<PathBuf> {
    // Must live inside mihomo's home dir (cache/) — mihomo rejects provider paths outside it.
    let target = crate::paths::cache_dir(data_dir).join("providers").join("upc-openai.yaml");
    if target.is_file() {
        return Some(target);
    }
    let src = ws_dir.join("proxy-providers").join("upc-openai.yaml");
    let text = std::fs::read_to_string(&src).ok()?;
    if !text.contains("proxies:") {
        return None;
    }
    std::fs::create_dir_all(target.parent()?).ok()?;
    std::fs::write(&target, text).ok()?;
    Some(target)
}

/// MASQUE device credentials extracted from a warpscout account file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MasqueAccount {
    pub private_key: String,
    pub public_key: String,
    pub ip: String,
}

pub fn masque_account_path(data_dir: &Path) -> PathBuf {
    data_dir.join("masque-account.json")
}

/// Ensures `data_dir/masque-account.json` exists (imported from WARPSCOUT on first use).
/// On a clean PC (no WARPSCOUT) `scripts/bootstrap-warp.ps1` writes the warpscout account
/// into the data dir itself — that location is checked as a fallback source.
pub fn ensure_masque_account(data_dir: &Path) -> Result<MasqueAccount, String> {
    match ensure_masque_account_from(data_dir, &default_warpscout_dir()) {
        Ok(a) => Ok(a),
        Err(_) => ensure_masque_account_from(data_dir, data_dir),
    }
}

pub fn ensure_masque_account_from(data_dir: &Path, ws_dir: &Path) -> Result<MasqueAccount, String> {
    let target = masque_account_path(data_dir);
    if let Ok(t) = std::fs::read_to_string(&target)
        && let Ok(a) = serde_json::from_str::<MasqueAccount>(&t)
        && !a.private_key.is_empty()
        && !a.public_key.is_empty()
    {
        return Ok(a);
    }
    let mut tried = Vec::new();
    for name in ["warpscout-account-new.json", "warpscout-account.json"] {
        let src = ws_dir.join(name);
        tried.push(src.display().to_string());
        let Ok(text) = std::fs::read_to_string(&src) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let Some(m) = v.get("masque") else { continue };
        let Some(pk) = m.get("private_key").and_then(|x| x.as_str()) else { continue };
        let Some(pubk) = m.get("peer_public_key").and_then(|x| x.as_str()) else { continue };
        // mihomo expects the raw base64 SPKI body (no PEM armor / line breaks).
        let pub_clean: String = pubk
            .replace("-----BEGIN PUBLIC KEY-----", "")
            .replace("-----END PUBLIC KEY-----", "")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let ip = m
            .get("ipv4")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("172.16.0.2")
            .to_string();
        if pk.is_empty() || pub_clean.is_empty() {
            continue;
        }
        let acct = MasqueAccount { private_key: pk.to_string(), public_key: pub_clean, ip };
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let body = serde_json::to_string_pretty(&acct).map_err(|e| e.to_string())?;
        std::fs::write(&target, body).map_err(|e| e.to_string())?;
        return Ok(acct);
    }
    Err(format!(
        "MASQUE-аккаунт не найден: нет секции \"masque\" в {}. Зарегистрируйте аккаунт: warpscout register",
        tried.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_warp_awg_proxies_from_local_warpscout() {
        let ws = PathBuf::from(r"C:\projects\WARPSCOUT");
        if !ws.join("config-warp-auto.yaml").is_file() {
            eprintln!("skip: local WARPSCOUT config not found");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-profile-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let n = ensure_warp_profile_from(&dir, &ws).expect("import");
        assert!(n >= 1, "expected at least one AWG proxy");
        let proxies = load_proxies(&dir).unwrap();
        let names = proxy_names(&proxies);
        assert!(names.iter().any(|n| n.starts_with("WARP-AWG")), "names: {names:?}");
        let p0 = &proxies[0];
        assert_eq!(p0.get("type").and_then(|v| v.as_str()), Some("wireguard"));
        assert!(p0.get("amnezia-wg-option").is_some(), "AWG options must be preserved");
        // second call is idempotent (reads existing file)
        assert_eq!(ensure_warp_profile_from(&dir, &ws).unwrap(), n);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_ignores_non_wireguard_entries() {
        let doc: Value = serde_yaml::from_str(
            r#"
proxies:
  - { name: "WG-1", type: wireguard, peers: [{ server: 1.2.3.4, port: 2408 }] }
  - { name: "SS-1", type: ss, server: 1.2.3.4, port: 8388 }
  - { name: "broken", type: wireguard }
"#,
        )
        .unwrap();
        let got = extract_wireguard_proxies(&doc);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].get("name").and_then(|v| v.as_str()), Some("WG-1"));
    }

    #[test]
    fn imports_masque_account_from_local_warpscout() {
        let ws = PathBuf::from(r"C:\projects\WARPSCOUT");
        if !ws.join("warpscout-account-new.json").is_file() && !ws.join("warpscout-account.json").is_file() {
            eprintln!("skip: local WARPSCOUT account not found");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-masque-acct-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let acct = ensure_masque_account_from(&dir, &ws).expect("masque account");
        assert!(!acct.private_key.is_empty());
        assert!(!acct.public_key.is_empty());
        assert!(!acct.public_key.contains("BEGIN") && !acct.public_key.contains('\n'));
        assert!(!acct.ip.is_empty());
        // second call reads the cached file
        let again = ensure_masque_account_from(&dir, Path::new(r"Z:\definitely-missing")).expect("cached");
        assert_eq!(acct, again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_masque_account_from_data_dir_bootstrap() {
        let ws = PathBuf::from(r"C:\projects\WARPSCOUT");
        let src = if ws.join("warpscout-account-new.json").is_file() {
            ws.join("warpscout-account-new.json")
        } else {
            ws.join("warpscout-account.json")
        };
        if !src.is_file() {
            eprintln!("skip: local WARPSCOUT account not found");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mila-masque-data-dir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Simulate scripts/bootstrap-warp.ps1 on a clean PC: account lives in the data dir.
        std::fs::copy(&src, dir.join("warpscout-account.json")).unwrap();
        let acct = ensure_masque_account_from(&dir, &dir).expect("bootstrap import from data dir");
        assert!(!acct.private_key.is_empty() && !acct.public_key.is_empty());
        assert!(dir.join("masque-account.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_masque_account_reports_error() {
        let dir = std::env::temp_dir().join("mila-masque-acct-missing-test");
        let _ = std::fs::remove_dir_all(&dir);
        let res = ensure_masque_account_from(&dir, &dir);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("MASQUE-аккаунт не найден"));
    }

    #[test]
    fn missing_profile_reports_error() {
        let dir = std::env::temp_dir().join("mila-profile-missing-test");
        let _ = std::fs::remove_dir_all(&dir);
        let res = ensure_warp_profile_from(&dir, &dir);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Не найден WARP AWG-профиль"));
        assert!(ensure_relay_provider_from(&dir, &dir).is_none());
    }
}
