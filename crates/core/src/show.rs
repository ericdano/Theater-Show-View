//! Show files: everything a show needs on one computer, in one file to keep,
//! copy and open again. A show file (`*.theatershow`, JSON) holds the devices,
//! cameras, Stage view boards, Deck Crew notes, the script with its cue marks,
//! and the talk channels.
//!
//! The engine keeps working from its data folder, saving every change there as
//! it happens, so nothing is lost if the computer stops. A show file is the
//! copy the user keeps: Save writes the current state to it, Open replaces the
//! data folder's contents with the file's (the engine is then started again),
//! and New starts an empty show. `show.json` in the data folder remembers which
//! file is open and what it held when last saved, so the app can say whether
//! there are unsaved changes.
//!
//! Camera passwords and device passcodes go into the file only when the user
//! says so. When a file without them is opened, the ones this computer already
//! has for the same camera or device are kept.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::boards::Board;
use crate::device::DeviceConfig;
use crate::notes::Note;
use crate::script::Script;
use crate::script::store::{Crew, CueMark, Saved as SavedScript};
use crate::store::{load_json, save_json};
use crate::audio::AudioSourceConfig;
use crate::video::CameraConfig;

pub const EXTENSION: &str = "theatershow";
const FORMAT: &str = "theatershowview-show";
const VERSION: u32 = 1;
pub const UNTITLED: &str = "Untitled show";

/// What a show is made of. Saved in a show file and in the data folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Content {
    pub devices: Vec<DeviceConfig>,
    pub cameras: Vec<CameraConfig>,
    /// Audio sources (a booth feed).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_sources: Vec<AudioSourceConfig>,
    pub boards: Vec<Board>,
    pub notes: Vec<Note>,
    pub script: Option<Script>,
    pub marks: Vec<CueMark>,
    /// Deck Crews (empty: the default A to D).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crews: Vec<Crew>,
    /// Talk channels (empty: the default ones, or for a show from before
    /// talk, whatever this computer has).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub talk_channels: Vec<TalkChannel>,
}

/// A talk channel, under the server's own. Kept in the data folder as
/// `intercom.json`, where the talk server saves each change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TalkChannel {
    pub id: u32,
    pub name: String,
}

/// Channels a new show starts with.
pub const DEFAULT_TALK_CHANNELS: [&str; 5] = ["Stage Manager", "Lighting", "Sound", "Deck", "Fly"];

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedTalk {
    pub channels: Vec<TalkChannel>,
}

/// The data folder's talk channels; empty when they are the default ones.
pub fn talk_channels(dir: &Path) -> Vec<TalkChannel> {
    let saved: SavedTalk = load_json(&dir.join("intercom.json")).unwrap_or_default();
    let defaults = saved.channels.iter().map(|c| c.name.as_str()).eq(DEFAULT_TALK_CHANNELS);
    if defaults { Vec::new() } else { saved.channels }
}

/// A show file on disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShowFile {
    pub format: String,
    pub version: u32,
    pub name: String,
    /// Unix time in seconds.
    pub saved_at: u64,
    /// The app that saved it, e.g. "Theater Show View 2.1.0".
    pub saved_by: String,
    /// Whether camera passwords and device passcodes are in the file.
    pub passwords: bool,
    #[serde(flatten)]
    pub content: Content,
}

/// Which show is open, kept in the data folder as `show.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShowState {
    pub name: String,
    /// The show file; empty until the show is first saved.
    pub path: String,
    /// Fingerprint of the content when the show was last opened or saved.
    pub saved: String,
    /// Save passwords into the file (the choice made at the last Save As).
    pub passwords: bool,
}

/// What apps are told about the open show.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShowInfo {
    pub name: String,
    /// The show file's name (not its folder: that is this computer's business).
    pub file: String,
    /// There is a file to save to.
    pub has_file: bool,
    pub modified: bool,
    pub passwords: bool,
}

/// Settings that hold a secret (QLab's `passcode`).
fn secret(key: &str) -> bool {
    key.to_lowercase().contains("pass")
}

