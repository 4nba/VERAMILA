//! Canary probes: real end-to-end checks through the active route.

use std::io::Read;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct CanaryResult {
    pub id: String,
    pub name: String,
    pub url: String,
    pub ok: bool,
    pub status: Option<u16>,
    pub ms: u64,
    /// "direct" | "proxy"
    pub via: String,
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Egress {
    pub ip: String,
    pub loc: String,
    pub colo: String,
    pub warp: String,
    pub error: String,
}

/// Regular probes read a small body sample (headers alone can pass while the body is cut).
const DEFAULT_BODY_LIMIT: u64 = 8 * 1024;
/// DPI boxes commonly truncate TLS streams at ~16 KiB; this image is >16 KiB and is used
/// by the DPI autopilot to detect such caps (idea from portmaster-rust's probe_16kb_cap).
const CDN_MIN_BYTES: usize = 18_000;
const CDN_BODY_LIMIT: u64 = 48 * 1024;

struct Spec {
    id: &'static str,
    name: &'static str,
    url: &'static str,
    accept: fn(u16) -> bool,
    /// Follow HTTP redirects? Gemini is probed without redirects: a 302 from
    /// gemini.google.com means the SNI-proxy route works (the redirect may lead to
    /// Google's "unusual traffic" captcha page, which returns 429 and is not a geo-block).
    follow_redirects: bool,
    /// Show in the user-facing canary suite (`run_suite`). Extra probes (like the
    /// 16 KiB CDN cap check) are only used by the DPI autopilot via `run_selected`.
    ui: bool,
    /// Minimum number of body bytes that must be read for the probe to pass.
    min_body: usize,
    /// Upper bound for body reading (keeps slow/tarpit responses bounded by agent timeout).
    body_limit: u64,
}

fn accept_2xx_3xx(c: u16) -> bool {
    (200..=399).contains(&c)
}

fn accept_openai(c: u16) -> bool {
    c == 200 || c == 401
}

const SPECS: &[Spec] = &[
    Spec { id: "gemini", name: "Gemini", url: "https://gemini.google.com/", accept: accept_2xx_3xx, follow_redirects: false, ui: true, min_body: 0, body_limit: DEFAULT_BODY_LIMIT },
    Spec { id: "openai", name: "OpenAI API", url: "https://api.openai.com/v1/models", accept: accept_openai, follow_redirects: true, ui: true, min_body: 0, body_limit: DEFAULT_BODY_LIMIT },
    Spec { id: "youtube", name: "YouTube", url: "https://www.youtube.com/", accept: accept_2xx_3xx, follow_redirects: true, ui: true, min_body: 0, body_limit: DEFAULT_BODY_LIMIT },
    Spec { id: "discord", name: "Discord", url: "https://discord.com/", accept: accept_2xx_3xx, follow_redirects: true, ui: true, min_body: 0, body_limit: DEFAULT_BODY_LIMIT },
    Spec { id: "github", name: "GitHub", url: "https://github.com/", accept: accept_2xx_3xx, follow_redirects: true, ui: true, min_body: 0, body_limit: DEFAULT_BODY_LIMIT },
    Spec { id: "youtube_cdn", name: "YouTube CDN 16KB", url: "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", accept: accept_2xx_3xx, follow_redirects: true, ui: false, min_body: CDN_MIN_BYTES, body_limit: CDN_BODY_LIMIT },
];

pub fn probe_ids() -> Vec<&'static str> {
    SPECS.iter().filter(|s| s.ui).map(|s| s.id).collect()
}

fn make_agent(proxy_port: Option<u16>, follow_redirects: bool) -> Result<ureq::Agent, String> {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(12)).user_agent("Mila/0.1 (Windows)");
    if !follow_redirects {
        // Gemini: a 302 from gemini.google.com means the route works; following it leads to
        // Google's anti-bot "unusual traffic" page (429), which is not a geo-block.
        b = b.redirects(0);
    }
    if let Some(port) = proxy_port {
        let proxy = ureq::Proxy::new(format!("http://127.0.0.1:{port}")).map_err(|e| e.to_string())?;
        b = b.proxy(proxy);
    }
    Ok(b.build())
}

