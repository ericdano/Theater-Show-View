//! End-to-end: a fake QLab server drops the connection (and then goes silent);
//! the device must notice, back off, reconnect and reload its cues by itself.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cueview_core::Emit;
use cueview_core::device::{DeviceKind, DeviceManager};
use cueview_core::notes::Notes;
use serde_json::Value;
use tokio::net::TcpListener;

mod common;
use common::fake_qlab;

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

async fn wait_for(log: &Log, pred: impl Fn(&Log) -> bool, secs: u64) -> bool {
    for _ in 0..secs * 20 {
        if pred(log) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn recovers_from_drop_and_from_silence() {
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Log::default());
        let mgr = DeviceManager::new(log.clone(), Notes::new(None), None);
        mgr.add(DeviceKind::Qlab, "127.0.0.1".into(), Some(port), String::new(), String::new()).unwrap();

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
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_holds_off_until_reconnected() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Log::default());
    let mgr = DeviceManager::new(log.clone(), Notes::new(None), None);
    let snap = mgr.add(DeviceKind::Qlab, "127.0.0.1".into(), Some(port), String::new(), String::new()).unwrap();

    let (s, _) = listener.accept().await.unwrap();
    let server = tokio::spawn(fake_qlab(s, None));
    assert!(wait_for(&log, |l| l.cue_count() == 2, 5).await);

    // Disconnect: the socket closes and no new connection is attempted.
    let mut cfg = snap.config.clone();
    cfg.enabled = false;
    mgr.update(cfg.clone()).unwrap();
    assert!(wait_for(&log, |l| l.states().last().map(String::as_str) == Some("off"), 5).await);
    assert!(tokio::time::timeout(Duration::from_secs(3), server).await.is_ok(), "server saw the socket close");
    assert!(tokio::time::timeout(Duration::from_secs(3), listener.accept()).await.is_err(), "no reconnect while off");

    // Connect again.
    cfg.enabled = true;
    mgr.update(cfg).unwrap();
    let (s, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await.expect("reconnected").unwrap();
    let server = tokio::spawn(fake_qlab(s, None));
    assert!(wait_for(&log, |l| l.states().last().map(String::as_str) == Some("live"), 5).await);
    server.abort();
}

/// A UDP device (TheatreMix) with nothing listening must back off like a TCP
/// one, not retry flat out: a UDP socket "connects" even when nobody answers.
#[tokio::test(flavor = "multi_thread")]
async fn udp_device_backs_off_when_nothing_answers() {
    // A port with nothing on it: bind, note it, close.
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let log = Arc::new(Log::default());
    let mgr = DeviceManager::new(log.clone(), Notes::new(None), None);
    mgr.add(DeviceKind::Theatremix, "127.0.0.1".into(), Some(port), String::new(), String::new()).unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let waits: Vec<u64> = log.0.lock().unwrap().iter()
        .filter(|(e, p)| e == "device-status" && p["status"]["state"] == "waiting")
        .map(|(_, p)| p["status"]["retryInMs"].as_u64().unwrap())
        .collect();
    assert!(!log.states().iter().any(|s| s == "live"), "never live: {:?}", log.states());
    assert!(waits.len() <= 4, "retried too often in 4 s: {waits:?}");
    assert!(waits.windows(2).all(|w| w[1] >= w[0]) && waits.last() > waits.first(), "wait grows: {waits:?}");
    mgr.shutdown();
}
