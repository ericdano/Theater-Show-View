//! Device connections.
//!
//! Every device runs in its own task with a simple, explicit lifecycle:
//!
//! ```text
//!   Connecting ──ok──▶ Live ──(socket error | heartbeat timeout)──▶ Waiting(backoff) ──▶ Connecting …
//! ```
//!
//! The task never gives up: it retries with exponential backoff (capped) until
//! the device is removed. Protocol logic (QLab, Eos, …) lives behind the
//! [`Protocol`] trait and never touches sockets or the UI directly; it only
//! queues outgoing messages and marks its state dirty. This replaces the old
//! Electron design where socket handling, plugin logic and DOM updates were
//! interleaved, and where a socket error simply closed the connection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rosc::OscMessage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;

use crate::notes::Notes;
use crate::osc::{SlipDecoder, flatten, slip_encode};
use crate::{Emit, eos, music, qlab, tmix};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Qlab,
    Eos,
    Theatremix,
    /// What Apple Music (or the system's media player) plays on this computer.
    Music,
}

impl DeviceKind {
    pub fn default_port(self) -> u16 {
        match self {
            DeviceKind::Qlab => 53000,
            DeviceKind::Eos => 3037,
            DeviceKind::Theatremix => 32000,
            DeviceKind::Music => 0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Qlab => "QLab",
            DeviceKind::Eos => "ETC Eos",
            DeviceKind::Theatremix => "TheatreMix",
            DeviceKind::Music => "Music",
        }
    }
    /// On this computer: no network connection.
    pub fn local(self) -> bool {
        matches!(self, DeviceKind::Music)
    }
    /// OSC over UDP datagrams rather than SLIP-framed TCP.
    pub fn udp(self) -> bool {
        matches!(self, DeviceKind::Theatremix)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub id: String,
    pub kind: DeviceKind,
    /// User-chosen name; when empty the device's own name is shown.
    #[serde(default)]
    pub name: String,
    pub host: String,
    pub port: u16,
    /// Plugin-specific settings, e.g. QLab `passcode`.
    #[serde(default)]
    pub fields: HashMap<String, String>,
    /// When false the device is kept (settings, cue list) but not connected.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Optional group shown in the device list, e.g. a theatre or venue.
    #[serde(default)]
    pub group: String,
}

/// Reject addresses that are plainly mistyped. A name made only of digits and
/// dots must be a full IPv4 address: "192.168.170" would otherwise be read as
/// 192.168.0.170 and silently never connect.
pub fn check_host(host: &str) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("an address is required".into());
    }
    if host.contains(char::is_whitespace) {
        return Err(format!("“{host}” is not a valid address"));
    }
    if host.chars().all(|c| c.is_ascii_digit() || c == '.') && host.parse::<std::net::Ipv4Addr>().is_err() {
        return Err(format!("“{host}” is not a complete IP address: it needs four numbers from 0 to 255, like 192.168.1.170"));
    }
    Ok(())
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    /// `connecting` | `live` | `waiting` | `off` (disconnected by the user)
    pub state: &'static str,
    /// Human-readable reason for the last disconnect, if any.
    pub detail: String,
    /// Consecutive failed attempts since the last successful connection.
    pub attempt: u32,
    /// When `waiting`, milliseconds until the next attempt.
    pub retry_in_ms: u64,
}

impl DeviceStatus {
    fn connecting(attempt: u32, detail: String) -> Self {
        Self { state: "connecting", detail, attempt, retry_in_ms: 0 }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    pub config: DeviceConfig,
    pub status: DeviceStatus,
    /// Device-reported name (e.g. Eos show name), shown when `config.name` is empty.
    pub default_name: String,
    /// Slow-changing data: workspaces, cue lists, cues.
    pub structure: Value,
    /// Fast-changing data: playheads, running cues, elapsed times.
    pub live: Value,
}

/// A cue-related event reported by a protocol, consumed by the notes engine.
#[derive(Debug, Clone, PartialEq)]
pub enum CueEvent {
    /// A cue was triggered (GO / fire).
    Fired { scope: String, cue_id: String },
    /// The playhead / pending cue moved to this cue (or None when cleared).
    Standby { scope: String, cue_id: Option<String> },
    /// A running cue's elapsed time moved from `before` (None: just started
    /// being watched) to `after`, in seconds. Drives timed notes.
    Progress { scope: String, cue_id: String, before: Option<f64>, after: f64 },
}

/// Something besides the notes that follows cues as they fire (the script).
pub trait CueListener: Send + Sync + 'static {
    fn on_cue_events(&self, events: &[CueEvent]);
}

