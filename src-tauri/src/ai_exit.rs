//! AI-exit via SNI-proxy (the same idea as VelaMirel's `AiSmartDns`):
//!
//! AI services (Gemini, OpenAI, Claude, …) are geo-blocked for Russian IPs, and plain
//! WARP exits with a Russian region. Instead of a foreign VPN, AI domains are resolved
//! through dedicated DNS-over-TLS servers that return *SNI-proxy* IPv4 addresses
//! (webshift `d.webshiftvpn.ru`, fallback per-domain `dns.bezmezhau.com`). mihomo then
//! gets `hosts:` overrides + `DIRECT` rules: the TCP connection goes straight to the
//! proxy IP while TLS keeps the original SNI, and the proxy exits from a non-RU country.
//!
//! Every candidate IP is validated with a real TLS handshake (SNI = AI domain, WebPKI
//! roots) before being used, so a dead/malicious DNS answer cannot hijack AI traffic.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const WEBSHIFT_IP: Ipv4Addr = Ipv4Addr::new(31, 31, 207, 68);
pub const WEBSHIFT_SNI: &str = "d.webshiftvpn.ru";
pub const BEZMEZHAU_IP: Ipv4Addr = Ipv4Addr::new(143, 20, 64, 55);
pub const BEZMEZHAU_SNI: &str = "dns.bezmezhau.com";

/// Resolution cache lifetime (seconds).
pub const CACHE_TTL_SECS: u64 = 1800;
/// Cache schema: v2 = per-domain validated SNI-proxy IPs (no single-IP broadcast).
/// Older caches (v0) are refreshed once on first start after the upgrade.
pub const CACHE_VERSION: u32 = 2;

/// Fallback SNI-proxy pool. Each IP is validated with a real WebPKI TLS handshake for the
/// exact domain before use, so dead/rotated entries are simply skipped. IPs and labels are
/// taken from the 2026-12..2027-01 Antigravity guides (lobzik645/LunaPatcher network.rs,
/// vezlin1/antigravity-bypass-russia, magicdns/pereval/bezmezhau) — see
/// docs/RESEARCH_ANTIGRAVITY.md. Order matters: providers covering the widest Google AI
/// set go first.
pub const FALLBACK_SNI_IPS: &[(&str, &str)] = &[
    ("144.31.159.185", "pereval"),      // DE: fast (~170 ms TLS), covers most AI/Antigravity hosts
    ("31.58.216.201", "bezmezhau"),     // NL
    ("143.20.64.55", "bezmezhau-dns"),  // NL
    ("109.120.187.249", "magicdns"),    // FI: www.googleapis.com + oauth2 + jetski/play
    ("179.254.186.80", "dagami"),       // US: www.googleapis.com + oauth2
    ("91.218.247.249", "luma"),         // US: www.googleapis.com + oauth2
];
/// Number of parallel workers used to validate AI domains against the SNI-proxy pool.
const RESOLVE_WORKERS: usize = 16;
/// Per-candidate TLS timeout: cert mismatches return in ~100 ms; slow/blackholed pool
/// entries must not stall the whole connect.
const CANDIDATE_TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AiEntry {
    pub domain: String,
    pub ip: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AiExitCache {
    #[serde(default)]
    pub version: u32,
    pub checked_at: u64,
    pub entries: Vec<AiEntry>,
    #[serde(default)]
    pub note: String,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ai-exit.json")
}

/// Rejects private/special ranges and Google-owned networks: the real geo-blocked
/// endpoints must never be mistaken for an SNI-proxy answer.
pub fn is_usable_proxy_ip(ip: Ipv4Addr) -> bool {
    if ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
    {
        return false;
    }
    let o = ip.octets();
    // CGNAT 100.64.0.0/10
    if o[0] == 100 && (o[1] & 0xC0) == 64 {
        return false;
    }
    if o[0] >= 224 {
        return false;
    }
    // Google ranges (approximate /16 prefixes covering Google/GFE/Cloud).
    const GOOGLE_PREFIXES: &[(u8, u8)] = &[
        (74, 125),
        (64, 233),
        (108, 177),
        (142, 250),
        (142, 251),
        (172, 217),
        (172, 253),
        (173, 194),
        (209, 85),
        (216, 58),
        (34, 64),
        (35, 190),
        (35, 191),
        (104, 154),
        (104, 196),
        (104, 197),
        (104, 198),
    ];
    !GOOGLE_PREFIXES.iter().any(|(a, b)| o[0] == *a && o[1] == *b)
}

fn build_query(domain: &str) -> Vec<u8> {
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&[0x4d, 0x41, 0x01, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
    for label in domain.trim_end_matches('.').split('.') {
        let len = label.len().min(63) as u8;
        q.push(len);
        q.extend_from_slice(&label.as_bytes()[..len as usize]);
    }
    q.push(0);
    q.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // QTYPE=A, QCLASS=IN
    q
}

fn skip_name(resp: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let b = *resp.get(i)?;
        if b == 0 {
            return Some(i + 1);
        }
        if b & 0xC0 == 0xC0 {
            return Some(i + 2);
        }
        i += 1 + b as usize;
    }
}

fn parse_a_records_inner(resp: &[u8]) -> Option<Vec<Ipv4Addr>> {
    if resp.len() < 12 {
        return None;
    }
    let qd = u16::from_be_bytes([resp[4], resp[5]]) as usize;
    let an = u16::from_be_bytes([resp[6], resp[7]]) as usize;
    let mut i = 12usize;
    for _ in 0..qd {
        i = skip_name(resp, i)?;
        i += 4;
    }
    let mut out = Vec::new();
    for _ in 0..an {
        i = skip_name(resp, i)?;
        if i + 10 > resp.len() {
            break;
        }
        let rtype = u16::from_be_bytes([resp[i], resp[i + 1]]);
        let rdlen = u16::from_be_bytes([resp[i + 8], resp[i + 9]]) as usize;
        i += 10;
        if i + rdlen > resp.len() {
            break;
        }
        if rtype == 1 && rdlen == 4 {
            out.push(Ipv4Addr::new(resp[i], resp[i + 1], resp[i + 2], resp[i + 3]));
        }
        i += rdlen;
    }
    Some(out)
}

pub fn parse_a_records(resp: &[u8]) -> Vec<Ipv4Addr> {
    parse_a_records_inner(resp).unwrap_or_default()
}

/// Certificate verifier for the webshift discovery endpoint only (its DoT certificate
/// has expired in late 2026). The answer is not trusted blindly: the returned IP must
/// still pass a WebPKI-validated TLS handshake for the real AI domain (see `tls_probe`).
#[derive(Debug)]
struct NoVerify;

impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        // ring provider is deprecated upstream (no PQ algorithms), but it is the one we link.
        #[allow(deprecated)]
        let schemes = rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes();
        schemes
    }
}

