//! Talk on phones and tablets: what the system needs around the talk client.
//!
//! * Before joining: the microphone permission, and audio set up for a call
//!   (iOS: the audio session; Android: communication mode and a foreground
//!   service, so talk keeps going with the screen off).
//! * While on talk: the channel, who is talking, the latest message, and
//!   Talk, Mute and Deafen buttons, on the lock screen and in the Dynamic
//!   Island (iOS 17+, a Live Activity) or in the notification (Android).
//!   The buttons come back through [`lock_action`].
//! * A call light buzzes the phone (even set to silent) and lights the
//!   screen, locked or not: an alert on the lock-screen panel (iOS), a
//!   notification (Android).
//!
//! The iOS side is `TalkBridge.swift` and the Android side `Talk.kt`, in the
//! app projects; both come from TheaterTalk.

use std::sync::{Arc, Mutex, OnceLock, Weak};

use cueview_core::Emit;
use cueview_core::talkclient::TalkClient;
use serde_json::{Value, json};

static CLIENT: OnceLock<Weak<TalkClient>> = OnceLock::new();

pub fn set_client(c: &Arc<TalkClient>) {
    let _ = CLIENT.set(Arc::downgrade(c));
}

/// Sends talk events to the page, and keeps the lock screen up to date.
pub struct LockScreen {
    page: crate::TauriEmit,
    shown: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    /// What the lock screen shows now (JSON), to send only changes.
    last: String,
    on: bool,
    message: Option<(String, String)>,
}

impl LockScreen {
    pub fn new(app: &tauri::AppHandle) -> Arc<Self> {
        Arc::new(Self { page: crate::TauriEmit(app.clone()), shown: Mutex::default() })
    }

    fn talk(&self, st: &Value) {
        let mut shown = self.shown.lock().unwrap();
        let state = st["state"].as_str().unwrap_or("off");
        if state != "connected" && state != "reconnecting" {
            if shown.on {
                *shown = Shown::default();
                drop(shown);
                platform::end();
            }
            return;
        }
        let Some(panel) = panel(st, shown.message.as_ref()) else { return };
        let text = panel.to_string();
        if text != shown.last {
            shown.last = text;
            shown.on = true;
            drop(shown);
            platform::show(&panel);
        }
    }
}

impl Emit for LockScreen {
    fn emit(&self, event: &str, payload: Value) {
        match event {
            "talk" => self.talk(&payload),
            "talk-call" => {
                let sender = payload["sender"].as_str().unwrap_or_default();
                log::info!("talk: call light from {sender}");
                platform::page(sender);
            }
            "talk-chat" => {
                let msg = (payload["sender"].as_str().unwrap_or_default().to_string(), payload["text"].as_str().unwrap_or_default().to_string());
                self.shown.lock().unwrap().message = Some(msg);
                if let Some(c) = CLIENT.get().and_then(Weak::upgrade) {
                    self.talk(&c.state());
                }
            }
            _ => {}
        }
        self.page.emit(event, payload);
    }
}

/// `{server, state}` for the lock screen: the server's name and what
/// TheaterTalk's Live Activity shows (`TalkActivityAttributes.ContentState`).
fn panel(st: &Value, message: Option<&(String, String)>) -> Option<Value> {
    let channels = st["channels"].as_array()?;
    let name_of = |id: &Value| channels.iter().find(|c| &c["id"] == id).and_then(|c| c["name"].as_str()).unwrap_or_default().to_string();
    let server = channels.iter().find(|c| c["parent"].is_null()).and_then(|c| c["name"].as_str()).unwrap_or("Talk");
    let talking: Vec<&str> = st["users"]
        .as_array()
        .map(|us| us.iter().filter(|u| u["talking"] == true && u["me"] != true).filter_map(|u| u["name"].as_str()).collect())
        .unwrap_or_default();
    Some(json!({
        "server": server,
        "state": {
            "channel": name_of(&st["ownChannel"]),
            "talking": talking,
            "muted": st["selfMute"] == true || st["serverMuted"] == true,
            "deafened": st["selfDeaf"] == true,
            "transmitting": st["transmitting"] == true,
            "talkLatched": st["pressed"] == true,
            "pushToTalk": true,
            "reconnecting": st["state"] == "reconnecting",
            "lastSender": message.map(|m| m.0.clone()),
            "lastMessage": message.map(|m| m.1.clone()),
        },
    }))
}

/// A lock-screen or notification button: `toggleTalk`, `toggleMute` or
/// `toggleDeafen`.
fn lock_action(action: &str) {
    let Some(c) = CLIENT.get().and_then(Weak::upgrade) else { return };
    let st = c.state();
    let flag = |k: &str| st[k] == true;
    let result = match action {
        "toggleTalk" => {
            c.push_to_talk(!flag("pressed"));
            Ok(())
        }
        "toggleMute" => c.set_mute(!flag("selfMute")),
        "toggleDeafen" => c.set_deaf(!flag("selfDeaf")),
        _ => Ok(()),
    };
    if let Err(e) = result {
        log::warn!("talk: {action}: {e}");
    }
}

/// Before joining: the microphone, and audio set up for a call. Without the
/// microphone, talk still joins, to listen.
pub async fn prepare() -> Result<(), String> {
    let granted = tauri::async_runtime::spawn_blocking(platform::prepare).await.map_err(|e| e.to_string())?;
    if !granted {
        log::warn!("talk: no microphone permission; listening only");
    }
    Ok(())
}