/// Where a cue sits in an ordered cue list, used to work out which note is in effect.
pub trait CueIndex {
    /// Whether this device holds the show `scope` (a QLab workspace, the Eos or
    /// TheatreMix show). Notes in other scopes belong to other devices.
    fn owns(&self, scope: &str) -> bool;
    /// Returns (list id, position within that list's top-level order) for a cue.
    /// Cues nested in groups report the position of their top-level ancestor.
    fn locate(&self, scope: &str, cue_id: &str) -> Option<(String, usize)>;
    /// Current standby cue for each list in the scope.
    fn standby(&self, scope: &str) -> Vec<String>;
    /// Display info for a cue: (number, name).
    fn describe(&self, scope: &str, cue_id: &str) -> Option<(String, String)>;
    /// Seconds into `cue_id` while it is running (or paused); `None` when it
    /// isn't, or the device doesn't report elapsed time.
    fn elapsed(&self, _scope: &str, _cue_id: &str) -> Option<f64> {
        None
    }
}

/// Side effects a protocol callback may produce.
#[derive(Default)]
pub struct Io {
    pub out: Vec<OscMessage>,
    pub structure_dirty: bool,
    pub live_dirty: bool,
    pub cue_events: Vec<CueEvent>,
    pub default_name: Option<String>,
}

impl Io {
    pub fn send(&mut self, m: OscMessage) {
        self.out.push(m);
    }
}

pub trait Protocol: CueIndex + Send + 'static {
    /// Called on every fresh TCP connection. Must (re)request everything needed.
    fn on_connected(&mut self, io: &mut Io);
    fn on_message(&mut self, m: OscMessage, io: &mut Io);
    /// Called every [`TICK`] while connected.
    fn on_tick(&mut self, now: Instant, io: &mut Io);
    fn on_disconnected(&mut self, _io: &mut Io) {}
    /// Silence longer than this means the connection is dead.
    fn heartbeat_timeout(&self) -> Duration;
    fn set_field(&mut self, _key: &str, _value: &str, _io: &mut Io) {}
    fn structure(&self) -> Value;
    fn live(&self) -> Value;
}

pub const TICK: Duration = Duration::from_millis(100);
/// UI updates are coalesced to at most one per this interval.
const EMIT_INTERVAL: Duration = Duration::from_millis(50);
/// Cue-list structure can be large (a big QLab show is hundreds of KB) and is
/// relayed to every network client, so it is sent at most 4 times a second.
const STRUCTURE_INTERVAL: Duration = Duration::from_millis(250);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const BACKOFF_MIN: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(10);

pub fn backoff(attempt: u32) -> Duration {
    let ms = BACKOFF_MIN.as_millis() as u64 * 2u64.saturating_pow(attempt.saturating_sub(1).min(16));
    Duration::from_millis(ms.min(BACKOFF_MAX.as_millis() as u64))
}

pub fn make_protocol(cfg: &DeviceConfig) -> Box<dyn Protocol> {
    match cfg.kind {
        DeviceKind::Qlab => Box::new(qlab::Qlab::new(cfg)),
        DeviceKind::Eos => Box::new(eos::Eos::new(cfg)),
        DeviceKind::Theatremix => Box::new(tmix::TheatreMix::new(cfg)),
        DeviceKind::Music => Box::new(music::Music::new(cfg)),
    }
}

/// The connection to a device: SLIP-framed OSC over TCP, or OSC over UDP.
enum Link {
    Tcp { rd: OwnedReadHalf, wr: OwnedWriteHalf, decoder: SlipDecoder },
    /// Connected to the device's address, so only its datagrams arrive.
    Udp(UdpSocket),
    /// On this computer (Music): nothing to send or receive.
    Local,
}

