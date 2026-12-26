//! Cameras: RTSP video from IP cameras, and USB cameras plugged into this
//! computer, relayed to Theater Show View apps over WebRTC.
//!
//! The server (or a standalone app) stores each camera's RTSP address and pulls
//! its H.264 video only while someone is watching: one RTSP connection per
//! camera however many apps watch it. The video is not re-encoded. It is cut
//! into WebRTC packets and sent to each watching app, whose web view plays it
//! with a fraction of a second of delay.
//!
//! Signalling uses the existing requests: an app sends a WebRTC offer with
//! [`Request::WatchCamera`](crate::Request::WatchCamera) and gets the answer
//! back. Media then flows over UDP directly between this computer and the app,
//! on one port for every viewer: the server's own port number (47100 by
//! default), so routed networks need just that UDP port opened.
//!
//! A new viewer's picture starts at the camera's next key frame, since an RTSP
//! camera can't be asked for one. Cameras that send a key frame every second or
//! two start quickest.
//!
//! A USB camera (see [`crate::usbcam`]) is encoded to H.264 on this computer,
//! only while someone watches, and makes a key frame whenever a viewer joins.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};

use crate::Emit;
use crate::audio::{AudioSources, Packet};
use crate::device::backoff;

/// Keep pulling a camera this long after its last viewer leaves, so switching
/// panels or a brief reconnect doesn't restart the camera connection.
const LINGER: Duration = Duration::from_secs(15);
/// No video for this long: reconnect to the camera.
const STALL: Duration = Duration::from_secs(10);
/// Most apps watching at once (all cameras together).
const MAX_VIEWERS: usize = 64;
/// Frames queued for the sender before frames are skipped (to the next key frame).
const QUEUE: usize = 256;
/// RTP timestamps are 90 kHz for video.
const CLOCK: i64 = 90_000;

/// A camera as stored. The password never leaves this computer: apps see
/// [`CameraInfo`] instead.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CameraConfig {
    pub id: String,
    pub name: String,
    /// `rtsp://host[:port]/path`, without user name or password.
    pub url: String,
    pub username: String,
    pub password: String,
    /// A USB camera on this computer instead of an RTSP address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<UsbSource>,
    /// An audio source (see [`crate::audio`]) heard with this camera; empty = none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub audio: String,
}

/// A USB camera plugged into the computer running the show.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UsbSource {
    /// The system's id for the camera.
    pub device: String,
    /// Its name when chosen, to show while it is unplugged.
    pub device_name: String,
    /// Picture size asked for (1920×1080 or 1280×720); the camera may give another.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl UsbSource {
    fn settings(&self) -> crate::usbcam::Settings {
        let (width, height) = if self.width == 0 || self.height == 0 { (1280, 720) } else { (self.width, self.height) };
        crate::usbcam::Settings { width, height, fps: if self.fps == 0 { 30 } else { self.fps.clamp(5, 60) } }
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CameraStatus {
    /// `idle` (nobody watching) | `connecting` | `live` | `waiting` (retrying after an error)
    pub state: &'static str,
    pub detail: String,
    /// Picture size, once known (0 before).
    pub width: u32,
    pub height: u32,
    /// Apps watching now.
    pub viewers: usize,
}

/// What apps are told about a camera.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CameraInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub username: String,
    pub has_password: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<UsbSource>,
    /// The audio source heard with it; empty = none.
    pub audio: String,
    pub status: CameraStatus,
}

