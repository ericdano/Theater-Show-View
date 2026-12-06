//! Connect an app to a Theater Show View server instead of to show devices.
//!
//! The client forwards the server's events to the local UI unchanged, so the UI
//! works the same in standalone and client mode. It reconnects with the same
//! backoff as device connections, and after every (re)connect sends the UI a
//! `resync` event with the server's full state. Its own state goes out as
//! `remote-status`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::device::backoff;
use crate::server::DEFAULT_PORT;
use crate::{Emit, Request, Role};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(5);
const SERVER_TIMEOUT: Duration = Duration::from_secs(15);
/// After a wrong passcode, retry slowly (the passcode may be fixed on the server).
const REJECTED_RETRY: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// `connecting` | `live` | `waiting` | `rejected`
    pub state: &'static str,
    pub detail: String,
    pub address: String,
    pub server: String,
    pub role: Option<Role>,
    pub retry_in_ms: u64,
}

type Pending = Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>;

pub struct RemoteClient {
    address: String,
    passcode: String,
    client_name: String,
    emit: Arc<dyn Emit>,
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next_id: AtomicU64,
    status: Mutex<RemoteStatus>,
    stop: tokio::sync::watch::Sender<bool>,
}

/// `host`, `host:port` → `host:port` (default port added).
pub fn with_default_port(address: &str) -> String {
    let a = address.trim();
    if a.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
        a.to_string()
    } else {
        format!("{a}:{DEFAULT_PORT}")
    }
}

impl RemoteClient {
    pub fn start(address: &str, passcode: &str, client_name: &str, emit: Arc<dyn Emit>) -> Arc<Self> {
        let (out, rx) = mpsc::unbounded_channel();
        let address = with_default_port(address);
        let me = Arc::new(Self {
            status: Mutex::new(RemoteStatus {
                state: "connecting",
                detail: String::new(),
                address: address.clone(),
                server: String::new(),
                role: None,
                retry_in_ms: 0,
            }),
            address,
            passcode: passcode.to_string(),
            client_name: client_name.to_string(),
            emit,
            out,
            pending: Mutex::default(),
            next_id: AtomicU64::new(1),
            stop: tokio::sync::watch::channel(false).0,
        });
        crate::spawn(me.clone().run(rx));
        me
    }