impl Link {
    async fn open(host: &str, port: u16, udp: bool) -> Result<Link, String> {
        let connect = async {
            if udp {
                let target = tokio::net::lookup_host((host, port))
                    .await
                    .map_err(|e| format!("connect failed: {e}"))?
                    .find(|a| a.is_ipv4())
                    .ok_or_else(|| format!("connect failed: no IPv4 address for {host}"))?;
                let sock = UdpSocket::bind(("0.0.0.0", 0)).await.map_err(|e| format!("connect failed: {e}"))?;
                sock.connect(target).await.map_err(|e| format!("connect failed: {e}"))?;
                Ok(Link::Udp(sock))
            } else {
                let stream = TcpStream::connect((host, port)).await.map_err(|e| format!("connect failed: {e}"))?;
                let _ = stream.set_nodelay(true);
                let (rd, wr) = stream.into_split();
                Ok(Link::Tcp { rd, wr, decoder: SlipDecoder::default() })
            }
        };
        tokio::time::timeout(CONNECT_TIMEOUT, connect).await.map_err(|_| "connect timed out".to_string())?
    }

    async fn send(&mut self, msgs: Vec<OscMessage>) -> Result<(), String> {
        match self {
            Link::Tcp { wr, .. } => {
                let bytes: Vec<u8> = msgs.iter().flat_map(slip_encode).collect();
                match tokio::time::timeout(WRITE_TIMEOUT, wr.write_all(&bytes)).await {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(format!("write failed: {e}")),
                    Err(_) => Err("write timed out".into()),
                }
            }
            Link::Udp(sock) => {
                for m in msgs {
                    let bytes = rosc::encoder::encode(&rosc::OscPacket::Message(m)).map_err(|e| format!("encode failed: {e:?}"))?;
                    sock.send(&bytes).await.map_err(|e| format!("send failed: {e}"))?;
                }
                Ok(())
            }
            Link::Local => Ok(()),
        }
    }

    /// Wait for data and decode it. Cancel-safe (used in `select!`).
    async fn recv(&mut self, buf: &mut [u8]) -> Result<Vec<OscMessage>, String> {
        match self {
            Link::Tcp { rd, decoder, .. } => match rd.read(buf).await {
                Ok(0) => Err("device closed the connection".into()),
                Ok(n) => Ok(decoder.feed(&buf[..n])),
                Err(e) => Err(format!("read failed: {e}")),
            },
            Link::Udp(sock) => match sock.recv(buf).await {
                Ok(n) => {
                    let mut out = Vec::new();
                    if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                        flatten(packet, &mut out);
                    }
                    Ok(out)
                }
                // e.g. "connection refused" when nothing listens on the port.
                Err(e) => Err(format!("receive failed: {e}")),
            },
            Link::Local => std::future::pending().await,
        }
    }
}

#[derive(Debug)]
enum Cmd {
    Shutdown,
    Reconfigure(DeviceConfig),
    ReconnectNow,
    SetField(String, String),
    /// Notes changed: recompute which note is in effect and next for this device's shows.
    RefreshNotes,
}

enum SessionEnd {
    Lost(String),
    Reconnect,
    Reconfigure(DeviceConfig),
    Shutdown,
}

/// State shared between a device task and the manager (for snapshots on demand).
type Shared = Arc<Mutex<HashMap<String, DeviceSnapshot>>>;

struct Runner {
    cfg: DeviceConfig,
    proto: Box<dyn Protocol>,
    rx: mpsc::UnboundedReceiver<Cmd>,
    emit: Arc<dyn Emit>,
    shared: Shared,
    notes: Arc<Notes>,
    listeners: Vec<Arc<dyn CueListener>>,
    last_structure: Instant,
    /// The current session reached "live" (TCP connected, or UDP answered).
    reached_live: bool,
}

