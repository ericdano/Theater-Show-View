//! Cue View: a dashboard for everything in your show.
//!
//! The Rust side owns all networking (one task per device, see [`device`]),
//! discovery and stagehand notes, and pushes state to the web UI as events:
//! `device-status`, `device-structure`, `device-live`, `device-name`,
//! `device-removed`, `discovery`, `notes-changed`, `notes-active`.

pub mod device;
pub mod discovery;
pub mod eos;
pub mod notes;
pub mod osc;
pub mod qlab;
pub mod store;

use std::sync::Arc;

use serde_json::{Value, json};
use tauri::{Emitter, Manager};

use device::{DeviceConfig, DeviceKind, DeviceManager, DeviceSnapshot};
use discovery::Discovery;
use notes::{Note, Notes};

/// Where backend state goes. Implemented for the Tauri app handle; tests use a stub.
pub trait Emit: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: Value);
}

struct TauriEmit(tauri::AppHandle);

impl Emit for TauriEmit {
    fn emit(&self, event: &str, payload: Value) {
        if let Err(e) = self.0.emit(event, payload) {
            log::warn!("emit {event} failed: {e}");
        }
    }
}

struct AppState {
    devices: DeviceManager,
    notes: Arc<Notes>,
    discovery: Arc<Discovery>,
    emit: Arc<dyn Emit>,
}

#[tauri::command]
fn get_state(state: tauri::State<AppState>) -> Value {
    json!({
        "devices": state.devices.snapshots(),
        "notes": state.notes.state(),
        "discovery": state.discovery.state(),
    })
}

#[tauri::command]
fn add_device(
    state: tauri::State<AppState>,
    kind: DeviceKind,
    host: String,
    port: Option<u16>,
    name: Option<String>,
) -> Result<DeviceSnapshot, String> {
    state.devices.add(kind, host, port, name.unwrap_or_default())
}

#[tauri::command]
fn update_device(state: tauri::State<AppState>, config: DeviceConfig) -> Result<(), String> {
    state.devices.update(config)
}

#[tauri::command]
fn remove_device(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.devices.remove(&id)
}

#[tauri::command]
fn reconnect_device(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.devices.reconnect(&id)
}

#[tauri::command]
fn set_device_field(state: tauri::State<AppState>, id: String, key: String, value: String) -> Result<(), String> {
    state.devices.set_field(&id, key, value)
}

#[tauri::command]
fn rescan(state: tauri::State<AppState>) {
    let d = state.discovery.clone();
    tauri::async_runtime::spawn(d.scan());
}

#[tauri::command]
fn save_note(state: tauri::State<AppState>, note: Note) -> Note {
    state.notes.upsert(note, &state.emit)
}

#[tauri::command]
fn delete_note(state: tauri::State<AppState>, id: String) {
    state.notes.delete(&id, &state.emit)
}

#[tauri::command]
fn activate_note(state: tauri::State<AppState>, scope: String, note_id: Option<String>) {
    state.notes.activate(&scope, note_id, &state.emit)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).try_init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir().ok();
            if let Some(d) = &dir {
                let _ = std::fs::create_dir_all(d);
                log::info!("data folder: {}", d.display());
            }
            let emit: Arc<dyn Emit> = Arc::new(TauriEmit(app.handle().clone()));
            let notes = Notes::new(dir.as_ref().map(|d| d.join("notes.json")));
            let devices = DeviceManager::new(emit.clone(), notes.clone(), dir.as_ref().map(|d| d.join("devices.json")));
            devices.load();
            let discovery = Discovery::new(emit.clone());
            discovery.start();
            app.manage(AppState { devices, notes, discovery, emit });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            add_device,
            update_device,
            remove_device,
            reconnect_device,
            set_device_field,
            rescan,
            save_note,
            delete_note,
            activate_note,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Cue View");
}