    /// Disconnect for good (used when switching modes).
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }

    pub fn status(&self) -> RemoteStatus {
        self.status.lock().unwrap().clone()
    }

    fn set_status(&self, f: impl FnOnce(&mut RemoteStatus)) {
        let mut s = self.status.lock().unwrap();
        let before = s.clone();
        f(&mut s);
        if *s != before {
            let snapshot = s.clone();
            drop(s);
            self.emit.emit("remote-status", json!(snapshot));
        }
    }

    /// Send a request to the server and wait for its answer.
    pub async fn request(&self, req: Request) -> Result<Value, String> {
        if self.status().state != "live" {
            if matches!(req, Request::GetState) {
                // The UI starts before the connection is up; the welcome resync fills it in.
                return Ok(json!({
                    "devices": [], "notes": { "notes": [], "active": {} },
                    "discovery": { "found": [], "scanning": false },
                }));
            }
            return Err(format!("not connected to the Theater Show View server at {}", self.address));
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({ "type": "request", "id": id, "req": req }).to_string();
        if self.out.send(msg).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("client stopped".into());
        }
        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("connection to the server was lost".into()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err("the server did not answer in time".into())
            }
        }
    }

    fn fail_pending(&self, why: &str) {
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(why.to_string()));
        }
    }

    async fn run(self: Arc<Self>, mut out_rx: mpsc::UnboundedReceiver<String>) {
        let mut attempt: u32 = 0;
        let mut stop = self.stop.subscribe();
        loop {
            if *stop.borrow() {
                return;
            }
            self.set_status(|s| {
                s.state = "connecting";
                s.retry_in_ms = 0;
            });
            let result = tokio::select! {
                r = self.session(&mut out_rx) => r,
                _ = stop.changed() => return,
            };
            self.fail_pending("connection to the server was lost");
            let wait = match result {
                Ok(()) => {
                    attempt = 0;
                    backoff(1)
                }
                Err(Failure::Rejected(msg)) => {
                    self.set_status(|s| {
                        s.state = "rejected";
                        s.detail = msg;
                        s.role = None;
                        s.retry_in_ms = REJECTED_RETRY.as_millis() as u64;
                    });
                    REJECTED_RETRY
                }
                Err(Failure::Lost(msg)) => {
                    attempt = attempt.saturating_add(1);
                    let wait = backoff(attempt);
                    self.set_status(|s| {
                        s.state = "waiting";
                        s.detail = msg;
                        s.role = None;
                        s.retry_in_ms = wait.as_millis() as u64;
                    });
                    wait
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = stop.changed() => return,
            }
        }
    }

    async fn session(&self, out_rx: &mut mpsc::UnboundedReceiver<String>) -> Result<(), Failure> {
        let url = format!("ws://{}/ws", self.address);
        let (mut ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url.as_str()))
            .await
            .map_err(|_| Failure::Lost("connect timed out".into()))?
            .map_err(|e| Failure::Lost(format!("connect failed: {e}")))?;

        let hello = json!({ "type": "hello", "passcode": self.passcode, "client": self.client_name });
        ws.send(Message::text(hello.to_string())).await.map_err(lost)?;

        // Wait for welcome or refusal.
        let welcome: Value = loop {
            let msg = tokio::time::timeout(CONNECT_TIMEOUT, ws.next())
                .await
                .map_err(|_| Failure::Lost("server did not answer".into()))?
                .ok_or_else(|| Failure::Lost("server closed the connection".into()))?
                .map_err(lost)?;
            if let Message::Text(t) = msg {
                let v: Value = serde_json::from_str(&t).map_err(|e| Failure::Lost(e.to_string()))?;
                match v["type"].as_str() {
                    Some("welcome") => break v,
                    Some("error") => {
                        return Err(Failure::Rejected(v["message"].as_str().unwrap_or("refused").to_string()));
                    }
                    _ => {}
                }
            }
        };
        let role: Option<Role> = serde_json::from_value(welcome["role"].clone()).ok();
        // Requests queued while disconnected are stale; drop them.
        while out_rx.try_recv().is_ok() {}
        self.set_status(|s| {
            s.state = "live";
            s.detail.clear();
            s.server = welcome["server"].as_str().unwrap_or_default().to_string();
            s.role = role;
            s.retry_in_ms = 0;
        });
        self.emit.emit("resync", welcome["state"].clone());

        let mut ping = tokio::time::interval(PING_EVERY);
        let mut last_rx = Instant::now();
        loop {
            tokio::select! {
                msg = ws.next() => {
                    let msg = msg.ok_or_else(|| Failure::Lost("server closed the connection".into()))?.map_err(lost)?;
                    last_rx = Instant::now();
                    match msg {
                        Message::Text(t) => {
                            // The server's operator disconnected this app: don't rush back.
                            if let Ok(v) = serde_json::from_str::<Value>(&t)
                                && v["type"] == "error"
                                && v["disconnected"] == true
                            {
                                return Err(Failure::Rejected(v["message"].as_str().unwrap_or("refused").to_string()));
                            }
                            self.on_text(&t);
                        }
                        Message::Close(_) => return Err(Failure::Lost("server closed the connection".into())),
                        _ => {}
                    }
                }
                out = out_rx.recv() => {
                    let Some(out) = out else { return Ok(()) };
                    ws.send(Message::text(out)).await.map_err(lost)?;
                }
                _ = ping.tick() => {
                    if last_rx.elapsed() > SERVER_TIMEOUT {
                        return Err(Failure::Lost(format!("no response for {}s", SERVER_TIMEOUT.as_secs())));
                    }
                    ws.send(Message::Ping(Default::default())).await.map_err(lost)?;
                }
            }
        }
    }

    fn on_text(&self, t: &str) {
        let Ok(v) = serde_json::from_str::<Value>(t) else { return };
        match v["type"].as_str() {
            Some("event") => {
                if let Some(event) = v["event"].as_str() {
                    self.emit.emit(event, v["payload"].clone());
                }
            }
            Some("response") => {
                let Some(id) = v["id"].as_u64() else { return };
                if let Some(tx) = self.pending.lock().unwrap().remove(&id) {
                    let r = if v["ok"].as_bool() == Some(true) {
                        Ok(v["result"].clone())
                    } else {
                        Err(v["error"].as_str().unwrap_or("request failed").to_string())
                    };
                    let _ = tx.send(r);
                }
            }
            Some("resync") => self.emit.emit("resync", v["state"].clone()),
            _ => {}
        }
    }
}

enum Failure {
    Lost(String),
    Rejected(String),
}

fn lost(e: impl std::fmt::Display) -> Failure {
    Failure::Lost(e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_port() {
        assert_eq!(super::with_default_port("10.98.1.5"), "10.98.1.5:47100");
        assert_eq!(super::with_default_port(" 10.98.1.5:5000 "), "10.98.1.5:5000");
        assert_eq!(super::with_default_port("show-server.local"), "show-server.local:47100");
    }
}
