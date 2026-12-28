//! Diagnostic helper: connect AWG, list RELAY-EXIT members and probe each relay
//! against Gemini/OpenAI, switching the select group via mihomo's controller API.

use std::time::{Duration, Instant};

use mila::{canary, mihomo, orchestrator::Orchestrator, paths, settings::Settings};

fn api(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<String, String> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let auth = format!("Bearer {}", mihomo::API_SECRET);
    let resp = match method {
        "GET" => ureq::get(&url).set("Authorization", &auth).call(),
        "PUT" => ureq::put(&url).set("Authorization", &auth).send_string(body.unwrap_or("")),
        _ => return Err("unsupported".into()),
    };
    match resp {
        Ok(r) => r.into_string().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(code, r)) => Err(format!("HTTP {code}: {}", r.into_string().unwrap_or_default())),
        Err(e) => Err(e.to_string()),
    }
}

fn main() {
    let dir = std::env::temp_dir().join("mila-relay-probe");
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings { mode: "awg".into(), dpi_strategy: "default".into(), mihomo_port: 17897, controller_port: 19099, ..Settings::default() };
    s.save(&dir).unwrap();
    // SAFETY: single-threaded diagnostic binary; the vars are only read by this process.
    unsafe {
        std::env::set_var("MILA_DATA_DIR", &dir);
        std::env::set_var("MILA_DISABLE_SYSPROXY", "1");
    }
    let mut o = Orchestrator::new(dir.clone(), paths::runtime_dir());
    o.connect("awg").expect("connect awg");

    let grp = api(s.controller_port, "GET", "/proxies/RELAY-EXIT", None).expect("RELAY-EXIT group");
    let v: serde_json::Value = serde_json::from_str(&grp).unwrap();
    let all: Vec<String> = v["all"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
    println!("RELAY-EXIT now={:?} members={} ", v["now"], all.len());
    for n in &all {
        println!("  member: {n}");
    }

    let proxy_url = format!("http://127.0.0.1:{}", s.mihomo_port);
    let started = Instant::now();
    for name in &all {
        if started.elapsed() > Duration::from_secs(240) {
            println!("time budget exhausted");
            break;
        }
        let body = serde_json::json!({ "name": name }).to_string();
        let sw = api(s.controller_port, "PUT", "/proxies/RELAY-EXIT", Some(&body));
        println!("--- select {name}: {sw:?}");
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .proxy(ureq::Proxy::new(&proxy_url).unwrap())
            .build();
        let g = canary::probe(&agent, "gemini", "Gemini", "https://gemini.google.com/", "proxy", |c| (200..=399).contains(&c));
        println!("  gemini ok={} status={:?} {}ms {}", g.ok, g.status, g.ms, g.note);
        let a = canary::probe(&agent, "openai", "OpenAI", "https://api.openai.com/v1/models", "proxy", |c| c == 200 || c == 401);
        println!("  openai ok={} status={:?} {}ms {}", a.ok, a.status, a.ms, a.note);
        if g.ok && a.ok {
            println!("WINNER: {name}");
            break;
        }
    }

    let log = std::fs::read_to_string(dir.join("logs").join("mihomo.log")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().collect();
    println!("--- mihomo log tail ---");
    for l in lines.iter().rev().take(30).collect::<Vec<_>>().into_iter().rev() {
        println!("{l}");
    }
    o.disconnect();
}
