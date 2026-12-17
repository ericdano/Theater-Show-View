//! Windows auto-update through `tauri-plugin-updater`.
//!
//! The feed is `latest.json` on the latest GitHub release (written by the
//! Build Windows workflow), and each installer is signed with the updater key
//! (`TAURI_SIGNING_PRIVATE_KEY`), checked against the public key in
//! `tauri.windows.conf.json`. Every hour (unless turned off in Settings) the
//! app checks for a newer version and offers it; nothing is installed unasked.
//! Installing runs the installer with only a progress bar, which closes this
//! app and starts the new one. Background checks are skipped while other apps
//! are connected to this one's server, so the offer never appears for that
//! mid-show.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt};

/// How often the automatic check runs; the first one is shortly after launch.
const CHECK_EVERY: Duration = Duration::from_secs(3600);
const FIRST_CHECK: Duration = Duration::from_secs(15);

/// The update found by the last check, kept for [`install`].
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

fn describe(u: &Update) -> Value {
    json!({ "version": u.version, "notes": u.body.clone().unwrap_or_default() })
}

/// Ask the feed for a newer version. `Ok(None)`: up to date.
pub async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<Option<Value>, String> {
    let update = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| format!("could not check for updates: {e}"))?;
    let found = update.as_ref().map(describe);
    *app.state::<Pending>().0.lock().unwrap() = update;
    Ok(found)
}

/// Download and install the update the last check found. On success the
/// installer takes over and this process exits; progress goes out as
/// `update-progress` events (`{ done, total }`).
pub async fn install<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let update = app.state::<Pending>().0.lock().unwrap().clone().ok_or("no update to install: check again")?;
    let mut done = 0u64;
    let progress = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                done += chunk as u64;
                let _ = progress.emit("update-progress", json!({ "done": done, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| format!("could not install the update: {e}"))
}

/// Check every hour while `enabled()` says so, skipping while `busy()`; offer a
/// newer version with an `update-available` event.
pub fn start<R: Runtime>(
    app: &AppHandle<R>,
    enabled: impl Fn() -> bool + Send + 'static,
    busy: impl Fn() -> bool + Send + 'static,
) {
    app.manage(Pending::default());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        let mut offered = String::new();
        loop {
            if enabled() && !busy() {
                match check(&app).await {
                    Ok(Some(found)) => {
                        // Offer each version once per run; Settings can check again.
                        let version = found["version"].as_str().unwrap_or_default().to_string();
                        if version != offered {
                            let _ = app.emit("update-available", found);
                            offered = version;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => log::info!("{e}"),
                }
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}