impl Runner {
    async fn run(mut self) {
        let mut attempt: u32 = 0;
        let mut detail = String::new();
        loop {
            if !self.cfg.enabled {
                // Disconnected by the user: hold no connection until re-enabled.
                self.set_status(DeviceStatus { state: "off", detail: String::new(), attempt: 0, retry_in_ms: 0 });
                match self.rx.recv().await {
                    None | Some(Cmd::Shutdown) => return,
                    Some(Cmd::Reconfigure(cfg)) => self.reconfigure(cfg),
                    Some(Cmd::SetField(k, v)) => {
                        self.cfg.fields.insert(k.clone(), v.clone());
                        let mut io = Io::default();
                        self.proto.set_field(&k, &v, &mut io);
                    }
                    Some(Cmd::ReconnectNow) => {}
                    Some(Cmd::RefreshNotes) => self.notes.refresh_from(&*self.proto, &self.emit),
                }
                attempt = 0;
                detail.clear();
                continue;
            }
            self.set_status(DeviceStatus::connecting(attempt, detail.clone()));
            self.reached_live = false;
            let opened = if self.cfg.kind.local() { Ok(Link::Local) } else { Link::open(&self.cfg.host, self.cfg.port, self.cfg.kind.udp()).await };
            let end = match opened {
                Ok(link) => self.session(link).await,
                Err(e) => SessionEnd::Lost(e),
            };
            // Only a session that went live resets the backoff. (A UDP "connection"
            // always opens, even with nothing listening.)
            if self.reached_live {
                attempt = 0;
            }

            let mut io = Io::default();
            self.proto.on_disconnected(&mut io);
            self.publish(&mut io, true);

            match end {
                SessionEnd::Shutdown => return,
                SessionEnd::Reconnect => {
                    detail = "reconnecting".into();
                    continue;
                }
                SessionEnd::Reconfigure(cfg) => {
                    self.reconfigure(cfg);
                    detail.clear();
                    attempt = 0;
                    continue;
                }
                SessionEnd::Lost(reason) => {
                    log::info!("{} {}: {reason}", self.cfg.kind.label(), self.cfg.host);
                    detail = reason;
                    attempt = attempt.saturating_add(1);
                }
            }

            // Back off, but stay responsive to commands.
            let wait = backoff(attempt);
            self.set_status(DeviceStatus {
                state: "waiting",
                detail: detail.clone(),
                attempt,
                retry_in_ms: wait.as_millis() as u64,
            });
            let sleep = tokio::time::sleep(wait);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    _ = &mut sleep => break,
                    cmd = self.rx.recv() => match cmd {
                        None | Some(Cmd::Shutdown) => return,
                        Some(Cmd::ReconnectNow) => { attempt = 0; break; }
                        Some(Cmd::Reconfigure(cfg)) => { self.reconfigure(cfg); attempt = 0; detail.clear(); break; }
                        Some(Cmd::SetField(k, v)) => {
                            self.cfg.fields.insert(k.clone(), v.clone());
                            let mut io = Io::default();
                            self.proto.set_field(&k, &v, &mut io);
                        }
                        Some(Cmd::RefreshNotes) => self.notes.refresh_from(&*self.proto, &self.emit),
                    }
                }
            }
        }
    }

    fn reconfigure(&mut self, cfg: DeviceConfig) {
        let kind_changed = cfg.kind != self.cfg.kind;
        self.cfg = cfg;
        if kind_changed {
            self.proto = make_protocol(&self.cfg);
        } else {
            for (k, v) in self.cfg.fields.clone() {
                let mut io = Io::default();
                self.proto.set_field(&k, &v, &mut io);
            }
        }
        if let Some(s) = self.shared.lock().unwrap().get_mut(&self.cfg.id) {
            s.config = self.cfg.clone();
        }
    }

    async fn session(&mut self, mut link: Link) -> SessionEnd {
        let mut buf = vec![0u8; 64 * 1024];
        let mut last_rx = Instant::now();
        let mut last_emit = Instant::now() - EMIT_INTERVAL;
        let mut pending = Io::default();
        let label = self.cfg.kind.label();

        // TCP is live once connected. UDP has no connection: it's live when the
        // device first answers.
        let mut live = !matches!(link, Link::Udp(_));
        if live {
            self.reached_live = true;
            log::info!("{label} {}: connected", self.cfg.host);
            self.set_status(DeviceStatus { state: "live", detail: String::new(), attempt: 0, retry_in_ms: 0 });
        } else {
            self.set_status(DeviceStatus::connecting(0, "waiting for a reply".into()));
        }
        self.proto.on_connected(&mut pending);

        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            // Flush anything the protocol queued.
            if !pending.out.is_empty() {
                let out = std::mem::take(&mut pending.out);
                for m in &out {
                    log::trace!("{} tx {} {:?}", self.cfg.host, m.addr, m.args);
                }
                if let Err(e) = link.send(out).await {
                    return SessionEnd::Lost(e);
                }
            }
            // A GO or standby change goes out at once; elapsed-time progress waits its turn.
            let urgent = pending.cue_events.iter().any(|e| !matches!(e, CueEvent::Progress { .. }));
            if last_emit.elapsed() >= EMIT_INTERVAL || urgent {
                self.publish(&mut pending, false);
                last_emit = Instant::now();
            }

            tokio::select! {
                r = link.recv(&mut buf) => match r {
                    Ok(msgs) => {
                        last_rx = Instant::now();
                        if !live && !msgs.is_empty() {
                            live = true;
                            self.reached_live = true;
                            log::info!("{label} {}: connected", self.cfg.host);
                            self.set_status(DeviceStatus { state: "live", detail: String::new(), attempt: 0, retry_in_ms: 0 });
                        }
                        for m in msgs {
                            log::trace!("{} rx {} {:?}", self.cfg.host, m.addr, m.args);
                            self.proto.on_message(m, &mut pending);
                        }
                    }
                    Err(e) => return SessionEnd::Lost(e),
                },
                _ = tick.tick() => {
                    let now = Instant::now();
                    if now.duration_since(last_rx) > self.proto.heartbeat_timeout() {
                        return SessionEnd::Lost(format!(
                            "no response for {}s", self.proto.heartbeat_timeout().as_secs()
                        ));
                    }
                    self.proto.on_tick(now, &mut pending);
                },
                cmd = self.rx.recv() => match cmd {
                    None | Some(Cmd::Shutdown) => return SessionEnd::Shutdown,
                    Some(Cmd::ReconnectNow) => return SessionEnd::Reconnect,
                    Some(Cmd::Reconfigure(cfg)) => {
                        let needs_reconnect = cfg.host != self.cfg.host
                            || cfg.port != self.cfg.port
                            || cfg.kind != self.cfg.kind
                            || cfg.enabled != self.cfg.enabled;
                        if needs_reconnect {
                            return SessionEnd::Reconfigure(cfg);
                        }
                        self.reconfigure(cfg);
                        pending.structure_dirty = true;
                    }
                    Some(Cmd::SetField(k, v)) => {
                        self.cfg.fields.insert(k.clone(), v.clone());
                        self.proto.set_field(&k, &v, &mut pending);
                    }
                    Some(Cmd::RefreshNotes) => self.notes.refresh_from(&*self.proto, &self.emit),
                },
            }
        }
    }

    /// Push dirty state to the UI and forward cue events to the notes engine.
    fn publish(&mut self, io: &mut Io, force: bool) {
        let id = self.cfg.id.clone();
        if let Some(name) = io.default_name.take() {
            if let Some(s) = self.shared.lock().unwrap().get_mut(&id) {
                s.default_name = name.clone();
            }
            self.emit.emit("device-name", json!({ "id": id, "defaultName": name }));
        }
        let send_structure =
            force || (io.structure_dirty && self.last_structure.elapsed() >= STRUCTURE_INTERVAL);
        if send_structure {
            self.last_structure = Instant::now();
            io.structure_dirty = false;
            let structure = self.proto.structure();
            if let Some(s) = self.shared.lock().unwrap().get_mut(&id) {
                s.structure = structure.clone();
            }
            self.emit.emit("device-structure", json!({ "id": id, "structure": structure }));
            self.notes.refresh_from(&*self.proto, &self.emit);
        }
        if io.live_dirty || send_structure {
            let live = self.proto.live();
            if let Some(s) = self.shared.lock().unwrap().get_mut(&id) {
                s.live = live.clone();
            }
            self.emit.emit("device-live", json!({ "id": id, "live": live }));
        }
        if !io.cue_events.is_empty() {
            let events: Vec<CueEvent> = std::mem::take(&mut io.cue_events);
            self.notes.on_cue_events(&events, &*self.proto, &self.emit);
            for l in &self.listeners {
                l.on_cue_events(&events);
            }
        }
        io.live_dirty = false;
    }

    fn set_status(&self, status: DeviceStatus) {
        let mut shared = self.shared.lock().unwrap();
        if let Some(s) = shared.get_mut(&self.cfg.id) {
            if s.status == status {
                return;
            }
            s.status = status.clone();
        }
        drop(shared);
        self.emit.emit("device-status", json!({ "id": self.cfg.id, "status": status }));
    }
}

