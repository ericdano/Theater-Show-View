//! Theater Show View app (macOS, Windows, iOS). The engine lives in `cueview-core`;
//! this crate hosts it in a Tauri window and adds two network roles:
//!
//! * **Client** (default): connects to a Theater Show View server and shows its devices
//!   and notes; never contacts show devices itself.
//! * **Standalone**: talks to devices itself. Optionally *shares* them with
//!   other Theater Show View apps by running a server.
//! * **Demo**: a simulated QLab and Eos running a show inside the app (see
//!   `cueview_core::demo`), so the app can be tried without a show network.
//!
//! Switching mode applies immediately (no restart, which iOS can't do).

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use cueview_core::client::{RemoteClient, RemoteStatus};
use cueview_core::server::{self, ServerConfig, ServerHandle};
use cueview_core::{Core, CoreConfig, Emit, Request, Role};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{Emitter, Manager};
use tokio::sync::Mutex;

#[cfg(target_os = "macos")]
mod sparkle;
mod talk;
#[cfg(windows)]
mod updater;
#[cfg(desktop)]
mod menu;

/// The iOS (and any mobile) app is a client only: it connects to a Theater Show View
/// server and never contacts show devices itself.
const CLIENT_ONLY: bool = cfg!(mobile);

/// Settings this build can't use are switched off.
fn allowed(mut s: Settings) -> Settings {
    if CLIENT_ONLY {
        if s.mode == Mode::Standalone {
            s.mode = Mode::Client;
        }
        s.share.enabled = false;
    }
    s
}

struct TauriEmit(tauri::AppHandle);

impl Emit for TauriEmit {
    fn emit(&self, event: &str, payload: Value) {
        if let Err(e) = self.0.emit(event, payload) {
            log::warn!("emit {event} failed: {e}");
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Standalone,
    /// Default: crew devices should go through a server so show devices are
    /// contacted once. Talking to devices directly is a deliberate choice.
    #[default]
    Client,
    /// A simulated show, nothing on the network (works on iOS too).
    Demo,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Share {
    enabled: bool,
    /// 0 means the default port.
    port: u16,
    /// Address to accept apps on; empty = every network this computer is on.
    listen: String,
    view_passcode: String,
    edit_passcode: String,
    name: String,
    /// Talk (the built-in intercom) is on unless this is set.
    talk_off: bool,
    /// 0 means talk's default port (64738).
    talk_port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    mode: Mode,
    /// Client mode: server address, `host` or `host:port`.
    server_address: String,
    server_passcode: String,
    /// How this app introduces itself to a server, e.g. "SL iPad".
    device_name: String,
    share: Share,
    /// Standalone: only discover devices in these networks (CIDR); empty = all.
    networks: Vec<String>,
    /// Desktop: don't look for new versions in the background.
    skip_update_checks: bool,
}

enum Backend {
    None,
    Local { core: Arc<Core>, share: Option<ServerHandle>, share_error: String },
    Remote(Arc<RemoteClient>),
    Demo { core: Arc<Core>, _sim: cueview_core::demo::Demo },
}

struct AppState {
    app: tauri::AppHandle,
    dir: Option<PathBuf>,
    settings: Mutex<Settings>,
    backend: Mutex<Backend>,
    /// This app's own talk connection (the intercom).
    #[cfg_attr(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")), allow(dead_code))]
    talk: talk::Client,
}

impl AppState {
    fn settings_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("settings.json"))
    }

    fn emit(&self) -> Arc<dyn Emit> {
        Arc::new(TauriEmit(self.app.clone()))
    }

    /// Tear down the current backend and start the one `s` describes.
    async fn apply(&self, s: &Settings) -> Result<(), String> {
        let networks = cueview_core::net::parse_list(&s.networks)?;
        talk::leave(self);
        let mut backend = self.backend.lock().await;
        match std::mem::replace(&mut *backend, Backend::None) {
            Backend::Local { core, share, .. } => {
                if let Some(h) = share {
                    h.stop();
                }
                core.shutdown();
            }
            Backend::Remote(c) => c.stop(),
            Backend::Demo { core, _sim } => {
                _sim.stop();
                core.shutdown();
            }
            Backend::None => {}
        }
        let emit = self.emit();
        *backend = match s.mode {
            Mode::Standalone => {
                let core = Core::start(
                    CoreConfig { data_dir: self.dir.clone(), networks, discovery: true },
                    vec![emit.clone()],
                );
                let (share, share_error) = if s.share.enabled {
                    match start_share(core.clone(), &s.share).await {
                        Ok(h) => (Some(h), String::new()),
                        Err(e) => (None, e),
                    }
                } else {
                    (None, String::new())
                };
                emit.emit("resync", core.state());
                Backend::Local { core, share, share_error }
            }
            Mode::Demo => {
                // In memory only: nothing the demo does is saved.
                let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![emit.clone()]);
                let sim = cueview_core::demo::start(&core).await?;
                emit.emit("resync", core.state());
                Backend::Demo { core, _sim: sim }
            }
            Mode::Client => {
                emit.emit("resync", empty_state());
                if s.server_address.trim().is_empty() {
                    Backend::None
                } else {
                    let name = if s.device_name.is_empty() { "Theater Show View app" } else { &s.device_name };
                    Backend::Remote(RemoteClient::start(&s.server_address, &s.server_passcode, name, emit.clone()))
                }
            }
        };
        drop(backend);
        emit.emit("app-status", self.status().await);
        Ok(())
    }