/// Split `rtsp://user:pass@host/path` into the address without credentials,
/// and the user name and password (empty when not given). Checks the address.
pub fn split_url(input: &str) -> Result<(String, String, String), String> {
    let input = input.trim();
    let mut url = url::Url::parse(input).map_err(|_| format!("“{input}” is not an RTSP address (rtsp://camera-address/path)"))?;
    if url.scheme() != "rtsp" {
        return Err("the camera address must start with rtsp://".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the camera address has no host".into());
    }
    let decode = |s: &str| percent_decode(s);
    let user = decode(url.username());
    let pass = url.password().map(decode).unwrap_or_default();
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Ok((url.to_string(), user, pass))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One H.264 access unit (Annex B, SPS/PPS before every key frame).
struct Frame {
    data: Arc<[u8]>,
    /// RTP time, 90 kHz, continuous across camera reconnects.
    ts: i64,
    key: bool,
    /// `profile_idc` from the camera's SPS (66 baseline, 77 main, 100 high).
    profile: u8,
}

enum HubMsg {
    Add(Box<Peer>),
    Remove(String),
    /// Close every viewer of a camera (it was removed or changed).
    DropCamera(String),
    Frame(String, Arc<Frame>),
    /// An Opus packet from an audio source.
    Audio(String, Arc<Packet>),
    Packet { local: SocketAddr, source: SocketAddr, data: Vec<u8> },
    Shutdown,
}

struct Cam {
    config: CameraConfig,
    status: CameraStatus,
    /// Stops the running RTSP puller.
    pull: Option<watch::Sender<bool>>,
    /// Last RTP time sent, so a new camera connection continues from it.
    last_ts: i64,
    /// When the last viewer left (the puller stops [`LINGER`] later).
    empty_since: Option<Instant>,
    /// Asks a running USB camera for a key frame.
    key: Option<Arc<AtomicBool>>,
}

impl Cam {
    fn new(config: CameraConfig) -> Cam {
        Cam { config, status: idle(), pull: None, last_ts: 0, empty_since: None, key: None }
    }
}

#[derive(Default)]
struct Sockets {
    /// Port the sockets are bound to (as asked; 0 = any).
    port: u16,
    list: Vec<(SocketAddr, Arc<UdpSocket>, tokio::task::JoinHandle<()>)>,
}

struct Shared {
    emit: Arc<dyn Emit>,
    path: Option<PathBuf>,
    cams: Mutex<Vec<Cam>>,
    /// UDP port for WebRTC (the server's port; 0 when not sharing).
    want_port: Mutex<u16>,
    sockets: Mutex<Sockets>,
    hub: Mutex<Option<mpsc::Sender<HubMsg>>>,
    /// Viewer sessions → camera id (empty for listen-only sessions).
    sessions: Mutex<BTreeMap<String, String>>,
    /// Sessions that hear an audio source → its id.
    listening: Mutex<BTreeMap<String, String>>,
    audio: Mutex<Option<AudioSources>>,
}

/// The cameras of a [`Core`](crate::Core).
#[derive(Clone)]
pub struct Cameras(Arc<Shared>);

impl Cameras {
    pub fn new(emit: Arc<dyn Emit>, path: Option<PathBuf>) -> Self {
        let saved: Vec<CameraConfig> = path.as_ref().and_then(|p| crate::store::load_json(p)).unwrap_or_default();
        let cams = saved
            .into_iter()
            .map(Cam::new)
            .collect();
        Cameras(Arc::new(Shared {
            emit,
            path,
            cams: Mutex::new(cams),
            want_port: Mutex::new(0),
            sockets: Mutex::default(),
            hub: Mutex::new(None),
            sessions: Mutex::default(),
            listening: Mutex::default(),
            audio: Mutex::new(None),
        }))
    }

    /// Use this UDP port for video (call before anyone watches; the server passes its own port).
    pub fn set_udp_port(&self, port: u16) {
        *self.0.want_port.lock().unwrap() = port;
    }

    pub fn snapshot(&self) -> Vec<CameraInfo> {
        self.0.snapshot()
    }

    /// The cameras as saved, passwords included (for show files; never sent to apps).
    pub fn configs(&self) -> Vec<CameraConfig> {
        self.0.cams.lock().unwrap().iter().map(|c| c.config.clone()).collect()
    }

    pub fn add(&self, name: String, url: &str, username: String, password: String) -> Result<CameraInfo, String> {
        let (url, u, p) = split_url(url)?;
        self.push(CameraConfig {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.trim().to_string(),
            url,
            username: if username.trim().is_empty() { u } else { username.trim().to_string() },
            password: if password.is_empty() { p } else { password },
            usb: None,
            audio: String::new(),
        })
    }

    /// Add a USB camera plugged into this computer.
    pub fn add_usb(&self, name: String, source: UsbSource) -> Result<CameraInfo, String> {
        check_usb(&source)?;
        let name = if name.trim().is_empty() { source.device_name.clone() } else { name.trim().to_string() };
        self.push(CameraConfig { id: uuid::Uuid::new_v4().to_string(), name, usb: Some(source), ..Default::default() })
    }

    fn push(&self, config: CameraConfig) -> Result<CameraInfo, String> {
        let id = config.id.clone();
        self.0.cams.lock().unwrap().push(Cam::new(config));
        self.0.save();
        self.0.changed();
        Ok(self.snapshot().into_iter().find(|c| c.id == id).expect("just added"))
    }

    /// Change a camera. `password: None` keeps the saved one.
    pub fn update(&self, id: &str, name: String, url: &str, username: String, password: Option<String>) -> Result<(), String> {
        let (url, u, p) = split_url(url)?;
        self.change(id, |c| {
            c.name = name.trim().to_string();
            c.url = url;
            c.username = if username.trim().is_empty() { u } else { username.trim().to_string() };
            if let Some(pw) = password {
                c.password = pw;
            } else if !p.is_empty() {
                c.password = p;
            }
            c.usb = None;
        })
    }

    /// Change a camera into (or keep it as) a USB camera on this computer.
    pub fn update_usb(&self, id: &str, name: String, source: UsbSource) -> Result<(), String> {
        check_usb(&source)?;
        self.change(id, |c| {
            c.name = if name.trim().is_empty() { source.device_name.clone() } else { name.trim().to_string() };
            c.url.clear();
            c.username.clear();
            c.password.clear();
            c.usb = Some(source);
        })
    }

    fn change(&self, id: &str, f: impl FnOnce(&mut CameraConfig)) -> Result<(), String> {
        let restart = {
            let mut cams = self.0.cams.lock().unwrap();
            let cam = cams.iter_mut().find(|c| c.config.id == id).ok_or("no such camera")?;
            let mut c = cam.config.clone();
            f(&mut c);
            let source_changed = (c.url.as_str(), c.username.as_str(), c.password.as_str(), &c.usb)
                != (cam.config.url.as_str(), cam.config.username.as_str(), cam.config.password.as_str(), &cam.config.usb);
            cam.config = c;
            if source_changed && let Some(stop) = cam.pull.take() {
                let _ = stop.send(true);
                true
            } else {
                false
            }
        };
        self.0.save();
        if restart {
            Shared::start_pull(&self.0, id);
        }
        self.0.changed();
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        {
            let mut cams = self.0.cams.lock().unwrap();
            let i = cams.iter().position(|c| c.config.id == id).ok_or("no such camera")?;
            let cam = cams.remove(i);
            if let Some(stop) = cam.pull {
                let _ = stop.send(true);
            }
        }
        self.0.send(HubMsg::DropCamera(id.to_string()));
        self.0.sessions.lock().unwrap().retain(|_, c| c != id);
        self.0.save();
        self.0.changed();
        Ok(())
    }

    /// Hear audio sources with cameras and in Listen panels: packets from
    /// `audio` go to the sessions that hear them.
    pub fn set_audio(&self, audio: AudioSources) {
        let weak = Arc::downgrade(&self.0);
        audio.set_sink(Arc::new(move |id: &str, p: Arc<Packet>| {
            if let Some(s) = weak.upgrade() {
                s.send(HubMsg::Audio(id.to_string(), p));
            }
        }));
        *self.0.audio.lock().unwrap() = Some(audio);
    }

    /// Hear an audio source with a camera (empty: none).
    pub fn set_camera_audio(&self, id: &str, audio: &str) -> Result<(), String> {
        if !audio.is_empty() && !self.audio().is_some_and(|a| a.exists(audio)) {
            return Err("that audio source was removed".into());
        }
        self.change(id, |c| c.audio = audio.to_string())?;
        // Apps watching reconnect, and hear the new source.
        self.0.send(HubMsg::DropCamera(id.to_string()));
        Ok(())
    }

    /// An audio source was removed: cameras stop using it.
    pub fn forget_audio(&self, audio: &str) {
        let ids: Vec<String> =
            self.0.cams.lock().unwrap().iter().filter(|c| c.config.audio == audio).map(|c| c.config.id.clone()).collect();
        for id in ids {
            let _ = self.change(&id, |c| c.audio.clear());
            self.0.send(HubMsg::DropCamera(id));
        }
    }

    fn audio(&self) -> Option<AudioSources> {
        self.0.audio.lock().unwrap().clone()
    }

    /// Answer an app's WebRTC offer to listen to an audio source: `{ session, answer }`.
    pub async fn listen(&self, audio: &str, offer: &str) -> Result<Value, String> {
        if !self.audio().is_some_and(|a| a.exists(audio)) {
            return Err("that audio source was removed".into());
        }
        self.session(String::new(), Some(audio.to_string()), offer).await
    }

    /// Answer an app's WebRTC offer to watch a camera: `{ session, answer }`.
    pub async fn watch(&self, id: &str, offer: &str) -> Result<Value, String> {
        let audio = {
            let cams = self.0.cams.lock().unwrap();
            let Some(c) = cams.iter().find(|c| c.config.id == id) else {
                return Err("that camera was removed".into());
            };
            c.config.audio.clone()
        };
        let audio = (!audio.is_empty() && self.audio().is_some_and(|a| a.exists(&audio))).then_some(audio);
        self.session(id.to_string(), audio, offer).await
    }

    async fn session(&self, camera: String, audio: Option<String>, offer: &str) -> Result<Value, String> {
        let id = camera.as_str();
        if self.0.sessions.lock().unwrap().len() >= MAX_VIEWERS {
            return Err(format!("too many apps are watching cameras (at most {MAX_VIEWERS})"));
        }
        let offer = SdpOffer::from_sdp_string(offer).map_err(|e| format!("bad video offer: {e}"))?;
        let locals = self.0.ensure_sockets().await?;
        let hub = self.0.ensure_hub();

        let mut rtc = RtcConfig::new()
            .set_ice_lite(true)
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(Instant::now());
        for addr in &locals {
            if let Ok(c) = Candidate::host(*addr, "udp") {
                let _ = rtc.add_local_candidate(c);
            }
        }
        let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| format!("could not accept the video offer: {e}"))?;
        let session = uuid::Uuid::new_v4().to_string();
        let peer = Peer {
            session: session.clone(),
            camera: id.to_string(),
            audio: audio.clone(),
            rtc,
            mid: None,
            pt: None,
            amid: None,
            apt: None,
            connected: false,
            started: false,
            next: Instant::now(),
            created: Instant::now(),
        };
        self.0.sessions.lock().unwrap().insert(session.clone(), id.to_string());
        if hub.try_send(HubMsg::Add(Box::new(peer))).is_err() {
            self.0.sessions.lock().unwrap().remove(&session);
            return Err("video is busy; try again".into());
        }
        if let Some(a) = &audio {
            self.0.listening.lock().unwrap().insert(session.clone(), a.clone());
            if let Some(sources) = self.audio() {
                sources.listener_joined(a);
            }
        }
        if !id.is_empty() {
            self.0.viewer_joined(id);
        }
        Ok(json!({ "session": session, "answer": answer.to_sdp_string() }))
    }

    /// An app stopped watching.
    pub fn stop_watching(&self, session: &str) {
        self.0.send(HubMsg::Remove(session.to_string()));
    }

    /// Stop every camera connection and viewer (used when switching modes).
    pub fn shutdown(&self) {
        for c in self.0.cams.lock().unwrap().iter_mut() {
            if let Some(stop) = c.pull.take() {
                let _ = stop.send(true);
            }
        }
        if let Some(hub) = self.0.hub.lock().unwrap().take() {
            let _ = hub.try_send(HubMsg::Shutdown);
        }
        for (_, _, reader) in std::mem::take(&mut self.0.sockets.lock().unwrap().list) {
            reader.abort();
        }
    }
}

fn idle() -> CameraStatus {
    CameraStatus { state: "idle", ..Default::default() }
}

impl Shared {
    fn snapshot(&self) -> Vec<CameraInfo> {
        self.cams
            .lock()
            .unwrap()
            .iter()
            .map(|c| CameraInfo {
                id: c.config.id.clone(),
                name: c.config.name.clone(),
                url: c.config.url.clone(),
                username: c.config.username.clone(),
                has_password: !c.config.password.is_empty(),
                usb: c.config.usb.clone(),
                audio: c.config.audio.clone(),
                status: c.status.clone(),
            })
            .collect()
    }

    fn changed(&self) {
        self.emit.emit("cameras", json!({ "cameras": self.snapshot() }));
    }

    fn save(&self) {
        if let Some(p) = &self.path {
            let list: Vec<CameraConfig> = self.cams.lock().unwrap().iter().map(|c| c.config.clone()).collect();
            if let Err(e) = crate::store::save_json(p, &list) {
                log::error!("could not save cameras: {e}");
            }
        }
    }

    fn send(&self, msg: HubMsg) {
        if let Some(hub) = self.hub.lock().unwrap().as_ref() {
            let _ = hub.try_send(msg);
        }
    }

    fn set_status(&self, id: &str, f: impl FnOnce(&mut CameraStatus)) {
        let changed = {
            let mut cams = self.cams.lock().unwrap();
            let Some(c) = cams.iter_mut().find(|c| c.config.id == id) else { return };
            let before = c.status.clone();
            f(&mut c.status);
            c.status != before
        };
        if changed {
            self.changed();
        }
    }

    fn viewer_joined(self: &Arc<Self>, id: &str) {
        let start = {
            let mut cams = self.cams.lock().unwrap();
            let Some(c) = cams.iter_mut().find(|c| c.config.id == id) else { return };
            c.status.viewers += 1;
            c.empty_since = None;
            if let Some(k) = &c.key {
                k.store(true, Ordering::Relaxed);
            }
            c.pull.is_none()
        };
        if start {
            Shared::start_pull(self, id);
        }
        self.changed();
    }

    fn viewer_left(&self, session: &str) {
        if let Some(a) = self.listening.lock().unwrap().remove(session)
            && let Some(sources) = self.audio.lock().unwrap().clone()
        {
            sources.listener_left(&a);
        }
        let Some(id) = self.sessions.lock().unwrap().remove(session) else { return };
        {
            let mut cams = self.cams.lock().unwrap();
            let Some(c) = cams.iter_mut().find(|c| c.config.id == id) else { return };
            c.status.viewers = c.status.viewers.saturating_sub(1);
            if c.status.viewers == 0 {
                c.empty_since = Some(Instant::now());
            }
        }
        self.changed();
    }

    fn start_pull(self: &Arc<Self>, id: &str) {
        let (tx, rx) = watch::channel(false);
        {
            let mut cams = self.cams.lock().unwrap();
            let Some(c) = cams.iter_mut().find(|c| c.config.id == id) else { return };
            if c.status.viewers == 0 {
                return;
            }
            c.pull = Some(tx);
        }
        crate::spawn(pull(Arc::downgrade(self), id.to_string(), rx));
    }

    /// Bind a UDP socket on each of this computer's IPv4 addresses (once, or
    /// again when the addresses or the wanted port changed and nobody is
    /// watching). Returns the addresses to offer as WebRTC candidates.
    async fn ensure_sockets(self: &Arc<Self>) -> Result<Vec<SocketAddr>, String> {
        let want = *self.want_port.lock().unwrap();
        let ips = local_ipv4s();
        {
            let mut s = self.sockets.lock().unwrap();
            let idle = self.sessions.lock().unwrap().is_empty();
            if s.port != want && idle {
                for (_, _, reader) in std::mem::take(&mut s.list) {
                    reader.abort();
                }
                s.port = want;
            }
        }
        let missing: Vec<IpAddr> = {
            let s = self.sockets.lock().unwrap();
            ips.iter().filter(|ip| !s.list.iter().any(|(a, _, _)| a.ip() == **ip)).copied().collect()
        };
        let hub = self.ensure_hub();
        for ip in missing {
            let socket = match UdpSocket::bind(SocketAddr::new(ip, want)).await {
                Ok(s) => s,
                Err(e) if want != 0 => {
                    log::warn!("video: UDP port {want} on {ip} is taken ({e}); using another");
                    match UdpSocket::bind(SocketAddr::new(ip, 0)).await {
                        Ok(s) => s,
                        Err(e) => {
                            log::warn!("video: can't use {ip}: {e}");
                            continue;
                        }
                    }
                }
                Err(e) => {
                    log::warn!("video: can't use {ip}: {e}");
                    continue;
                }
            };
            let Ok(local) = socket.local_addr() else { continue };
            let socket = Arc::new(socket);
            let reader = crate::spawn(read_socket(socket.clone(), local, hub.clone()));
            self.sockets.lock().unwrap().list.push((local, socket, reader));
        }
        let s = self.sockets.lock().unwrap();
        // Current addresses only: a socket on an address this computer no longer has is useless.
        let addrs: Vec<SocketAddr> = s.list.iter().map(|(a, _, _)| *a).filter(|a| ips.contains(&a.ip())).collect();
        if addrs.is_empty() {
            return Err("no network to send video on".into());
        }
        Ok(addrs)
    }

    fn ensure_hub(self: &Arc<Self>) -> mpsc::Sender<HubMsg> {
        let mut hub = self.hub.lock().unwrap();
        if let Some(h) = hub.as_ref()
            && !h.is_closed()
        {
            return h.clone();
        }
        let (tx, rx) = mpsc::channel(QUEUE * 4);
        crate::spawn(run_hub(Arc::downgrade(self), rx));
        *hub = Some(tx.clone());
        tx
    }

    fn socket_for(&self, source: SocketAddr) -> Option<Arc<UdpSocket>> {
        let s = self.sockets.lock().unwrap();
        s.list.iter().find(|(a, _, _)| *a == source).or_else(|| s.list.first()).map(|(_, s, _)| s.clone())
    }
}

/// IPv4 addresses to receive video viewers on: every interface's, loopback last.
fn local_ipv4s() -> Vec<IpAddr> {
    let mut v: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() => Some(IpAddr::V4(a.ip)),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
    v
}

async fn read_socket(socket: Arc<UdpSocket>, local: SocketAddr, hub: mpsc::Sender<HubMsg>) {
    let mut buf = vec![0u8; 2048];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((n, source)) => {
                let msg = HubMsg::Packet { local, source, data: buf[..n].to_vec() };
                if hub.send(msg).await.is_err() {
                    return;
                }
            }
            // Windows reports an ICMP "port unreachable" from an earlier send as a receive error.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => continue,
            Err(e) => {
                log::warn!("video: receive on {local} failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// One app watching one camera.
struct Peer {
    session: String,
    /// Empty for a listen-only session.
    camera: String,
    /// The audio source this session hears.
    audio: Option<String>,
    rtc: Rtc,
    mid: Option<Mid>,
    pt: Option<Pt>,
    amid: Option<Mid>,
    apt: Option<Pt>,
    connected: bool,
    /// Frames are sent from the first key frame after connecting.
    started: bool,
    /// When `rtc` next wants a timeout.
    next: Instant,
    created: Instant,
}

/// An app that never connects (blocked UDP, wrong address) is dropped after this.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

impl Peer {
    /// Drain the engine after a change: send packets, note events, find the next timeout.
    /// False when the peer is finished.
    fn drive(&mut self, shared: &Shared) -> bool {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    self.next = t;
                    return self.rtc.is_alive();
                }
                Ok(Output::Transmit(t)) => {
                    if let Some(sock) = shared.socket_for(t.source) {
                        // Best effort: UDP, and the engine resends what matters.
                        let _ = sock.try_send_to(&t.contents, t.destination);
                    }
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => self.connected = true,
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => return false,
                    Event::MediaAdded(m) if m.kind == MediaKind::Video => self.mid = Some(m.mid),
                    Event::MediaAdded(m) if m.kind == MediaKind::Audio => self.amid = Some(m.mid),
                    _ => {}
                },
                Err(e) => {
                    log::info!("video: viewer {} ended: {e}", short(&self.session));
                    return false;
                }
            }
        }
    }

    /// The payload type to send: H.264 that can be fragmented (packetization
    /// mode 1), preferably with the camera's own profile.
    fn choose_pt(&mut self, profile: u8) -> Option<Pt> {
        if self.pt.is_some() {
            return self.pt;
        }
        let mid = self.mid?;
        let writer = self.rtc.writer(mid)?;
        let h264: Vec<(Pt, Option<u8>, Option<u32>)> = writer
            .payload_params()
            .filter(|p| p.spec().codec == Codec::H264)
            .map(|p| (p.pt(), p.spec().format.packetization_mode, p.spec().format.profile_level_id))
            .collect();
        let mode1 = |p: &&(Pt, Option<u8>, Option<u32>)| p.1 == Some(1);
        let pick = h264
            .iter()
            .filter(mode1)
            .find(|p| p.2.is_some_and(|id| (id >> 16) as u8 == profile))
            .or_else(|| h264.iter().find(mode1))
            .or_else(|| h264.first())
            .map(|p| p.0);
        self.pt = pick;
        pick
    }

    /// Send one frame. False when the peer is finished.
    fn write(&mut self, f: &Frame, shared: &Shared) -> bool {
        if !self.connected || self.mid.is_none() {
            return true;
        }
        if !self.started {
            if !f.key {
                return true;
            }
            self.started = true;
        }
        let Some(pt) = self.choose_pt(f.profile) else { return true };
        let Some(writer) = self.mid.and_then(|m| self.rtc.writer(m)) else { return true };
        if let Err(e) = writer.write(pt, Instant::now(), MediaTime::from_90khz(f.ts as u64), f.data.clone()) {
            log::warn!("video: send failed: {e}");
        }
        self.drive(shared)
    }
}

impl Peer {
    /// Send one Opus packet. False when the peer is finished.
    fn write_audio(&mut self, p: &Packet, shared: &Shared) -> bool {
        if !self.connected {
            return true;
        }
        let Some(mid) = self.amid else { return true };
        if self.apt.is_none() {
            self.apt = self
                .rtc
                .writer(mid)
                .and_then(|w| w.payload_params().find(|x| x.spec().codec == Codec::Opus).map(|x| x.pt()));
        }
        let Some(pt) = self.apt else { return true };
        let Some(writer) = self.rtc.writer(mid) else { return true };
        let time = MediaTime::new(p.ts, Frequency::FORTY_EIGHT_KHZ);
        if let Err(e) = writer.write(pt, Instant::now(), time, p.data.to_vec()) {
            log::warn!("audio: send failed: {e}");
        }
        self.drive(shared)
    }
}

fn short(s: &str) -> &str {
    s.get(..8).unwrap_or(s)
}

/// Sends every camera's frames to its viewers, and runs their WebRTC engines.
async fn run_hub(shared: Weak<Shared>, mut rx: mpsc::Receiver<HubMsg>) {
    let mut peers: Vec<Box<Peer>> = Vec::new();
    loop {
        let next = peers.iter().map(|p| p.next).min().unwrap_or_else(|| Instant::now() + Duration::from_secs(1));
        let msg = tokio::select! {
            m = rx.recv() => match m {
                Some(m) => Some(m),
                None => break,
            },
            _ = tokio::time::sleep_until(next.into()) => None,
        };
        let Some(shared) = shared.upgrade() else { break };
        let mut ended: Vec<String> = Vec::new();
        match msg {
            None => {
                let now = Instant::now();
                for p in peers.iter_mut().filter(|p| p.next <= now) {
                    let alive = p.rtc.handle_input(Input::Timeout(now)).is_ok() && p.drive(&shared);
                    let stuck = !p.connected && p.created.elapsed() > CONNECT_TIMEOUT;
                    if !alive || stuck {
                        ended.push(p.session.clone());
                    }
                }
            }
            Some(HubMsg::Shutdown) => {
                for p in &mut peers {
                    p.rtc.disconnect();
                }
                break;
            }
            Some(HubMsg::Add(mut p)) => {
                if p.drive(&shared) {
                    log::info!("video: viewer {} watching", short(&p.session));
                    peers.push(p);
                } else {
                    ended.push(p.session.clone());
                }
            }
            Some(HubMsg::Remove(session)) => ended.push(session),
            Some(HubMsg::DropCamera(id)) => ended.extend(peers.iter().filter(|p| p.camera == id).map(|p| p.session.clone())),
            Some(HubMsg::Audio(id, pkt)) => {
                for p in peers.iter_mut().filter(|p| p.audio.as_deref() == Some(id.as_str())) {
                    if !p.write_audio(&pkt, &shared) {
                        ended.push(p.session.clone());
                    }
                }
            }
            Some(HubMsg::Frame(id, f)) => {
                for p in peers.iter_mut().filter(|p| p.camera == id) {
                    if !p.write(&f, &shared) {
                        ended.push(p.session.clone());
                    }
                }
            }
            Some(HubMsg::Packet { local, source, data }) => {
                let Ok(contents) = data.as_slice().try_into() else { continue };
                let input = Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents });
                if let Some(p) = peers.iter_mut().find(|p| p.rtc.accepts(&input)) {
                    let alive = p.rtc.handle_input(input).is_ok() && p.drive(&shared);
                    if !alive {
                        ended.push(p.session.clone());
                    }
                }
            }
        }
        for session in ended {
            if let Some(i) = peers.iter().position(|p| p.session == session) {
                let mut p = peers.remove(i);
                p.rtc.disconnect();
                let _ = p.drive(&shared);
                log::info!("video: viewer {} left", short(&session));
            }
            shared.viewer_left(&session);
        }
    }
}

