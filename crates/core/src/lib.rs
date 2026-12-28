//! Theater Show View engine, shared by the desktop/iOS app and the headless server.
//!
//! * [`device`]: one connection task per show device, with heartbeat and reconnects.
//! * [`qlab`], [`eos`]: protocol logic.
//! * [`discovery`]: Bonjour + subnet sweep.
//! * [`notes`]: Deck Crew notes bound to cues.
//! * [`server`]: shares a [`Core`] with Theater Show View apps over the network.
//! * [`client`]: connects an app to a server instead of to devices.
//! * [`demo`]: a simulated QLab and Eos running a show, for trying the app.
//! * [`video`]: RTSP cameras relayed to apps over WebRTC.
//! * [`boards`]: Stage view boards saved by name, for TV screens.
//! * [`show`]: show files, everything above in one file to keep and open again.
//! * [`script`]: scripts read from PDF and Word files.
//! * [`web`]: the app's pages, served to browsers (TV screens).
//!
//! State leaves the engine only through [`Emit`] as named JSON events:
//! `device-status`, `device-structure`, `device-live`, `device-name`,
//! `device-removed`, `discovery`, `notes-changed`, `notes-active`, `cameras`,
//! `boards`, `show`, `script`, `script-marks`, `script-live`.

pub mod audio;
pub mod boards;
pub mod client;
pub mod demo;
pub mod device;
pub mod discovery;
pub mod eos;
pub mod finder;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod intercom;
#[cfg(any(target_os = "ios", target_os = "android"))]
#[path = "intercom_none.rs"]
pub mod intercom;
pub mod music;
pub mod net;
pub mod notes;
pub mod osc;
pub mod qlab;
pub mod script;
pub mod server;
pub mod show;
pub mod store;
#[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
pub mod talkclient;
pub mod tmix;
pub mod usbcam;
pub mod video;
pub mod web;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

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
    /// Add an RTSP camera (credentials may be given separately or in the
    /// address), or a USB camera on this computer when `usb` is given.
    AddCamera {
        name: String,
        #[serde(default)]
        url: String,
        username: Option<String>,
        password: Option<String>,
        #[serde(default)]
        usb: Option<video::UsbSource>,
    },
    /// Change a camera; `password: None` keeps the saved password.
    UpdateCamera {
        id: String,
        name: String,
        #[serde(default)]
        url: String,
        username: Option<String>,
        password: Option<String>,
        #[serde(default)]
        usb: Option<video::UsbSource>,
    },
    /// The USB cameras plugged into this computer: `{ supported, devices: [{ id, name }] }`.
    ListUsbCameras,
    RemoveCamera { id: String },
    /// Start watching a camera: a WebRTC offer (SDP) in, `{ session, answer }` out.
    WatchCamera { id: String, offer: String },
    StopWatching { session: String },
    /// The audio inputs on this computer: `{ supported, devices: [{ id, name, channels, default }] }`.
    ListAudioInputs,
    /// Add an audio source (a booth feed); `talk` also sends it into a TheaterTalk channel.
    AddAudioSource {
        name: String,
        #[serde(default)]
        input: audio::AudioInput,
        #[serde(default)]
        bitrate: u32,
        #[serde(default)]
        talk: Option<audio::TalkEdit>,
    },
    /// Change an audio source; a `talk` password of `None` keeps the saved one.
    UpdateAudioSource {
        id: String,
        name: String,
        #[serde(default)]
        input: audio::AudioInput,
        #[serde(default)]
        bitrate: u32,
        #[serde(default)]
        talk: Option<audio::TalkEdit>,
    },
    RemoveAudioSource { id: String },
    /// Start listening to an audio source: a WebRTC offer (SDP) in, `{ session, answer }` out.
    ListenAudio { id: String, offer: String },
    /// Hear an audio source with a camera (empty `audio`: none).
    SetCameraAudio { id: String, audio: String },
    /// Save a Stage view board for TV screens, replacing one of the same name.
    SaveBoard { name: String, layout: Value },
    RemoveBoard { name: String },
    /// Talk (the built-in intercom): add a channel under the top one.
    TalkAddChannel { name: String },
    TalkRenameChannel { id: u32, name: String },
    /// Anyone in it moves to the top channel.
    TalkRemoveChannel { id: u32 },
    /// Mute someone on talk (they still hear), or let them talk again.
    TalkMuteUser { session: u32, mute: bool },
    /// Remove someone from talk (they may connect again).
    TalkKickUser { session: u32 },
    /// Use a newly imported script; cue marks move to the same lines in it.
    ImportScript { script: script::Script },
    /// Save corrections to the script (same block ids); marks stay put.
    UpdateScript { script: script::Script },
    ClearScript,
    /// Add a cue mark (empty id) or change one.
    SaveCueMark { mark: script::store::CueMark },
    /// Change the show's Deck Crews (letter, name, colour).
    SaveCrews { crews: Vec<script::store::Crew> },
    DeleteCueMark { id: String },
    /// Become the script follower: the one app moving through the script line
    /// by line (view-only apps too). Refused while another app follows, unless `take_over`.
    /// `holder` (which connection) is filled in by the engine, never by apps.
    FollowScript {
        name: String,
        #[serde(default)]
        take_over: bool,
        #[serde(default, skip_deserializing)]
        holder: String,
    },
    StopFollowingScript {
        #[serde(default, skip_deserializing)]
        holder: String,
    },
    /// The script follower moves to a line (block id).
    SetScriptLine {
        block_id: u32,
        #[serde(default, skip_deserializing)]
        holder: String,
    },
    /// Save the open show to its file, on the computer running the engine.
    /// Choosing a file, opening and starting shows happen only on that computer.
    SaveShow,
}