    async fn status(&self) -> Value {
        let settings = self.settings.lock().await.clone();
        let backend = self.backend.lock().await;
        let (role, remote, share): (Role, Option<RemoteStatus>, Value) = match &*backend {
            Backend::Local { share, share_error, .. } => (
                Role::Edit,
                None,
                json!({
                    "running": share.is_some(),
                    "port": share.as_ref().map(|h| h.addr.port()),
                    "clients": share.as_ref().map(|h| h.clients()).unwrap_or(0),
                    "error": share_error,
                }),
            ),
            Backend::Remote(c) => {
                let st = c.status();
                (st.role.unwrap_or(Role::View), Some(st), Value::Null)
            }
            Backend::Demo { .. } => (Role::Edit, None, Value::Null),
            Backend::None => (Role::View, None, Value::Null),
        };
        json!({
            "settings": settings,
            "role": role,
            "remote": remote,
            "share": share,
            "addresses": local_addresses(),
            "clientOnly": CLIENT_ONLY,
            "demo": matches!(&*backend, Backend::Demo { .. }),
            "updates": updates_kind(),
            "talk": cfg!(any(target_os = "macos", windows, target_os = "ios", target_os = "android")),
            // A talk key that works with another app in front.
            "globalKeys": cfg!(any(target_os = "macos", windows)),
        })
    }
}

/// How this build updates itself: "sparkle" (macOS), "windows", or null.
fn updates_kind() -> Value {
    #[cfg(target_os = "macos")]
    if sparkle::available() {
        return json!("sparkle");
    }
    #[cfg(windows)]
    return json!("windows");
    #[allow(unreachable_code)]
    Value::Null
}

fn empty_state() -> Value {
    json!({ "devices": [], "notes": { "notes": [], "active": {} }, "discovery": { "found": [], "scanning": false } })
}

async fn start_share(core: Arc<Core>, s: &Share) -> Result<ServerHandle, String> {
    let ip: IpAddr = if s.listen.trim().is_empty() {
        IpAddr::from([0, 0, 0, 0])
    } else {
        s.listen.trim().parse().map_err(|_| format!("“{}” is not an IP address", s.listen))?
    };
    let port = if s.port == 0 { server::DEFAULT_PORT } else { s.port };
    let cfg = ServerConfig {
        listen: SocketAddr::new(ip, port),
        view_passcode: s.view_passcode.clone(),
        edit_passcode: s.edit_passcode.clone(),
        name: if s.name.is_empty() { "Theater Show View".into() } else { s.name.clone() },
        talk_port: (!s.talk_off).then_some(s.talk_port),
    };
    server::start(core, cfg).await
}

/// This computer's IPv4 addresses, to tell other apps where to connect.
fn local_addresses() -> Vec<Value> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && !i.is_p2p())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(json!({ "interface": i.name, "address": v4.ip.to_string(), "prefix": v4.prefixlen })),
            _ => None,
        })
        .collect()
}

#[tauri::command]
async fn call(state: tauri::State<'_, AppState>, req: Request) -> Result<Value, String> {
    let backend = state.backend.lock().await;
    match &*backend {
        Backend::Local { core, .. } => {
            let core = core.clone();
            drop(backend);
            core.handle(req, Role::Edit).await
        }
        Backend::Remote(c) => {
            let c = c.clone();
            drop(backend);
            c.request(req).await
        }
        Backend::Demo { core, .. } => match req {
            Request::AddDevice { .. } | Request::RemoveDevice { .. } | Request::UpdateDevice { .. } | Request::Rescan => {
                Err("the demo show's devices can't be changed; leave the demo to use your own".into())
            }
            req => {
                let core = core.clone();
                drop(backend);
                core.handle(req, Role::Edit).await
            }
        },
        Backend::None => match req {
            Request::GetState => Ok(empty_state()),
            _ => Err("not connected: enter the Theater Show View server's address in Settings".into()),
        },
    }
}

