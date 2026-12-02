//! Headless check against real gear, without the UI:
//!   cargo run --example probe -- qlab 127.0.0.1 [seconds] [passcode]
//!   cargo run --example probe -- scan
use std::sync::Arc;
use std::time::Duration;

use cueview_lib::Emit;
use cueview_lib::device::{DeviceKind, DeviceManager};
use cueview_lib::notes::Notes;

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

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let emit: Arc<dyn Emit> = Arc::new(Print);
    tauri::async_runtime::block_on(async move {
        if args.first().map(String::as_str) == Some("scan") {
            let d = cueview_lib::discovery::Discovery::new(emit.clone());
            d.scan().await;
            return;
        }
        let kind = match args.first().map(String::as_str) { Some("eos") => DeviceKind::Eos, _ => DeviceKind::Qlab };
        let host = args.get(1).cloned().unwrap_or("127.0.0.1".into());
        let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
        let notes = Notes::new(None);
        let mgr = DeviceManager::new(emit.clone(), notes, None);
        let snap = mgr.add(kind, host, None, String::new()).unwrap();
        if let Some(p) = args.get(3) {
            mgr.set_field(&snap.config.id, "passcode".into(), p.clone()).unwrap();
        }
        tokio::time::sleep(Duration::from_secs(secs)).await;
    });
}