/// Owns all device tasks.
pub struct DeviceManager {
    senders: Mutex<HashMap<String, mpsc::UnboundedSender<Cmd>>>,
    shared: Shared,
    emit: Arc<dyn Emit>,
    notes: Arc<Notes>,
    store: Option<std::path::PathBuf>,
    listeners: Mutex<Vec<Arc<dyn CueListener>>>,
}

impl DeviceManager {
    pub fn new(emit: Arc<dyn Emit>, notes: Arc<Notes>, store: Option<std::path::PathBuf>) -> Self {
        Self { senders: Mutex::default(), shared: Arc::default(), emit, notes, store, listeners: Mutex::default() }
    }

    /// Also send cue events to `l` (for devices started from now on).
    pub fn add_listener(&self, l: Arc<dyn CueListener>) {
        self.listeners.lock().unwrap().push(l);
    }

    /// Load saved devices and start them.
    pub fn load(&self) {
        let Some(path) = &self.store else { return };
        let configs: Vec<DeviceConfig> = crate::store::load_json(path).unwrap_or_default();
        log::info!("loading {} saved devices", configs.len());
        for c in configs {
            self.spawn(c);
        }
    }

    fn save(&self) {
        let Some(path) = &self.store else { return };
        let shared = self.shared.lock().unwrap();
        let mut configs: Vec<&DeviceConfig> = shared.values().map(|s| &s.config).collect();
        configs.sort_by(|a, b| a.id.cmp(&b.id));
        if let Err(e) = crate::store::save_json(path, &configs) {
            log::error!("could not save devices: {e}");
        }
    }

