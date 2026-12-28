//! Audio sources: a feed from the booth (an aux send into an audio
//! interface, say) on the computer running the engine, for apps to listen to.
//!
//! Each source captures one input (one channel of it, or all channels mixed
//! to mono) and encodes it once to Opus, 48 kHz mono in 20 ms packets. The
//! packets go two ways:
//!
//! * to apps over WebRTC, through the camera relay (see `video.rs`): a
//!   "Listen" panel, or a camera panel paired with the source;
//! * optionally into a channel of a TheaterTalk (Mumble) server, as a user
//!   named after the source, so phones can listen with the screen locked
//!   (see `talk.rs`).
//!
//! A source captures only while an app listens (and for [`LINGER`] after),
//! or all the time when it feeds TheaterTalk.
//!
//! Capture needs the Mac or Windows app or server; elsewhere [`SUPPORTED`] is
//! false and sources say so.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Emit;

#[cfg(any(target_os = "macos", windows))]
mod capture;
#[cfg(any(target_os = "macos", windows))]
mod talk;
#[cfg(any(target_os = "macos", windows))]
mod talklisten;
#[cfg(target_os = "macos")]
mod apptap_mac;
#[cfg(windows)]
mod apptap_win;

/// Audio capture works on this computer.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// Opus: 48 kHz, mono, 20 ms packets.
pub const SAMPLE_RATE: u32 = 48_000;
pub const PACKET_SAMPLES: usize = 960;
const DEFAULT_BITRATE: u32 = 40_000;
const MAX_SOURCES: usize = 8;
/// Capture keeps running this long after the last app stops listening.
const LINGER: Duration = Duration::from_secs(15);
const DEFAULT_TALK_PORT: u16 = 64738;

/// The input a source captures.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioInput {
    /// The system's id for the input device; empty = the computer's default input.
    pub device: String,
    /// Its name when chosen, to show while it is unplugged.
    pub device_name: String,
    /// One channel (0 = the first), or `None` for all channels mixed to mono.
    pub channel: Option<u16>,
}

/// A TheaterTalk (Mumble) server and channel to send a source into.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TalkTarget {
    pub host: String,
    /// 0 = Mumble's port, 64738.
    pub port: u16,
    /// The channel to join, by name; created by whoever runs the server.
    pub channel: String,
    /// The server's password, if it has one. Never sent to apps.
    pub password: String,
    /// SHA-256 of the server's certificate, trusted the first time it connects.
    pub fingerprint: String,
}

/// An audio source as stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSourceConfig {
    pub id: String,
    pub name: String,
    pub input: AudioInput,
    /// Opus bits a second (16 000 to 96 000).
    pub bitrate: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Option<TalkTarget>,
}

/// What apps see of a TheaterTalk target (no password).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TalkInfo {
    pub host: String,
    pub port: u16,
    pub channel: String,
    pub has_password: bool,
}

/// A TheaterTalk target as an app sends it: `password: None` keeps the saved one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TalkEdit {
    pub host: String,
    pub port: u16,
    pub channel: String,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    /// `idle` (nobody listening) | `starting` | `live` | `waiting` (retrying after an error) | `unavailable`
    pub state: &'static str,
    pub detail: String,
    /// Apps listening now.
    pub listeners: usize,
    /// TheaterTalk: `off` | `connecting` | `live` | `waiting`.
    pub talk: &'static str,
    pub talk_detail: String,
}

/// What apps are told about a source.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioSourceInfo {
    pub id: String,
    pub name: String,
    pub input: AudioInput,
    pub bitrate: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Option<TalkInfo>,
    pub status: AudioStatus,
}

/// An input device on this computer.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub default: bool,
}

/// One Opus packet (20 ms).
pub struct Packet {
    pub data: Arc<[u8]>,
    /// RTP time, 48 kHz, continuous across capture restarts.
    pub ts: u64,
}

/// Where packets go (the camera relay's hub).
pub type Sink = Arc<dyn Fn(&str, Arc<Packet>) + Send + Sync>;