/// The page says what's possible now, for the menu bar (Mac and Windows).
#[tauri::command]
fn menu_state(app: tauri::AppHandle, state: Value) {
    #[cfg(desktop)]
    if let Ok(s) = serde_json::from_value::<menu::MenuState>(state) {
        menu::update(&app, &s);
    }
    #[cfg(not(desktop))]
    let _ = (app, state);
}

/// Scale the whole page (text and all), like a browser's zoom. 1.0 = actual size.
#[tauri::command]
fn set_zoom(webview: tauri::Webview, scale: f64) -> Result<(), String> {
    webview.set_zoom(scale.clamp(0.5, 3.0)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_status(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    Ok(state.status().await)
}

#[tauri::command]
async fn save_settings(state: tauri::State<'_, AppState>, settings: Settings) -> Result<Value, String> {
    let settings = allowed(settings);
    cueview_core::net::parse_list(&settings.networks)?;
    if let Some(p) = state.settings_path() {
        cueview_core::store::save_json(&p, &settings).map_err(|e| format!("could not save settings: {e}"))?;
    }
    *state.settings.lock().await = settings.clone();
    #[cfg(target_os = "macos")]
    {
        let on = !settings.skip_update_checks;
        let _ = state.app.run_on_main_thread(move || sparkle::set_automatic_checks(on));
    }
    state.apply(&settings).await?;
    Ok(state.status().await)
}

/// Theater Show View servers on the local network, for the Connect panel.
#[tauri::command]
async fn find_servers() -> Vec<cueview_core::finder::FoundServer> {
    cueview_core::finder::find(std::time::Duration::from_secs(3)).await
}

/// Look for a newer version now. macOS: opens Sparkle's window (returns null).
/// Windows: `{ version, notes }` of a newer version, or null when up to date.
#[tauri::command]
async fn check_for_updates(app: tauri::AppHandle) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    if sparkle::available() {
        app.run_on_main_thread(sparkle::check_for_updates).map_err(|e| e.to_string())?;
        return Ok(Value::Null);
    }
    #[cfg(windows)]
    return Ok(updater::check(&app).await?.unwrap_or(Value::Null));
    #[allow(unreachable_code)]
    {
        let _ = app;
        Err("this build doesn't update itself".into())
    }
}

/// Windows: install the version the last check found (the app then restarts).
#[tauri::command]
async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    return updater::install(&app).await;
    #[allow(unreachable_code)]
    {
        let _ = app;
        Err("this build doesn't update itself".into())
    }
}

/// A show's Deck Crew notes on disk (`*.cuenotes`, JSON).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotesFile {
    format: String,
    version: u32,
    show: String,
    saved_at: u64,
    notes: Vec<cueview_core::notes::Note>,
}

const NOTES_FORMAT: &str = "cueview-notes";
/// A backup of every show's notes: each note keeps its own show (`scope`).
const ALL_NOTES_FORMAT: &str = "cueview-notes-all";

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn read_notes_file(path: &str) -> Result<NotesFile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not open {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("not a Theater Show View notes file: {e}"))
}

/// Server mode: the apps connected now, and the ones disconnected (refused).
#[tauri::command]
async fn server_sessions(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let backend = state.backend.lock().await;
    match &*backend {
        Backend::Local { share: Some(h), .. } => Ok(json!({ "sessions": h.sessions(), "blocked": h.blocked() })),
        _ => Ok(json!({ "sessions": [], "blocked": [] })),
    }
}

/// Server mode: drop a connected app and refuse it until allowed again.
#[tauri::command]
async fn server_disconnect(state: tauri::State<'_, AppState>, id: u64) -> Result<bool, String> {
    let backend = state.backend.lock().await;
    match &*backend {
        Backend::Local { share: Some(h), .. } => Ok(h.disconnect(id)),
        _ => Err("not sharing".into()),
    }
}

/// Server mode: let a disconnected app connect again.
#[tauri::command]
async fn server_allow(state: tauri::State<'_, AppState>, blocked: server::Blocked) -> Result<(), String> {
    let backend = state.backend.lock().await;
    match &*backend {
        Backend::Local { share: Some(h), .. } => {
            h.allow(&blocked);
            Ok(())
        }
        _ => Err("not sharing".into()),
    }
}