impl Content {
    /// The same content without camera passwords and device passcodes.
    pub fn without_passwords(mut self) -> Content {
        for c in &mut self.cameras {
            c.password.clear();
        }
        for t in self.audio_sources.iter_mut().filter_map(|a| a.talk.as_mut()) {
            t.password.clear();
        }
        for d in &mut self.devices {
            d.fields.retain(|k, _| !secret(k));
        }
        self
    }

    /// Fill in passwords this content leaves out from `from` (what this
    /// computer had), matching cameras and devices by id, then by address.
    fn keep_passwords(&mut self, from: &Content) {
        for c in &mut self.cameras {
            if c.password.is_empty()
                && let Some(old) = from.cameras.iter().find(|o| o.id == c.id).or_else(|| from.cameras.iter().find(|o| o.url == c.url))
                && (c.username.is_empty() || c.username == old.username)
            {
                c.password = old.password.clone();
                if c.username.is_empty() {
                    c.username = old.username.clone();
                }
            }
        }
        for a in &mut self.audio_sources {
            if let Some(t) = a.talk.as_mut()
                && t.password.is_empty()
                && let Some(old) = from.audio_sources.iter().find(|o| o.id == a.id).and_then(|o| o.talk.as_ref())
                && old.host == t.host
            {
                t.password = old.password.clone();
            }
        }
        for d in &mut self.devices {
            let Some(old) = from
                .devices
                .iter()
                .find(|o| o.id == d.id)
                .or_else(|| from.devices.iter().find(|o| o.kind == d.kind && o.host == d.host))
            else {
                continue;
            };
            for (k, v) in &old.fields {
                if secret(k) && d.fields.get(k).is_none_or(String::is_empty) {
                    d.fields.insert(k.clone(), v.clone());
                }
            }
        }
    }

    /// A short text that changes whenever the content does. Independent of
    /// the order devices and boards are listed in.
    pub fn fingerprint(&self) -> String {
        let mut c = self.clone();
        c.devices.sort_by(|a, b| a.id.cmp(&b.id));
        c.boards.sort_by_key(|b| b.name.to_lowercase());
        let mut text = String::new();
        canonical(&serde_json::to_value(&c).unwrap_or_default(), &mut text);
        // FNV-1a: stable across Rust versions, unlike std's hasher.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }

    /// Read the content from a data folder.
    pub fn load(dir: &Path) -> Content {
        let script: SavedScript = load_json(&dir.join("script.json")).unwrap_or_default();
        Content {
            script: script.script,
            marks: script.marks,
            crews: script.crews,
            devices: load_json(&dir.join("devices.json")).unwrap_or_default(),
            cameras: load_json(&dir.join("cameras.json")).unwrap_or_default(),
            audio_sources: load_json(&dir.join("audio.json")).unwrap_or_default(),
            boards: load_json(&dir.join("boards.json")).unwrap_or_default(),
            notes: load_json(&dir.join("notes.json")).unwrap_or_default(),
            talk_channels: talk_channels(dir),
        }
    }

    /// Write the content into a data folder, as the engine saves it.
    fn store(&self, dir: &Path) -> Result<(), String> {
        let err = |e: std::io::Error| format!("could not write to {}: {e}", dir.display());
        save_json(&dir.join("devices.json"), &self.devices).map_err(err)?;
        save_json(&dir.join("cameras.json"), &self.cameras).map_err(err)?;
        save_json(&dir.join("audio.json"), &self.audio_sources).map_err(err)?;
        save_json(&dir.join("boards.json"), &self.boards).map_err(err)?;
        save_json(&dir.join("notes.json"), &self.notes).map_err(err)?;
        save_json(&dir.join("script.json"), &SavedScript { script: self.script.clone(), marks: self.marks.clone(), crews: self.crews.clone() }).map_err(err)?;
        if !self.talk_channels.is_empty() {
            save_json(&dir.join("intercom.json"), &SavedTalk { channels: self.talk_channels.clone() }).map_err(err)?;
        }
        Ok(())
    }
}

/// JSON with object keys in order, so equal values give equal text.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

impl ShowState {
    pub fn load(dir: &Path) -> Option<ShowState> {
        load_json(&dir.join("show.json"))
    }

