//! Test helpers shared by the integration tests.
#![allow(dead_code)]

use cueview_core::osc::{SlipDecoder, msg, slip_encode};
use rosc::OscType;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Answer like QLab 5 with one workspace and two cues. `silent_after` stops
/// replying (without closing) after that many messages, to exercise the heartbeat.
pub async fn fake_qlab(mut s: TcpStream, silent_after: Option<usize>) {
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

