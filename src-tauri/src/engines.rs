//! Engine version manifest (`runtime/engines.json`) and upstream update check.
//!
//! The check is read-only: it asks GitHub for the latest release of each upstream
//! project and reports what is newer than the installed version. Applying updates is
//! done by `scripts/fetch-runtime.ps1` (pinned, reviewed versions) — Mila never
//! replaces binaries automatically from the network.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct EngineVersions {
    pub mihomo: String,
    pub zapret: String,
    pub warpscout: String,
    pub tgws: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EngineUpdate {
    pub engine: String,
    pub installed: String,
    pub latest: String,
    pub update_available: bool,
    /// True when `fetch-runtime.ps1` can safely install the latest release as-is.
    pub auto_capable: bool,
    pub asset_url: String,
    pub note: String,
}

/// Upstream repositories of the bundled engines.
/// `asset_hints` are substrings that must all be present in the release asset name.
pub const SOURCES: &[(&str, &str, &[&str])] = &[
    ("mihomo", "MetaCubeX/mihomo", &["windows-amd64-compatible", ".zip"]),
    ("zapret", "Flowseal/zapret-discord-youtube", &[".zip"]),
    ("warpscout", "vernette/warpscout", &["windows_amd64", ".zip"]),
    ("tgws", "valnesfjord/tg-ws-proxy-rs", &["x86_64-pc-windows-gnu", ".zip"]),
];

/// Reads installed engine versions from `runtime/engines.json` (written by prepare-runtime.ps1).
pub fn installed(runtime_dir: &Path) -> EngineVersions {
    std::fs::read_to_string(runtime_dir.join("engines.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<EngineVersions>(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

fn installed_version<'a>(installed: &'a EngineVersions, engine: &str) -> &'a str {
    match engine {
        "mihomo" => &installed.mihomo,
        "zapret" => &installed.zapret,
        "warpscout" => &installed.warpscout,
        "tgws" => &installed.tgws,
        _ => "",
    }
}

/// Compares dotted numeric versions ("1.19.36" > "1.19.9", "2.0.0" > "1.10.4").
pub fn version_gt(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// Picks the release asset whose name contains every hint.
pub fn pick_asset<'a>(assets: &'a [(String, String)], hints: &[&str]) -> Option<&'a str> {
    assets
        .iter()
        .find(|(name, _)| hints.iter().all(|h| name.contains(h)))
        .map(|(_, url)| url.as_str())
}