    pub fn store(&self, dir: &Path) -> Result<(), String> {
        save_json(&dir.join("show.json"), self).map_err(|e| format!("could not write to {}: {e}", dir.display()))
    }

    pub fn info(&self, current: &Content) -> ShowInfo {
        ShowInfo {
            name: if self.name.is_empty() { UNTITLED.into() } else { self.name.clone() },
            file: Path::new(&self.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
            has_file: !self.path.is_empty(),
            modified: current.fingerprint() != self.saved,
            passwords: self.passwords,
        }
    }
}

/// A show's name from its file name: "Chicago.theatershow" is "Chicago".
pub fn name_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| UNTITLED.into())
}

/// Read a show file.
pub fn read(path: &Path) -> Result<ShowFile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not open {}: {e}", path.display()))?;
    let file: ShowFile = serde_json::from_str(&text).map_err(|_| "this isn't a Theater Show View show file".to_string())?;
    if file.format != FORMAT {
        return Err("this isn't a Theater Show View show file".into());
    }
    if file.version > VERSION {
        return Err("this show was saved by a newer version of Theater Show View: update this app to open it".into());
    }
    Ok(file)
}

/// Write a show file.
pub fn write(path: &Path, content: Content, passwords: bool) -> Result<(), String> {
    let file = ShowFile {
        format: FORMAT.into(),
        version: VERSION,
        name: name_of(path),
        saved_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        saved_by: format!("Theater Show View {}", env!("CARGO_PKG_VERSION")),
        passwords,
        content: if passwords { content } else { content.without_passwords() },
    };
    save_json(path, &file).map_err(|e| format!("could not save {}: {e}", path.display()))
}

/// Make the show file at `path` the data folder's show. The engine must be
/// stopped first and started again afterwards. Returns the show's name.
pub fn open(dir: &Path, path: &Path) -> Result<String, String> {
    let file = read(path)?;
    let mut content = file.content;
    let here = Content::load(dir);
    content.keep_passwords(&here);
    if content.talk_channels.is_empty() {
        // Default channels, or a show from before talk: keep this computer's.
        content.talk_channels = here.talk_channels;
    }
    content.store(dir)?;
    let name = name_of(path);
    ShowState { name: name.clone(), path: absolute(path), saved: content.fingerprint(), passwords: file.passwords }.store(dir)?;
    Ok(name)
}

/// Start a new, unsaved show in the data folder, keeping the devices and
/// cameras if asked. The engine must be stopped first and started again afterwards.
pub fn new(dir: &Path, keep_equipment: bool) -> Result<(), String> {
    let old = Content::load(dir);
    // Talk channels stay, like the intercom stations they stand for.
    let content = if keep_equipment {
        Content { devices: old.devices, cameras: old.cameras, audio_sources: old.audio_sources, talk_channels: old.talk_channels, ..Content::default() }
    } else {
        Content { talk_channels: old.talk_channels, ..Content::default() }
    };
    content.store(dir)?;
    // Not saved yet: an empty show has nothing to lose; one with devices does.
    let saved = if keep_equipment { String::new() } else { content.fingerprint() };
    ShowState { name: UNTITLED.into(), path: String::new(), saved, passwords: false }.store(dir)
}

fn absolute(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path)).to_string_lossy().into_owned()
}

/// The data folder's show; a folder from before show files gets one, unsaved
/// but not marked as changed.
pub fn current(dir: &Path) -> ShowState {
    ShowState::load(dir).unwrap_or_else(|| {
        let s = ShowState { name: UNTITLED.into(), path: String::new(), saved: Content::load(dir).fingerprint(), passwords: false };
        let _ = s.store(dir);
        s
    })
}

/// Record that the show was saved to `path` with this content.
pub fn saved(dir: Option<&Path>, state: &mut ShowState, path: &Path, content: &Content, passwords: bool) -> Result<(), String> {
    state.name = name_of(path);
    state.path = absolute(path);
    state.saved = content.fingerprint();
    state.passwords = passwords;
    match dir {
        Some(d) => state.store(d),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