fn build_client_config(verify: bool) -> Result<Arc<rustls::ClientConfig>, String> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let cfg = if verify {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify))
            .with_no_client_auth()
    };
    Ok(Arc::new(cfg))
}

/// Cached TLS configs: building the root store per handshake is expensive when we validate
/// ~100 domains × several proxy candidates.
fn client_config(verify: bool) -> Result<Arc<rustls::ClientConfig>, String> {
    static VERIFIED: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    static DISCOVERY: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    if verify {
        VERIFIED.get_or_init(|| build_client_config(true)).clone()
    } else {
        DISCOVERY.get_or_init(|| build_client_config(false)).clone()
    }
}

fn tcp_connect(ip: Ipv4Addr, port: u16, timeout: Duration) -> Result<TcpStream, String> {
    let addr = SocketAddr::from((ip, port));
    let stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("connect {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    Ok(stream)
}

/// Minimal DNS-over-TLS A-record query (RFC 7858 wire format).
fn dot_query(ip: Ipv4Addr, sni: &str, verify: bool, domain: &str, timeout: Duration) -> Result<Vec<Ipv4Addr>, String> {
    let cfg = client_config(verify)?;
    let mut tcp = tcp_connect(ip, 853, timeout)?;
    let server_name = rustls::pki_types::ServerName::try_from(sni.to_string()).map_err(|e| format!("sni: {e}"))?;
    let mut conn = rustls::ClientConnection::new(cfg, server_name).map_err(|e| e.to_string())?;
    // Drive the TLS handshake to completion.
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp).map_err(|e| format!("tls handshake: {e}"))?;
    }
    let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
    let query = build_query(domain);
    let mut framed = Vec::with_capacity(query.len() + 2);
    framed.extend_from_slice(&(query.len() as u16).to_be_bytes());
    framed.extend_from_slice(&query);
    tls.write_all(&framed).map_err(|e| format!("dot write: {e}"))?;
    tls.flush().map_err(|e| format!("dot flush: {e}"))?;
    let mut len_bytes = [0u8; 2];
    tls.read_exact(&mut len_bytes).map_err(|e| format!("dot read len: {e}"))?;
    let len = u16::from_be_bytes(len_bytes) as usize;
    if len == 0 || len > 4096 {
        return Err(format!("dot bad response length {len}"));
    }
    let mut resp = vec![0u8; len];
    tls.read_exact(&mut resp).map_err(|e| format!("dot read body: {e}"))?;
    Ok(parse_a_records(&resp))
}

