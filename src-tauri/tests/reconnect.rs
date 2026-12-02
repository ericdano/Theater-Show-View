//! End-to-end: a fake QLab server drops the connection (and then goes silent);
//! the device must notice, back off, reconnect and reload its cues by itself.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cueview_lib::Emit;
use cueview_lib::device::{DeviceKind, DeviceManager};
use cueview_lib::notes::Notes;
use cueview_lib::osc::{SlipDecoder, msg, slip_encode};
use rosc::OscType;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct Log(Mutex<Vec<(String, Value)>>);
impl Emit for Log {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}
impl Log {
    fn states(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(e, _)| e == "device-status")
            .map(|(_, p)| p["status"]["state"].as_str().unwrap().to_string())
            .collect()
    }
    fn cue_count(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(e, _)| e == "device-structure")
            .and_then(|(_, p)| p["structure"]["workspaces"][0]["lists"][0]["cues"].as_array().map(Vec::len))
            .unwrap_or(0)
    }
}

/// Answer like QLab 5 with one workspace and two cues. `silent_after` stops
/// replying (without closing) after that many messages, to exercise the heartbeat.
async fn fake_qlab(mut s: TcpStream, silent_after: Option<usize>) {
    let mut dec = SlipDecoder::default();
    let mut buf = [0u8; 4096];
    let mut seen = 0;
    loop {
        let n = match s.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        for m in dec.feed(&buf[..n]) {
            seen += 1;
            if silent_after.is_some_and(|k| seen > k) {
                continue;
            }
            let data = match m.addr.as_str() {
                "/workspaces" => json!([{"uniqueID":"W","displayName":"Test","version":"5.6.5"}]),
                "/workspace/W/connect" => json!("ok:control"),
                "/workspace/W/cueLists" => json!([{"uniqueID":"L","type":"Cue List","listName":"Main","cues":[
                    {"uniqueID":"a","type":"Memo","number":"1","listName":"One"},
                    {"uniqueID":"b","type":"Memo","number":"2","listName":"Two"}]}]),
                "/thump" => json!("thump"),
                "/workspace/W/runningCues" | "/workspace/W/runningOrPausedCues" => json!([]),
                _ => continue,
            };
            let body = json!({"workspace_id":"W","address":m.addr,"status":"ok","data":data}).to_string();
            let reply = msg(format!("/reply{}", m.addr), vec![OscType::String(body)]);
            if s.write_all(&slip_encode(&reply)).await.is_err() {
                return;
            }
        }
    }
}

async fn wait_for(log: &Log, pred: impl Fn(&Log) -> bool, secs: u64) -> bool {
    for _ in 0..secs * 20 {
        if pred(log) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[test]
fn recovers_from_drop_and_from_silence() {
    tauri::async_runtime::block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Log::default());
        let mgr = DeviceManager::new(log.clone(), Notes::new(None), None);
        mgr.add(DeviceKind::Qlab, "127.0.0.1".into(), Some(port), String::new()).unwrap();

        // 1st connection: loads cues, then the server hangs up.
        let (s, _) = listener.accept().await.unwrap();
        let server = tokio::spawn(fake_qlab(s, None));
        assert!(wait_for(&log, |l| l.cue_count() == 2, 5).await, "cues loaded");
        server.abort();
        let _ = server.await;

        // Device notices, waits, and reconnects on its own.
        let (s, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await.expect("reconnected").unwrap();
        assert!(log.states().iter().any(|s| s == "waiting"), "went to waiting: {:?}", log.states());
        // 2nd connection: replies a little, then goes silent with the socket open.
        let server = tokio::spawn(fake_qlab(s, Some(6)));
        assert!(wait_for(&log, |l| l.states().last().map(String::as_str) == Some("live"), 5).await, "{:?}", log.0.lock().unwrap().iter().filter(|(e, _)| e == "device-status").collect::<Vec<_>>());

        // Heartbeat timeout (5 s) must detect the silent device and reconnect again.
        let (s, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await.expect("reconnected after silence").unwrap();
        server.abort();
        let server = tokio::spawn(fake_qlab(s, None));
        assert!(wait_for(&log, |l| l.cue_count() == 2 && l.states().last().map(String::as_str) == Some("live"), 5).await);
        let details: Vec<String> = log.0.lock().unwrap().iter()
            .filter(|(e, _)| e == "device-status")
            .filter_map(|(_, p)| p["status"]["detail"].as_str().map(str::to_string))
            .collect();
        assert!(details.iter().any(|d| d.contains("no response")), "heartbeat reason reported: {details:?}");
        server.abort();
    });
}