/// Pull one camera's video while anyone watches it (and for [`LINGER`] after),
/// reconnecting with backoff.
async fn pull(shared: Weak<Shared>, id: String, mut stop: watch::Receiver<bool>) {
    let mut attempt: u32 = 0;
    loop {
        let Some(s) = shared.upgrade() else { return };
        // Nobody has watched for a while: stop until someone does.
        let (config, base, done) = {
            let mut cams = s.cams.lock().unwrap();
            let Some(c) = cams.iter_mut().find(|c| c.config.id == id) else { return };
            let done = c.status.viewers == 0 && c.empty_since.is_some_and(|t| t.elapsed() >= LINGER);
            if done {
                c.pull = None;
            }
            (c.config.clone(), c.last_ts, done)
        };
        if done || *stop.borrow() {
            s.set_status(&id, |st| {
                st.state = "idle";
                st.detail.clear();
            });
            return;
        }
        // The last error stays up while retrying, so it can be read.
        s.set_status(&id, |st| st.state = "connecting");
        drop(s);
        let result = tokio::select! {
            r = async {
                match &config.usb {
                    Some(usb) => stream_usb(&shared, &id, usb, base).await,
                    None => stream_camera(&shared, &id, &config, base).await,
                }
            } => r,
            _ = stop.changed() => return,
        };
        let Some(s) = shared.upgrade() else { return };
        let wait = match result {
            // Stopped because nobody is watching: loop round to go idle.
            Ok(()) => {
                attempt = 0;
                Duration::ZERO
            }
            Err(e) => {
                attempt = attempt.saturating_add(1);
                let wait = backoff(attempt);
                let what = config.usb.as_ref().map_or(config.url.as_str(), |u| u.device_name.as_str());
                log::warn!("camera {}: {e}", if config.name.is_empty() { what } else { &config.name });
                s.set_status(&id, |st| {
                    st.state = "waiting";
                    st.detail = e;
                });
                wait
            }
        };
        drop(s);
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = stop.changed() => return,
        }
    }
}

