//! mihomo config generation and process control (WARP AWG / Hybrid engine).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_yaml::{Mapping, Value};

use crate::settings::Settings;

pub const API_SECRET: &str = "mila-local";

/// AI / geo-restricted domains routed to the foreign exit (RELAY-EXIT when available).
/// Entries are domain suffixes for mihomo `+.domain` hosts overrides and `DOMAIN-SUFFIX`
/// rules. Antigravity/Google AI hosts are compiled from the 2026-12..2027-01 guides
/// (RixyPow/netzapret, vezlin1/antigravity-bypass-russia, lobzik645/LunaPatcher,
/// itdoginfo/allow-domains, Dushnilin/tachyon-lists); see docs/RESEARCH_ANTIGRAVITY.md.
/// `accounts.google.com` is intentionally NOT here: shared SNI-proxy IPs trigger Google
/// captcha on the login page, so it stays on the normal tunnel route.
pub const AI_DOMAINS: &[&str] = &[
    // OpenAI / Anthropic
    "openai.com",
    "chatgpt.com",
    "oaistatic.com",
    "oaiusercontent.com",
    "sora.com",
    "chat.com",
    "openaiapi-site.azureedge.net",
    "anthropic.com",
    "claude.ai",
    "claude.com",
    "claudeusercontent.com",
    // Google Gemini / AI Studio / NotebookLM / Labs / Jules / Stitch / Flow / Opal
    "gemini.google.com",
    "gemini.gstatic.com",
    "gemini.google",
    "bard.google.com",
    "aistudio.google.com",
    "generativelanguage.googleapis.com",
    "alkalicore-pa.clients.google.com",
    "alkalicore-pa.clients6.google.com",
    "alkalimakersuite-pa.clients.google.com",
    "alkalimakersuite-pa.clients6.google.com",
    "alkalimakersuite-pa.googleapis.com",
    "alkalimakersuiteapplets.pa.clients.google.com",
    "alkalimakersuiteapplets.pa.googleapis.com",
    "appsgenaiserver-pa.clients.google.com",
    "appsgenaiserver-pa.clients6.google.com",
    "appsgenaiserver-pa.googleapis.com",
    "assistant-s3-pa.googleapis.com",
    "aisandbox-pa.googleapis.com",
    "aitestkitchen.withgoogle.com",
    "geminiweb-pa.clients.google.com",
    "geminiweb-pa.clients6.google.com",
    "webchannel-alkalimakersuite-pa.clients.google.com",
    "webchannel-alkalimakersuite-pa.clients6.google.com",
    "bard-pa.googleapis.com",
    "geller-pa.googleapis.com",
    "signaler-pa.googleapis.com",
    "waa-pa.googleapis.com",
    "jnn-pa.googleapis.com",
    "proactivebackend-pa.googleapis.com",
    "robinfrontend-pa.googleapis.com",
    "developerprofiles-pa.googleapis.com",
    "optimizationguide-pa.googleapis.com",
    "notebooklm.google",
    "notebooklm.google.com",
    "notebooklm.googleapis.com",
    "notebooklm-pa.googleapis.com",
    "notebook.google",
    "notebook.google.com",
    "notebook-pa.googleapis.com",
    "labs.google",
    "labs.google.com",
    "labstailwind.pa.googleapis.com",
    "jules.google",
    "jules.google.com",
    "stitch.google.com",
    "stitch.googleapis.com",
    "stitch.withgoogle.com",
    "flow.google",
    "flow.google.com",
    "opal.google",
    "opal.google.com",
    "opal.withgoogle.com",
    "ai.studio",
    "deepmind.google",
    "deepmind.com",
    "ai.google.dev",
    "makersuite.google.com",
    "generativeai.google",
    "codeassist.google.com",
    // Google Antigravity (IDE / desktop / CLI / Code Assist backend)
    "antigravity.google",
    "antigravity.google.com",
    "antigravity.googleapis.com",
    "antigravity-pa.googleapis.com",
    "antigravity-unleash.goog",
    "antigravity.static.usercontent.goog",
    "cloudcode-pa.googleapis.com",
    "daily-cloudcode-pa.googleapis.com",
    "autopush-cloudcode-pa.googleapis.com",
    "daily-cloudcode-pa.sandbox.googleapis.com",
    "autopush-cloudcode-pa.sandbox.googleapis.com",
    "cloudaicompanion.googleapis.com",
    "cloudaicompanion.sandbox.googleapis.com",
    "aicode.googleapis.com",
    "businessaicode.googleapis.com",
    "agentaicode.googleapis.com",
    "autopush-aicode.sandbox.googleapis.com",
    "aicode.clients.google.com",
    "aicode.clients6.google.com",
    "jetski-webchannel.googleapis.com",
    "aida.googleapis.com",
    "content-push.googleapis.com",
    "contribution.usercontent.google.com",
    // OAuth / Google APIs used by Antigravity (login page itself stays outside SNI-exit)
    "www.googleapis.com",
    "oauth2.googleapis.com",
    "aiplatform.googleapis.com",
    "s-aiplatform.googleapis.com",
    "speech.googleapis.com",
    "speechs3proto2-pa.googleapis.com",
    "firebaseinstallations.googleapis.com",
    "firebaseremoteconfig.googleapis.com",
    // Other AI services
    "perplexity.ai",
    "grok.com",
    "x.ai",
    "copilot.microsoft.com",
    "sydney.bing.com",
];

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn num(v: i64) -> Value {
    Value::Number(v.into())
}