struct ProbeOutcome {
    status: Option<u16>,
    bytes: usize,
    note: String,
    body_ok: bool,
}

fn read_body(resp: ureq::Response, limit: u64) -> (usize, Option<String>) {
    let mut buf = Vec::new();
    match resp.into_reader().take(limit).read_to_end(&mut buf) {
        Ok(_) => (buf.len(), None),
        Err(e) => (buf.len(), Some(format!("тело прервано после {} байт: {e}", buf.len()))),
    }
}

/// Performs the request and actually reads up to `body_limit` bytes of the response body:
/// headers alone can succeed through a DPI that stalls or cuts the TLS stream afterwards.
fn probe_once(agent: &ureq::Agent, url: &str, body_limit: u64) -> ProbeOutcome {
    match agent.get(url).call() {
        Ok(resp) => {
            let code = resp.status();
            let (bytes, body_err) = read_body(resp, body_limit);
            if let Some(e) = body_err {
                return ProbeOutcome { status: Some(code), bytes, note: e, body_ok: false };
            }
            let note = if (300..400).contains(&code) { format!("HTTP {code} (redirect)") } else { String::new() };
            ProbeOutcome { status: Some(code), bytes, note, body_ok: true }
        }
        Err(ureq::Error::Status(code, resp)) => {
            let (bytes, body_err) = read_body(resp, body_limit);
            let mut note = format!("HTTP {code}");
            if let Some(e) = body_err {
                note = format!("{note}; {e}");
                return ProbeOutcome { status: Some(code), bytes, note, body_ok: false };
            }
            ProbeOutcome { status: Some(code), bytes, note, body_ok: true }
        }
        Err(ureq::Error::Transport(t)) => ProbeOutcome { status: None, bytes: 0, note: t.to_string(), body_ok: false },
    }
}

/// Four agents: direct/proxy × follow/no-redirect. All are cheap clones (Arc inside ureq).
fn agents_for(proxy_port: Option<u16>) -> Result<(ureq::Agent, ureq::Agent, ureq::Agent, ureq::Agent), String> {
    let direct_follow = make_agent(None, true)?;
    let direct_plain = make_agent(None, false)?;
    match proxy_port {
        Some(p) => Ok((direct_follow, direct_plain, make_agent(Some(p), true)?, make_agent(Some(p), false)?)),
        None => Ok((direct_follow.clone(), direct_plain.clone(), direct_follow, direct_plain)),
    }
}

fn pick_agent(
    agents: &(ureq::Agent, ureq::Agent, ureq::Agent, ureq::Agent),
    use_proxy: bool,
    follow_redirects: bool,
) -> ureq::Agent {
    match (use_proxy, follow_redirects) {
        (false, true) => agents.0.clone(),
        (false, false) => agents.1.clone(),
        (true, true) => agents.2.clone(),
        (true, false) => agents.3.clone(),
    }
}

/// Backwards-compatible single probe with default body limits (used by tests/helpers).
pub fn probe(agent: &ureq::Agent, id: &str, name: &str, url: &str, via: &str, accept: fn(u16) -> bool) -> CanaryResult {
    probe_spec(agent, id, name, url, via, accept, 0, DEFAULT_BODY_LIMIT)
}

#[allow(clippy::too_many_arguments)]
fn probe_spec(
    agent: &ureq::Agent,
    id: &str,
    name: &str,
    url: &str,
    via: &str,
    accept: fn(u16) -> bool,
    min_body: usize,
    body_limit: u64,
) -> CanaryResult {
    let t0 = Instant::now();
    let out = probe_once(agent, url, body_limit);
    let ms = t0.elapsed().as_millis() as u64;
    let mut note = out.note;
    let mut ok = out.body_ok && out.status.map(accept).unwrap_or(false);
    if ok && out.bytes < min_body {
        ok = false;
        let msg = format!("тело {} байт < {} (обрезка DPI?)", out.bytes, min_body);
        note = if note.is_empty() { msg } else { format!("{note}; {msg}") };
    }
    CanaryResult { id: id.into(), name: name.into(), url: url.into(), ok, status: out.status, ms, via: via.into(), note }
}