/// Real TLS handshake to `ip:443` with SNI `domain` and WebPKI certificate validation.
/// Succeeds only when the SNI-proxy actually serves a valid certificate for that domain.
pub fn tls_probe(ip: Ipv4Addr, domain: &str, timeout: Duration) -> bool {
    let Ok(cfg) = client_config(true) else { return false };
    let Ok(mut tcp) = tcp_connect(ip, 443, timeout) else { return false };
    let Ok(server_name) = rustls::pki_types::ServerName::try_from(domain.to_string()) else { return false };
    let Ok(mut conn) = rustls::ClientConnection::new(cfg, server_name) else { return false };
    let started = Instant::now();
    while conn.is_handshaking() {
        if started.elapsed() > timeout {
            return false;
        }
        if conn.complete_io(&mut tcp).is_err() {
            return false;
        }
    }
    true
}

/// Domain suffix -> host used for the TLS validation handshake. Apexes of a few OpenAI
/// suffixes do not serve a usable TLS endpoint through SNI proxies, so their real
/// service hostnames are probed instead (`+.suffix` still covers all subdomains).
fn probe_host(domain: &str) -> &str {
    match domain {
        "openai.com" => "api.openai.com",
        "oaistatic.com" => "cdn.oaistatic.com",
        "oaiusercontent.com" => "files.oaiusercontent.com",
        _ => domain,
    }
}

