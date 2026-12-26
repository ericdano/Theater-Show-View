//! What the music player on this computer is playing: Apple Music (or iTunes)
//! on a Mac, and whatever app Windows lists as playing (Apple Music, iTunes,
//! Spotify…) on Windows. Shown as a "Music" device, so its panel reaches every
//! app and TV screen like the cue lists do. Read-only: nothing here plays,
//! pauses or skips.
//!
//! The player is asked once a second, on a thread of its own (asking can take
//! a moment, and on a Mac it runs `osascript`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rosc::OscMessage;
use serde::Serialize;
use serde_json::Value;

use crate::device::{CueIndex, DeviceConfig, Io, Protocol};

/// How often the player is asked.
const POLL: Duration = Duration::from_secs(1);

/// What is playing, as sent to the apps (`live` of the Music device).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    /// `playing`, `paused`, `stopped` (nothing playing), `closed` (the player
    /// isn't open), `denied` (not allowed to ask it), `unavailable` (no player
    /// this computer can read), or `error`.
    pub state: String,
    /// Why, for `denied`, `unavailable` and `error`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The app playing, when it isn't Apple Music on a Mac (e.g. "Spotify").
    #[serde(skip_serializing_if = "String::is_empty")]
    pub player: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds; `None` for a stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// Seconds into the track when this was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
}

impl NowPlaying {
    fn state(state: &str, detail: &str) -> NowPlaying {
        NowPlaying { state: state.into(), detail: detail.into(), ..NowPlaying::default() }
    }
}

pub struct Music {
    latest: Arc<Mutex<Option<NowPlaying>>>,
    stop: Option<Arc<AtomicBool>>,
    sent: Option<NowPlaying>,
}

impl Music {
    pub fn new(_cfg: &DeviceConfig) -> Music {
        Music { latest: Arc::default(), stop: None, sent: None }
    }

    fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.stop();
    }
}

impl CueIndex for Music {
    fn owns(&self, _scope: &str) -> bool {
        false
    }
    fn locate(&self, _scope: &str, _cue_id: &str) -> Option<(String, usize)> {
        None
    }
    fn standby(&self, _scope: &str) -> Vec<String> {
        vec![]
    }
    fn describe(&self, _scope: &str, _cue_id: &str) -> Option<(String, String)> {
        None
    }
}

impl Protocol for Music {
    fn on_connected(&mut self, io: &mut Io) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        let latest = self.latest.clone();
        std::thread::Builder::new()
            .name("music".into())
            .spawn(move || {
                let mut player = Player::new();
                while !stop.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    let now = player.poll();
                    *latest.lock().unwrap() = Some(now);
                    // Sleep in short steps, to stop soon after being asked.
                    while started.elapsed() < POLL && !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .ok();
        io.live_dirty = true;
    }

    fn on_message(&mut self, _m: OscMessage, _io: &mut Io) {}

    fn on_tick(&mut self, _now: Instant, io: &mut Io) {
        let latest = self.latest.lock().unwrap().take();
        if let Some(n) = latest
            && self.sent.as_ref() != Some(&n)
        {
            // Sent every second while playing (the position moves): an app
            // or TV screen that connects late is never more than a second out.
            self.sent = Some(n);
            io.live_dirty = true;
        }
    }

    fn on_disconnected(&mut self, _io: &mut Io) {
        self.stop();
    }

    fn heartbeat_timeout(&self) -> Duration {
        // Nothing to lose: the player is on this computer.
        Duration::from_secs(60 * 60 * 24 * 365)
    }

    fn structure(&self) -> Value {
        Value::Null
    }

    fn live(&self) -> Value {
        serde_json::to_value(self.sent.clone().unwrap_or_else(|| NowPlaying::state("stopped", ""))).unwrap_or(Value::Null)
    }
}

// ----- Mac: Apple Music (or iTunes) by AppleScript ------------------------

#[cfg(target_os = "macos")]
struct Player {
    /// The app to ask: Music, or iTunes before macOS 10.15.
    app: Option<&'static str>,
}

#[cfg(target_os = "macos")]
impl Player {
    fn new() -> Player {
        let here = |p: &str| std::path::Path::new(p).exists();
        let app = if here("/System/Applications/Music.app") {
            Some("com.apple.Music")
        } else if here("/Applications/iTunes.app") {
            Some("com.apple.iTunes")
        } else {
            None
        };
        Player { app }
    }

