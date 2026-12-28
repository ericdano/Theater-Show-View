//! Talk from this computer: the app's own connection to a talk server (the
//! one built into the Theater Show View server, see [`crate::intercom`]),
//! with this computer's microphone and speakers. Push-to-talk only.
//!
//! From TheaterTalk's session (mumble-mobile, `app/rust`), with the Flutter
//! bridge replaced by engine events: `talk` (the whole state, whenever it
//! changes) and `talk-chat` (a text message).

mod io;
#[cfg(target_os = "android")]
pub use io::set_output_device;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mumble_audio::bandwidth::{self, Overhead};
use mumble_audio::{Mixer, TransmitMode, Transmitter};
use mumble_core::client::{DisconnectReason, RejectKind};
use mumble_core::text::{escape_html, html_to_plain};
use mumble_core::{Client, ConnectOptions, Error, Event};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::Emit;
use io::{AudioIo, SharedClient};

/// Opus bitrate and packet length before the server's bandwidth limit is applied.
const BITRATE: i32 = 40_000;
const PACKET_FRAMES: u32 = 2;
/// How often talking indicators are refreshed.
const TICK: Duration = Duration::from_millis(100);
const RECONNECT_FIRST_WAIT: Duration = Duration::from_secs(1);
const RECONNECT_MAX_WAIT: Duration = Duration::from_secs(15);
/// A show computer keeps trying for the whole show.
const RECONNECT_WINDOW: Duration = Duration::from_secs(4 * 60 * 60);
/// The voice target for an all call: every channel on the server.
const ALL_CALL: u8 = 1;
/// A call light is a text message starting with this: Theater Show View
/// flashes the screen, other Mumble apps (TheaterTalk) show the message.
const CALL_LIGHT: &str = "💡 Call light";

/// Where to connect, worked out by the app from its settings and the server's state.
#[derive(Debug, Clone, Deserialize)]
pub struct Target {
    pub host: String,
    pub port: u16,
    /// The talk server's certificate (SHA-256), from the server's state:
    /// trusted without asking.
    pub fingerprint: String,
    pub password: String,
    /// How others see this computer on talk.
    pub name: String,
}

/// This app's talk connection: none, or one session.
pub struct TalkClient {
    emit: Arc<dyn Emit>,
    session: Mutex<Option<Arc<Session>>>,
    /// Bumped by every connect and disconnect, so a slow connect that was
    /// overtaken gives up.
    generation: AtomicU64,
}

struct Session {
    client: SharedClient,
    options: ConnectOptions,
    stopped: AtomicBool,
    stop: tokio::sync::Notify,
    mixer: Arc<Mutex<Mixer>>,
    tx: Arc<Mutex<Transmitter>>,
    audio: Mutex<Option<AudioIo>>,
    notice: Mutex<String>,
    reconnecting: Mutex<Option<String>>,
    talking: Mutex<BTreeSet<u32>>,
}

impl TalkClient {
    pub fn new(emit: Arc<dyn Emit>) -> Arc<Self> {
        Arc::new(Self { emit, session: Mutex::default(), generation: AtomicU64::new(0) })
    }

    /// Connect (leaving any earlier connection) and start the microphone and speakers.
    pub async fn connect(self: &Arc<Self>, target: Target) -> Result<(), String> {
        self.disconnect();
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.emit.emit("talk", json!({ "state": "connecting" }));
        let mut opts = ConnectOptions::new(target.host.trim(), target.name.trim());
        opts.port = target.port;
        opts.password = Some(target.password).filter(|p| !p.is_empty());
        opts.trusted_certificates = vec![target.fingerprint];
        opts.release = concat!("Theater Show View ", env!("CARGO_PKG_VERSION")).into();

        let result = Client::connect(opts.clone()).await;
        if self.generation.load(Ordering::SeqCst) != generation {
            if let Ok((c, _)) = result {
                c.disconnect();
            }
            return Err("cancelled".into());
        }
        let (client, events) = match result {
            Ok(c) => c,
            Err(e) => {
                let message = friendly(&e);
                self.emit.emit("talk", json!({ "state": "off", "error": message }));
                return Err(message);
            }
        };
        setup(&client);
        let state = client.state();
        let (bitrate, frames) = bandwidth::fit(state.max_bandwidth, BITRATE, PACKET_FRAMES, Overhead { positional: false, tcp: false });
        let tx = Transmitter::new(TransmitMode::PushToTalk, frames * 10, bitrate).map_err(|e| e.to_string())?;
        let tx = Arc::new(Mutex::new(tx));
        let mixer = Arc::new(Mutex::new(Mixer::default()));
        let shared: SharedClient = Arc::new(std::sync::RwLock::new(client));
        let rt = tokio::runtime::Handle::current();
        let (audio, notice) = match AudioIo::start(shared.clone(), mixer.clone(), tx.clone(), rt) {
            Ok((a, warning)) => (Some(a), warning.unwrap_or_default()),
            Err(e) => (None, format!("No speakers or microphone: {e:#}")),
        };
        let session = Arc::new(Session {
            client: shared,
            options: opts,
            stopped: AtomicBool::new(false),
            stop: tokio::sync::Notify::new(),
            mixer,
            tx,
            audio: Mutex::new(audio),
            notice: Mutex::new(notice),
            reconnecting: Mutex::default(),
            talking: Mutex::default(),
        });
        *self.session.lock().unwrap() = Some(session.clone());
        self.emit.emit("talk", session.state());
        crate::spawn(pump(Arc::downgrade(self), session, events));
        Ok(())
    }

