//! Engine version manifest (`runtime/engines.json`) and upstream update check.
//!
//! The check is read-only: it asks GitHub for the latest release of each upstream
//! project and reports what is newer than the installed version. Applying updates is
//! done by `scripts/fetch-runtime.ps1` (pinned, reviewed versions) — Mila never
//! replaces binaries automatically from the network.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
        // Errors are flattened to String early: `ureq::Error` is a large enum and returning it
        // from a closure trips clippy::result_large_err on newer toolchains.
        let resp = agent
            .get(&url)
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| e.to_string())
            .and_then(|r| r.into_string().map_err(|e| e.to_string()));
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

        // zapret 2.x switched to winws2/zapret2 (Lua strategies). Mila can install and run it
        // (prepare-runtime supports both engines), but switching the DPI engine generation is a
        // deliberate manual step — `-Latest` keeps the pinned 1.10.x.
        let mut auto_capable = true;
        let mut note = String::new();
        if *engine == "zapret" && latest.starts_with("2.") && !current.starts_with("2.") {
            auto_capable = false;
            note = format!(
                "2.x = winws2/zapret2; смена поколения DPI вручную: scripts\\fetch-runtime.ps1 -ZapretVersion {} (проверьте канарейки DPI)",
                latest
            );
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

/// Finds `scripts/fetch-runtime.ps1` walking up from `start_dir` (exe dir in dev and dist layouts).
pub fn find_fetch_script(start_dir: &Path) -> Option<PathBuf> {
    let mut dir = Some(start_dir);
    while let Some(d) = dir {
        let cand = d.join("scripts").join("fetch-runtime.ps1");
        if cand.is_file() {
            return Some(cand);
        }
        dir = d.parent();
    }
    None
}

fn tail_chars(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let skip = s.chars().count() - max;
        format!("…{}", s.chars().skip(skip).collect::<String>())
    }
}

/// Runs `powershell -File <script> -Latest` and returns its combined output on success.
/// The caller must stop processes that lock files in `runtime/` (mihomo, tg-ws-proxy) first.
pub fn run_fetch_latest(script: &Path, timeout: Duration) -> Result<String, String> {
    let root = script.parent().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_default();
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(script)
        .arg("-Latest");
    cmd.current_dir(&root).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // If the parent environment came from PowerShell 7, Windows PowerShell 5.1 would inherit
    // pwsh's PSModulePath and may load incompatible built-in modules (e.g. Expand-Archive).
    cmd.env_remove("PSModulePath");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| format!("не удалось запустить powershell: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                let mut text = String::from_utf8_lossy(&out.stdout).to_string();
                let err = String::from_utf8_lossy(&out.stderr);
                if !err.trim().is_empty() {
                    text.push_str("\n[stderr]\n");
                    text.push_str(&err);
                }
                if status.success() {
                    return Ok(text);
                }
                return Err(format!("fetch-runtime.ps1 завершился с {status}: {}", tail_chars(&text, 700)));
            }
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("обновление движков не завершилось за отведённое время".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_fetch_script_in_ancestor() {
        let base = std::env::temp_dir().join(format!("mila-engines-script-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let scripts = base.join("scripts");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(scripts.join("fetch-runtime.ps1"), "# test").unwrap();
        let deep = base.join("src-tauri").join("target").join("release");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(find_fetch_script(&deep), Some(scripts.join("fetch-runtime.ps1")));
        // dist layout: scripts next to the exe
        assert_eq!(find_fetch_script(&base), Some(scripts.join("fetch-runtime.ps1")));
        let elsewhere = std::env::temp_dir().join(format!("mila-engines-noscript-{}", std::process::id()));
        std::fs::create_dir_all(&elsewhere).unwrap();
        let _ = find_fetch_script(&elsewhere); // may be None or unrelated; must not panic
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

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
