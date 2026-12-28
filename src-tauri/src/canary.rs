//! Canary probes: real end-to-end checks through the active route.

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

struct Spec {
    id: &'static str,
    name: &'static str,
    url: &'static str,
    accept: fn(u16) -> bool,
    /// Follow HTTP redirects? Gemini is probed without redirects: a 302 from
    /// gemini.google.com means the SNI-proxy route works (the redirect may lead to
    /// Google's "unusual traffic" captcha page, which returns 429 and is not a geo-block).
    follow_redirects: bool,
}

fn accept_2xx_3xx(c: u16) -> bool {
    (200..=399).contains(&c)
}

fn accept_openai(c: u16) -> bool {
    c == 200 || c == 401
}

const SPECS: &[Spec] = &[
    Spec { id: "gemini", name: "Gemini", url: "https://gemini.google.com/", accept: accept_2xx_3xx, follow_redirects: false },
    Spec { id: "openai", name: "OpenAI API", url: "https://api.openai.com/v1/models", accept: accept_openai, follow_redirects: true },
    Spec { id: "youtube", name: "YouTube", url: "https://www.youtube.com/", accept: accept_2xx_3xx, follow_redirects: true },
    Spec { id: "discord", name: "Discord", url: "https://discord.com/", accept: accept_2xx_3xx, follow_redirects: true },
    Spec { id: "github", name: "GitHub", url: "https://github.com/", accept: accept_2xx_3xx, follow_redirects: true },
];

pub fn probe_ids() -> Vec<&'static str> {
    SPECS.iter().map(|s| s.id).collect()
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

fn probe_once(agent: &ureq::Agent, url: &str) -> (Option<u16>, String) {
    match agent.get(url).call() {
        Ok(resp) => {
            let code = resp.status();
            let note = if (300..400).contains(&code) { format!("HTTP {code} (redirect)") } else { String::new() };
            (Some(code), note)
        }
        Err(ureq::Error::Status(code, _)) => (Some(code), format!("HTTP {code}")),
        Err(ureq::Error::Transport(t)) => (None, t.to_string()),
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

pub fn probe(agent: &ureq::Agent, id: &str, name: &str, url: &str, via: &str, accept: fn(u16) -> bool) -> CanaryResult {
    let t0 = Instant::now();
    let (status, note) = probe_once(agent, url);
    let ms = t0.elapsed().as_millis() as u64;
    let ok = status.map(accept).unwrap_or(false);
    CanaryResult { id: id.into(), name: name.into(), url: url.into(), ok, status, ms, via: via.into(), note }
}

/// Runs the canary suite in parallel.
/// - `proxy_port`: mihomo mixed port (`None` = direct).
/// - `direct_ids`: ids forced to go direct even when a proxy is configured (Hybrid mode:
///   YouTube/Discord must validate the DPI bypass, AI services validate the tunnel exit).
pub fn run_suite(proxy_port: Option<u16>, direct_ids: &[String]) -> Result<Vec<CanaryResult>, String> {
    let agents = agents_for(proxy_port)?;
    let mut handles = Vec::new();
    for spec in SPECS {
        let via_direct = proxy_port.is_none() || direct_ids.iter().any(|d| d == spec.id);
        let agent = pick_agent(&agents, !via_direct, spec.follow_redirects);
        let via = if via_direct { "direct" } else { "proxy" };
        let (id, name, url, accept) = (spec.id, spec.name, spec.url, spec.accept);
        handles.push(std::thread::spawn(move || probe(&agent, id, name, url, via, accept)));
    }

    let mut out = Vec::new();
    for h in handles {
        out.push(h.join().map_err(|_| "canary probe thread panicked".to_string())?);
    }
    Ok(out)
}

/// Runs only the selected probe ids in parallel (used by the DPI autopilot scoring).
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
        let (id, name, url, accept) = (spec.id, spec.name, spec.url, spec.accept);
        handles.push(std::thread::spawn(move || probe(&agent, id, name, url, via, accept)));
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

    #[test]
    fn suite_returns_all_probe_ids() {
        let res = run_suite(None, &[]).unwrap();
        let ids: Vec<&str> = res.iter().map(|r| r.id.as_str()).collect();
        for id in probe_ids() {
            assert!(ids.contains(&id), "missing probe {id}");
        }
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
