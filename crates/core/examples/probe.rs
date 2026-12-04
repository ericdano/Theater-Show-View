//! Headless check against real gear, without the UI:
//!   cargo run --example probe -- qlab 127.0.0.1 [seconds] [passcode]
//!   cargo run --example probe -- scan
use std::sync::Arc;
use std::time::Duration;

use cueview_core::Emit;
use cueview_core::device::{DeviceKind, DeviceManager};
use cueview_core::notes::Notes;

struct Print;
impl Emit for Print {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        match event {
            "device-structure" => {
                let s = &payload["structure"];
                for ws in s["workspaces"].as_array().into_iter().flatten() {
                    let n: usize = ws["lists"].as_array().map(|l| l.iter().map(|l| l["cues"].as_array().map_or(0, |c| c.len())).sum()).unwrap_or(0);
                    println!("[structure] workspace {:?} v{} permission={} cues={n} loading={}", ws["name"], ws["version"], ws["permission"], ws["loading"]);
                }
                for l in s["lists"].as_array().into_iter().flatten() {
                    println!("[structure] eos list {} {:?} cues={}", l["id"], l["name"], l["cues"].as_array().map_or(0, |c| c.len()));
                }
            }
            "device-live" => println!("[live] {}", payload["live"]),
            _ => println!("[{event}] {payload}"),
        }
    }
}

#[tokio::main]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let emit: Arc<dyn Emit> = Arc::new(Print);
    {
        if args.first().map(String::as_str) == Some("scan") {
            let d = cueview_core::discovery::Discovery::new(emit.clone(), vec![], true);
            d.scan().await;
            return;
        }
        if args.first().map(String::as_str) == Some("remote") {
            let c = cueview_core::client::RemoteClient::start(&args[1], args.get(2).map_or("", |s| s), "probe", emit.clone());
            tokio::time::sleep(Duration::from_secs(2)).await;
            println!("[status] {:?}", c.status());
            if let Some(host) = args.get(3) {
                let r = c.request(cueview_core::Request::AddDevice { kind: DeviceKind::Qlab, host: host.clone(), port: None, name: None, group: None }).await;
                println!("[add] {:?}", r.map(|_| "ok"));
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
            return;
        }
        let kind = match args.first().map(String::as_str) { Some("eos") => DeviceKind::Eos, Some("theatremix") => DeviceKind::Theatremix, _ => DeviceKind::Qlab };
        let host = args.get(1).cloned().unwrap_or("127.0.0.1".into());
        let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
        let notes = Notes::new(None);
        let mgr = DeviceManager::new(emit.clone(), notes, None);
        let snap = mgr.add(kind, host, None, String::new(), String::new()).unwrap();
        if let Some(p) = args.get(3) {
            mgr.set_field(&snap.config.id, "passcode".into(), p.clone()).unwrap();
        }
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }
}
