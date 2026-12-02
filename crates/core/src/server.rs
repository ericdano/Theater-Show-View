//! Share a [`Core`] with Cue View apps over the network.
//!
//! Apps connect by address (no Bonjour or broadcast needed, so it works across
//! routed subnets) with a WebSocket at `ws://<server>:<port>/ws` and speak JSON:
//!
//! ```text
//! app → server  {"type":"hello","passcode":"…","client":"Stage Left iPad"}
//! server → app  {"type":"welcome","role":"view"|"edit","server":"…","protocol":1,"state":{…}}
//!               or {"type":"error","message":"wrong passcode"} and the socket closes
//! app → server  {"type":"request","id":7,"req":{"cmd":"save_note",…}}
//! server → app  {"type":"response","id":7,"ok":true,"result":…}  /  {"ok":false,"error":"…"}
//! server → app  {"type":"event","event":"device-live","payload":{…}}   (every change, as it happens)
//! server → app  {"type":"resync","state":{…}}   (if an app fell behind and events were dropped)
//! ```
//!
//! Every event carries the full current value for its key (a device's whole
//! status, structure or live state; all notes), so events are idempotent and a
//! client that missed some can always catch up from a resync.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::response::IntoResponse;
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::{Core, Emit, Request, Role};

pub const DEFAULT_PORT: u16 = 47100;
pub const PROTOCOL: u32 = 1;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(5);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);
/// Events buffered per client before it is considered behind (then resynced).
const BACKLOG: usize = 4096;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    /// Passcode for watching. Empty: anyone who can connect may watch.
    pub view_passcode: String,
    /// Passcode for editing notes and devices. Empty: every client may edit.
    pub edit_passcode: String,
    /// Shown to apps, e.g. "FOH Mac mini".
    pub name: String,
}

impl ServerConfig {
    /// Edit passcode → edit. View passcode (or none set) → view, or edit when no
    /// edit passcode is set. Anything else is refused.
    pub fn role_for(&self, passcode: &str) -> Option<Role> {
        if !self.edit_passcode.is_empty() && passcode == self.edit_passcode {
            return Some(Role::Edit);
        }
        if !self.view_passcode.is_empty() && passcode != self.view_passcode {
            return None;
        }
        Some(if self.edit_passcode.is_empty() { Role::Edit } else { Role::View })
    }
}

/// Forwards engine events to every connected app.
struct Relay(broadcast::Sender<Utf8Bytes>);

impl Emit for Relay {
    fn emit(&self, event: &str, payload: Value) {
        if self.0.receiver_count() == 0 {
            return;
        }
        let text = json!({ "type": "event", "event": event, "payload": payload }).to_string();
        let _ = self.0.send(text.into());
    }
}

struct Shared {
    core: Arc<Core>,
    cfg: ServerConfig,
    events: broadcast::Sender<Utf8Bytes>,
    clients: AtomicUsize,
    stop: tokio::sync::watch::Sender<bool>,
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl ServerHandle {
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::Relaxed)
    }
    /// Stop listening and disconnect every app.
    pub fn stop(self) {
        let _ = self.shared.stop.send(true);
        self.task.abort();
    }
}

/// Start listening. Returns once the port is bound (so bind errors are reported).
pub async fn start(core: Arc<Core>, cfg: ServerConfig) -> Result<ServerHandle, String> {
    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .map_err(|e| format!("could not listen on {}: {e}", cfg.listen))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let (events, _) = broadcast::channel(BACKLOG);
    core.emit.add(Arc::new(Relay(events.clone())));
    let (stop, _) = tokio::sync::watch::channel(false);
    let shared = Arc::new(Shared { core, cfg, events, clients: AtomicUsize::new(0), stop });
    let app = Router::new()
        .route("/ws", get(upgrade))
        .route("/", get(|| async { "Cue View server. Connect with the Cue View app." }))
        .with_state(shared.clone());
    log::info!("Cue View server listening on {addr}");
    let task = crate::spawn(async move {
        if let Err(e) = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await {
            log::error!("server stopped: {e}");
        }
    });
    Ok(ServerHandle { addr, shared, task })
}