#[tauri::command]
async fn export_notes(state: tauri::State<'_, AppState>, path: String, scope: String, show: String) -> Result<usize, String> {
    let all = call(state, Request::GetState).await?;
    let notes: Vec<cueview_core::notes::Note> =
        serde_json::from_value(all["notes"]["notes"].clone()).map_err(|e| e.to_string())?;
    let mut notes: Vec<_> = notes.into_iter().filter(|n| n.scope == scope).collect();
    notes.sort_by(|a, b| a.cue_number.cmp(&b.cue_number));
    let count = notes.len();
    let file = NotesFile {
        format: NOTES_FORMAT.into(),
        version: 1,
        show,
        saved_at: now_secs(),
        notes,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("could not save {path}: {e}"))?;
    Ok(count)
}

#[tauri::command]
async fn import_notes(
    state: tauri::State<'_, AppState>,
    path: String,
    scope: String,
    show: String,
    replace: bool,
) -> Result<Value, String> {
    let file = read_notes_file(&path)?;
    if file.format == ALL_NOTES_FORMAT {
        return Err("this file holds the notes for every show: load it with Load all notes… in Settings".into());
    }
    if file.format != NOTES_FORMAT {
        return Err("not a Theater Show View notes file".into());
    }
    call(state, Request::ImportNotes { notes: file.notes, scope, scope_name: show, replace }).await
}

/// Save every show's notes (all the notes this app or server holds) to one file.
#[tauri::command]
async fn export_all_notes(state: tauri::State<'_, AppState>, path: String) -> Result<Value, String> {
    let all = call(state, Request::GetState).await?;
    let mut notes: Vec<cueview_core::notes::Note> =
        serde_json::from_value(all["notes"]["notes"].clone()).map_err(|e| e.to_string())?;
    notes.sort_by(|a, b| a.scope_name.cmp(&b.scope_name).then(a.cue_number.cmp(&b.cue_number)));
    let mut shows: Vec<&str> = notes.iter().map(|n| n.scope.as_str()).collect();
    shows.sort_unstable();
    shows.dedup();
    let summary = json!({ "notes": notes.len(), "shows": shows.len() });
    let file = NotesFile { format: ALL_NOTES_FORMAT.into(), version: 1, show: String::new(), saved_at: now_secs(), notes };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("could not save {path}: {e}"))?;
    Ok(summary)
}

/// Load a file from [`export_all_notes`]: each show's notes go back to that show.
/// A single show's file is loaded into the show it was saved from.
#[tauri::command]
async fn import_all_notes(state: tauri::State<'_, AppState>, path: String, replace: bool) -> Result<Value, String> {
    let file = read_notes_file(&path)?;
    if file.format != ALL_NOTES_FORMAT && file.format != NOTES_FORMAT {
        return Err("not a Theater Show View notes file".into());
    }
    call(state, Request::RestoreNotes { notes: file.notes, replace }).await
}

/// Read a script from a PDF or Word file, for the import review. Nothing is
/// stored until the reviewed script is sent with `import_script`.
#[tauri::command]
async fn script_read(path: String) -> Result<Value, String> {
    #[cfg(desktop)]
    {
        let bytes = std::fs::read(&path).map_err(|e| format!("could not open {path}: {e}"))?;
        let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let script = tauri::async_runtime::spawn_blocking(move || cueview_core::script::import(&name, bytes))
            .await
            .map_err(|e| e.to_string())??;
        let characters = script.characters();
        Ok(json!({ "script": script, "characters": characters }))
    }
    #[cfg(mobile)]
    {
        let _ = path;
        Err("scripts are imported on a Mac or Windows computer".into())
    }
}

/// Save the script as a Word file with a cue tag for each cue mark, to mark up
/// offline and import again.
#[tauri::command]
async fn script_export(state: tauri::State<'_, AppState>, path: String) -> Result<Value, String> {
    #[cfg(desktop)]
    {
        let all = call(state, Request::GetState).await?;
        let script: Option<cueview_core::script::Script> =
            serde_json::from_value(all["script"]["script"].clone()).map_err(|e| e.to_string())?;
        let script = script.ok_or("there's no script to export")?;
        let marks: Vec<cueview_core::script::store::CueMark> =
            serde_json::from_value(all["script"]["marks"].clone()).map_err(|e| e.to_string())?;
        let notes: Vec<cueview_core::notes::Note> =
            serde_json::from_value(all["notes"]["notes"].clone()).map_err(|e| e.to_string())?;
        let (bytes, sum) = cueview_core::script::export::docx(&script, &marks, &notes)?;
        std::fs::write(&path, bytes).map_err(|e| format!("could not save {path}: {e}"))?;
        serde_json::to_value(sum).map_err(|e| e.to_string())
    }
    #[cfg(mobile)]
    {
        let _ = (state, path);
        Err("scripts are exported on a Mac or Windows computer".into())
    }
}