    fn spawn(&self, cfg: DeviceConfig) -> DeviceSnapshot {
        let (tx, rx) = mpsc::unbounded_channel();
        let snapshot = DeviceSnapshot {
            config: cfg.clone(),
            status: DeviceStatus::connecting(0, String::new()),
            default_name: cfg.kind.label().to_string(),
            structure: Value::Null,
            live: Value::Null,
        };
        self.shared.lock().unwrap().insert(cfg.id.clone(), snapshot.clone());
        self.senders.lock().unwrap().insert(cfg.id.clone(), tx);
        // Before the device's own news: apps already connected (TV screens,
        // iPads) learn of it here, or a board showing it finds nothing.
        self.emit.emit("device-added", json!({ "device": snapshot }));
        let runner = Runner {
            proto: make_protocol(&cfg),
            cfg,
            rx,
            emit: self.emit.clone(),
            shared: self.shared.clone(),
            notes: self.notes.clone(),
            listeners: self.listeners.lock().unwrap().clone(),
            last_structure: Instant::now() - STRUCTURE_INTERVAL,
            reached_live: false,
        };
        crate::spawn(runner.run());
        snapshot
    }

    pub fn add(&self, kind: DeviceKind, host: String, port: Option<u16>, name: String, group: String) -> Result<DeviceSnapshot, String> {
        // A Music device reads this computer: it has no address of its own.
        let host = if kind.local() { "localhost".to_string() } else { host.trim().to_string() };
        check_host(&host)?;
        if kind.local() {
            if self.shared.lock().unwrap().values().any(|s| s.config.kind == kind) {
                return Err(format!("{} is already added", kind.label()));
            }
        } else if self.find(kind, &host).is_some() {
            return Err(format!("{} at {host} is already added", kind.label()));
        }
        let cfg = DeviceConfig {
            id: uuid::Uuid::new_v4().to_string(),
            kind,
            name,
            host,
            port: port.unwrap_or(kind.default_port()),
            fields: HashMap::new(),
            enabled: true,
            group: group.trim().to_string(),
        };
        let snap = self.spawn(cfg);
        self.save();
        Ok(snap)
    }