/// One RTSP session. Ok when it ended because nobody watches any more.
async fn stream_camera(shared: &Weak<Shared>, id: &str, cfg: &CameraConfig, base: i64) -> Result<(), String> {
    use retina::client::{PlayOptions, Session, SessionOptions, SetupOptions, TcpTransportOptions, Transport};
    use retina::codec::{CodecItem, FrameFormat, ParametersRef};

    let url = url::Url::parse(&cfg.url).map_err(|e| format!("bad address: {e}"))?;
    let creds = (!cfg.username.is_empty() || !cfg.password.is_empty())
        .then(|| retina::client::Credentials { username: cfg.username.clone(), password: cfg.password.clone() });
    let opts = SessionOptions::default().creds(creds).user_agent("Theater Show View".into());
    let mut session = tokio::time::timeout(STALL, Session::describe(url, opts))
        .await
        .map_err(|_| "the camera did not answer".to_string())?
        .map_err(|e| friendly(&e.to_string()))?;
    let streams = session.streams();
    let Some(i) = streams.iter().position(|s| s.media() == "video" && s.encoding_name().eq_ignore_ascii_case("h264")) else {
        let codecs: Vec<String> = streams.iter().filter(|s| s.media() == "video").map(|s| s.encoding_name().to_uppercase()).collect();
        return Err(if codecs.is_empty() {
            "the camera sent no video stream".into()
        } else {
            format!("the camera sends {} video; set it to H.264", codecs.join("/"))
        });
    };
    let size = |p: Option<ParametersRef<'_>>| match p {
        Some(ParametersRef::Video(v)) => Some((v.pixel_dimensions(), v.extra_data().get(1).copied().unwrap_or(0))),
        _ => None,
    };
    let mut known = size(session.streams()[i].parameters());
    session
        .setup(i, SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())).frame_format(FrameFormat::SIMPLE))
        .await
        .map_err(|e| friendly(&e.to_string()))?;
    let playing = session.play(PlayOptions::default()).await.map_err(|e| friendly(&e.to_string()))?;
    let mut demuxed = Box::pin(playing.demuxed().map_err(|e| e.to_string())?);

    let Some(s) = shared.upgrade() else { return Ok(()) };
    let hub = s.ensure_hub();
    s.set_status(id, |st| {
        st.state = "live";
        st.detail.clear();
        if let Some(((w, h), _)) = known {
            (st.width, st.height) = (w, h);
        }
    });
    drop(s);

    // RTP time continues from the last session's, a frame's length later.
    let offset = base + CLOCK / 10;
    let mut first: Option<i64> = None;
    // After a dropped frame, skip to the next key frame (the rest would be garbage).
    let mut need_key = false;
    let mut check = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            item = tokio::time::timeout(STALL, demuxed.next()) => {
                let item = item.map_err(|_| "no video from the camera".to_string())?;
                let item = item.ok_or("the camera ended the stream")?.map_err(|e| friendly(&e.to_string()))?;
                let CodecItem::VideoFrame(f) = item else { continue };
                if f.has_new_parameters() {
                    known = size(demuxed.streams()[i].parameters());
                    if let (Some(((w, h), _)), Some(s)) = (known, shared.upgrade()) {
                        s.set_status(id, |st| (st.width, st.height) = (w, h));
                    }
                }
                let t = f.timestamp().elapsed();
                let start = *first.get_or_insert(t);
                let ts = offset + (t - start) * CLOCK / i64::from(f.timestamp().clock_rate().get());
                let key = f.is_random_access_point();
                if need_key && !key {
                    continue;
                }
                need_key = false;
                let frame = Frame { data: f.into_data().into(), ts, key, profile: known.map_or(0, |k| k.1) };
                if let Some(s) = shared.upgrade()
                    && let Some(c) = s.cams.lock().unwrap().iter_mut().find(|c| c.config.id == id)
                {
                    c.last_ts = ts;
                }
                if hub.try_send(HubMsg::Frame(id.to_string(), Arc::new(frame))).is_err() {
                    need_key = true;
                }
            }
            _ = check.tick() => {
                let Some(s) = shared.upgrade() else { return Ok(()) };
                let cams = s.cams.lock().unwrap();
                let Some(c) = cams.iter().find(|c| c.config.id == id) else { return Ok(()) };
                if c.status.viewers == 0 && c.empty_since.is_some_and(|t| t.elapsed() >= LINGER) {
                    return Ok(());
                }
            }
        }
    }
}