impl Request {
    /// Say which connection sent a script-follower request (see [`Request::FollowScript`]).
    pub fn set_holder(&mut self, who: &str) {
        if let Request::FollowScript { holder, .. } | Request::StopFollowingScript { holder } | Request::SetScriptLine { holder, .. } = self {
            *holder = who.to_string();
        }
    }

    pub fn needs_edit(&self) -> bool {
        // Following the script moves only the shared line, so view-only apps may do it too.
        !matches!(
            self,
            Request::GetState
                | Request::WatchCamera { .. }
                | Request::ListenAudio { .. }
                | Request::StopWatching { .. }
                | Request::FollowScript { .. }
                | Request::StopFollowingScript { .. }
                | Request::SetScriptLine { .. }
        )
    }
}

/// Requests with no connection named come from the app running the engine.
fn local(holder: &str) -> &str {
    if holder.is_empty() { "local" } else { holder }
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
    pub audio: audio::AudioSources,
    pub boards: boards::Boards,
    /// Talk: the Mumble server that runs while the engine shares.
    pub intercom: Arc<intercom::Intercom>,
    /// The show's script and its cue marks.
    pub script: Arc<script::store::ScriptStore>,
    pub emit: Arc<Fanout>,
    data_dir: Option<PathBuf>,
    /// The open show, and what apps were last told about it.
    show: Mutex<show::ShowState>,
    show_sent: Mutex<Option<show::ShowInfo>>,
    /// Save the show to its file after every change (the headless server's `--show`).
    autosave: std::sync::atomic::AtomicBool,
}

/// Checks for unsaved changes after the engine changes something by itself
/// (notes following renamed cues, for example).
struct ShowWatch(OnceLock<Weak<Core>>);