async fn upgrade(
    ws: WebSocketUpgrade,
    State(shared): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| session(socket, shared, peer))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMsg {
    Hello {
        #[serde(default)]
        passcode: String,
        #[serde(default)]
        client: String,
    },
    Request {
        id: u64,
        req: Request,
    },
}

fn text(v: Value) -> Message {
    Message::Text(v.to_string().into())
}

async fn session(mut socket: WebSocket, shared: Arc<Shared>, peer: SocketAddr) {
    // 1. Hello with passcode.
    let (role, client) = match tokio::time::timeout(HELLO_TIMEOUT, socket.recv()).await {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<ClientMsg>(&t) {
            Ok(ClientMsg::Hello { passcode, client }) => match shared.cfg.role_for(&passcode) {
                Some(role) => (role, client),
                None => {
                    log::warn!("{peer}: wrong passcode");
                    // Slow down guessing.
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let _ = socket.send(text(json!({ "type": "error", "message": "wrong passcode" }))).await;
                    return;
                }
            },
            _ => return,
        },
        _ => return,
    };

    // 2. Subscribe before taking the snapshot so no change falls in between.
    let mut events = shared.events.subscribe();
    let welcome = json!({
        "type": "welcome", "role": role, "server": shared.cfg.name,
        "protocol": PROTOCOL, "state": shared.core.state(),
    });
    if socket.send(text(welcome)).await.is_err() {
        return;
    }
    let n = shared.clients.fetch_add(1, Ordering::Relaxed) + 1;
    log::info!("{peer} connected as {role:?} ({}); {n} client(s)", if client.is_empty() { "app" } else { &client });
    shared.core.emit.emit("server-clients", json!({ "count": n }));

    let mut ping = tokio::time::interval(PING_EVERY);
    let mut last_seen = Instant::now();
    let mut stop = shared.stop.subscribe();
    loop {
        tokio::select! {
            _ = stop.changed() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            msg = socket.recv() => {
                let Some(Ok(msg)) = msg else { break };
                last_seen = Instant::now();
                match msg {
                    Message::Text(t) => {
                        let reply = match serde_json::from_str::<ClientMsg>(&t) {
                            Ok(ClientMsg::Request { id, req }) => match shared.core.handle(req, role).await {
                                Ok(result) => json!({ "type": "response", "id": id, "ok": true, "result": result }),
                                Err(error) => json!({ "type": "response", "id": id, "ok": false, "error": error }),
                            },
                            Ok(ClientMsg::Hello { .. }) => continue,
                            Err(e) => json!({ "type": "error", "message": format!("bad message: {e}") }),
                        };
                        if socket.send(text(reply)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            ev = events.recv() => match ev {
                Ok(t) => {
                    if socket.send(Message::Text(t)).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    log::warn!("{peer} fell behind; resyncing");
                    if socket.send(text(json!({ "type": "resync", "state": shared.core.state() }))).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = ping.tick() => {
                if last_seen.elapsed() > CLIENT_TIMEOUT {
                    log::info!("{peer} timed out");
                    break;
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
        }
    }
    let n = shared.clients.fetch_sub(1, Ordering::Relaxed) - 1;
    log::info!("{peer} disconnected; {n} client(s)");
    shared.core.emit.emit("server-clients", json!({ "count": n }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(view: &str, edit: &str) -> ServerConfig {
        ServerConfig { listen: "127.0.0.1:0".parse().unwrap(), view_passcode: view.into(), edit_passcode: edit.into(), name: "t".into() }
    }

    #[test]
    fn roles() {
        let c = cfg("crew", "sm");
        assert_eq!(c.role_for("sm"), Some(Role::Edit));
        assert_eq!(c.role_for("crew"), Some(Role::View));
        assert_eq!(c.role_for(""), None);
        assert_eq!(c.role_for("nope"), None);
        // No view passcode: anyone may watch; editing still needs the edit passcode.
        assert_eq!(cfg("", "sm").role_for(""), Some(Role::View));
        // No edit passcode: whoever may watch may also edit.
        assert_eq!(cfg("crew", "").role_for("crew"), Some(Role::Edit));
        assert_eq!(cfg("crew", "").role_for("x"), None);
        assert_eq!(cfg("", "").role_for(""), Some(Role::Edit));
    }
}
