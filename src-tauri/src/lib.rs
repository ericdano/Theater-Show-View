//! Cue View app (macOS, Windows, iOS). The engine lives in `cueview-core`;
//! this crate hosts it in a Tauri window and adds two network roles:
//!
//! * **Standalone** (default): talks to devices itself. Optionally *shares*
//!   them with other Cue View apps by running a server.
//! * **Client**: connects to a Cue View server and shows its devices and notes.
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
    #[default]
    Standalone,
    Client,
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
}

enum Backend {
    None,
    Local { core: Arc<Core>, share: Option<ServerHandle>, share_error: String },
    Remote(Arc<RemoteClient>),
}

struct AppState {
    app: tauri::AppHandle,
    dir: Option<PathBuf>,
    settings: Mutex<Settings>,
    backend: Mutex<Backend>,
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
        let mut backend = self.backend.lock().await;
        match std::mem::replace(&mut *backend, Backend::None) {
            Backend::Local { core, share, .. } => {
                if let Some(h) = share {
                    h.stop();
                }
                core.shutdown();
            }
            Backend::Remote(c) => c.stop(),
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
            Mode::Client => {
                emit.emit("resync", empty_state());
                if s.server_address.trim().is_empty() {
                    Backend::None
                } else {
                    let name = if s.device_name.is_empty() { "Cue View app" } else { &s.device_name };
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
            Backend::None => (Role::View, None, Value::Null),
        };
        json!({
            "settings": settings,
            "role": role,
            "remote": remote,
            "share": share,
            "addresses": local_addresses(),
        })
    }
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
        name: if s.name.is_empty() { "Cue View".into() } else { s.name.clone() },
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
        Backend::None => match req {
            Request::GetState => Ok(empty_state()),
            _ => Err("not connected: enter the Cue View server's address in Settings".into()),
        },
    }
}

#[tauri::command]
async fn get_status(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    Ok(state.status().await)
}

#[tauri::command]
async fn save_settings(state: tauri::State<'_, AppState>, settings: Settings) -> Result<Value, String> {
    cueview_core::net::parse_list(&settings.networks)?;
    if let Some(p) = state.settings_path() {
        cueview_core::store::save_json(&p, &settings).map_err(|e| format!("could not save settings: {e}"))?;
    }
    *state.settings.lock().await = settings.clone();
    state.apply(&settings).await?;
    Ok(state.status().await)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).try_init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            cueview_core::set_runtime(tauri::async_runtime::handle().inner().clone());
            let dir = app.path().app_data_dir().ok();
            let settings: Settings = dir
                .as_ref()
                .and_then(|d| cueview_core::store::load_json(&d.join("settings.json")))
                .unwrap_or_default();
            let state = AppState {
                app: app.handle().clone(),
                dir,
                settings: Mutex::new(settings.clone()),
                backend: Mutex::new(Backend::None),
            };
            if let Err(e) = tauri::async_runtime::block_on(state.apply(&settings)) {
                log::error!("settings: {e}");
            }
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, get_status, save_settings])
        .run(tauri::generate_context!())
        .expect("error while running Cue View");
}
