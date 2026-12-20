//! Theater Show View engine, shared by the desktop/iOS app and the headless server.
//!
//! * [`device`]: one connection task per show device, with heartbeat and reconnects.
//! * [`qlab`], [`eos`]: protocol logic.
//! * [`discovery`]: Bonjour + subnet sweep.
//! * [`notes`]: Stage Crew notes bound to cues.
//! * [`server`]: shares a [`Core`] with Theater Show View apps over the network.
//! * [`client`]: connects an app to a server instead of to devices.
//! * [`demo`]: a simulated QLab and Eos running a show, for trying the app.
//! * [`video`]: RTSP cameras relayed to apps over WebRTC.
//! * [`boards`]: Stage view boards saved by name, for TV screens.
//! * [`web`]: the app's pages, served to browsers (TV screens).
//!
//! State leaves the engine only through [`Emit`] as named JSON events:
//! `device-status`, `device-structure`, `device-live`, `device-name`,
//! `device-removed`, `discovery`, `notes-changed`, `notes-active`, `cameras`,
//! `boards`.

pub mod boards;
pub mod script;
pub mod client;
pub mod demo;
pub mod device;
pub mod discovery;
pub mod eos;
pub mod net;
pub mod notes;
pub mod osc;
pub mod qlab;
pub mod server;
pub mod store;
pub mod tmix;
pub mod video;
pub mod web;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use device::{DeviceConfig, DeviceKind, DeviceManager};
use discovery::Discovery;
use notes::{Note, Notes};

/// Where engine state goes: the app's UI, network clients, or a test log.
pub trait Emit: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
}

/// Sends every event to several sinks (e.g. the local UI and the network server).
#[derive(Default)]
pub struct Fanout {
    sinks: RwLock<Vec<Arc<dyn Emit>>>,
}

impl Fanout {
    pub fn add(&self, sink: Arc<dyn Emit>) {
        self.sinks.write().unwrap().push(sink);
    }
}

impl Emit for Fanout {
    fn emit(&self, event: &str, payload: Value) {
        let sinks = self.sinks.read().unwrap().clone();
        if let Some((last, rest)) = sinks.split_last() {
            for s in rest {
                s.emit(event, payload.clone());
            }
            last.emit(event, payload);
        }
    }
}

static RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Tell the engine which Tokio runtime to use when called from outside one
/// (the Tauri app calls this with its runtime during setup).
pub fn set_runtime(handle: tokio::runtime::Handle) {
    let _ = RUNTIME.set(handle);
}

pub fn spawn<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(h) => h.spawn(fut),
        Err(_) => RUNTIME.get().expect("cueview_core::set_runtime was not called").spawn(fut),
    }
}

/// What a network client may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Watch cues and notes.
    View,
    /// Also edit notes and devices.
    Edit,
}

/// Every operation on the engine. The app's UI and network clients send the
/// same requests, so standalone and client modes behave identically.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Request {
    GetState,
    AddDevice { kind: DeviceKind, host: String, port: Option<u16>, name: Option<String>, group: Option<String> },
    UpdateDevice { config: DeviceConfig },
    RemoveDevice { id: String },
    ReconnectDevice { id: String },
    SetDeviceField { id: String, key: String, value: String },
    Rescan,
    SaveNote { note: Note },
    DeleteNote { id: String },
    ActivateNote { scope: String, note_id: Option<String> },
    /// Load notes from a file into a show (see [`notes::Notes::import`]).
    ImportNotes { notes: Vec<Note>, scope: String, scope_name: String, replace: bool },
    /// Load a backup of every show's notes, each into its own show.
    RestoreNotes { notes: Vec<Note>, replace: bool },
    /// Add an RTSP camera. Credentials may be given separately or in the address.
    AddCamera { name: String, url: String, username: Option<String>, password: Option<String> },
    /// Change a camera; `password: None` keeps the saved password.
    UpdateCamera { id: String, name: String, url: String, username: Option<String>, password: Option<String> },
    RemoveCamera { id: String },
    /// Start watching a camera: a WebRTC offer (SDP) in, `{ session, answer }` out.
    WatchCamera { id: String, offer: String },
    StopWatching { session: String },
    /// Save a Stage view board for TV screens, replacing one of the same name.
    SaveBoard { name: String, layout: Value },
    RemoveBoard { name: String },
}

impl Request {
    pub fn needs_edit(&self) -> bool {
        !matches!(self, Request::GetState | Request::WatchCamera { .. } | Request::StopWatching { .. })
    }
}

pub struct CoreConfig {
    /// Folder for devices.json, notes.json, cameras.json and boards.json; `None` keeps everything in memory.
    pub data_dir: Option<PathBuf>,
    /// Limit discovery to these networks (empty = all local networks).
    pub networks: Vec<net::Net>,
    /// Allow scanning for devices (it only runs when asked: [`Request::Rescan`]).
    pub discovery: bool,
}

pub struct Core {
    pub devices: DeviceManager,
    pub notes: Arc<Notes>,
    pub discovery: Arc<Discovery>,
    pub cameras: video::Cameras,
    pub boards: boards::Boards,
    pub emit: Arc<Fanout>,
}