    /// Leave talk.
    pub fn disconnect(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(s) = self.session.lock().unwrap().take() {
            s.stopped.store(true, Ordering::SeqCst);
            s.stop.notify_one();
            s.audio.lock().unwrap().take();
            s.client().disconnect();
            self.emit.emit("talk", json!({ "state": "off" }));
        }
    }

    pub fn state(&self) -> Value {
        match &*self.session.lock().unwrap() {
            Some(s) => s.state(),
            None => json!({ "state": "off" }),
        }
    }

    /// The push-to-talk button, held or let go.
    pub fn push_to_talk(&self, pressed: bool) {
        self.press(pressed, 0);
    }

    /// The all-call button: held, it talks to every channel at once.
    pub fn all_call(&self, pressed: bool) {
        self.press(pressed, ALL_CALL);
    }

    fn press(&self, pressed: bool, target: u8) {
        if let Some(s) = self.current() {
            let mut tx = s.tx.lock().unwrap();
            // Letting go keeps the target, so the last packet goes to the same people.
            if pressed {
                tx.target = target;
            } else if tx.target != target {
                return;
            }
            tx.ptt_pressed = pressed;
            drop(tx);
            self.emit.emit("talk", s.state());
        }
    }

    /// Hear another channel as well as the one joined.
    pub fn listen(&self, channel: u32, on: bool) -> Result<(), String> {
        self.with(|s| if on { s.client().start_listening(vec![channel]) } else { s.client().stop_listening(vec![channel]) })
    }

    pub fn join(&self, channel: u32) -> Result<(), String> {
        self.with(|s| s.client().join_channel(channel))
    }

    /// Stop sending (still hearing).
    pub fn set_mute(&self, mute: bool) -> Result<(), String> {
        self.with(|s| {
            s.tx.lock().unwrap().muted = mute;
            if !mute {
                // Unmuting also undeafens, as in Mumble.
                s.mixer.lock().unwrap().master_gain = 1.0;
            }
            s.client().set_self_mute(mute)
        })
    }

    /// Stop hearing (and sending).
    pub fn set_deaf(&self, deaf: bool) -> Result<(), String> {
        self.with(|s| {
            s.mixer.lock().unwrap().master_gain = if deaf { 0.0 } else { 1.0 };
            s.tx.lock().unwrap().muted = deaf;
            s.client().set_self_deaf(deaf)?;
            if !deaf {
                s.client().set_self_mute(false)?;
            }
            Ok(())
        })
    }

    /// A text message to everyone in this computer's channel.
    pub fn send_message(&self, text: &str) -> Result<(), String> {
        self.with(|s| {
            let channel = s.client().state().own_user().map(|u| u.channel_id).unwrap_or(0);
            s.client().send_text_to_channel(channel, escape_html(text))
        })
    }

    /// Flash someone's screen (a session), or everyone's in a channel.
    pub fn call_light(&self, session: Option<u32>, channel: Option<u32>) -> Result<(), String> {
        self.with(|s| match (session, channel) {
            (Some(u), _) => s.client().send_text_to_user(u, CALL_LIGHT),
            (None, Some(c)) => s.client().send_text_to_channel(c, CALL_LIGHT),
            (None, None) => Ok(()),
        })
    }

    fn current(&self) -> Option<Arc<Session>> {
        self.session.lock().unwrap().clone()
    }

    fn with(&self, f: impl FnOnce(&Session) -> Result<(), Error>) -> Result<(), String> {
        let s = self.current().ok_or("not on talk")?;
        f(&s).map_err(|e| e.to_string())?;
        self.emit.emit("talk", s.state());
        Ok(())
    }
}

impl Session {
    fn client(&self) -> Client {
        self.client.read().unwrap().clone()
    }