fn map(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Mapping::new();
    for (k, v) in pairs {
        m.insert(s(k), v);
    }
    Value::Mapping(m)
}

fn str_list(items: &[&str]) -> Value {
    Value::Sequence(items.iter().map(|x| s(x)).collect())
}

fn names_list(names: &[String]) -> Value {
    Value::Sequence(names.iter().map(|x| s(x)).collect())
}

/// Cloudflare MASQUE endpoints for WARP (name, server, port, transport).
/// "h3" = CONNECT-IP over QUIC (mihomo default, `network` key omitted),
/// "h2" = CONNECT-IP over TCP (`network: h2`). Verified reachable through RU DPI
/// with SNI `www.apple.com`.
pub const MASQUE_ENDPOINTS: &[(&str, &str, u16, &str)] = &[
    ("MASQUE-H3-A", "162.159.198.2", 443, "h3"),
    ("MASQUE-H3-B", "162.159.198.2", 1701, "h3"),
    ("MASQUE-H3-C", "162.159.198.1", 4500, "h3"),
    ("MASQUE-H3-D", "162.159.198.1", 443, "h3"),
    ("MASQUE-H2-A", "162.159.198.2", 1701, "h2"),
    ("MASQUE-H2-B", "162.159.198.1", 443, "h2"),
    ("MASQUE-H2-C", "162.159.199.70", 443, "h2"),
    ("MASQUE-H2-D", "162.159.198.239", 8443, "h2"),
];

/// Builds mihomo `type: masque` proxy entries from the imported MASQUE device account.
pub fn build_masque_proxies(acct: &crate::profile::MasqueAccount, sni: &str) -> Vec<Value> {
    MASQUE_ENDPOINTS
        .iter()
        .map(|(name, server, port, transport)| {
            let mut m = Mapping::new();
            m.insert(s("name"), s(name));
            m.insert(s("type"), s("masque"));
            m.insert(s("server"), s(server));
            m.insert(s("port"), num(*port as i64));
            if *transport == "h2" {
                m.insert(s("network"), s("h2"));
            }
            m.insert(s("sni"), s(sni));
            m.insert(s("private-key"), s(&acct.private_key));
            m.insert(s("public-key"), s(&acct.public_key));
            m.insert(s("ip"), s(&acct.ip));
            m.insert(s("udp"), Value::Bool(true));
            Value::Mapping(m)
        })
        .collect()
}

/// Builds the full mihomo YAML profile for AWG/Hybrid mode (primary group `WARP-AUTO`).
///
/// `relay_provider` is a path to a file provider (e.g. upc-openai.yaml with foreign
/// relays). When present, AI domains are routed to `AI-EXIT` (`RELAY-EXIT` → `WARP-AUTO`
/// fallback); otherwise straight to `WARP-AUTO`.
pub fn build_config(settings: &Settings, proxies: &[Value], relay_provider: Option<&Path>) -> Result<String, String> {
    build_config_ai(settings, proxies, relay_provider, &[])
}

/// Like [`build_config`] plus AI SNI-proxy overrides (`domain -> proxy IPv4`):
/// adds mihomo `hosts:` mappings and `DIRECT` rules for those AI domains so TLS goes
/// straight to the SNI-proxy IP with the original SNI (see `crate::ai_exit`).
pub fn build_config_ai(
    settings: &Settings,
    proxies: &[Value],
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
) -> Result<String, String> {
    build_config_tun(settings, proxies, relay_provider, ai_sni, false)
}