/// Runs the user-facing canary suite in parallel.
/// - `proxy_port`: mihomo mixed port (`None` = direct).
/// - `direct_ids`: ids forced to go direct even when a proxy is configured (Hybrid mode:
///   YouTube/Discord must validate the DPI bypass, AI services validate the tunnel exit).
pub fn run_suite(proxy_port: Option<u16>, direct_ids: &[String]) -> Result<Vec<CanaryResult>, String> {
    let agents = agents_for(proxy_port)?;
    let mut handles = Vec::new();
    for spec in SPECS.iter().filter(|s| s.ui) {
        let via_direct = proxy_port.is_none() || direct_ids.iter().any(|d| d == spec.id);
        let agent = pick_agent(&agents, !via_direct, spec.follow_redirects);
        let via = if via_direct { "direct" } else { "proxy" };
        let (id, name, url, accept, min_body, body_limit) =
            (spec.id, spec.name, spec.url, spec.accept, spec.min_body, spec.body_limit);
        handles.push(std::thread::spawn(move || probe_spec(&agent, id, name, url, via, accept, min_body, body_limit)));
    }

    let mut out = Vec::new();
    for h in handles {
        out.push(h.join().map_err(|_| "canary probe thread panicked".to_string())?);
    }
    Ok(out)
}

/// Runs only the selected probe ids in parallel (used by the DPI autopilot scoring).
/// All specs are addressable here, including the non-UI `youtube_cdn` 16 KiB cap check.
pub fn run_selected(proxy_port: Option<u16>, ids: &[&str]) -> Result<Vec<CanaryResult>, String> {
    let agents = agents_for(proxy_port)?;
    let mut handles = Vec::new();
    for spec in SPECS {
        if !ids.contains(&spec.id) {
            continue;
        }
        let use_proxy = proxy_port.is_some();
        let agent = pick_agent(&agents, use_proxy, spec.follow_redirects);
        let via = if use_proxy { "proxy" } else { "direct" };
        let (id, name, url, accept, min_body, body_limit) =
            (spec.id, spec.name, spec.url, spec.accept, spec.min_body, spec.body_limit);
        handles.push(std::thread::spawn(move || probe_spec(&agent, id, name, url, via, accept, min_body, body_limit)));
    }
    let mut out = Vec::new();
    for h in handles {
        out.push(h.join().map_err(|_| "canary probe thread panicked".to_string())?);
    }
    Ok(out)
}

pub fn parse_trace(text: &str) -> Egress {
    let mut e = Egress::default();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "ip" => e.ip = v.trim().to_string(),
                "loc" => e.loc = v.trim().to_string(),
                "colo" => e.colo = v.trim().to_string(),
                "warp" => e.warp = v.trim().to_string(),
                _ => {}
            }
        }
    }
    e
}