    fn poll(&mut self) -> NowPlaying {
        let Some(app) = self.app else {
            return NowPlaying::state("unavailable", "Apple Music isn't on this Mac");
        };
        // "is running" doesn't open the app: nothing starts the player but you.
        let script = format!(
            r#"if application id "{app}" is not running then return "closed"
tell application id "{app}"
  set playerState to player state as text
  if playerState is "stopped" then return "stopped"
  set theTrack to current track
  set trackName to ""
  set trackArtist to ""
  set trackAlbum to ""
  set trackLength to ""
  try
    set trackName to name of theTrack
  end try
  try
    set trackArtist to artist of theTrack
  end try
  try
    set trackAlbum to album of theTrack
  end try
  try
    set trackLength to (duration of theTrack) as text
  end try
  try
    set streamName to current stream title
    if streamName is not missing value and streamName is not "" then
      set trackAlbum to trackName
      set trackName to streamName
    end if
  end try
  set playerPosition to ""
  try
    set playerPosition to (player position) as text
  end try
  return playerState & tab & trackName & tab & trackArtist & tab & trackAlbum & tab & trackLength & tab & playerPosition
end tell"#
        );
        let out = match std::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output() {
            Ok(o) => o,
            Err(e) => return NowPlaying::state("error", &format!("can't ask Apple Music: {e}")),
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            if err.contains("-1743") || err.to_lowercase().contains("not authori") {
                return NowPlaying::state(
                    "denied",
                    "Allow Theater Show View to control Music: System Settings ▸ Privacy & Security ▸ Automation",
                );
            }
            // Music quitting while asked, and the like: next time will tell.
            return NowPlaying::state("error", err.trim());
        }
        parse_mac(&String::from_utf8_lossy(&out.stdout))
    }
}

/// The script's answer: "closed", "stopped", or state, name, artist, album,
/// duration and position separated by tabs.
#[cfg(any(target_os = "macos", test))]
fn parse_mac(out: &str) -> NowPlaying {
    let out = out.trim_end_matches(['\n', '\r']);
    let f: Vec<&str> = out.split('\t').collect();
    if f.len() < 6 {
        return match f[0].trim() {
            "closed" => NowPlaying::state("closed", ""),
            _ => NowPlaying::state("stopped", ""),
        };
    }
    // Numbers come in the Mac's own format ("213,5" in much of Europe).
    let num = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0);
    let state = match f[0].trim() {
        "playing" | "fast forwarding" | "rewinding" => "playing",
        "paused" => "paused",
        _ => "stopped",
    };
    NowPlaying {
        state: state.into(),
        title: f[1].trim().into(),
        artist: f[2].trim().into(),
        album: f[3].trim().into(),
        duration: num(f[4]).filter(|d| *d > 0.0),
        position: num(f[5]),
        ..NowPlaying::default()
    }
}

// ----- Windows: the system's "now playing" (media transport controls) -----

#[cfg(windows)]
struct Player {
    manager: Option<windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager>,
}

#[cfg(windows)]
impl Player {
    fn new() -> Player {
        // This thread talks to Windows Runtime objects.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        Player { manager: None }
    }

    fn poll(&mut self) -> NowPlaying {
        match self.read() {
            Ok(n) => n,
            Err(e) => {
                // Ask for a fresh manager next time.
                self.manager = None;
                NowPlaying::state("error", &format!("can't read what's playing: {e}"))
            }
        }
    }