/// Like [`build_config_ai`], optionally enabling the mihomo `tun:` inbound (Wintun).
/// TUN mode intercepts all system traffic, so the system proxy is not used and the
/// `direct-nameserver: [system]` entry is replaced with DoH IPs to avoid a DNS loop
/// through the TUN DNS hijack.
pub fn build_config_tun(
    settings: &Settings,
    proxies: &[Value],
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
    tun: bool,
) -> Result<String, String> {
    build_engine_config(settings, proxies, relay_provider, "WARP-AUTO", 5000, ai_sni, tun)
}

/// Builds the mihomo YAML profile for MASQUE mode (primary group `MASQUE-AUTO`).
pub fn build_masque_config(
    settings: &Settings,
    acct: &crate::profile::MasqueAccount,
    relay_provider: Option<&Path>,
) -> Result<String, String> {
    build_masque_config_ai(settings, acct, relay_provider, &[])
}

pub fn build_masque_config_ai(
    settings: &Settings,
    acct: &crate::profile::MasqueAccount,
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
) -> Result<String, String> {
    build_masque_config_tun(settings, acct, relay_provider, ai_sni, false)
}

pub fn build_masque_config_tun(
    settings: &Settings,
    acct: &crate::profile::MasqueAccount,
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
    tun: bool,
) -> Result<String, String> {
    let proxies = build_masque_proxies(acct, &settings.masque_sni);
    // Cold MASQUE handshakes can take >5 s on a throttled link — give url-test 8 s.
    build_engine_config(settings, &proxies, relay_provider, "MASQUE-AUTO", 8000, ai_sni, tun)
}