/// Fetches `https://www.cloudflare.com/cdn-cgi/trace` through the given route.
pub fn check_egress(proxy_port: Option<u16>) -> Egress {
    let agent = match make_agent(proxy_port, true) {
        Ok(a) => a,
        Err(err) => return Egress { error: err, ..Default::default() },
    };
    match agent.get("https://www.cloudflare.com/cdn-cgi/trace").call() {
        Ok(resp) => match resp.into_string() {
            Ok(body) => parse_trace(&body),
            Err(err) => Egress { error: err.to_string(), ..Default::default() },
        },
        Err(err) => Egress { error: err.to_string(), ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cloudflare_trace() {
        let sample = "fl=123f45\nh=www.cloudflare.com\nip=104.28.197.9\nts=1766950000.000\nvisit_scheme=https\nuag=Mila/0.1\ncolo=AMS\nsliver=none\nhttp=http/2\nloc=NL\ntls=TLSv1.3\nsni=plaintext\nwarp=on\ngateway=off\nrbi=off\nkex=X25519\n";
        let e = parse_trace(sample);
        assert_eq!(e.ip, "104.28.197.9");
        assert_eq!(e.loc, "NL");
        assert_eq!(e.colo, "AMS");
        assert_eq!(e.warp, "on");
        assert!(e.error.is_empty());
    }

    fn serve_http(content_length: usize, send_bytes: usize) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut req = [0u8; 1024];
                let _ = sock.read(&mut req);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {content_length}\r\nConnection: close\r\nContent-Type: text/plain\r\n\r\n"
                );
                let _ = sock.write_all(head.as_bytes());
                let _ = sock.write_all(&vec![b'x'; send_bytes]);
                let _ = sock.flush();
            }
        });
        (format!("http://{addr}/"), handle)
    }

    #[test]
    fn probe_reads_body_and_detects_16k_cap() {
        let agent = make_agent(None, true).unwrap();
        // 20 KB body: passes the 18 KB minimum.
        let (url, h) = serve_http(20_000, 20_000);
        let ok = probe_spec(&agent, "cdn", "CDN", &url, "direct", accept_2xx_3xx, 18_000, CDN_BODY_LIMIT);
        h.join().unwrap();
        assert!(ok.ok, "20KB body must pass: {ok:?}");
        assert_eq!(ok.status, Some(200));

        // 4 KB body: header 200 is not enough, the 16 KiB DPI cap check must fail.
        let (url, h) = serve_http(4_000, 4_000);
        let short = probe_spec(&agent, "cdn", "CDN", &url, "direct", accept_2xx_3xx, 18_000, CDN_BODY_LIMIT);
        h.join().unwrap();
        assert!(!short.ok, "4KB body must fail 18KB minimum: {short:?}");
        assert!(short.note.contains("18000"), "note should explain the cap: {}", short.note);

        // Truncated stream (Content-Length 50000, only 100 bytes sent): body read fails.
        let (url, h) = serve_http(50_000, 100);
        let cut = probe_spec(&agent, "cdn", "CDN", &url, "direct", accept_2xx_3xx, 18_000, CDN_BODY_LIMIT);
        h.join().unwrap();
        assert!(!cut.ok, "truncated body must fail: {cut:?}");
    }

    #[test]
    fn suite_returns_all_probe_ids() {
        let res = run_suite(None, &[]).unwrap();
        let ids: Vec<&str> = res.iter().map(|r| r.id.as_str()).collect();
        for id in probe_ids() {
            assert!(ids.contains(&id), "missing probe {id}");
        }
        assert!(!ids.contains(&"youtube_cdn"), "CDN cap probe is autopilot-only, not a UI canary");
        assert_eq!(res.len(), 5);
        for r in &res {
            eprintln!("{} ({}) -> ok={} status={:?} {}ms {}", r.name, r.via, r.ok, r.status, r.ms, r.note);
        }
    }

    #[test]
    fn run_selected_only_probes_requested_ids() {
        let res = run_selected(None, &["github", "youtube"]).unwrap();
        let ids: Vec<&str> = res.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"github") && ids.contains(&"youtube"));
        assert!(res.iter().all(|r| r.via == "direct"));
    }

    #[test]
    fn autopilot_selected_probes_include_youtube_cdn_16kb() {
        let ids = ["youtube", "discord", "github", "youtube_cdn"];
        let res = run_selected(None, &ids).unwrap();
        assert_eq!(res.len(), 4);
        let cdn = res.iter().find(|r| r.id == "youtube_cdn").expect("youtube_cdn probe");
        eprintln!("youtube_cdn -> ok={} status={:?} {}ms {}", cdn.ok, cdn.status, cdn.ms, cdn.note);
        // Live reachability of i.ytimg.com depends on the ISP/DPI state (YouTube is often
        // throttled without DPI bypass), so only log it here; strict pass/fail logic for the
        // 16 KiB cap is covered deterministically by `probe_reads_body_and_detects_16k_cap`.
        assert_eq!(cdn.id, "youtube_cdn");
    }

    #[test]
    fn direct_ids_force_direct_via() {
        let direct = vec!["youtube".to_string(), "discord".to_string()];
        // proxy port that is closed: forced-direct probes must still succeed independently
        let res = run_suite(Some(1), &direct).unwrap();
        for r in &res {
            if direct.contains(&r.id) {
                assert_eq!(r.via, "direct");
            } else {
                assert_eq!(r.via, "proxy");
                assert!(!r.ok, "closed proxy port must not succeed: {:?}", r);
            }
        }
    }
}
