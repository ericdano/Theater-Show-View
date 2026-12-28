//! Talk (the show's intercom) from this app: commands for the page.
//!
//! The app connects to the talk server built into the Theater Show View
//! server: its own when it shares, or the server it is a client of. The
//! port and the certificate come from the server's state, the passcode from
//! Settings. On phones and tablets `talk_mobile.rs` adds what the system
//! needs: the microphone permission, audio that keeps going with the screen
//! locked, and controls on the lock screen (iOS) or in a notification (Android).

use serde_json::Value;

use crate::AppState;

#[cfg(any(target_os = "ios", target_os = "android"))]
#[path = "talk_mobile.rs"]
mod mobile;

#[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
mod client {
    use std::sync::Arc;

    use cueview_core::talkclient::{TalkClient, Target};
    use serde_json::Value;

    use crate::{AppState, Backend};

    pub type Client = Arc<TalkClient>;

    pub fn new(app: &tauri::AppHandle) -> Client {
        #[cfg(any(target_os = "macos", windows))]
        let emit = Arc::new(crate::TauriEmit(app.clone()));
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let emit = super::mobile::LockScreen::new(app);
        let client = TalkClient::new(emit);
        #[cfg(any(target_os = "ios", target_os = "android"))]
        super::mobile::set_client(&client);
        client
    }

    /// Where talk is for this app now. `port` and `fingerprint` are what
    /// the page has from a remote server's state.
    pub async fn target(state: &AppState, port: u16, fingerprint: String) -> Result<Target, String> {
        let settings = state.settings.lock().await.clone();
        let backend = state.backend.lock().await;
        match &*backend {
            Backend::Local { core, share: Some(_), .. } => {
                let t = core.intercom.state();
                if t["running"] != true {
                    let error = t["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("Talk is off: turn it on in Settings ▸ Share.");
                    return Err(error.into());
                }
                let s = &settings.share;
                Ok(Target {
                    host: "127.0.0.1".into(),
                    port: t["port"].as_u64().unwrap_or(0) as u16,
                    fingerprint: t["fingerprint"].as_str().unwrap_or_default().into(),
                    password: if s.edit_passcode.is_empty() { s.view_passcode.clone() } else { s.edit_passcode.clone() },
                    name: first_nonempty(&[&settings.device_name, &s.name, "Theater Show View"]),
                })
            }
            Backend::Remote(_) => {
                if fingerprint.is_empty() {
                    return Err("This server doesn't have talk. It needs Theater Show View 2.7 or later, with talk on.".into());
                }
                Ok(Target {
                    host: host_of(&settings.server_address),
                    port,
                    fingerprint,
                    password: settings.server_passcode.clone(),
                    name: first_nonempty(&[&settings.device_name, "Theater Show View app"]),
                })
            }
            Backend::Local { share: None, .. } => {
                Err("Talk runs on the shared server: turn on Settings ▸ Share, or connect to a server.".into())
            }
            _ => Err("Connect to a Theater Show View server first.".into()),
        }
    }

    pub fn call(c: &Client, what: &str, args: &Value) -> Result<Value, String> {
        let flag = || args["on"].as_bool().unwrap_or(false);
        match what {
            "ptt" => c.push_to_talk(flag()),
            "allcall" => c.all_call(flag()),
            "call" => c.call_light(args["session"].as_u64().map(|v| v as u32), args["channel"].as_u64().map(|v| v as u32))?,
            "listen" => c.listen(args["channel"].as_u64().ok_or("which channel?")? as u32, flag())?,
            "join" => c.join(args["channel"].as_u64().ok_or("which channel?")? as u32)?,
            "mute" => c.set_mute(flag())?,
            "deaf" => c.set_deaf(flag())?,
            "message" => c.send_message(args["text"].as_str().unwrap_or_default())?,
            "disconnect" => c.disconnect(),
            "state" => return Ok(c.state()),
            _ => return Err(format!("unknown talk action {what}")),
        }
        Ok(Value::Null)
    }

    /// The talk key that works with another app in front, such as QLab or
    /// Eos: hold it to talk, let go to stop. `key` is an accelerator like
    /// `F13` or `Alt+Backquote`; empty turns it off. The system keeps the key
    /// for this app while it is set, so other apps no longer see it.
    #[cfg(any(target_os = "macos", windows))]
    pub fn set_global_key(app: &tauri::AppHandle, c: &Client, key: &str) -> Result<(), String> {
        use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
        let keys = app.global_shortcut();
        keys.unregister_all().map_err(|e| e.to_string())?;
        let key = key.trim();
        if key.is_empty() {
            return Ok(());
        }
        let shortcut: Shortcut = key.parse().map_err(|e| format!("{key} can't be the talk key: {e}"))?;
        let c = c.clone();
        keys.on_shortcut(shortcut, move |_, _, e| c.push_to_talk(e.state == ShortcutState::Pressed))
            .map_err(|e| format!("Couldn't take {key} as the talk key: another app may be using it ({e})."))
    }

    fn first_nonempty(names: &[&str]) -> String {
        names.iter().map(|n| n.trim()).find(|n| !n.is_empty()).unwrap_or("Theater Show View").to_string()
    }

    /// `host`, `host:port`, `[v6]:port` → the host.
    fn host_of(address: &str) -> String {
        let a = address.trim();
        if let Some(rest) = a.strip_prefix('[') {
            return rest.split(']').next().unwrap_or(rest).to_string();
        }
        match a.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() && !h.contains(':') => h.to_string(),
            _ => a.to_string(),
        }
    }