fn build_engine_config(
    settings: &Settings,
    proxies: &[Value],
    relay_provider: Option<&Path>,
    main_group: &str,
    group_timeout_ms: i64,
    ai_sni: &[(String, String)],
    tun: bool,
) -> Result<String, String> {
    let names = crate::profile::proxy_names(proxies);
    if names.is_empty() {
        return Err("в профиле нет прокси (WARP AWG / MASQUE)".into());
    }

    let mut root = Mapping::new();
    root.insert(s("mixed-port"), num(settings.mihomo_port as i64));
    root.insert(s("allow-lan"), Value::Bool(false));
    root.insert(s("bind-address"), s("127.0.0.1"));
    root.insert(s("mode"), s("rule"));
    // Needed for user PROCESS-NAME rules: mihomo resolves the local process of proxied connections.
    root.insert(s("find-process-mode"), s("strict"));
    root.insert(s("log-level"), s("info"));
    root.insert(s("ipv6"), Value::Bool(false));
    root.insert(s("unified-delay"), Value::Bool(true));
    root.insert(s("tcp-concurrent"), Value::Bool(true));
    root.insert(s("external-controller"), s(&format!("127.0.0.1:{}", settings.controller_port)));
    root.insert(s("secret"), s(API_SECRET));
    root.insert(
        s("profile"),
        map(vec![("store-selected", Value::Bool(false)), ("store-fake-ip", Value::Bool(true))]),
    );

    // System TUN inbound (Wintun): intercepts all traffic without the system proxy.
    // `mixed` stack = system TCP + gvisor UDP; auto-detect-interface keeps the WARP /
    // MASQUE underlay sockets on the physical adapter so they never loop into the TUN.
    if tun {
        root.insert(
            s("tun"),
            map(vec![
                ("enable", Value::Bool(true)),
                ("stack", s("mixed")),
                ("auto-route", Value::Bool(true)),
                ("auto-detect-interface", Value::Bool(true)),
                ("mtu", num(1500)),
                ("dns-hijack", str_list(&["any:53", "tcp://any:53"])),
            ]),
        );
    }

    // DNS: fake-ip + DoH for regular domains; proxy endpoint hostnames (WARP/relay servers)
    // are resolved by the OS resolver directly ("system") — never through the rules/tunnel,
    // otherwise relay domains resolved through a dead relay cause a DNS deadlock.
    // In TUN mode the OS resolver points at the TUN DNS hijack, so `direct-nameserver`
    // must use DoH IPs instead of "system" (a loop back into mihomo's own DNS).
    let direct_dns: &[&str] = if tun {
        &["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"]
    } else {
        &["system"]
    };
    root.insert(
        s("dns"),
        map(vec![
            ("enable", Value::Bool(true)),
            ("ipv6", Value::Bool(false)),
            ("cache-algorithm", s("arc")),
            ("prefer-h3", Value::Bool(false)),
            ("use-hosts", Value::Bool(true)),
            ("use-system-hosts", Value::Bool(true)),
            ("respect-rules", Value::Bool(true)),
            ("enhanced-mode", s("fake-ip")),
            ("fake-ip-range", s("198.18.0.1/16")),
            (
                "fake-ip-filter",
                str_list(&["*.lan", "*.local", "localhost", "*.msftconnecttest.com", "*.msftncsi.com"]),
            ),
            ("default-nameserver", str_list(&["1.1.1.1", "8.8.8.8"])),
            ("proxy-server-nameserver", str_list(&["system"])),
            ("direct-nameserver", str_list(direct_dns)),
            ("nameserver", str_list(&["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"])),
        ]),
    );

    root.insert(s("proxies"), Value::Sequence(proxies.to_vec()));

    // AI SNI-proxy hosts overrides: `+.domain` covers the domain and all subdomains
    // (e.g. `+.openai.com` -> api.openai.com / platform.openai.com); TLS SNI stays the domain.
    if !ai_sni.is_empty() {
        let mut hosts = Mapping::new();
        for (domain, ip) in ai_sni {
            hosts.insert(s(&format!("+.{domain}")), s(ip));
        }
        root.insert(s("hosts"), Value::Mapping(hosts));
    }

    let relay = relay_provider.filter(|p| p.is_file());
    if let Some(path) = relay {
        let mut providers = Mapping::new();
        providers.insert(
            s("upc"),
            map(vec![
                ("type", s("file")),
                ("path", s(&path.to_string_lossy())),
                ("health-check", map(vec![("enable", Value::Bool(false))])),
            ]),
        );
        root.insert(s("proxy-providers"), Value::Mapping(providers));
    }

    // Groups.
    let warp_auto = map(vec![
        ("name", s(main_group)),
        ("type", s("url-test")),
        ("proxies", names_list(&names)),
        ("url", s("https://www.gstatic.com/generate_204")),
        ("expected-status", num(204)),
        ("interval", num(180)),
        ("timeout", num(group_timeout_ms)),
        ("tolerance", num(20)),
        ("lazy", Value::Bool(false)),
    ]);
    let mut groups = vec![warp_auto];
    if relay.is_some() {
        groups.push(map(vec![
            ("name", s("RELAY-EXIT")),
            ("type", s("select")),
            ("use", str_list(&["upc"])),
            // Only [🌍] relay nodes (skip local-socks / TEL / other helper entries), never RU relays.
            ("filter", s("🌍")),
            ("exclude-filter", s("🇷🇺|TEL")),
        ]));
        // AI-EXIT: prefer the foreign relay exit; fall back to WARP-AUTO when relays die.
        // Health probe: unauthenticated api.openai.com/v1/models answers 401 when the exit is
        // not geo-blocked (403 = country block, timeout = dead relay).
        groups.push(map(vec![
            ("name", s("AI-EXIT")),
            ("type", s("fallback")),
            ("proxies", Value::Sequence(vec![s("RELAY-EXIT"), s(main_group)])),
            ("url", s("https://api.openai.com/v1/models")),
            ("expected-status", num(401)),
            ("interval", num(300)),
            ("timeout", num(8000)),
            ("lazy", Value::Bool(false)),
        ]));
    }
    root.insert(s("proxy-groups"), Value::Sequence(groups));

    // Rules.
    let ai_target = if relay.is_some() { "AI-EXIT" } else { main_group };
    let mut rules: Vec<Value> = vec![s("PROCESS-NAME,warpscout.exe,DIRECT")];
    // User per-app routing: PROCESS-NAME rules have the highest priority after warpscout.
    for p in &settings.proxy_processes {
        rules.push(s(&format!("PROCESS-NAME,{p},{main_group}")));
    }
    for p in &settings.direct_processes {
        rules.push(s(&format!("PROCESS-NAME,{p},DIRECT")));
    }
    rules.extend([
        s("IP-CIDR,127.0.0.0/8,DIRECT,no-resolve"),
        s("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"),
        s("IP-CIDR,172.16.0.0/12,DIRECT,no-resolve"),
        s("IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"),
        s("IP-CIDR,169.254.0.0/16,DIRECT,no-resolve"),
        s("DOMAIN-SUFFIX,local,DIRECT"),
    ]);
    // AI SNI-proxy: domains with a validated proxy IP go DIRECT to that IP (via `hosts:`),
    // bypassing WARP/relays entirely — the proxy exits from a non-RU country.
    for (domain, _ip) in ai_sni {
        rules.push(s(&format!("DOMAIN-SUFFIX,{domain},DIRECT")));
    }
    // User "via tunnel" list has priority over AI/direct/geo rules.
    for d in &settings.proxy_domains {
        rules.push(s(&format!("DOMAIN-SUFFIX,{d},{main_group}")));
    }
    for d in AI_DOMAINS {
        rules.push(s(&format!("DOMAIN-SUFFIX,{d},{ai_target}")));
    }
    // User "direct" list overrides tunnel/AI defaults but never local/private rules.
    for d in &settings.direct_domains {
        rules.push(s(&format!("DOMAIN-SUFFIX,{d},DIRECT")));
    }
    rules.push(s("DOMAIN-SUFFIX,ru,DIRECT"));
    rules.push(s("DOMAIN-SUFFIX,su,DIRECT"));
    rules.push(s(&format!("MATCH,{main_group}")));
    root.insert(s("rules"), Value::Sequence(rules));

    serde_yaml::to_string(&Value::Mapping(root)).map_err(|e| e.to_string())
}