/// Finds and validates a proxy IP for one AI domain suffix: webshift candidate IPs first,
/// then the verified fallback pool. Every candidate must pass a real WebPKI TLS handshake
/// (SNI = `probe_host(domain)`); domains without any valid proxy are left on the normal
/// route (their AI domain rule still sends them through WARP-AUTO).
fn resolve_domain(domain: &str, candidates: &[(Ipv4Addr, &'static str)]) -> Option<AiEntry> {
    let host = probe_host(domain);
    for (ip, source) in candidates {
        if tls_probe(*ip, host, CANDIDATE_TIMEOUT) {
            return Some(AiEntry { domain: domain.to_string(), ip: ip.to_string(), source: (*source).to_string() });
        }
    }
    None
}

/// Performs the network resolution/validation. Returns entries (possibly empty) and a note.
///
/// Unlike the old single-IP broadcast, every AI domain is validated separately: the
/// webshift SNI proxy only serves a subset of Google AI hostnames, while Antigravity/OAuth
/// domains (aicode, antigravity-pa, www.googleapis.com, oauth2.googleapis.com, …) need
/// other foreign SNI proxies (magicdns/pereval/bezmezhau/…); a single shared IP would
/// break those hosts with a certificate mismatch.
pub fn resolve_ai_exit() -> AiExitCache {
    let mut notes: Vec<String> = Vec::new();
    let mut candidates: Vec<(Ipv4Addr, &'static str)> = Vec::new();

    // 1) webshift discovery (expired DoT cert tolerated for discovery; each IP is then
    //    validated with WebPKI TLS by resolve_domain).
    match dot_query(WEBSHIFT_IP, WEBSHIFT_SNI, false, "gemini.google.com", Duration::from_secs(6)) {
        Ok(ips) => {
            let mut any = false;
            for ip in ips.into_iter().filter(|ip| is_usable_proxy_ip(*ip)) {
                if candidates.iter().any(|(c, _)| *c == ip) {
                    continue;
                }
                candidates.push((ip, "webshift"));
                any = true;
            }
            if !any {
                notes.push("webshift: нет пригодных IP".into());
            }
        }
        Err(e) => notes.push(format!("webshift: {e}")),
    }

    // 2) Verified fallback SNI-proxy pool (order = widest coverage first).
    for (ip_str, source) in FALLBACK_SNI_IPS {
        if let Ok(ip) = ip_str.parse::<Ipv4Addr>()
            && is_usable_proxy_ip(ip)
            && !candidates.iter().any(|(c, _)| *c == ip)
        {
            candidates.push((ip, source));
        }
    }

    // 3) Validate every AI domain in parallel workers.
    let workers = RESOLVE_WORKERS.min(crate::mihomo::AI_DOMAINS.len()).max(1);
    let mut slots: Vec<Option<AiEntry>> = vec![None; crate::mihomo::AI_DOMAINS.len()];
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for w in 0..workers {
            let cand = &candidates;
            handles.push(scope.spawn(move || {
                let mut local: Vec<(usize, AiEntry)> = Vec::new();
                for (idx, domain) in crate::mihomo::AI_DOMAINS.iter().enumerate() {
                    if idx % workers != w {
                        continue;
                    }
                    if let Some(entry) = resolve_domain(domain, cand) {
                        local.push((idx, entry));
                    }
                }
                local
            }));
        }
        for h in handles {
            if let Ok(local) = h.join() {
                for (idx, entry) in local {
                    slots[idx] = Some(entry);
                }
            }
        }
    });
    let entries: Vec<AiEntry> = slots.into_iter().flatten().collect();
    let missing = crate::mihomo::AI_DOMAINS.len() - entries.len();
    if missing > 0 {
        notes.push(format!("без SNI-proxy: {missing} доменов (обычный маршрут)"));
    }
    AiExitCache { version: CACHE_VERSION, checked_at: now_secs(), entries, note: notes.join("; ") }
}

/// Returns cached AI SNI-proxy entries when fresh; otherwise resolves them (and refreshes
/// the cache). On total failure the stale cache is used if present.
pub fn ensure_ai_exit(data_dir: &Path, force: bool) -> AiExitCache {
    let path = cache_path(data_dir);
    let cached: Option<AiExitCache> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
    if !force
        && let Some(c) = &cached
        && c.version >= CACHE_VERSION
        && !c.entries.is_empty()
        && now_secs().saturating_sub(c.checked_at) < CACHE_TTL_SECS
    {
        return c.clone();
    }
    let fresh = resolve_ai_exit();
    if !fresh.entries.is_empty() {
        let _ = std::fs::create_dir_all(data_dir);
        if let Ok(body) = serde_json::to_string_pretty(&fresh) {
            let _ = std::fs::write(&path, body);
        }
        return fresh;
    }
    if let Some(mut old) = cached
        && !old.entries.is_empty()
    {
        if old.note.is_empty() {
            old.note = fresh.note;
        }
        return old;
    }
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_packet_build_and_parse_roundtrip() {
        let q = build_query("gemini.google.com");
        assert_eq!(&q[0..2], &[0x4d, 0x41]);
        assert_eq!(u16::from_be_bytes([q[4], q[5]]), 1);
        assert!(q.ends_with(&[0, 0, 1, 0, 1]));
        // Synthetic answer: question + one CNAME + one A 31.31.207.68
        let mut resp = q.clone();
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[7] = 2; // ANCOUNT=2
        // CNAME answer pointing to name offset 12 (pointer 0xC00C)
        resp.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x05, 0x00, 0x01, 0, 0, 0, 60, 0x00, 0x02, 0xC0, 0x0C]);
        // A answer
        resp.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01, 0, 0, 0, 60, 0x00, 0x04, 31, 31, 207, 68]);
        assert_eq!(parse_a_records(&resp), vec![Ipv4Addr::new(31, 31, 207, 68)]);
        // Garbage does not panic
        assert!(parse_a_records(&[0, 1, 2]).is_empty());
        assert!(parse_a_records(&resp[..20]).is_empty());
    }

    #[test]
    fn proxy_ip_filter() {
        assert!(is_usable_proxy_ip(Ipv4Addr::new(31, 31, 207, 68)));
        assert!(is_usable_proxy_ip(Ipv4Addr::new(31, 58, 216, 201)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(142, 251, 153, 2))); // Google
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(172, 217, 112, 1))); // Google GFE
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(74, 125, 1, 1)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(0, 0, 0, 0)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(10, 1, 2, 3)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_usable_proxy_ip(Ipv4Addr::new(224, 0, 0, 1)));
        // Every fallback pool IP must pass the usable-proxy filter.
        for (ip, source) in FALLBACK_SNI_IPS {
            let ip: Ipv4Addr = ip.parse().expect("fallback ip");
            assert!(is_usable_proxy_ip(ip), "fallback {source} {ip} filtered out");
        }
    }

    #[test]
    fn probe_host_maps_openai_apexes() {
        assert_eq!(probe_host("openai.com"), "api.openai.com");
        assert_eq!(probe_host("oaistatic.com"), "cdn.oaistatic.com");
        assert_eq!(probe_host("oaiusercontent.com"), "files.oaiusercontent.com");
        assert_eq!(probe_host("daily-cloudcode-pa.googleapis.com"), "daily-cloudcode-pa.googleapis.com");
        for d in ["openai.com", "daily-cloudcode-pa.googleapis.com", "antigravity-pa.googleapis.com", "www.googleapis.com", "oauth2.googleapis.com"] {
            assert!(crate::mihomo::AI_DOMAINS.contains(&d), "{d} missing from AI_DOMAINS");
        }
        assert!(
            !crate::mihomo::AI_DOMAINS.contains(&"accounts.google.com"),
            "login page must not go through shared SNI-proxy IPs"
        );
    }

    #[test]
    fn live_resolve_returns_gemini_and_openai_entries() {
        let started = Instant::now();
        let cache = resolve_ai_exit();
        println!(
            "entries={} in {}ms note={:?}",
            cache.entries.len(),
            started.elapsed().as_millis(),
            cache.note
        );
        let mut by_source: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for e in &cache.entries {
            *by_source.entry(e.source.as_str()).or_default() += 1;
        }
        println!("sources: {by_source:?}");
        for e in &cache.entries {
            let ip: Ipv4Addr = e.ip.parse().expect("ip");
            assert!(is_usable_proxy_ip(ip), "bad proxy ip {ip}");
            if e.source != "webshift" && e.source != "magicdns" {
                println!("  extra: {} -> {} ({})", e.domain, e.ip, e.source);
            }
        }
        let missing: Vec<&str> = crate::mihomo::AI_DOMAINS
            .iter()
            .filter(|d| !cache.entries.iter().any(|e| e.domain == **d))
            .copied()
            .collect();
        println!("missing: {missing:?}");
        assert_eq!(cache.version, CACHE_VERSION);
        // Per-domain validation: required domains include Antigravity/OAuth endpoints whose
        // certs the webshift single-IP proxy does NOT serve.
        let required = [
            ("gemini.google.com", "gemini.google.com"),
            ("openai.com", "api.openai.com"),
            ("daily-cloudcode-pa.googleapis.com", "daily-cloudcode-pa.googleapis.com"),
            ("cloudcode-pa.googleapis.com", "cloudcode-pa.googleapis.com"),
            ("antigravity.googleapis.com", "antigravity.googleapis.com"),
            ("antigravity-pa.googleapis.com", "antigravity-pa.googleapis.com"),
            ("aicode.googleapis.com", "aicode.googleapis.com"),
            ("antigravity.google", "antigravity.google"),
            ("www.googleapis.com", "www.googleapis.com"),
            ("oauth2.googleapis.com", "oauth2.googleapis.com"),
        ];
        for (domain, host) in required {
            let e = cache
                .entries
                .iter()
                .find(|e| e.domain == domain)
                .unwrap_or_else(|| panic!("{domain} entry missing (note={:?})", cache.note));
            let ip: Ipv4Addr = e.ip.parse().unwrap();
            assert!(
                tls_probe(ip, host, Duration::from_secs(4)),
                "{domain} -> {ip} ({}) must pass TLS probe for {host}",
                e.source
            );
            println!("  {domain:38} -> {ip:15} ({})", e.source);
        }
        // A single IP cannot serve every domain: expect multiple distinct SNI-proxy IPs.
        let distinct: std::collections::BTreeSet<&str> = cache.entries.iter().map(|e| e.ip.as_str()).collect();
        assert!(distinct.len() >= 3, "expected per-domain IPs, got {distinct:?}");
    }

    #[test]
    fn ensure_ai_exit_uses_cache_and_falls_back_to_stale() {
        let dir = std::env::temp_dir().join(format!("mila-aiexit-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cached = AiExitCache {
            version: CACHE_VERSION,
            checked_at: now_secs(),
            entries: vec![AiEntry { domain: "gemini.google.com".into(), ip: "31.31.207.68".into(), source: "cached".into() }],
            note: String::new(),
        };
        std::fs::write(cache_path(&dir), serde_json::to_string(&cached).unwrap()).unwrap();
        // Fresh cache with the current schema is returned without network access.
        let got = ensure_ai_exit(&dir, false);
        assert_eq!(got, cached);
        // Old-schema cache (version 0, single-IP broadcast) is not reused as fresh.
        let mut old = cached.clone();
        old.version = 0;
        old.entries[0].domain = "openai.com".into();
        std::fs::write(cache_path(&dir), serde_json::to_string(&old).unwrap()).unwrap();
        // ensure_ai_exit will re-resolve (live); just check the fresh result has the new schema.
        let refreshed = ensure_ai_exit(&dir, false);
        assert_eq!(refreshed.version, CACHE_VERSION);
        assert!(refreshed.entries.len() > 1, "re-resolve must produce per-domain entries");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
