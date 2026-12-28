//! Share a [`Core`] with Theater Show View apps over the network.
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
//! The server's operator can disconnect an app: it gets
//! `{"type":"error","message":"…","disconnected":true}`, and that app (its
//! address and device name) is refused, like a wrong passcode, until allowed
//! again or the server restarts. Otherwise it would simply reconnect.
//!
//! Every event carries the full current value for its key (a device's whole
//! status, structure or live state; all notes), so events are idempotent and a
//! client that missed some can always catch up from a resync.
//!
//! Any other address serves the app's own pages (see [`crate::web`]), so a
//! browser at `http://<server>:<port>/?board=<name>` shows a Stage view board
//! full screen: a TV screen (kiosk). It connects back to `/ws` like an app.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::{Deserialize, Serialize};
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
/// Told to an app the operator disconnected, now and whenever it tries again.
const DISCONNECTED: &str = "Disconnected by the server. Ask whoever runs it to allow this device again.";

/// An app the operator disconnected.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub address: IpAddr,
    pub name: String,
}

/// An app connected to this server, as the operator sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: u64,
    /// The name the app gave (its "name for this device"), or empty.
    pub name: String,
    pub address: IpAddr,
    pub role: Role,
    /// Unix time in ms.
    pub since: u64,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    /// Passcode for watching. Empty: anyone who can connect may watch.
    pub view_passcode: String,
    /// Passcode for editing notes and devices. Empty: every client may edit.
    pub edit_passcode: String,
    /// Shown to apps, e.g. "FOH Mac mini".
    pub name: String,
    /// Talk (the built-in Mumble server) on this port (0: 64738), or off.
    pub talk_port: Option<u16>,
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
    /// For apps looking for servers: the same on all of this server's addresses.
    id: String,
    events: broadcast::Sender<Utf8Bytes>,
    clients: AtomicUsize,
    stop: tokio::sync::watch::Sender<bool>,
    next_id: AtomicU64,
    /// Connected apps, with a way to drop each.
    sessions: Mutex<BTreeMap<u64, (SessionInfo, tokio::sync::watch::Sender<bool>)>>,
    /// Apps the operator disconnected, by address and device name: refused until allowed again.
    blocked: Mutex<BTreeSet<Blocked>>,
}

impl Shared {
    fn clients_changed(&self) {
        let n = self.clients.load(Ordering::Relaxed);
        self.core.emit.emit("server-clients", json!({ "count": n }));
    }
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
    /// The Bonjour announcement apps find the server by (goodbye when dropped).
    _announcer: Option<crate::finder::Announcer>,
}

impl ServerHandle {
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::Relaxed)
    }

    /// The apps connected now, longest-connected first.
    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.shared.sessions.lock().unwrap().values().map(|(i, _)| i.clone()).collect()
    }

    /// Apps refused after being disconnected.
    pub fn blocked(&self) -> Vec<Blocked> {
        self.shared.blocked.lock().unwrap().iter().cloned().collect()
    }

    /// Drop an app and refuse it (same address and device name) until
    /// [`allow`](Self::allow)ed or the server restarts. False if `id` is gone.
    pub fn disconnect(&self, id: u64) -> bool {
        let sessions = self.shared.sessions.lock().unwrap();
        let Some((info, _)) = sessions.get(&id) else { return false };
        let b = Blocked { address: info.address, name: info.name.clone() };
        for (i, kick) in sessions.values() {
            if i.address == b.address && i.name == b.name {
                let _ = kick.send(true);
            }
        }
        log::info!("disconnected {} ({})", b.address, if b.name.is_empty() { "app" } else { &b.name });
        self.shared.blocked.lock().unwrap().insert(b);
        true
    }

    /// Let a disconnected app connect again.
    pub fn allow(&self, b: &Blocked) {
        self.shared.blocked.lock().unwrap().remove(b);
        self.shared.clients_changed();
    }
    /// Stop listening and disconnect every app.
    pub fn stop(self) {
        self.shared.core.intercom.stop();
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
    // Camera video goes to apps over UDP on the same port number.
    core.cameras.set_udp_port(addr.port());
    match cfg.talk_port {
        Some(port) => core.intercom.start(crate::intercom::TalkConfig {
            port,
            name: cfg.name.clone(),
            view_passcode: cfg.view_passcode.clone(),
            edit_passcode: cfg.edit_passcode.clone(),
        }),
        None => core.intercom.stop(),
    }
    let (events, _) = broadcast::channel(BACKLOG);
    core.emit.add(Arc::new(Relay(events.clone())));
    let (stop, _) = tokio::sync::watch::channel(false);
    let shared = Arc::new(Shared {
        core,
        cfg,
        id: crate::finder::new_id(),
        events,
        clients: AtomicUsize::new(0),
        stop,
        next_id: AtomicU64::new(1),
        sessions: Mutex::default(),
        blocked: Mutex::default(),
    });
    let app = Router::new()
        .route("/ws", get(upgrade))
        .route("/server-info", get(server_info))
        .fallback(get(page))
        .with_state(shared.clone());
    log::info!("Theater Show View server listening on {addr}");
    let task = crate::spawn(async move {
        if let Err(e) = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await {
            log::error!("server stopped: {e}");
        }
    });
    let announcer = crate::finder::Announcer::start(&shared.cfg.name, &shared.id, addr.port())
        .map_err(|e| log::warn!("server: can't announce on the local network: {e}"))
        .ok();
    Ok(ServerHandle { addr, shared, task, _announcer: announcer })
}