    pub fn find(&self, kind: DeviceKind, host: &str) -> Option<String> {
        self.shared
            .lock()
            .unwrap()
            .values()
            .find(|s| s.config.kind == kind && s.config.host == host)
            .map(|s| s.config.id.clone())
    }

    pub fn update(&self, mut cfg: DeviceConfig) -> Result<(), String> {
        cfg.host = cfg.host.trim().to_string();
        cfg.group = cfg.group.trim().to_string();
        check_host(&cfg.host)?;
        {
            let mut shared = self.shared.lock().unwrap();
            let s = shared.get_mut(&cfg.id).ok_or("no such device")?;
            s.config = cfg.clone();
        }
        self.command(&cfg.id, Cmd::Reconfigure(cfg.clone()))?;
        self.save();
        self.emit.emit("device-config", json!({ "config": cfg }));
        Ok(())
    }

    pub fn set_field(&self, id: &str, key: String, value: String) -> Result<(), String> {
        let cfg = {
            let mut shared = self.shared.lock().unwrap();
            let s = shared.get_mut(id).ok_or("no such device")?;
            s.config.fields.insert(key.clone(), value.clone());
            s.config.clone()
        };
        self.command(id, Cmd::SetField(key, value))?;
        self.save();
        self.emit.emit("device-config", json!({ "config": cfg }));
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        if let Some(tx) = self.senders.lock().unwrap().remove(id) {
            let _ = tx.send(Cmd::Shutdown);
        }
        self.shared.lock().unwrap().remove(id).ok_or("no such device")?;
        self.save();
        self.emit.emit("device-removed", json!({ "id": id }));
        Ok(())
    }

    pub fn reconnect(&self, id: &str) -> Result<(), String> {
        self.command(id, Cmd::ReconnectNow)
    }

    /// After notes change, have every device recompute the note in effect and
    /// the next note (each device knows its own cue order).
    pub fn refresh_notes(&self) {
        for tx in self.senders.lock().unwrap().values() {
            let _ = tx.send(Cmd::RefreshNotes);
        }
    }

    fn command(&self, id: &str, cmd: Cmd) -> Result<(), String> {
        let senders = self.senders.lock().unwrap();
        let tx = senders.get(id).ok_or("no such device")?;
        tx.send(cmd).map_err(|_| "device task has stopped".to_string())
    }

    pub fn snapshots(&self) -> Vec<DeviceSnapshot> {
        let mut v: Vec<DeviceSnapshot> = self.shared.lock().unwrap().values().cloned().collect();
        v.sort_by(|a, b| a.config.host.cmp(&b.config.host).then(a.config.id.cmp(&b.config.id)));
        v
    }

    /// Stop every device task (saved devices are kept on disk).
    pub fn shutdown(&self) {
        for (_, tx) in self.senders.lock().unwrap().drain() {
            let _ = tx.send(Cmd::Shutdown);
        }
        self.shared.lock().unwrap().clear();
    }

    pub fn configs(&self) -> Vec<DeviceConfig> {
        self.shared.lock().unwrap().values().map(|s| s.config.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_millis(500));
        assert_eq!(backoff(2), Duration::from_millis(1000));
        assert_eq!(backoff(3), Duration::from_millis(2000));
        assert_eq!(backoff(10), BACKOFF_MAX);
        assert_eq!(backoff(1000), BACKOFF_MAX);
    }
}

#[cfg(test)]
mod host_tests {
    use super::check_host;

    #[test]
    fn rejects_incomplete_ip_addresses() {
        assert!(check_host("192.168.1.170").is_ok());
        assert!(check_host("qlab-mac.local").is_ok());
        assert!(check_host("10.98.1.5").is_ok());
        assert!(check_host("192.168.170").is_err());
        assert!(check_host("192.168.1.300").is_err());
        assert!(check_host("192.168.1.").is_err());
        assert!(check_host("").is_err());
        assert!(check_host("10.0.0.1 extra").is_err());
    }
}