struct Source {
    config: AudioSourceConfig,
    status: AudioStatus,
    /// Peak level of the last ~quarter second, 0..1 (f32 bits).
    level: Arc<AtomicU32>,
    /// Stops the running supervisor.
    running: Option<Arc<AtomicBool>>,
    /// Stops the TheaterTalk sender.
    talk: Option<Arc<AtomicBool>>,
    empty_since: Option<Instant>,
    /// Last RTP time sent, so a restarted capture continues from it.
    last_ts: u64,
}

impl Source {
    fn new(config: AudioSourceConfig) -> Source {
        Source {
            config,
            status: idle(),
            level: Arc::new(AtomicU32::new(0)),
            running: None,
            talk: None,
            empty_since: None,
            last_ts: 0,
        }
    }

    fn wanted(&self) -> bool {
        self.config.talk.is_some()
            || self.status.listeners > 0
            || self.empty_since.is_some_and(|t| t.elapsed() < LINGER)
    }
}

fn idle() -> AudioStatus {
    AudioStatus {
        state: if SUPPORTED { "idle" } else { "unavailable" },
        detail: if SUPPORTED { String::new() } else { "Audio sources need the Mac or Windows app".into() },
        talk: "off",
        ..Default::default()
    }
}

struct Shared {
    emit: Arc<dyn Emit>,
    path: Option<PathBuf>,
    sources: Mutex<Vec<Source>>,
    sink: Mutex<Option<Sink>>,
    /// Talk senders get packets here.
    talk_tx: Mutex<BTreeMap<String, tokio::sync::broadcast::Sender<Arc<Packet>>>>,
    /// The built-in talk server, for sources that are a talk channel.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    intercom: Mutex<std::sync::Weak<crate::intercom::Intercom>>,
}

/// The audio sources of a [`Core`](crate::Core).
#[derive(Clone)]
pub struct AudioSources(Arc<Shared>);

impl AudioSources {
    pub fn new(emit: Arc<dyn Emit>, path: Option<PathBuf>) -> Self {
        let saved: Vec<AudioSourceConfig> = path.as_ref().and_then(|p| crate::store::load_json(p)).unwrap_or_default();
        AudioSources(Arc::new(Shared {
            emit,
            path,
            sources: Mutex::new(saved.into_iter().map(Source::new).collect()),
            sink: Mutex::new(None),
            talk_tx: Mutex::default(),
            intercom: Mutex::default(),
        }))
    }

    /// Where sources that are a talk channel listen.
    pub fn set_intercom(&self, intercom: &Arc<crate::intercom::Intercom>) {
        *self.0.intercom.lock().unwrap() = Arc::downgrade(intercom);
    }

    /// The talk channels, as inputs to choose from.
    pub fn talk_inputs(intercom: &crate::intercom::Intercom) -> Vec<InputDevice> {
        if !SUPPORTED {
            return Vec::new();
        }
        intercom
            .channels()
            .into_iter()
            .map(|(id, name)| InputDevice { id: format!("talk:{id}"), name: format!("Talk: {name}"), channels: 1, default: false })
            .collect()
    }

    /// Start what runs on its own (TheaterTalk feeds). Call once the runtime is up.
    pub fn start(&self) {
        let ids: Vec<String> = self.0.sources.lock().unwrap().iter().map(|s| s.config.id.clone()).collect();
        for id in ids {
            self.0.refresh(&id);
        }
    }

    /// Where packets go: the camera relay.
    pub fn set_sink(&self, sink: Sink) {
        *self.0.sink.lock().unwrap() = Some(sink);
    }

    pub fn snapshot(&self) -> Vec<AudioSourceInfo> {
        self.0.snapshot()
    }

    pub fn configs(&self) -> Vec<AudioSourceConfig> {
        self.0.sources.lock().unwrap().iter().map(|s| s.config.clone()).collect()
    }

    pub fn exists(&self, id: &str) -> bool {
        self.0.sources.lock().unwrap().iter().any(|s| s.config.id == id)
    }

    /// The input devices on this computer.
    pub fn inputs() -> Result<Vec<InputDevice>, String> {
        #[cfg(any(target_os = "macos", windows))]
        return capture::inputs();
        #[cfg(not(any(target_os = "macos", windows)))]
        Ok(Vec::new())
    }

