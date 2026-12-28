//! Talk: the show's intercom, a Mumble server built into the Theater Show
//! View server.
//!
//! It runs while the server shares (the app's "Share" setting, or the
//! headless server), on its own port (64738, Mumble's), so Theater Show View
//! apps and any stock Mumble app can talk. Push-to-talk only in our apps.
//! Anyone with the view passcode may talk; the edit passcode works too. Only
//! edit connections manage channels or mute and remove people.
//!
//! Apps learn the port and the certificate fingerprint from the engine state
//! (`intercom`), so they trust the server without asking. Channels are kept
//! in intercom.json; who is on and who is talking is sent as `intercom`
//! events while it changes.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use mumble_server::{ChannelSpec, ServerHandle, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Emit;

pub const DEFAULT_PORT: u16 = mumble_server::DEFAULT_PORT;
/// How often who is on and who is talking is checked for changes.
const WATCH: Duration = Duration::from_millis(150);
/// Channels a new show starts with, under the server's own (root) channel.
/// Binding again after a stop: tries, 100 ms apart.
const RESTART_TRIES: u32 = 10;
const DEFAULT_CHANNELS: [&str; 5] = ["Stage Manager", "Lighting", "Sound", "Deck", "Fly"];

/// How to run it, from the share settings.
#[derive(Debug, Clone)]
pub struct TalkConfig {
    /// 0: [`DEFAULT_PORT`].
    pub port: u16,
    /// The server's name, shown as the top channel.
    pub name: String,
    /// The view passcode: needed to connect when set.
    pub view_passcode: String,
    /// The edit passcode, accepted as well.
    pub edit_passcode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct SavedChannel {
    id: u32,
    name: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    channels: Vec<SavedChannel>,
}

pub struct Intercom {
    emit: Arc<dyn Emit>,
    store: Option<PathBuf>,
    /// The server certificate's folder; `None` makes a new one each start (demo).
    cert_dir: Option<PathBuf>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    server: Option<ServerHandle>,
    port: u16,
    /// For the server's own connections (a talk channel as an audio source).
    password: Option<String>,
    error: String,
    /// Bumped on every start, so an old watcher stops.
    run: u64,
    last: Value,
}

impl Intercom {
    pub fn new(emit: Arc<dyn Emit>, data_dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            emit,
            store: data_dir.as_ref().map(|d| d.join("intercom.json")),
            cert_dir: data_dir.map(|d| d.join("talk")),
            inner: Mutex::default(),
        })
    }

    /// Start (or restart with new settings). A failure (port in use) is kept
    /// in the state for the app to show; the rest of the server runs on.
    pub fn start(self: &Arc<Self>, cfg: TalkConfig) {
        self.stop();
        let port = if cfg.port == 0 { DEFAULT_PORT } else { cfg.port };
        let result = self.identity(&cfg.name).and_then(|id| {
            let settings = Settings {
                name: if cfg.name.trim().is_empty() { "Theater Show View".into() } else { cfg.name.trim().into() },
                port,
                password: Some(cfg.view_passcode.clone()).filter(|p| !p.is_empty()),
                also_accepted: [cfg.edit_passcode.clone()].into_iter().filter(|p| !p.is_empty()).collect(),
                channels: self.saved_channels(),
                // Stock Mumble apps find it on the network by itself.
                advertise: true,
                ..Default::default()
            };
            // Just after a stop the old sockets may still be closing (in
            // the background): try again for a moment.
            let mut tries = 0;
            loop {
                match ServerHandle::start(settings.clone(), id.clone()) {
                    Err(mumble_server::StartError::Bind { .. }) if tries < RESTART_TRIES => {
                        tries += 1;
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    r => break r.map_err(|e| e.to_string()),
                }
            }
        });
        let run = {
            let mut inner = self.inner.lock().unwrap();
            inner.run += 1;
            inner.port = port;
            inner.password = Some(cfg.view_passcode.clone()).filter(|p| !p.is_empty());
            match result {
                Ok(server) => {
                    log::info!("talk server on port {port}");
                    inner.server = Some(server);
                    inner.error.clear();
                }
                Err(e) => {
                    log::warn!("talk server didn't start: {e}");
                    inner.error = if e.contains("in use") {
                        format!("Talk couldn't use port {port}: another program has it (TheaterTalk Server, or Mumble's own server?). Quit it, or choose another talk port.")
                    } else {
                        format!("Talk didn't start: {e}")
                    };
                }
            }
            inner.run
        };
        self.save_channels();
        self.changed();
        let weak = Arc::downgrade(self);
        crate::spawn(watch(weak, run));
    }

    /// Disconnect everyone and close the port.
    pub fn stop(&self) {
        let server = {
            let mut inner = self.inner.lock().unwrap();
            inner.run += 1;
            inner.error.clear();
            inner.server.take()
        };
        if let Some(mut s) = server {
            s.stop();
            self.changed();
        }
    }

    /// For apps: `{ running, port, fingerprint, error, channels, users }`.
    pub fn state(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        let Some(server) = &inner.server else {
            return json!({ "running": false, "port": inner.port, "error": inner.error, "channels": [], "users": [] });
        };
        let snap = server.snapshot();
        let mut users: Vec<Value> = snap
            .users
            .iter()
            .map(|u| {
                json!({
                    "session": u.session,
                    "name": u.name,
                    "channel": u.channel,
                    "talking": u.talking,
                    "muted": u.self_mute || u.server_mute,
                    "deafened": u.self_deaf || u.server_deaf,
                    "serverMuted": u.server_mute,
                    "client": u.client,
                })
            })
            .collect();
        users.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        json!({
            "running": true,
            "port": server.port(),
            "fingerprint": server.certificate_fingerprint(),
            "error": "",
            "channels": snap.channels.iter().map(|c| json!({ "id": c.id, "parent": c.parent, "name": c.name })).collect::<Vec<_>>(),
            "users": users,
        })
    }

    /// How the server itself joins: port, certificate fingerprint, password.
    pub fn local_target(&self) -> Option<(u16, String, Option<String>)> {
        let inner = self.inner.lock().unwrap();
        let s = inner.server.as_ref()?;
        Some((s.port(), s.certificate_fingerprint().to_string(), inner.password.clone()))
    }

    /// The channels, for picking one as an audio source: `(id, name)`, the top one first.
    pub fn channels(&self) -> Vec<(u32, String)> {
        self.with_server(|s| s.snapshot().channels.into_iter().map(|c| (c.id, c.name)).collect())
    }

    pub fn add_channel(&self, name: &str) -> Result<Value, String> {
        let id = self.with_server(|s| s.add_channel(0, name)).ok_or("couldn't add that channel")?;
        self.after_channels();
        Ok(json!({ "id": id }))
    }

    pub fn rename_channel(&self, id: u32, name: &str) -> Result<(), String> {
        if id == 0 || !self.with_server(|s| s.rename_channel(id, name)) {
            return Err("couldn't rename that channel".into());
        }
        self.after_channels();
        Ok(())
    }

    /// Anyone in it moves to the top channel.
    pub fn remove_channel(&self, id: u32) -> Result<(), String> {
        if id == 0 || !self.with_server(|s| s.remove_channel(id)) {
            return Err("couldn't remove that channel".into());
        }
        self.after_channels();
        Ok(())
    }

    pub fn mute_user(&self, session: u32, mute: bool) -> Result<(), String> {
        self.with_server(|s| s.set_server_mute(session, mute)).then_some(()).ok_or_else(|| "they're no longer on talk".into())
    }

    pub fn kick_user(&self, session: u32) -> Result<(), String> {
        self.with_server(|s| s.kick(session, "Removed from talk by the show's operator"))
            .then_some(())
            .ok_or_else(|| "they're no longer on talk".into())
    }

    fn with_server<T: Default>(&self, f: impl FnOnce(&ServerHandle) -> T) -> T {
        match &self.inner.lock().unwrap().server {
            Some(s) => f(s),
            None => T::default(),
        }
    }

    fn after_channels(&self) {
        self.save_channels();
        self.changed();
    }

    /// Sends the state if it changed since last sent.
    fn changed(&self) {
        let state = self.state();
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.last == state {
                return;
            }
            inner.last = state.clone();
        }
        self.emit.emit("intercom", state);
    }

    fn identity(&self, name: &str) -> Result<mumble_core::Identity, String> {
        match &self.cert_dir {
            // Kept, so apps and Mumble apps that trusted it keep trusting it.
            Some(dir) => mumble_server::load_or_create_certificate(dir, name).map_err(|e| e.to_string()),
            None => mumble_core::Identity::generate(name).map_err(|e| e.to_string()),
        }
    }

    fn saved_channels(&self) -> Vec<ChannelSpec> {
        let saved: Option<Saved> = self.store.as_deref().and_then(crate::store::load_json);
        match saved {
            Some(s) => s.channels.into_iter().map(|c| ChannelSpec { id: Some(c.id), parent: 0, name: c.name }).collect(),
            None => DEFAULT_CHANNELS.iter().map(|n| ChannelSpec { id: None, parent: 0, name: (*n).into() }).collect(),
        }
    }

    fn save_channels(&self) {
        let Some(path) = &self.store else { return };
        let channels = self.with_server(|s| {
            s.snapshot()
                .channels
                .into_iter()
                .filter(|c| c.parent == Some(0))
                .map(|c| SavedChannel { id: c.id, name: c.name })
                .collect::<Vec<_>>()
        });
        if self.inner.lock().unwrap().server.is_none() {
            return;
        }
        if let Err(e) = crate::store::save_json(path, &Saved { channels }) {
            log::error!("could not save talk channels: {e}");
        }
    }
}