#[cfg(target_os = "ios")]
mod platform {
    use std::ffi::{CStr, CString, c_char};

    use serde_json::Value;

    unsafe extern "C" {
        fn tsv_talk_prepare() -> bool;
        fn tsv_talk_finish();
        fn tsv_talk_activity(json: *const c_char);
        fn tsv_talk_page(sender: *const c_char);
    }

    pub fn page(sender: &str) {
        let sender = CString::new(sender.replace('\0', "")).unwrap_or_default();
        unsafe { tsv_talk_page(sender.as_ptr()) }
    }

    /// The lock screen's buttons (`TalkBridge.swift`).
    #[unsafe(no_mangle)]
    pub extern "C" fn tsv_talk_lock_action(action: *const c_char) {
        if action.is_null() {
            return;
        }
        let action = unsafe { CStr::from_ptr(action) }.to_string_lossy().into_owned();
        super::lock_action(&action);
    }

    pub fn prepare() -> bool {
        unsafe { tsv_talk_prepare() }
    }

    pub fn show(panel: &Value) {
        if let Ok(json) = CString::new(panel.to_string()) {
            unsafe { tsv_talk_activity(json.as_ptr()) };
        }
    }

    pub fn end() {
        unsafe {
            tsv_talk_activity(std::ptr::null());
            tsv_talk_finish();
        }
    }
}

#[cfg(target_os = "android")]
mod platform {
    use std::time::{Duration, Instant};

    use jni::JNIEnv;
    use jni::objects::{JClass, JObject, JString, JValue};
    use serde_json::Value;

    /// How long to wait for the user to answer the microphone question.
    const ASK_FOR: Duration = Duration::from_secs(60);

    /// Runs `f` with `com.cueview2.app.Talk` (`Talk.kt`) and the app's
    /// context (Tauri gives native code the application, not the activity).
    /// The app's classes are found through its class loader: a native
    /// thread's own loader doesn't know them.
    fn with_talk<T>(what: &str, f: impl FnOnce(&mut JNIEnv, &JClass, &JObject) -> jni::errors::Result<T>) -> Option<T> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        // The context is the app's, not this frame's: never deleted here.
        let activity = std::mem::ManuallyDrop::new(unsafe { JObject::from_raw(ctx.context().cast()) });
        let result = (|| {
            let loader = env.call_method(&*activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
            let name = env.new_string("com.cueview2.app.Talk")?;
            let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
            f(&mut env, &JClass::from(class), &activity)
        })();
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
                log::warn!("talk: Talk.{what}: {e}");
                None
            }
        }
    }

    fn flag(what: &str) -> bool {
        with_talk(what, |env, c, a| env.call_static_method(c, what, "(Landroid/content/Context;)Z", &[JValue::Object(a)])?.z()).unwrap_or(false)
    }

    fn void(what: &str) {
        with_talk(what, |env, c, a| env.call_static_method(c, what, "(Landroid/content/Context;)V", &[JValue::Object(a)]).map(|_| ()));
    }

    pub fn page(sender: &str) {
        with_talk("page", |env, c, a| {
            let sender = env.new_string(sender)?;
            env.call_static_method(c, "page", "(Landroid/content/Context;Ljava/lang/String;)V", &[JValue::Object(a), JValue::Object(&sender)])
                .map(|_| ())
        });
    }

    /// The notification's buttons (`Talk.kt`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_cueview2_app_Talk_nativeAction(mut env: JNIEnv, _: JClass, action: JString) {
        if let Ok(a) = env.get_string(&action) {
            super::lock_action(&String::from(a));
        }
    }

    pub fn prepare() -> bool {
        // Asks if needed, then waits for the answer.
        let granted = flag("prepare") || {
            let until = Instant::now() + ASK_FOR;
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if flag("hasMic") {
                    break true;
                }
                if Instant::now() >= until {
                    break false;
                }
            }
        };
        void("start");
        // Talk plays on the loudspeaker or a headset, never the earpiece.
        let device = with_talk("outputDevice", |env, c, a| {
            env.call_static_method(c, "outputDevice", "(Landroid/content/Context;)I", &[JValue::Object(a)])?.i()
        });
        cueview_core::talkclient::set_output_device(device.unwrap_or(0));
        granted
    }

    pub fn show(panel: &Value) {
        let s = &panel["state"];
        let mut title = s["channel"].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            title = panel["server"].as_str().unwrap_or("Talk").to_string();
        }
        let talking: Vec<&str> = s["talking"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        let text = if s["reconnecting"] == true {
            "Reconnecting…".to_string()
        } else if s["transmitting"] == true {
            "You're talking".to_string()
        } else if !talking.is_empty() {
            format!("Talking: {}", talking.join(", "))
        } else if let (Some(who), Some(what)) = (s["lastSender"].as_str(), s["lastMessage"].as_str()) {
            format!("{who}: {what}")
        } else if s["deafened"] == true {
            "Deafened".to_string()
        } else if s["muted"] == true {
            "Muted".to_string()
        } else {
            "Listening".to_string()
        };
        let b = |k: &str| JValue::Bool(u8::from(s[k] == true));
        with_talk("update", |env, c, a| {
            let (t, x) = (env.new_string(&title)?, env.new_string(&text)?);
            env.call_static_method(
                c,
                "update",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ZZZ)V",
                &[JValue::Object(a), JValue::Object(&t), JValue::Object(&x), b("talkLatched"), b("muted"), b("deafened")],
            )
            .map(|_| ())
        });
    }

    pub fn end() {
        void("stop");
    }
}