    fn state(&self) -> Value {
        let state = self.client().state();
        let tx = self.tx.lock().unwrap();
        let transmitting = tx.is_transmitting();
        let talking = self.talking.lock().unwrap();
        let own = state.own_user();
        let reconnecting = self.reconnecting.lock().unwrap().clone();
        let mut channels: Vec<_> = state.channels.values().collect();
        channels.sort_by(|a, b| (a.position, &a.name).cmp(&(b.position, &b.name)));
        let mut users: Vec<_> = state.users.values().collect();
        users.sort_by_key(|u| u.name.to_lowercase());
        json!({
            "state": if reconnecting.is_some() { "reconnecting" } else { "connected" },
            "error": reconnecting.unwrap_or_default(),
            "notice": *self.notice.lock().unwrap(),
            "channels": channels.iter().map(|c| json!({ "id": c.id, "parent": c.parent, "name": c.name })).collect::<Vec<_>>(),
            "users": users.iter().map(|u| {
                let me = state.own_session == Some(u.session);
                json!({
                    "session": u.session,
                    "name": u.name,
                    "channel": u.channel_id,
                    "muted": u.self_mute || u.mute || u.suppress,
                    "deafened": u.self_deaf || u.deaf,
                    "talking": if me { transmitting } else { talking.contains(&u.session) },
                    "listening": u.listening_channels.iter().collect::<Vec<_>>(),
                    "me": me,
                })
            }).collect::<Vec<_>>(),
            "ownSession": state.own_session,
            "ownChannel": own.map(|u| u.channel_id),
            "selfMute": own.is_some_and(|u| u.self_mute),
            "selfDeaf": own.is_some_and(|u| u.self_deaf),
            "serverMuted": own.is_some_and(|u| u.mute || u.suppress),
            "transmitting": transmitting,
            "pressed": tx.ptt_pressed,
            "allCall": tx.ptt_pressed && tx.target == ALL_CALL,
            "listening": own.map(|u| u.listening_channels.iter().collect::<Vec<_>>()).unwrap_or_default(),
            "level": tx.level_db(),
        })
    }
}

fn friendly(e: &Error) -> String {
    match e {
        Error::UntrustedCertificate { .. } => {
            "The talk server isn't the one the Theater Show View server announced. Connect to the server again.".into()
        }
        Error::Rejected { kind: RejectKind::WrongServerPassword | RejectKind::WrongUserPassword, .. } => {
            "Talk refused the passcode. Check the passcode in Settings.".into()
        }
        Error::Rejected { kind: RejectKind::UsernameInUse, .. } => {
            "Someone on talk already has this computer's name. Change the device name in Settings.".into()
        }
        Error::Rejected { reason, .. } if !reason.is_empty() => format!("Talk refused: {reason}"),
        Error::Unreachable(_) | Error::Timeout => {
            "Couldn't reach talk on the server. Is talk on there, and is its port open in the firewall?".into()
        }
        e => format!("Talk: {e}"),
    }
}

/// Turns the connection's events into `talk` events until it ends; a dropped
/// connection is retried.
async fn pump(owner: std::sync::Weak<TalkClient>, s: Arc<Session>, mut rx: mpsc::UnboundedReceiver<Event>) {
    let mut tick = tokio::time::interval(TICK);
    let mut last = Value::Null;
    loop {
        let lost = tokio::select! {
            ev = rx.recv() => match ev {
                None => Some("Connection closed.".to_string()),
                Some(Event::Audio(a)) => {
                    s.mixer.lock().unwrap().push(&a);
                    None
                }
                Some(Event::Disconnected(DisconnectReason::ConnectionLost(e))) => Some(format!("Connection lost: {e}")),
                Some(Event::Disconnected(reason)) => {
                    end(&owner, &s, describe(&reason));
                    return;
                }
                Some(Event::TextMessage { actor, channels, trees, message, .. }) => {
                    let state = s.client().state();
                    let sender = actor.and_then(|a| state.users.get(&a)).map(|u| u.name.clone()).unwrap_or_else(|| "Server".into());
                    let text = html_to_plain(&message);
                    let private = channels.is_empty() && trees.is_empty();
                    if let Some(o) = owner.upgrade() {
                        if text.trim_start().starts_with(CALL_LIGHT) {
                            o.emit.emit("talk-call", json!({ "sender": sender, "private": private }));
                        }
                        o.emit.emit("talk-chat", json!({ "sender": sender, "text": text, "private": private }));
                    }
                    None
                }
                Some(Event::UserRemoved { session, .. }) => {
                    s.mixer.lock().unwrap().remove_user(session);
                    None
                }
                Some(_) => None,
            },
            _ = tick.tick() => {
                let now: BTreeSet<u32> = s.mixer.lock().unwrap().talking().into_iter().collect();
                *s.talking.lock().unwrap() = now;
                None
            }
        };
        if s.stopped.load(Ordering::SeqCst) {
            return;
        }
        let Some(o) = owner.upgrade() else { return };
        if let Some(why) = lost {
            match reconnect(&o, &s, why).await {
                Ok(new_rx) => {
                    rx = new_rx;
                    s.talking.lock().unwrap().clear();
                    *s.reconnecting.lock().unwrap() = None;
                }
                Err(message) => {
                    end(&owner, &s, message);
                    return;
                }
            }
        }
        // Only what changed (talking lights, mostly), at most every tick.
        let mut st = s.state();
        st["level"] = Value::Null;
        if st != last {
            last = st;
            o.emit.emit("talk", s.state());
        }
    }
}