impl Emit for ShowWatch {
    fn emit(&self, event: &str, _: Value) {
        if matches!(event, "notes-changed" | "cameras" | "audio-sources" | "boards" | "device-removed" | "script" | "script-marks")
            && let Some(core) = self.0.get().and_then(Weak::upgrade)
            && let Some(rt) = tokio::runtime::Handle::try_current().ok().or_else(|| RUNTIME.get().cloned())
        {
            // Later, not now: the event may be sent while a store is locked.
            rt.spawn(async move { core.show_check() });
        }
    }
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
        let script = script::store::ScriptStore::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("script.json")));
        script.set_notes(notes.clone());
        devices.add_listener(script.clone());
        devices.load();
        let discovery = Discovery::new(emit.clone(), cfg.networks, cfg.discovery);
        let cameras = video::Cameras::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("cameras.json")));
        let audio = audio::AudioSources::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("audio.json")));
        cameras.set_audio(audio.clone());
        audio.start();
        let boards = boards::Boards::new(emit.clone(), cfg.data_dir.as_ref().map(|d| d.join("boards.json")));
        let intercom = intercom::Intercom::new(emit.clone(), cfg.data_dir.clone());
        audio.set_intercom(&intercom);
        let show = cfg.data_dir.as_deref().map(show::current).unwrap_or_default();
        let watch = Arc::new(ShowWatch(OnceLock::new()));
        fanout.add(watch.clone());
        let core = Arc::new(Core {
            devices,
            notes,
            discovery,
            cameras,
            audio,
            boards,
            intercom,
            script,
            emit: fanout,
            data_dir: cfg.data_dir,
            show: Mutex::new(show),
            show_sent: Mutex::default(),
            autosave: Default::default(),
        });
        if core.data_dir.is_none() {
            // Nothing is saved (the demo): nothing to lose either.
            core.show.lock().unwrap().saved = core.content().fingerprint();
        }
        let _ = watch.0.set(Arc::downgrade(&core));
        core
    }

    /// What the open show is made of now, passwords included.
    pub fn content(&self) -> show::Content {
        let script = self.script.saved();
        show::Content {
            script: script.script,
            marks: script.marks,
            crews: script.crews,
            devices: self.devices.configs(),
            cameras: self.cameras.configs(),
            audio_sources: self.audio.configs(),
            boards: self.boards.snapshot(),
            notes: self.notes.list(),
            talk_channels: self.data_dir.as_deref().map(show::talk_channels).unwrap_or_default(),
        }
    }

    pub fn show_info(&self) -> show::ShowInfo {
        self.show.lock().unwrap().info(&self.content())
    }

    /// Keep the show file up to date by saving it after every change.
    pub fn set_autosave(&self, on: bool) {
        self.autosave.store(on, std::sync::atomic::Ordering::Relaxed);
        self.show_check();
    }

    /// Tell apps if the show's name or saved state changed (saving first when
    /// autosaving).
    pub fn show_check(&self) {
        let info = self.show_info();
        if info.modified && info.has_file && self.autosave.load(std::sync::atomic::Ordering::Relaxed) {
            // save_show checks again once saved.
            if let Err(e) = self.save_show(None, None) {
                log::error!("could not save the show: {e}");
            } else {
                return;
            }
        }
        let mut sent = self.show_sent.lock().unwrap();
        if sent.as_ref() != Some(&info) {
            *sent = Some(info.clone());
            drop(sent);
            self.emit.emit("show", serde_json::to_value(info).unwrap_or_default());
        }
    }

    /// Save the show to `path`, or to its own file when `None`. `passwords:
    /// None` keeps the choice made when the show was last saved.
    pub fn save_show(&self, path: Option<&Path>, passwords: Option<bool>) -> Result<show::ShowInfo, String> {
        let mut st = self.show.lock().unwrap().clone();
        let path = match path {
            Some(p) if p.extension().is_some_and(|e| e == show::EXTENSION) => p.to_path_buf(),
            Some(p) => PathBuf::from(format!("{}.{}", p.display(), show::EXTENSION)),
            None if !st.path.is_empty() => PathBuf::from(&st.path),
            None => return Err("this show hasn't been saved to a file yet: save it on the computer running Theater Show View".into()),
        };
        let passwords = passwords.unwrap_or(st.passwords);
        let content = self.content();
        show::write(&path, content.clone(), passwords)?;
        show::saved(self.data_dir.as_deref(), &mut st, &path, &content, passwords)?;
        *self.show.lock().unwrap() = st;
        self.show_check();
        Ok(self.show_info())
    }

    /// Stop all device connections and discovery (used when switching modes).
    pub fn shutdown(&self) {
        self.devices.shutdown();
        self.discovery.stop();
        self.cameras.shutdown();
        self.audio.shutdown();
        self.intercom.stop();
    }

    /// The device cue a script's cue tag names (`{LX 12}`, `{SQ 4}`, `{TM 14}`),
    /// in a connected device of its kind: by cue number (an Eos number may
    /// carry its list, 1/12). TheatreMix cues are known by number alone.
    pub fn find_tagged_cue(&self, t: &script::tags::Tag) -> Option<script::store::Found> {
        let want = t.number.trim();
        let matches = |num: &str| num == want || num.rsplit_once('/').is_some_and(|(_, n)| n == want);
        for d in self.devices.snapshots() {
            let st = &d.structure;
            if st["kind"] != t.kind.as_str() {
                continue;
            }
            let str_of = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let mut scopes: Vec<(String, String, &Value)> = Vec::new();
            match t.kind.as_str() {
                "qlab" => {
                    for w in st["workspaces"].as_array().into_iter().flatten() {
                        scopes.push((str_of(&w["id"]), str_of(&w["name"]), &w["lists"]));
                    }
                }
                _ => scopes.push((str_of(&st["scope"]), str_of(&st["show"]), &st["lists"])),
            }
            for (scope, name, lists) in scopes {
                if scope.is_empty() {
                    continue;
                }
                if t.kind == "theatremix" {
                    if want.parse::<f64>().is_ok() {
                        return Some((scope, name, want.into(), want.into(), String::new()));
                    }
                    continue;
                }
                for l in lists.as_array().into_iter().flatten() {
                    for c in l["cues"].as_array().into_iter().flatten() {
                        if matches(c["number"].as_str().unwrap_or_default()) {
                            return Some((scope, name, str_of(&c["id"]), str_of(&c["number"]), str_of(&c["name"])));
                        }
                    }
                }
            }
        }
        None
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
            "audio": audio::state(&self.audio),
            "boards": self.boards.snapshot(),
            "intercom": self.intercom.state(),
            "show": self.show_info(),
            "script": self.script.state(),
        })
    }

    pub async fn handle(&self, req: Request, role: Role) -> Result<Value, String> {
        if req.needs_edit() && role != Role::Edit {
            return Err("this connection is view-only".into());
        }
        let changes = req.needs_edit();
        let out = self.handle_inner(req).await;
        if changes {
            self.show_check();
        }
        out
    }

    async fn handle_inner(&self, req: Request) -> Result<Value, String> {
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
                self.script.crew_notes_changed();
                serde_json::to_value(saved).map_err(|e| e.to_string())
            }
            Request::DeleteNote { id } => {
                self.notes.delete(&id, &emit);
                self.devices.refresh_notes();
                self.script.crew_notes_changed();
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
                self.script.crew_notes_changed();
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
                self.script.crew_notes_changed();
                Ok(json!({ "shows": shows.len(), "summary": total }))
            }
            Request::AddCamera { name, url, username, password, usb } => match usb {
                Some(usb) => self.cameras.add_usb(name, usb),
                None => self.cameras.add(name, &url, username.unwrap_or_default(), password.unwrap_or_default()),
            }
            .and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
            Request::UpdateCamera { id, name, url, username, password, usb } => match usb {
                Some(usb) => self.cameras.update_usb(&id, name, usb),
                None => self.cameras.update(&id, name, &url, username.unwrap_or_default(), password),
            }
            .and_then(ok),
            Request::ListUsbCameras => {
                let devices = tokio::task::spawn_blocking(usbcam::devices).await.map_err(|e| e.to_string())??;
                Ok(json!({ "supported": usbcam::SUPPORTED, "devices": devices }))
            }
            Request::RemoveCamera { id } => self.cameras.remove(&id).and_then(ok),
            Request::WatchCamera { id, offer } => self.cameras.watch(&id, &offer).await,
            Request::StopWatching { session } => {
                self.cameras.stop_watching(&session);
                Ok(Value::Null)
            }
            Request::ListAudioInputs => {
                let mut devices = tokio::task::spawn_blocking(audio::AudioSources::inputs).await.map_err(|e| e.to_string())??;
                devices.extend(audio::AudioSources::talk_inputs(&self.intercom));
                Ok(json!({ "supported": audio::SUPPORTED, "devices": devices }))
            }
            Request::AddAudioSource { name, input, bitrate, talk } => self
                .audio
                .add(name, input, bitrate, talk)
                .and_then(|a| serde_json::to_value(a).map_err(|e| e.to_string())),
            Request::UpdateAudioSource { id, name, input, bitrate, talk } => {
                self.audio.update(&id, name, input, bitrate, talk).and_then(ok)
            }
            Request::RemoveAudioSource { id } => {
                self.audio.remove(&id)?;
                self.cameras.forget_audio(&id);
                Ok(Value::Null)
            }
            Request::ListenAudio { id, offer } => self.cameras.listen(&id, &offer).await,
            Request::SetCameraAudio { id, audio } => self.cameras.set_camera_audio(&id, &audio).and_then(ok),
            Request::SaveBoard { name, layout } => {
                self.boards.save(&name, layout).and_then(|b| serde_json::to_value(b).map_err(|e| e.to_string()))
            }
            Request::RemoveBoard { name } => self.boards.remove(&name).and_then(ok),
            Request::TalkAddChannel { name } => self.intercom.add_channel(&name),
            Request::TalkRenameChannel { id, name } => self.intercom.rename_channel(id, &name).and_then(ok),
            Request::TalkRemoveChannel { id } => self.intercom.remove_channel(id).and_then(ok),
            Request::TalkMuteUser { session, mute } => self.intercom.mute_user(session, mute).and_then(ok),
            Request::TalkKickUser { session } => self.intercom.kick_user(session).and_then(ok),
            Request::ImportScript { mut script } => {
                // Cue tags typed into the file become marks once the script is in.
                let tags = std::mem::take(&mut script.tags);
                let placed = self.script.import(script)?;
                let tagged = self.script.place_tags(&tags, |t| self.find_tagged_cue(t));
                let mut out = serde_json::to_value(placed).map_err(|e| e.to_string())?;
                out["tags"] = serde_json::to_value(tagged).map_err(|e| e.to_string())?;
                Ok(out)
            }
            Request::SaveCrews { crews } => self.script.save_crews(crews).and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
            Request::UpdateScript { script } => self.script.update(script).and_then(ok),
            Request::ClearScript => {
                self.script.clear();
                Ok(Value::Null)
            }
            Request::SaveCueMark { mark } => self.script.save_mark(mark).and_then(|m| serde_json::to_value(m).map_err(|e| e.to_string())),
            Request::DeleteCueMark { id } => self.script.delete_mark(&id).and_then(ok),
            Request::FollowScript { name, take_over, holder } => self.script.follow(local(&holder), &name, take_over),
            Request::StopFollowingScript { holder } => {
                self.script.unfollow(local(&holder));
                Ok(Value::Null)
            }
            Request::SetScriptLine { block_id, holder } => self.script.set_line(local(&holder), block_id).and_then(ok),
            Request::SaveShow => self.save_show(None, None).and_then(|i| serde_json::to_value(i).map_err(|e| e.to_string())),
        }
    }
}