    pub fn add(&self, name: String, input: AudioInput, bitrate: u32, talk: Option<TalkEdit>) -> Result<AudioSourceInfo, String> {
        let name = clean_name(&name)?;
        let config = AudioSourceConfig {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            input,
            bitrate: clamp_bitrate(bitrate),
            talk: talk.map(|t| merge_talk(t, None)).transpose()?,
        };
        let id = config.id.clone();
        {
            let mut list = self.0.sources.lock().unwrap();
            if list.len() >= MAX_SOURCES {
                return Err(format!("at most {MAX_SOURCES} audio sources"));
            }
            list.push(Source::new(config));
        }
        self.0.save();
        self.0.refresh(&id);
        self.0.changed();
        self.snapshot().into_iter().find(|s| s.id == id).ok_or_else(|| "the source was removed".into())
    }

    pub fn update(&self, id: &str, name: String, input: AudioInput, bitrate: u32, talk: Option<TalkEdit>) -> Result<(), String> {
        let name = clean_name(&name)?;
        let restart = {
            let mut list = self.0.sources.lock().unwrap();
            let s = list.iter_mut().find(|s| s.config.id == id).ok_or("that audio source was removed")?;
            let talk = talk.map(|t| merge_talk(t, s.config.talk.as_ref())).transpose()?;
            let restart = s.config.input != input || s.config.bitrate != clamp_bitrate(bitrate);
            let talk_changed = s.config.talk != talk;
            s.config.name = name;
            s.config.input = input;
            s.config.bitrate = clamp_bitrate(bitrate);
            s.config.talk = talk;
            if talk_changed && let Some(stop) = s.talk.take() {
                stop.store(true, Ordering::Relaxed);
                s.status.talk = "off";
                s.status.talk_detail.clear();
            }
            restart
        };
        if restart {
            self.0.stop_capture(id);
        }
        self.0.save();
        self.0.refresh(id);
        self.0.changed();
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let gone = {
            let mut list = self.0.sources.lock().unwrap();
            let i = list.iter().position(|s| s.config.id == id).ok_or("that audio source was removed")?;
            list.remove(i)
        };
        for stop in [gone.running, gone.talk].into_iter().flatten() {
            stop.store(true, Ordering::Relaxed);
        }
        self.0.talk_tx.lock().unwrap().remove(id);
        self.0.save();
        self.0.changed();
        Ok(())
    }

    /// An app started listening (a Listen panel, or a camera paired with the source).
    pub fn listener_joined(&self, id: &str) {
        {
            let mut list = self.0.sources.lock().unwrap();
            let Some(s) = list.iter_mut().find(|s| s.config.id == id) else { return };
            s.status.listeners += 1;
            s.empty_since = None;
        }
        self.0.refresh(id);
        self.0.changed();
    }

    pub fn listener_left(&self, id: &str) {
        {
            let mut list = self.0.sources.lock().unwrap();
            let Some(s) = list.iter_mut().find(|s| s.config.id == id) else { return };
            s.status.listeners = s.status.listeners.saturating_sub(1);
            if s.status.listeners == 0 {
                s.empty_since = Some(Instant::now());
            }
        }
        self.0.changed();
    }