/// What every connection needs: the all-call target.
fn setup(client: &Client) {
    use mumble_core::proto::mumble::voice_target::Target;
    let everyone = Target { channel_id: Some(0), children: Some(true), ..Default::default() };
    if let Err(e) = client.set_voice_target(u32::from(ALL_CALL), vec![everyone]) {
        log::warn!("talk: no all call: {e}");
    }
}

fn end(owner: &std::sync::Weak<TalkClient>, s: &Session, message: String) {
    s.audio.lock().unwrap().take();
    if let Some(o) = owner.upgrade() {
        let mine = o.session.lock().unwrap().as_ref().is_some_and(|c| std::ptr::eq(c.as_ref(), s));
        if mine {
            o.session.lock().unwrap().take();
            o.emit.emit("talk", json!({ "state": "off", "error": message }));
        }
    }
}

fn describe(r: &DisconnectReason) -> String {
    match r {
        DisconnectReason::Requested => String::new(),
        DisconnectReason::Removed { reason, .. } => {
            if reason.is_empty() { "You were removed from talk.".into() } else { format!("You were removed from talk: {reason}") }
        }
        DisconnectReason::Rejected { reason, .. } => format!("Talk refused the connection: {reason}"),
        DisconnectReason::ConnectionLost(e) => format!("Connection lost: {e}"),
    }
}

/// Gets a dropped connection back, waiting longer between tries (1 s
/// doubling to 15 s). Back in, it rejoins the same channel, muted or
/// deafened as before.
async fn reconnect(o: &TalkClient, s: &Session, why: String) -> Result<mpsc::UnboundedReceiver<Event>, String> {
    log::info!("talk: {why}; reconnecting");
    let old = s.client().state();
    let channel = old.own_user().map(|u| u.channel_id);
    let (mute, deaf) = old.own_user().map(|u| (u.self_mute, u.self_deaf)).unwrap_or_default();
    let listening: Vec<u32> = old.own_user().map(|u| u.listening_channels.iter().copied().collect()).unwrap_or_default();
    s.mixer.lock().unwrap().clear();
    let deadline = Instant::now() + RECONNECT_WINDOW;
    let mut wait = RECONNECT_FIRST_WAIT;
    let mut reason = why;
    loop {
        if s.stopped.load(Ordering::SeqCst) {
            return Err(String::new());
        }
        if Instant::now() >= deadline {
            return Err(format!("Talk gave up reconnecting: {reason}"));
        }
        *s.reconnecting.lock().unwrap() = Some(reason.clone());
        o.emit.emit("talk", s.state());
        match Client::connect(s.options.clone()).await {
            Ok((client, rx)) => {
                if s.stopped.load(Ordering::SeqCst) {
                    client.disconnect();
                    return Err(String::new());
                }
                *s.client.write().unwrap() = client.clone();
                setup(&client);
                let listening: Vec<u32> = listening.iter().copied().filter(|c| client.state().channels.contains_key(c)).collect();
                if !listening.is_empty() {
                    let _ = client.start_listening(listening);
                }
                if let Some(ch) = channel.filter(|&c| c != 0 && client.state().channels.contains_key(&c)) {
                    let _ = client.join_channel(ch);
                }
                if deaf {
                    let _ = client.set_self_deaf(true);
                } else if mute {
                    let _ = client.set_self_mute(true);
                }
                return Ok(rx);
            }
            Err(e @ (Error::UntrustedCertificate { .. } | Error::Tls(_))) => return Err(friendly(&e)),
            Err(e @ Error::Rejected { kind, .. }) if kind != RejectKind::UsernameInUse => return Err(friendly(&e)),
            Err(e) => reason = friendly(&e),
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = s.stop.notified() => {}
        }
        wait = (wait * 2).min(RECONNECT_MAX_WAIT);
    }
}