    fn read(&mut self) -> windows::core::Result<NowPlaying> {
        use windows::Media::Control::{
            GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        };
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.join()?);
        }
        let manager = self.manager.as_ref().unwrap();
        // No session: nothing has played since the player opened, or no player is open.
        let Ok(session) = manager.GetCurrentSession() else {
            return Ok(NowPlaying::state("closed", ""));
        };
        let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
        let state = match status {
            Status::Playing => "playing",
            Status::Paused => "paused",
            Status::Closed => return Ok(NowPlaying::state("closed", "")),
            _ => "stopped",
        };
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let timeline = session.GetTimelineProperties()?;
        let secs = |t: windows::Foundation::TimeSpan| t.Duration as f64 / 10_000_000.0;
        let start = secs(timeline.StartTime()?);
        let end = secs(timeline.EndTime()?);
        let mut position = secs(timeline.Position()?) - start;
        // The position is as of its last update: carry it on to now while playing.
        if state == "playing" {
            let updated = timeline.LastUpdatedTime()?.UniversalTime;
            // 100 ns ticks since 1601 → since 1970.
            let updated_ms = (updated - 116_444_736_000_000_000) / 10_000;
            let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            if updated_ms > 0 && now_ms > updated_ms {
                position += (now_ms - updated_ms) as f64 / 1000.0;
            }
        }
        let duration = (end > start).then_some(end - start);
        if let Some(d) = duration {
            position = position.min(d);
        }
        let app = session.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default();
        Ok(NowPlaying {
            state: state.into(),
            player: player_name(&app),
            title: props.Title()?.to_string(),
            artist: props.Artist()?.to_string(),
            album: props.AlbumTitle()?.to_string(),
            duration,
            position: Some(position.max(0.0)),
            ..NowPlaying::default()
        })
    }
}

/// A readable name for the app Windows says is playing ("AppleInc.AppleMusicWin_…!App" → "Apple Music").
#[cfg(any(windows, test))]
fn player_name(app: &str) -> String {
    let lower = app.to_lowercase();
    for (key, name) in [("applemusic", "Apple Music"), ("itunes", "iTunes"), ("spotify", "Spotify"), ("vlc", "VLC"), ("zune", "Media Player"), ("mediaplayer", "Media Player")] {
        if lower.contains(key) {
            return name.into();
        }
    }
    // "Something.exe" or "Publisher.App_hash!App": the readable middle.
    let base = app.rsplit(['\\', '/']).next().unwrap_or(app);
    let base = base.split('!').next().unwrap_or(base).trim_end_matches(".exe");
    let base = base.split('_').next().unwrap_or(base);
    base.rsplit('.').next().unwrap_or(base).to_string()
}

// ----- Anywhere else (Linux): no player to read ---------------------------

#[cfg(not(any(target_os = "macos", windows)))]
struct Player;

#[cfg(not(any(target_os = "macos", windows)))]
impl Player {
    fn new() -> Player {
        Player
    }
    fn poll(&mut self) -> NowPlaying {
        NowPlaying::state("unavailable", "Music can be shown from a Mac or a Windows computer running Theater Show View")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mac_answer() {
        let n = parse_mac("playing\tAll That Jazz\tCatherine Zeta-Jones\tChicago\t215,4\t12.25\n");
        assert_eq!(n.state, "playing");
        assert_eq!((n.title.as_str(), n.artist.as_str(), n.album.as_str()), ("All That Jazz", "Catherine Zeta-Jones", "Chicago"));
        assert_eq!((n.duration, n.position), (Some(215.4), Some(12.25)));
        assert_eq!(parse_mac("closed\n").state, "closed");
        assert_eq!(parse_mac("stopped").state, "stopped");
        // A stream: no duration.
        let s = parse_mac("paused\tSong\tArtist\tStation\t\t3");
        assert_eq!((s.state.as_str(), s.duration, s.position), ("paused", None, Some(3.0)));
    }

    #[test]
    fn names_windows_players() {
        assert_eq!(player_name("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"), "Apple Music");
        assert_eq!(player_name("Spotify.exe"), "Spotify");
        assert_eq!(player_name("C:\\Program Files\\Foobar\\foobar2000.exe"), "foobar2000");
    }
}