/// Writes the generated AWG/Hybrid profile into `data_dir/cache/mihomo-awg.yaml`.
pub fn write_config(
    data_dir: &Path,
    settings: &Settings,
    proxies: &[Value],
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
    tun: bool,
) -> Result<PathBuf, String> {
    let yaml = build_config_tun(settings, proxies, relay_provider, ai_sni, tun)?;
    let dir = crate::paths::cache_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("mihomo-awg.yaml");
    std::fs::write(&path, yaml).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Writes the generated MASQUE profile into `data_dir/cache/mihomo-masque.yaml`.
pub fn write_masque_config(
    data_dir: &Path,
    settings: &Settings,
    acct: &crate::profile::MasqueAccount,
    relay_provider: Option<&Path>,
    ai_sni: &[(String, String)],
    tun: bool,
) -> Result<PathBuf, String> {
    let yaml = build_masque_config_tun(settings, acct, relay_provider, ai_sni, tun)?;
    let dir = crate::paths::cache_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("mihomo-masque.yaml");
    std::fs::write(&path, yaml).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Spawns `runtime/mihomo/mihomo.exe -f <config>` with logs redirected to a file.
pub fn spawn(config_path: &Path, runtime_dir: &Path, log_path: &Path) -> Result<Child, String> {
    let exe = runtime_dir.join("mihomo").join("mihomo.exe");
    if !exe.is_file() {
        return Err(format!("mihomo.exe не найден: {}", exe.display()));
    }
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let log = std::fs::File::create(log_path).map_err(|e| format!("{}: {e}", log_path.display()))?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let home = config_path.parent().unwrap_or_else(|| Path::new("."));

    let mut cmd = Command::new(&exe);
    cmd.arg("-f").arg(config_path).arg("-d").arg(home);
    cmd.stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log_err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().map_err(|e| format!("не удалось запустить mihomo: {e}"))
}

/// Polls mihomo's external controller `/version` until it answers.
pub fn wait_ready(controller_port: u16, timeout: Duration) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_millis(1200)).build();
    let url = format!("http://127.0.0.1:{controller_port}/version");
    let deadline = Instant::now() + timeout;
    let mut last_err = String::from("нет ответа");
    while Instant::now() < deadline {
        match agent.get(&url).set("Authorization", &format!("Bearer {API_SECRET}")).call() {
            Ok(resp) if resp.status() == 200 => return Ok(()),
            Ok(resp) => last_err = format!("HTTP {}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!("mihomo controller не ответил за {} с ({last_err})", timeout.as_secs()))
}

/// Kills the child process and waits for it.
pub fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Last N lines of a log file (for error messages).
pub fn tail_log(path: &Path, max_chars: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let text = text.trim();
    if text.len() <= max_chars {
        text.to_string()
    } else {
        let mut start = text.len() - max_chars;
        while start < text.len() && !text.is_char_boundary(start) {
            start += 1;
        }
        format!("…{}", &text[start..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_proxies() -> Vec<Value> {
        // Valid 32-byte base64 WireGuard keys (all zeroes) — mihomo validates key encoding.
        let yaml = r#"
- name: "WARP-AWG-1"
  type: wireguard
  private-key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
  ip: 172.16.0.2
  peers:
    - server: 188.114.97.220
      port: 2408
      public-key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
      allowed-ips: ['0.0.0.0/0']
  amnezia-wg-option:
    version: 3
    jc: 6
- name: "WARP-AWG-2"
  type: wireguard
  private-key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
  ip: 172.16.0.2
  peers:
    - server: 8.39.125.125
      port: 2408
      public-key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
      allowed-ips: ['0.0.0.0/0']
  amnezia-wg-option:
    version: 3
    jc: 6
"#;
        serde_yaml::from_str::<Vec<Value>>(yaml).unwrap()
    }

    #[test]
    fn config_without_relay_routes_ai_to_warp() {
        let settings = Settings::default();
        let yaml = build_config(&settings, &sample_proxies(), None).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert!(rules.contains(&"DOMAIN-SUFFIX,gemini.google.com,WARP-AUTO"));
        assert!(!rules.contains(&"DOMAIN-SUFFIX,api.openai.com,WARP-AUTO")); // suffix rule uses openai.com
        assert!(rules.contains(&"DOMAIN-SUFFIX,openai.com,WARP-AUTO"));
        assert_eq!(rules.last().copied(), Some("MATCH,WARP-AUTO"));
        assert!(doc.get("proxy-providers").is_none());
        assert_eq!(doc["mixed-port"].as_u64(), Some(crate::settings::DEFAULT_MIHOMO_PORT as u64));
        let expected_ctrl = format!("127.0.0.1:{}", crate::settings::DEFAULT_CONTROLLER_PORT);
        assert_eq!(doc["external-controller"].as_str(), Some(expected_ctrl.as_str()));
    }

    #[test]
    fn config_with_relay_routes_ai_to_relay() {
        let tmp = std::env::temp_dir().join(format!("mila-mihomo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let relay = tmp.join("upc-openai.yaml");
        std::fs::write(&relay, "proxies:\n  - name: \"[🌍] 🇳🇱 Нидерланды\"\n    type: wireguard\n    server: 1.2.3.4\n    port: 2408\n").unwrap();

        let yaml = build_config(&Settings::default(), &sample_proxies(), Some(&relay)).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert!(rules.contains(&"DOMAIN-SUFFIX,gemini.google.com,AI-EXIT"));
        let groups = doc["proxy-groups"].as_sequence().unwrap();
        assert!(groups.iter().any(|g| g["name"].as_str() == Some("RELAY-EXIT")));
        let ai = groups.iter().find(|g| g["name"].as_str() == Some("AI-EXIT")).expect("AI-EXIT group");
        assert_eq!(ai["type"].as_str(), Some("fallback"));
        let members: Vec<&str> = ai["proxies"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(members, vec!["RELAY-EXIT", "WARP-AUTO"]);
        assert_eq!(ai["expected-status"].as_u64(), Some(401));
        assert!(doc.get("proxy-providers").is_some());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn generated_configs_pass_mihomo_dash_t() {
        let rt = crate::paths::runtime_dir();
        let mihomo = rt.join("mihomo").join("mihomo.exe");
        if !mihomo.is_file() {
            eprintln!("skip: mihomo.exe not staged");
            return;
        }
        let tmp = std::env::temp_dir().join(format!("mila-mihomo-t-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let relay = tmp.join("upc-openai.yaml");
        std::fs::write(&relay, "proxies:\n  - name: \"[🌍] 🇳🇱 Нидерланды\"\n    type: wireguard\n    server: 1.2.3.4\n    port: 2408\n    private-key: AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n    peers: [{server: 1.2.3.4, port: 2408, public-key: AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=, allowed-ips: ['0.0.0.0/0']}]\n").unwrap();

        for relay_opt in [None, Some(relay.as_path())] {
            let yaml = build_config(&Settings::default(), &sample_proxies(), relay_opt).unwrap();
            let cfg = tmp.join("mihomo.yaml");
            std::fs::write(&cfg, yaml).unwrap();
            let out = Command::new(&mihomo).arg("-t").arg("-f").arg(&cfg).arg("-d").arg(&tmp).output().expect("run mihomo -t");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "mihomo -t failed (relay={}): {stdout}\n{stderr}", relay_opt.is_some());
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn tun_config_enables_tun_and_avoids_dns_loop() {
        let settings = Settings { tun: true, ..Settings::default() };
        let yaml = build_config_tun(&settings, &sample_proxies(), None, &[], true).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(doc["tun"]["enable"].as_bool(), Some(true));
        assert_eq!(doc["tun"]["stack"].as_str(), Some("mixed"));
        assert_eq!(doc["tun"]["auto-route"].as_bool(), Some(true));
        assert_eq!(doc["tun"]["auto-detect-interface"].as_bool(), Some(true));
        let hijack: Vec<&str> = doc["tun"]["dns-hijack"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(hijack.contains(&"any:53") && hijack.contains(&"tcp://any:53"));
        let direct_dns: Vec<&str> = doc["dns"]["direct-nameserver"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(!direct_dns.contains(&"system"), "TUN must not use system DNS (loop): {direct_dns:?}");
        assert!(direct_dns.iter().all(|d| d.starts_with("https://")));
        // Non-TUN keeps the system resolver and has no tun section.
        let plain = build_config(&Settings::default(), &sample_proxies(), None).unwrap();
        let pd: Value = serde_yaml::from_str(&plain).unwrap();
        assert!(pd.get("tun").is_none());
        let plain_dns: Vec<&str> = pd["dns"]["direct-nameserver"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(plain_dns, vec!["system"]);
        // MASQUE profile also accepts the TUN inbound.
        let acct = crate::profile::MasqueAccount { private_key: "PK".into(), public_key: "PUB".into(), ip: "172.16.0.2".into() };
        let m = build_masque_config_tun(&settings, &acct, None, &[], true).unwrap();
        let md: Value = serde_yaml::from_str(&m).unwrap();
        assert_eq!(md["tun"]["enable"].as_bool(), Some(true));
    }

    #[test]
    fn tun_configs_pass_mihomo_dash_t() {
        let rt = crate::paths::runtime_dir();
        let mihomo = rt.join("mihomo").join("mihomo.exe");
        if !mihomo.is_file() {
            eprintln!("skip: mihomo.exe not staged");
            return;
        }
        let tmp = std::env::temp_dir().join(format!("mila-mihomo-tun-t-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let settings = Settings { tun: true, ..Settings::default() };
        let ai = vec![("gemini.google.com".to_string(), "31.31.207.68".to_string())];
        // MASQUE keys are real P-256 credentials (not available in unit tests), so `mihomo -t`
        // validates the AWG TUN profile here; MASQUE TUN shares build_engine_config.
        let yaml = build_config_tun(&settings, &sample_proxies(), None, &ai, true).unwrap();
        let cfg = tmp.join("tun-awg.yaml");
        std::fs::write(&cfg, yaml).unwrap();
        let out = Command::new(&mihomo).arg("-t").arg("-f").arg(&cfg).arg("-d").arg(&tmp).output().expect("run mihomo -t");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "mihomo -t failed for TUN config: {stdout}\n{stderr}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn user_process_rules_are_emitted_before_domain_rules() {
        let settings = Settings {
            proxy_processes: vec!["Telegram.exe".into()],
            direct_processes: vec!["qbittorrent.exe".into()],
            ..Settings::default()
        };
        let yaml = build_config(&settings, &sample_proxies(), None).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(doc["find-process-mode"].as_str(), Some("strict"));
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        let ws = rules.iter().position(|r| *r == "PROCESS-NAME,warpscout.exe,DIRECT").unwrap();
        let tel = rules.iter().position(|r| *r == "PROCESS-NAME,Telegram.exe,WARP-AUTO").expect("proxy process rule");
        let qb = rules.iter().position(|r| *r == "PROCESS-NAME,qbittorrent.exe,DIRECT").expect("direct process rule");
        let cidr = rules.iter().position(|r| *r == "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve").unwrap();
        assert!(ws < tel && tel < qb && qb < cidr, "process rule order: {rules:?}");
    }

    #[test]
    fn config_respects_user_domain_lists() {
        let settings = Settings {
            proxy_domains: vec!["forced.example".into()],
            direct_domains: vec!["home.example".into()],
            ..Settings::default()
        };
        let yaml = build_config(&settings, &sample_proxies(), None).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        let pos = |needle: &str| rules.iter().position(|r| *r == needle).unwrap_or_else(|| panic!("missing rule {needle}"));
        let forced = pos("DOMAIN-SUFFIX,forced.example,WARP-AUTO");
        let ai = pos("DOMAIN-SUFFIX,gemini.google.com,WARP-AUTO");
        let direct = pos("DOMAIN-SUFFIX,home.example,DIRECT");
        let ru = pos("DOMAIN-SUFFIX,ru,DIRECT");
        let private = pos("IP-CIDR,192.168.0.0/16,DIRECT,no-resolve");
        assert!(private < forced, "private rules stay above user lists");
        assert!(forced < ai, "user tunnel list must beat AI rules");
        assert!(ai < direct, "AI rules must beat user direct list");
        assert!(direct < ru, "user direct list sits before geo RU shortcuts");
        assert_eq!(rules.last().copied(), Some("MATCH,WARP-AUTO"));
    }

    #[test]
    fn config_with_ai_sni_adds_hosts_and_direct_rules() {
        let ai = vec![
            ("gemini.google.com".to_string(), "31.31.207.68".to_string()),
            ("api.openai.com".to_string(), "31.31.207.68".to_string()),
        ];
        let yaml = build_config_ai(&Settings::default(), &sample_proxies(), None, &ai).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        // `+.domain` hosts keys cover subdomains too (api.openai.com via +.openai.com).
        assert_eq!(doc["hosts"]["+.gemini.google.com"].as_str(), Some("31.31.207.68"));
        assert_eq!(doc["hosts"]["+.api.openai.com"].as_str(), Some("31.31.207.68"));
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        let sni_rule = rules
            .iter()
            .position(|r| *r == "DOMAIN-SUFFIX,gemini.google.com,DIRECT")
            .expect("SNI DIRECT rule");
        let warp_rule = rules
            .iter()
            .position(|r| *r == "DOMAIN-SUFFIX,gemini.google.com,WARP-AUTO")
            .expect("AI tunnel rule");
        let private_idx = rules.iter().position(|r| *r == "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve").unwrap();
        assert!(
            private_idx < sni_rule && sni_rule < warp_rule,
            "SNI rule must come after private rules and before AI tunnel rules: {rules:?}"
        );
        // MASQUE profile gets the same overrides.
        let acct = crate::profile::MasqueAccount { private_key: "PK".into(), public_key: "PUB".into(), ip: "172.16.0.2".into() };
        let m = build_masque_config_ai(&Settings::default(), &acct, None, &ai).unwrap();
        let md: Value = serde_yaml::from_str(&m).unwrap();
        assert_eq!(md["hosts"]["+.api.openai.com"].as_str(), Some("31.31.207.68"));
        // Without overrides there is no hosts section.
        let plain = build_config(&Settings::default(), &sample_proxies(), None).unwrap();
        let pd: Value = serde_yaml::from_str(&plain).unwrap();
        assert!(pd.get("hosts").is_none());
    }

    #[test]
    fn masque_proxy_entries_have_expected_shape() {
        let acct = crate::profile::MasqueAccount { private_key: "PK".into(), public_key: "PUB".into(), ip: "172.16.0.2".into() };
        let proxies = build_masque_proxies(&acct, "www.apple.com");
        assert_eq!(proxies.len(), MASQUE_ENDPOINTS.len());
        let h3 = &proxies[0];
        assert_eq!(h3["type"].as_str(), Some("masque"));
        assert_eq!(h3["server"].as_str(), Some("162.159.198.2"));
        assert_eq!(h3["port"].as_u64(), Some(443));
        assert!(h3.get("network").is_none(), "QUIC transport must omit `network`");
        assert_eq!(h3["sni"].as_str(), Some("www.apple.com"));
        assert_eq!(h3["private-key"].as_str(), Some("PK"));
        assert_eq!(h3["public-key"].as_str(), Some("PUB"));
        assert_eq!(h3["ip"].as_str(), Some("172.16.0.2"));
        let h2 = proxies.iter().find(|p| p["name"].as_str() == Some("MASQUE-H2-A")).unwrap();
        assert_eq!(h2["network"].as_str(), Some("h2"));
        assert!(proxies.iter().filter(|p| p["network"].as_str() == Some("h2")).count() == 4);
    }

    #[test]
    fn masque_config_uses_masque_group_and_rules() {
        let acct = crate::profile::MasqueAccount { private_key: "PK".into(), public_key: "PUB".into(), ip: "172.16.0.2".into() };
        let yaml = build_masque_config(&Settings::default(), &acct, None).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        let groups = doc["proxy-groups"].as_sequence().unwrap();
        assert!(groups.iter().any(|g| g["name"].as_str() == Some("MASQUE-AUTO")));
        assert!(!groups.iter().any(|g| g["name"].as_str() == Some("WARP-AUTO")));
        assert_eq!(groups[0]["timeout"].as_u64(), Some(8000));
        let rules: Vec<&str> = doc["rules"].as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(rules.contains(&"DOMAIN-SUFFIX,gemini.google.com,MASQUE-AUTO"));
        assert_eq!(rules.last().copied(), Some("MATCH,MASQUE-AUTO"));
        let names: Vec<&str> = doc["proxies"].as_sequence().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
        assert!(names.contains(&"MASQUE-H3-A") && names.contains(&"MASQUE-H2-D"));
    }
}