fn check_usb(source: &UsbSource) -> Result<(), String> {
    if !crate::usbcam::SUPPORTED {
        return Err("USB cameras work on a Mac or Windows computer running the show".into());
    }
    if source.device.is_empty() {
        return Err("choose a USB camera".into());
    }
    Ok(())
}

/// A USB camera, stopped off the async runtime when dropped (stopping one can take a moment).
struct UsbCapture(Option<crate::usbcam::Capture>);

impl Drop for UsbCapture {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            std::thread::spawn(move || drop(c));
        }
    }
}

/// Clears a camera's key-frame request when its USB capture ends.
struct ForgetKey<'a>(&'a Weak<Shared>, &'a str);

impl Drop for ForgetKey<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.0.upgrade()
            && let Some(c) = s.cams.lock().unwrap().iter_mut().find(|c| c.config.id == self.1)
        {
            c.key = None;
        }
    }
}

/// One run of a USB camera. Ok when it ended because nobody watches any more.
async fn stream_usb(shared: &Weak<Shared>, id: &str, src: &UsbSource, base: i64) -> Result<(), String> {
    use crate::usbcam::{self, Encoded};

    let (tx, mut rx) = mpsc::channel::<Result<Encoded, String>>(64);
    // Set when a picture had to be thrown away: the next must be a key frame.
    let lost = Arc::new(AtomicBool::new(false));
    let sink: usbcam::Sink = {
        let lost = lost.clone();
        Box::new(move |r| {
            if tx.try_send(r).is_err() {
                lost.store(true, Ordering::Relaxed);
            }
        })
    };
    let (device, settings) = (src.device.clone(), src.settings());
    let capture =
        tokio::task::spawn_blocking(move || usbcam::open(&device, settings, sink)).await.map_err(|e| e.to_string())??;
    let capture = UsbCapture(Some(capture));
    let cap = capture.0.as_ref().expect("just opened");

    let _forget = ForgetKey(shared, id);
    let Some(s) = shared.upgrade() else { return Ok(()) };
    let hub = s.ensure_hub();
    if let Some(c) = s.cams.lock().unwrap().iter_mut().find(|c| c.config.id == id) {
        c.key = Some(cap.key_flag());
    }
    s.set_status(id, |st| {
        st.state = "live";
        st.detail.clear();
    });
    drop(s);

    let offset = base + CLOCK / 10;
    let mut first: Option<i64> = None;
    let mut size = (0, 0);
    let mut profile = 0u8;
    let mut need_key = false;
    let mut check = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            item = tokio::time::timeout(STALL, rx.recv()) => {
                let item = item.map_err(|_| "no picture from the camera".to_string())?;
                let e = item.ok_or("the camera stopped")??;
                if lost.swap(false, Ordering::Relaxed) {
                    need_key = true;
                    cap.key_frame();
                }
                if (e.width, e.height) != size {
                    size = (e.width, e.height);
                    if let Some(s) = shared.upgrade() {
                        s.set_status(id, |st| (st.width, st.height) = size);
                    }
                }
                if need_key && !e.key {
                    continue;
                }
                need_key = false;
                if e.key {
                    profile = match usbcam::profile(&e.data) {
                        0 => profile,
                        p => p,
                    };
                }
                let start = *first.get_or_insert(e.micros);
                let ts = offset + (e.micros - start).max(0) * CLOCK / 1_000_000;
                let frame = Frame { data: e.data.into(), ts, key: e.key, profile };
                if let Some(s) = shared.upgrade()
                    && let Some(c) = s.cams.lock().unwrap().iter_mut().find(|c| c.config.id == id)
                {
                    c.last_ts = ts;
                }
                if hub.try_send(HubMsg::Frame(id.to_string(), Arc::new(frame))).is_err() {
                    need_key = true;
                    cap.key_frame();
                }
            }
            _ = check.tick() => {
                let Some(s) = shared.upgrade() else { return Ok(()) };
                let cams = s.cams.lock().unwrap();
                let Some(c) = cams.iter().find(|c| c.config.id == id) else { return Ok(()) };
                if c.status.viewers == 0 && c.empty_since.is_some_and(|t| t.elapsed() >= LINGER) {
                    return Ok(());
                }
            }
        }
    }
}