impl Core {
    /// Build the engine and load saved devices and notes. Nothing scans the
    /// network until asked to.
    pub fn start(cfg: CoreConfig, sinks: Vec<Arc<dyn Emit>>) -> Arc<Core> {
        let fanout = Arc::new(Fanout::default());
        for s in sinks {
            fanout.add(s);
        }
        let emit: Arc<dyn Emit> = fanout.clone();
        if let Some(d) = &cfg.data_dir {
            let _ = std::fs::create_dir_all(d);
            log::info!("data folder: {}", d.display());
        }
        let notes = Notes::new(cfg.data_dir.as_ref().map(|d| d.join("notes.json")));
        let devices = DeviceManager::new(emit.clone(), notes.clone(), cfg.data_dir.as_ref().map(|d| d.join("devices.json")));
        devices.load();
        let discovery = Discovery::new(emit.clone(), cfg.networks, cfg.discovery);
        let cameras = video::Cameras::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("cameras.json")));
        let boards = boards::Boards::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("boards.json")));
        Arc::new(Core { devices, notes, discovery, cameras, boards, emit: fanout })
    }

    /// Stop all device connections and discovery (used when switching modes).
    pub fn shutdown(&self) {
        self.devices.shutdown();
        self.discovery.stop();
        self.cameras.shutdown();
    }

    /// (id, number, name) of every cue in a show, from the devices' current cue lists.
    pub fn cues_in_scope(&self, scope: &str) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        let mut take = |lists: &Value| {
            for l in lists.as_array().into_iter().flatten() {
                for c in l["cues"].as_array().into_iter().flatten() {
                    let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
                    out.push((s("id"), s("number"), s("name")));
                }
            }
        };
        for d in self.devices.snapshots() {
            let st = &d.structure;
            if st["kind"] == "eos" && st["scope"] == scope {
                take(&st["lists"]);
            }
            for w in st["workspaces"].as_array().into_iter().flatten() {
                if w["id"] == scope {
                    take(&w["lists"]);
                }
            }
        }
        out
    }

    pub fn state(&self) -> Value {
        json!({
            "devices": self.devices.snapshots(),
            "notes": self.notes.state(),
            "discovery": self.discovery.state(),
            "cameras": self.cameras.snapshot(),
            "boards": self.boards.snapshot(),
        })
    }

    pub async fn handle(&self, req: Request, role: Role) -> Result<Value, String> {
        if req.needs_edit() && role != Role::Edit {
            return Err("this connection is view-only".into());
        }
        let emit: Arc<dyn Emit> = self.emit.clone();
        let ok = |_| Ok(Value::Null);
        match req {
            Request::GetState => Ok(self.state()),
            Request::AddDevice { kind, host, port, name, group } => self
                .devices
                .add(kind, host, port, name.unwrap_or_default(), group.unwrap_or_default())
                .and_then(|s| serde_json::to_value(s).map_err(|e| e.to_string())),
            Request::UpdateDevice { config } => self.devices.update(config).and_then(ok),
            Request::RemoveDevice { id } => self.devices.remove(&id).and_then(ok),
            Request::ReconnectDevice { id } => self.devices.reconnect(&id).and_then(ok),
            Request::SetDeviceField { id, key, value } => self.devices.set_field(&id, key, value).and_then(ok),
            Request::Rescan => {
                spawn(self.discovery.clone().scan());
                Ok(Value::Null)
            }
            Request::SaveNote { note } => {
                let saved = self.notes.upsert(note, &emit);
                self.devices.refresh_notes();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }
            Request::DeleteNote { id } => {
                self.notes.delete(&id, &emit);
                self.devices.refresh_notes();
                Ok(Value::Null)
            }
            Request::ActivateNote { scope, note_id } => {
                self.notes.activate(&scope, note_id, &emit);
                Ok(Value::Null)
            }
            Request::ImportNotes { notes, scope, scope_name, replace } => {
                let cues = self.cues_in_scope(&scope);
                let sum = self.notes.import(notes, &scope, &scope_name, &cues, replace, &emit);
                self.devices.refresh_notes();
                serde_json::to_value(sum).map_err(|e| e.to_string())
            }
            Request::RestoreNotes { notes, replace } => {
                let mut shows: Vec<(String, String, Vec<Note>)> = Vec::new();
                for n in notes {
                    match shows.iter_mut().find(|(s, _, _)| *s == n.scope) {
                        Some((_, _, v)) => v.push(n),
                        None => shows.push((n.scope.clone(), n.scope_name.clone(), vec![n])),
                    }
                }
                let mut total = notes::ImportSummary::default();
                for (scope, name, notes) in &shows {
                    let cues = self.cues_in_scope(scope);
                    let s = self.notes.import(notes.clone(), scope, name, &cues, replace, &emit);
                    total.imported += s.imported;
                    total.by_number += s.by_number;
                    total.skipped += s.skipped;
                    total.removed += s.removed;
                    total.unmatched.extend(s.unmatched.into_iter().map(|u| format!("{u} ({name})")));
                }
                self.devices.refresh_notes();
                Ok(json!({ "shows": shows.len(), "summary": total }))
            }
            Request::AddCamera { name, url, username, password } => self
                .cameras
                .add(name, &url, username.unwrap_or_default(), password.unwrap_or_default())
                .and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
            Request::UpdateCamera { id, name, url, username, password } => {
                self.cameras.update(&id, name, &url, username.unwrap_or_default(), password).and_then(ok)
            }
            Request::RemoveCamera { id } => self.cameras.remove(&id).and_then(ok),
            Request::WatchCamera { id, offer } => self.cameras.watch(&id, &offer).await,
            Request::StopWatching { session } => {
                self.cameras.stop_watching(&session);
                Ok(Value::Null)
            }
            Request::SaveBoard { name, layout } => {
                self.boards.save(&name, layout).and_then(|b| serde_json::to_value(b).map_err(|e| e.to_string()))
            }
            Request::RemoveBoard { name } => self.boards.remove(&name).and_then(ok),
        }
    }
}