    /// Stop everything (switching modes, quitting).
    pub fn shutdown(&self) {
        for s in self.0.sources.lock().unwrap().iter_mut() {
            for stop in [s.running.take(), s.talk.take()].into_iter().flatten() {
                stop.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("give the audio source a name".into());
    }
    Ok(name.chars().take(60).collect())
}

fn clamp_bitrate(b: u32) -> u32 {
    if b == 0 { DEFAULT_BITRATE } else { b.clamp(16_000, 96_000) }
}

fn merge_talk(t: TalkEdit, old: Option<&TalkTarget>) -> Result<TalkTarget, String> {
    let host = t.host.trim().to_string();
    if host.is_empty() {
        return Err("give the TheaterTalk server's address".into());
    }
    let channel = t.channel.trim().to_string();
    if channel.is_empty() {
        return Err("give the TheaterTalk channel to send to".into());
    }
    let port = if t.port == 0 { DEFAULT_TALK_PORT } else { t.port };
    // A different server: trust its certificate afresh.
    let same_server = old.is_some_and(|o| o.host == host && o.port == port);
    Ok(TalkTarget {
        password: t.password.unwrap_or_else(|| old.map(|o| o.password.clone()).unwrap_or_default()),
        fingerprint: if same_server { old.map(|o| o.fingerprint.clone()).unwrap_or_default() } else { String::new() },
        host,
        port,
        channel,
    })
}

/// Peak (0..1) to dBFS, floored at -60.
// Capture (and so these) exists only on the Mac and Windows.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn db(peak: f32) -> f32 {
    if peak <= 0.001 { -60.0 } else { (20.0 * peak.log10()).max(-60.0) }
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
impl Shared {
    fn snapshot(&self) -> Vec<AudioSourceInfo> {
        self.sources
            .lock()
            .unwrap()
            .iter()
            .map(|s| AudioSourceInfo {
                id: s.config.id.clone(),
                name: s.config.name.clone(),
                input: s.config.input.clone(),
                bitrate: s.config.bitrate,
                talk: s.config.talk.as_ref().map(|t| TalkInfo {
                    host: t.host.clone(),
                    port: t.port,
                    channel: t.channel.clone(),
                    has_password: !t.password.is_empty(),
                }),
                status: s.status.clone(),
            })
            .collect()
    }

    fn changed(&self) {
        self.emit.emit("audio-sources", json!({ "sources": self.snapshot() }));
    }

    fn save(&self) {
        if let Some(p) = &self.path {
            let list: Vec<AudioSourceConfig> = self.sources.lock().unwrap().iter().map(|s| s.config.clone()).collect();
            if let Err(e) = crate::store::save_json(p, &list) {
                log::error!("could not save audio sources: {e}");
            }
        }
    }

    fn set_status(&self, id: &str, f: impl FnOnce(&mut AudioStatus)) {
        let changed = {
            let mut list = self.sources.lock().unwrap();
            let Some(s) = list.iter_mut().find(|s| s.config.id == id) else { return };
            let before = s.status.clone();
            f(&mut s.status);
            s.status != before
        };
        if changed {
            self.changed();
        }
    }

    fn stop_capture(&self, id: &str) {
        if let Some(s) = self.sources.lock().unwrap().iter_mut().find(|s| s.config.id == id)
            && let Some(stop) = s.running.take()
        {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Start capture (and the TheaterTalk sender) if wanted and not running.
    fn refresh(self: &Arc<Self>, id: &str) {
        if !SUPPORTED {
            return;
        }
        let (start_capture, start_talk) = {
            let mut list = self.sources.lock().unwrap();
            let Some(s) = list.iter_mut().find(|s| s.config.id == id) else { return };
            let capture = (s.wanted() && s.running.is_none()).then(|| {
                let stop = Arc::new(AtomicBool::new(false));
                s.running = Some(stop.clone());
                stop
            });
            let talk = (s.config.talk.is_some() && s.talk.is_none()).then(|| {
                let stop = Arc::new(AtomicBool::new(false));
                s.talk = Some(stop.clone());
                stop
            });
            (capture, talk)
        };
        if let Some(stop) = start_capture {
            let weak = Arc::downgrade(self);
            let id = id.to_string();
            crate::spawn(async move { supervise(weak, id, stop).await });
        }
        #[cfg(any(target_os = "macos", windows))]
        if let Some(stop) = start_talk {
            let rx = self.talk_sender(id).subscribe();
            crate::spawn(talk::run(Arc::downgrade(self), id.to_string(), stop, rx));
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = start_talk;
    }

    fn talk_sender(&self, id: &str) -> tokio::sync::broadcast::Sender<Arc<Packet>> {
        self.talk_tx
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_insert_with(|| tokio::sync::broadcast::channel(50).0)
            .clone()
    }

    fn config(&self, id: &str) -> Option<AudioSourceConfig> {
        self.sources.lock().unwrap().iter().find(|s| s.config.id == id).map(|s| s.config.clone())
    }

    /// The TheaterTalk server's certificate, trusted the first time.
    fn trust(&self, id: &str, fingerprint: &str) {
        if let Some(s) = self.sources.lock().unwrap().iter_mut().find(|s| s.config.id == id)
            && let Some(t) = s.config.talk.as_mut()
        {
            t.fingerprint = fingerprint.to_string();
        }
        self.save();
    }
}

/// Keep one source capturing while it is wanted, retrying with backoff.
async fn supervise(shared: Weak<Shared>, id: String, stop: Arc<AtomicBool>) {
    let mut attempt: u32 = 0;
    loop {
        let Some(s) = shared.upgrade() else { return };
        let (config, level, base, wanted, mine) = {
            let mut list = s.sources.lock().unwrap();
            let Some(src) = list.iter_mut().find(|x| x.config.id == id) else { return };
            let wanted = src.wanted() && !stop.load(Ordering::Relaxed);
            // A newer supervisor replaced this one (the input changed).
            let mine = src.running.as_ref().is_some_and(|r| Arc::ptr_eq(r, &stop));
            if !wanted && mine {
                src.running = None;
            }
            (src.config.clone(), src.level.clone(), src.last_ts, wanted, mine)
        };
        if !wanted {
            if mine {
                s.set_status(&id, |st| {
                    st.state = "idle";
                    st.detail.clear();
                });
            }
            return;
        }
        s.set_status(&id, |st| {
            st.state = "starting";
            st.detail.clear();
        });
        let error = run_capture(&shared, &id, &config, level, base, &stop).await;
        let Some(s) = shared.upgrade() else { return };
        match error {
            None => attempt = 0,
            Some(e) => {
                log::warn!("audio: {}: {e}", config.name);
                s.set_status(&id, |st| {
                    st.state = "waiting";
                    st.detail = e;
                });
                attempt += 1;
            }
        }
        drop(s);
        let wait = Duration::from_millis((1000u64 << attempt.min(4)).min(15_000));
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// Capture until stopped, no longer wanted, or failed (the error).
#[cfg(any(target_os = "macos", windows))]
async fn run_capture(
    shared: &Weak<Shared>,
    id: &str,
    config: &AudioSourceConfig,
    level: Arc<AtomicU32>,
    base: u64,
    stop: &Arc<AtomicBool>,
) -> Option<String> {
    let (sink, talk) = {
        let s = shared.upgrade()?;
        let sink = s.sink.lock().unwrap().clone();
        (sink, s.talk_sender(id))
    };
    let failed: Arc<Mutex<Option<String>>> = Arc::default();
    let last_ts = Arc::new(std::sync::atomic::AtomicU64::new(base));
    let out = {
        let id = id.to_string();
        let last_ts = last_ts.clone();
        move |p: Packet| {
            last_ts.store(p.ts, Ordering::Relaxed);
            let p = Arc::new(p);
            if let Some(sink) = &sink {
                sink(&id, p.clone());
            }
            let _ = talk.send(p);
        }
    };
    let cap: Box<dyn std::any::Any + Send> = if let Some(channel) = config.input.device.strip_prefix(talklisten::TALK) {
        // A talk channel: the server listens to it itself.
        let Ok(channel) = channel.parse::<u32>() else { return Some("not a talk channel".into()) };
        let intercom = shared.upgrade()?.intercom.lock().unwrap().upgrade();
        let Some(intercom) = intercom else { return Some("talk is off on this server".into()) };
        let failed = failed.clone();
        let started =
            talklisten::start(&intercom, channel, &config.name, config.bitrate, base, out, level.clone(), move |e| {
                *failed.lock().unwrap() = Some(e)
            })
            .await;
        match started {
            Ok(l) => Box::new(l),
            Err(e) => return Some(e),
        }
    } else {
        let cap = {
            let input = config.input.clone();
            let bitrate = config.bitrate;
            let level = level.clone();
            let failed = failed.clone();
            tokio::task::spawn_blocking(move || {
                capture::start(&input, bitrate, base, out, level, move |e| *failed.lock().unwrap() = Some(e))
            })
            .await
        };
        match cap {
            Ok(Ok(c)) => Box::new(c),
            Ok(Err(e)) => return Some(e),
            Err(e) => return Some(e.to_string()),
        }
    };
    if let Some(s) = shared.upgrade() {
        s.set_status(id, |st| {
            st.state = "live";
            st.detail.clear();
        });
    }
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let error = loop {
        tick.tick().await;
        if let Some(e) = failed.lock().unwrap().take() {
            break Some(e);
        }
        let Some(s) = shared.upgrade() else { break None };
        let still = !stop.load(Ordering::Relaxed)
            && s.sources.lock().unwrap().iter().find(|x| x.config.id == id).is_some_and(|x| x.wanted());
        if !still {
            break None;
        }
        // Meters in apps: the peak since the last tick.
        let peak = f32::from_bits(level.swap(0, Ordering::Relaxed));
        s.emit.emit("audio-level", json!({ "id": id, "db": db(peak) }));
    };
    drop(cap);
    if let Some(s) = shared.upgrade()
        && let Some(src) = s.sources.lock().unwrap().iter_mut().find(|x| x.config.id == id)
    {
        // Continue the RTP clock after a restart, with a gap so players resync.
        src.last_ts = last_ts.load(Ordering::Relaxed) + SAMPLE_RATE as u64;
    }
    error
}

#[cfg(not(any(target_os = "macos", windows)))]
async fn run_capture(
    _: &Weak<Shared>,
    _: &str,
    _: &AudioSourceConfig,
    _: Arc<AtomicU32>,
    _: u64,
    _: &Arc<AtomicBool>,
) -> Option<String> {
    Some("Audio sources need the Mac or Windows app".into())
}

/// The state apps get: `{ supported, sources }`.
pub fn state(sources: &AudioSources) -> Value {
    json!({ "supported": SUPPORTED, "sources": sources.snapshot() })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl Emit for Quiet {
        fn emit(&self, _: &str, _: Value) {}
    }

    #[test]
    fn talk_password_and_trust_carry_over() {
        let old = TalkTarget {
            host: "booth.local".into(),
            port: 64738,
            channel: "Booth feed".into(),
            password: "secret".into(),
            fingerprint: "ab".into(),
        };
        let edit = TalkEdit { host: "booth.local".into(), port: 0, channel: "Show relay".into(), password: None };
        let t = merge_talk(edit, Some(&old)).unwrap();
        assert_eq!((t.password.as_str(), t.fingerprint.as_str(), t.port), ("secret", "ab", 64738));
        // Another server: its certificate is trusted afresh.
        let edit = TalkEdit { host: "10.0.0.9".into(), port: 0, channel: "x".into(), password: Some(String::new()) };
        let t = merge_talk(edit, Some(&old)).unwrap();
        assert_eq!((t.password.as_str(), t.fingerprint.as_str()), ("", ""));
    }

    #[test]
    fn sources_save_load_and_hide_passwords() {
        let dir = std::env::temp_dir().join(format!("tsv-audio-{}", std::process::id()));
        let path = dir.join("audio.json");
        let a = AudioSources::new(Arc::new(Quiet), Some(path.clone()));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _g = rt.enter();
        let talk = TalkEdit { host: "h".into(), port: 0, channel: "c".into(), password: Some("pw".into()) };
        let info = a.add("Booth feed".into(), AudioInput::default(), 0, Some(talk)).unwrap();
        assert_eq!(info.bitrate, DEFAULT_BITRATE);
        assert!(info.talk.as_ref().unwrap().has_password);
        assert!(!serde_json::to_string(&a.snapshot()).unwrap().contains("pw"));
        a.shutdown();
        let again = AudioSources::new(Arc::new(Quiet), Some(path));
        assert_eq!(again.configs()[0].talk.as_ref().unwrap().password, "pw");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn levels_in_db() {
        assert_eq!(db(0.0), -60.0);
        assert!((db(1.0)).abs() < 1e-6);
        assert!((db(0.5) + 6.02).abs() < 0.01);
    }
}