/// Stop the local engine, change its data folder with `f`, and start it again.
/// Shows are opened and started only on the computer that runs them.
async fn with_engine_stopped<T>(state: &AppState, f: impl FnOnce(&std::path::Path) -> Result<T, String>) -> Result<T, String> {
    let settings = state.settings.lock().await.clone();
    if settings.mode != Mode::Standalone {
        return Err("shows are opened on the computer that runs the show: in Settings, choose Connect to devices directly".into());
    }
    let dir = state.dir.clone().ok_or("this app has no data folder")?;
    if let Backend::Local { core, share, .. } = std::mem::replace(&mut *state.backend.lock().await, Backend::None) {
        if let Some(h) = share {
            h.stop();
        }
        core.shutdown();
    }
    let out = f(&dir);
    // Start again whatever happened: a failed open leaves the show as it was.
    state.apply(&settings).await?;
    out
}

/// Open a show file in place of the current show (standalone mode).
#[tauri::command]
async fn show_open(state: tauri::State<'_, AppState>, path: String) -> Result<String, String> {
    // Check the file before stopping anything.
    cueview_core::show::read(std::path::Path::new(&path))?;
    with_engine_stopped(&state, |dir| cueview_core::show::open(dir, std::path::Path::new(&path))).await
}

/// Start a new, unsaved show, keeping this computer's devices and cameras if asked.
#[tauri::command]
async fn show_new(state: tauri::State<'_, AppState>, keep_equipment: bool) -> Result<(), String> {
    with_engine_stopped(&state, |dir| cueview_core::show::new(dir, keep_equipment)).await
}

/// Save the show to a file chosen on this computer.
#[tauri::command]
async fn show_save_as(state: tauri::State<'_, AppState>, path: String, passwords: bool) -> Result<Value, String> {
    let backend = state.backend.lock().await;
    let Backend::Local { core, .. } = &*backend else {
        return Err("shows are saved to a file on the computer that runs the show".into());
    };
    let info = core.save_show(Some(std::path::Path::new(&path)), Some(passwords))?;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

/// True while other apps are connected to this app's server (an update would
/// restart the app and disconnect them). Also true if the backend is busy
/// being switched, to err on the side of not interrupting.
#[cfg(any(target_os = "macos", windows))]
fn sharing_with_apps(app: &tauri::AppHandle) -> bool {
    let Some(state) = app.try_state::<AppState>() else { return false };
    let Ok(backend) = state.backend.try_lock() else { return true };
    matches!(&*backend, Backend::Local { share: Some(h), .. } if h.clients() > 0)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Android has no terminal: its log is logcat (tag TheaterShowView).
    #[cfg(target_os = "android")]
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("TheaterShowView"));
    #[cfg(not(target_os = "android"))]
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).try_init();

    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(any(target_os = "macos", windows))]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            cueview_core::set_runtime(tauri::async_runtime::handle().inner().clone());
            let dir = app.path().app_data_dir().ok();
            let settings: Settings = allowed(
                dir.as_ref().and_then(|d| cueview_core::store::load_json(&d.join("settings.json"))).unwrap_or_default(),
            );
            let state = AppState {
                app: app.handle().clone(),
                dir,
                settings: Mutex::new(settings.clone()),
                backend: Mutex::new(Backend::None),
                talk: talk::new(app.handle()),
            };
            if let Err(e) = tauri::async_runtime::block_on(state.apply(&settings)) {
                log::error!("settings: {e}");
            }
            app.manage(state);
            #[cfg(desktop)]
            if let Err(e) = menu::install(app.handle()) {
                log::error!("menu: {e}");
            }
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                sparkle::start(app.handle(), move || sharing_with_apps(&handle));
                sparkle::set_automatic_checks(!settings.skip_update_checks);
            }
            #[cfg(windows)]
            {
                let (a, b) = (app.handle().clone(), app.handle().clone());
                updater::start(
                    app.handle(),
                    move || a.state::<AppState>().settings.try_lock().map_or(true, |s| !s.skip_update_checks),
                    move || sharing_with_apps(&b),
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call,
            find_servers,
            get_status,
            save_settings,
            export_notes,
            import_notes,
            export_all_notes,
            import_all_notes,
            script_read,
            script_export,
            show_open,
            show_new,
            show_save_as,
            server_sessions,
            server_disconnect,
            server_allow,
            check_for_updates,
            install_update,
            menu_state,
            set_zoom,
            talk::talk_connect,
            talk::talk,
            talk::talk_global_key
        ])
        .run(tauri::generate_context!())
        .expect("error while running Theater Show View");
}