/// Who this is, for apps looking for servers (no passcode needed: just the name).
async fn server_info(State(shared): State<Arc<Shared>>) -> Response {
    let body = crate::finder::info(&shared.cfg.name, &shared.id, shared.cfg.talk_port.is_some());
    ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-cache")], body.to_string()).into_response()
}

async fn upgrade(
    ws: WebSocketUpgrade,
    State(shared): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| session(socket, shared, peer))
}

/// The app's pages, for browsers (TV screens). Unknown page addresses get the
/// app itself, which works out what to show from the address.
async fn page(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let found = crate::web::file(path).map(|f| (f, path.starts_with("_app/immutable/")));
    let found = found.or_else(|| {
        let page = path.is_empty() || !path.rsplit('/').next().unwrap_or_default().contains('.');
        page.then(|| crate::web::file("index.html")).flatten().map(|f| (f, false))
    });
    match found {
        // File names under _app/immutable change with their contents.
        Some(((bytes, kind), immutable)) => {
            let cache = if immutable { "public, max-age=31536000, immutable" } else { "no-cache" };
            ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache)], bytes).into_response()
        }
        None if path.is_empty() => {
            "Theater Show View server. Connect with the Theater Show View app. (TV screens: this build has no pages; run npm run build, then build the server.)"
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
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
    // An app the operator disconnected is refused (slowly, like a wrong passcode).
    let me = Blocked { address: peer.ip(), name: client.trim().to_string() };
    if shared.blocked.lock().unwrap().contains(&me) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let _ = socket.send(text(json!({ "type": "error", "message": DISCONNECTED, "disconnected": true }))).await;
        return;
    }

    // 2. Subscribe before taking the snapshot so no change falls in between.
    let mut events = shared.events.subscribe();
    let welcome = json!({
        "type": "welcome", "role": role, "server": shared.cfg.name,
        "protocol": PROTOCOL, "state": shared.core.state(),
    });
    if socket.send(text(welcome)).await.is_err() {
        return;
    }
    let id = shared.next_id.fetch_add(1, Ordering::Relaxed);
    let holder = format!("app{id}");
    let (kick_tx, mut kick) = tokio::sync::watch::channel(false);
    let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let info = SessionInfo { id, name: client.trim().to_string(), address: peer.ip(), role, since };
    shared.sessions.lock().unwrap().insert(id, (info, kick_tx));
    let n = shared.clients.fetch_add(1, Ordering::Relaxed) + 1;
    log::info!("{peer} connected as {role:?} ({}); {n} client(s)", if client.is_empty() { "app" } else { &client });
    shared.clients_changed();

    let mut ping = tokio::time::interval(PING_EVERY);
    let mut last_seen = Instant::now();
    let mut stop = shared.stop.subscribe();
    // Cameras this app watches, stopped when it goes (rather than when the video times out).
    let mut watching: Vec<String> = Vec::new();
    loop {
        tokio::select! {
            _ = stop.changed() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            _ = kick.changed() => {
                let _ = socket.send(text(json!({ "type": "error", "message": DISCONNECTED, "disconnected": true }))).await;
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
            msg = socket.recv() => {
                let Some(Ok(msg)) = msg else { break };
                last_seen = Instant::now();
                match msg {
                    Message::Text(t) => {
                        let reply = match serde_json::from_str::<ClientMsg>(&t) {
                            Ok(ClientMsg::Request { id, mut req }) => {
                                req.set_holder(&holder);
                                let watch = matches!(req, Request::WatchCamera { .. } | Request::ListenAudio { .. });
                                if let Request::StopWatching { session } = &req {
                                    watching.retain(|s| s != session);
                                }
                                match shared.core.handle(req, role).await {
                                    Ok(result) => {
                                        if watch && let Some(s) = result["session"].as_str() {
                                            watching.push(s.to_string());
                                        }
                                        json!({ "type": "response", "id": id, "ok": true, "result": result })
                                    }
                                    Err(error) => json!({ "type": "response", "id": id, "ok": false, "error": error }),
                                }
                            }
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
    shared.sessions.lock().unwrap().remove(&id);
    // An app that goes stops being the script follower.
    shared.core.script.unfollow(&holder);
    for s in watching {
        shared.core.cameras.stop_watching(&s);
    }
    let n = shared.clients.fetch_sub(1, Ordering::Relaxed) - 1;
    log::info!("{peer} disconnected; {n} client(s)");
    shared.clients_changed();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(view: &str, edit: &str) -> ServerConfig {
        ServerConfig { listen: "127.0.0.1:0".parse().unwrap(), view_passcode: view.into(), edit_passcode: edit.into(), name: "t".into(), talk_port: None }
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