/// Sends who is on and who is talking as it changes, until stopped.
async fn watch(intercom: Weak<Intercom>, run: u64) {
    let mut tick = tokio::time::interval(WATCH);
    loop {
        tick.tick().await;
        let Some(i) = intercom.upgrade() else { return };
        if i.inner.lock().unwrap().run != run {
            return;
        }
        i.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sink(Mutex<Vec<Value>>);
    impl Emit for Sink {
        fn emit(&self, event: &str, payload: Value) {
            if event == "intercom" {
                self.0.lock().unwrap().push(payload);
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_with_default_channels_and_keeps_them() {
        let dir = std::env::temp_dir().join(format!("tsv-intercom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sink = Arc::new(Sink(Mutex::default()));
        let cfg = TalkConfig { port: 0, name: "Booth".into(), view_passcode: "crew".into(), edit_passcode: "sm".into() };

        let i = Intercom::new(sink.clone(), Some(dir.clone()));
        // Port 0 isn't "the default" to the server crate's tests, but here it is: use a free one.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        i.start(TalkConfig { port: free, ..cfg.clone() });
        let st = i.state();
        assert_eq!(st["running"], true, "{st}");
        let names: Vec<&str> = st["channels"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
        assert!(names.contains(&"Booth") && names.contains(&"Lighting"), "{names:?}");
        let fp = st["fingerprint"].as_str().unwrap().to_string();
        assert!(!sink.0.lock().unwrap().is_empty());

        let id = i.add_channel("Wardrobe").unwrap()["id"].as_u64().unwrap() as u32;
        i.remove_channel(DEFAULT_CHANNELS.len() as u32).unwrap_or(());
        i.rename_channel(id, "Costumes").unwrap();
        assert!(i.rename_channel(0, "x").is_err(), "the top channel is the server's name");
        i.stop();
        assert_eq!(i.state()["running"], false);

        // Same certificate and channels after a restart.
        let i = Intercom::new(sink.clone(), Some(dir.clone()));
        i.start(TalkConfig { port: free, ..cfg });
        let st = i.state();
        assert_eq!(st["fingerprint"], fp.as_str());
        let costumes = st["channels"].as_array().unwrap().iter().find(|c| c["name"] == "Costumes").cloned();
        assert_eq!(costumes.map(|c| c["id"].clone()), Some(json!(id)));
        i.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_taken_port_is_reported() {
        // Another Mumble server (TheaterTalk Server) on the same port.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let cfg = TalkConfig { port, name: String::new(), view_passcode: String::new(), edit_passcode: String::new() };
        let sink = Arc::new(Sink(Mutex::default()));
        let held = Intercom::new(sink.clone(), None);
        held.start(cfg.clone());
        assert_eq!(held.state()["running"], true);
        let i = Intercom::new(sink, None);
        i.start(cfg);
        let st = i.state();
        assert_eq!(st["running"], false);
        assert!(st["error"].as_str().unwrap().contains(&port.to_string()), "{st}");
    }
}