    #[cfg(test)]
    #[test]
    fn hosts() {
        assert_eq!(host_of("10.0.0.5"), "10.0.0.5");
        assert_eq!(host_of(" booth.local:47100 "), "booth.local");
        assert_eq!(host_of("[fe80::1]:47100"), "fe80::1");
        assert_eq!(host_of("fe80::1"), "fe80::1");
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
pub use client::{Client, new};

#[cfg(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")))]
pub type Client = ();
#[cfg(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")))]
pub fn new(_: &tauri::AppHandle) -> Client {}

/// Join talk. `port` and `fingerprint` come from a remote server's state.
#[tauri::command]
pub async fn talk_connect(state: tauri::State<'_, AppState>, port: u16, fingerprint: String) -> Result<(), String> {
    #[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
    {
        let target = client::target(&state, port, fingerprint).await?;
        #[cfg(any(target_os = "ios", target_os = "android"))]
        mobile::prepare().await?;
        state.talk.connect(target).await
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")))]
    {
        let _ = (state, port, fingerprint);
        Err("Talk isn't in this version.".into())
    }
}

/// Everything else talk does: `ptt` {on}, `allcall` {on}, `listen`
/// {channel, on}, `call` {session or channel} (a call light), `join` {channel}, `mute` {on},
/// `deaf` {on}, `message` {text}, `disconnect`, `state`.
#[tauri::command]
pub fn talk(state: tauri::State<'_, AppState>, what: String, args: Option<Value>) -> Result<Value, String> {
    #[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
    {
        client::call(&state.talk, &what, &args.unwrap_or(Value::Null))
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")))]
    {
        let _ = (state, args);
        if what == "state" { Ok(serde_json::json!({ "state": "off" })) } else { Err("Talk isn't in this version yet.".into()) }
    }
}

/// Set (or, with an empty key, clear) the talk key that works while another
/// app is in front.
#[tauri::command]
pub fn talk_global_key(app: tauri::AppHandle, state: tauri::State<'_, AppState>, key: String) -> Result<(), String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        client::set_global_key(&app, &state.talk, &key)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (app, state, key);
        Ok(())
    }
}

/// Leave talk when the app switches server or mode.
pub fn leave(state: &AppState) {
    #[cfg(any(target_os = "macos", windows, target_os = "ios", target_os = "android"))]
    state.talk.disconnect();
    #[cfg(not(any(target_os = "macos", windows, target_os = "ios", target_os = "android")))]
    let _ = state;
}