/// Queries GitHub `releases/latest` for every engine and compares with the installed manifest.
pub fn check_updates(runtime_dir: &Path) -> Result<Vec<EngineUpdate>, String> {
    let inst = installed(runtime_dir);
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .user_agent("Mila/0.1 (engine update check)")
        .build();

    let mut out = Vec::new();
    let mut ok_count = 0usize;
    for (engine, repo, hints) in SOURCES {
        let current = installed_version(&inst, engine).to_string();
        let url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let resp = agent
            .get(&url)
            .set("Accept", "application/vnd.github+json")
            .call()
            .and_then(|r| r.into_string().map_err(ureq::Error::from));
        let body = match resp {
            Ok(b) => b,
            Err(e) => {
                out.push(EngineUpdate {
                    engine: engine.to_string(),
                    installed: current,
                    latest: String::new(),
                    update_available: false,
                    auto_capable: false,
                    asset_url: String::new(),
                    note: format!("не удалось проверить ({e})"),
                });
                continue;
            }
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) else {
            out.push(EngineUpdate {
                engine: engine.to_string(),
                installed: current,
                latest: String::new(),
                update_available: false,
                auto_capable: false,
                asset_url: String::new(),
                note: "некорректный ответ GitHub API".to_string(),
            });
            continue;
        };
        let latest = v["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
        let assets: Vec<(String, String)> = v["assets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| {
                        (
                            x["name"].as_str().unwrap_or("").to_string(),
                            x["browser_download_url"].as_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let asset_url = pick_asset(&assets, hints).unwrap_or("").to_string();
        if latest.is_empty() {
            out.push(EngineUpdate {
                engine: engine.to_string(),
                installed: current,
                latest: String::new(),
                update_available: false,
                auto_capable: false,
                asset_url,
                note: "в ответе нет tag_name".to_string(),
            });
            continue;
        }
        ok_count += 1;

        // zapret 2.x switched to winws2/zapret2 (Lua strategies) — the strategy parser in
        // Mila targets winws.exe (1.10.x), so a 2.x release is reported but not auto-applied.
        let mut auto_capable = true;
        let mut note = String::new();
        if *engine == "zapret" && latest.starts_with("2.") && !current.starts_with("2.") {
            auto_capable = false;
            note = "2.x использует winws2/zapret2 — парсер стратегий Mila его пока не поддерживает, остаёмся на 1.10.4".to_string();
        }
        let update_available = !current.is_empty() && version_gt(&latest, &current);
        if current.is_empty() {
            note = if note.is_empty() { "установленная версия неизвестна (перезапустите prepare-runtime.ps1)".to_string() } else { note };
        }
        out.push(EngineUpdate {
            engine: engine.to_string(),
            installed: current,
            latest,
            update_available,
            auto_capable,
            asset_url,
            note,
        });
    }
    if ok_count == 0 {
        return Err("не удалось получить данные ни по одному движку (нет сети или лимит GitHub API)".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(version_gt("1.19.36", "1.19.35"));
        assert!(version_gt("1.19.36", "1.19.9"));
        assert!(version_gt("2.0.0", "1.10.4"));
        assert!(!version_gt("1.19.35", "1.19.36"));
        assert!(!version_gt("1.19.36", "1.19.36"));
        assert!(!version_gt("v1.19.36", "1.19.36"));
        assert!(version_gt("0.19.1", "0.19.0"));
        assert!(!version_gt("", "1.0.0"));
        assert!(version_gt("1.0.0", "0"));
    }

    #[test]
    fn asset_pick_requires_all_hints() {
        let assets = vec![
            ("mihomo-windows-amd64-v1.19.36.zip".to_string(), "u1".to_string()),
            ("mihomo-windows-amd64-compatible-v1.19.36.zip".to_string(), "u2".to_string()),
        ];
        assert_eq!(pick_asset(&assets, &["windows-amd64-compatible", ".zip"]), Some("u2"));
        assert_eq!(pick_asset(&assets, &["linux"]), None);
    }

    #[test]
    fn installed_manifest_parsing() {
        let dir = std::env::temp_dir().join(format!("mila-engines-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // missing manifest → empty
        assert_eq!(installed(&dir), EngineVersions::default());
        // BOM tolerance (PowerShell 5.1 wrote UTF-8 with BOM in older runs)
        std::fs::write(
            dir.join("engines.json"),
            "\u{feff}{\"mihomo\":\"1.19.36\",\"zapret\":\"1.10.4\",\"warpscout\":\"0.19.0\",\"tgws\":\"2.9.1\"}",
        )
        .unwrap();
        let v = installed(&dir);
        assert_eq!(v.mihomo, "1.19.36");
        assert_eq!(v.zapret, "1.10.4");
        assert_eq!(v.warpscout, "0.19.0");
        assert_eq!(v.tgws, "2.9.1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_check_returns_all_engines() {
        let rt = crate::paths::runtime_dir();
        if !rt.join("mihomo").join("mihomo.exe").is_file() {
            eprintln!("skip: runtime not staged");
            return;
        }
        match check_updates(&rt) {
            Ok(list) => {
                assert_eq!(list.len(), 4);
                let names: Vec<&str> = list.iter().map(|u| u.engine.as_str()).collect();
                assert_eq!(names, vec!["mihomo", "zapret", "warpscout", "tgws"]);
                for u in &list {
                    println!(
                        "{}: installed={:?} latest={:?} update={} auto={} note={:?} url={}",
                        u.engine, u.installed, u.latest, u.update_available, u.auto_capable, u.note, u.asset_url
                    );
                }
                // At least one engine must have answered (network/API limit tolerates partial failures).
                assert!(list.iter().any(|u| !u.latest.is_empty()), "GitHub API unreachable for all engines");
            }
            Err(e) => eprintln!("skip live update check: {e}"),
        }
    }
}