/// Camera errors in words a stage manager can act on.
fn friendly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("401") || l.contains("unauthorized") {
        "the camera refused the user name or password".into()
    } else if l.contains("404") || l.contains("not found") {
        "the camera has no stream at that address (check the path after the host)".into()
    } else if l.contains("connection refused") {
        "the camera refused the connection (is RTSP turned on, and is the port right?)".into()
    } else if l.contains("timed out") || l.contains("no route") || l.contains("unreachable") {
        "can't reach the camera".into()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_credentials() {
        let (u, user, pass) = split_url(" rtsp://admin:p%40ss@10.98.1.40:554/live/main ").unwrap();
        assert_eq!(u, "rtsp://10.98.1.40:554/live/main");
        assert_eq!(user, "admin");
        assert_eq!(pass, "p@ss");
        let (u, user, pass) = split_url("rtsp://cam.local/stream1").unwrap();
        assert_eq!((u.as_str(), user.as_str(), pass.as_str()), ("rtsp://cam.local/stream1", "", ""));
        assert!(split_url("http://cam/x").is_err());
        assert!(split_url("10.0.0.5").is_err());
    }

    #[test]
    fn usb_cameras_save_and_load() {
        let rtsp = CameraConfig { id: "a".into(), url: "rtsp://cam/x".into(), ..Default::default() };
        assert!(!serde_json::to_string(&rtsp).unwrap().contains("usb"), "RTSP cameras save as before");
        let usb = CameraConfig {
            id: "b".into(),
            name: "Wide".into(),
            usb: Some(UsbSource { device: "0x1234".into(), device_name: String::new(), width: 1920, height: 1080, fps: 30 }),
            ..Default::default()
        };
        let back: CameraConfig = serde_json::from_str(&serde_json::to_string(&usb).unwrap()).unwrap();
        assert_eq!(back, usb);
        let req: crate::Request = serde_json::from_value(json!({
            "cmd": "add_camera", "name": "",
            "usb": { "device": "0x1234", "deviceName": "C920", "width": 1280, "height": 720, "fps": 30 }
        }))
        .unwrap();
        assert!(matches!(req, crate::Request::AddCamera { usb: Some(u), .. } if u.device_name == "C920" && u.settings().height == 720));
        assert_eq!(UsbSource::default().settings().width, 1280, "a size by default");
    }

    #[test]
    fn decodes_percent() {
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
