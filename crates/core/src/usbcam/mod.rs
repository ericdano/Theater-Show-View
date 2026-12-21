//! USB cameras plugged into the computer running the engine (a Logitech
//! webcam, say), as a video source for the camera relay (see `video.rs`).
//!
//! Webcams send raw or MJPEG pictures, not H.264, so the computer encodes them
//! with the system's own encoder: AVFoundation and VideoToolbox on the Mac,
//! Media Foundation on Windows. The relay gets the same H.264 frames an RTSP
//! camera gives it. Unlike an RTSP camera, a key frame can be asked for at any
//! time, so a new viewer's picture starts at once.
//!
//! Other systems (Linux, phones) have no USB camera support: [`devices`] is
//! empty and [`open`] says so.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

/// A camera on this computer.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsbDevice {
    /// The system's id for it (stable while it stays plugged into the same port).
    pub id: String,
    pub name: String,
}

/// How to capture: the picture size asked for (the camera may give another) and frames a second.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Settings {
    /// Bits a second for H.264 at this size: enough for a clear picture on a stage.
    pub fn bitrate(&self) -> u32 {
        let pixels = u64::from(self.width.max(320)) * u64::from(self.height.max(240));
        // About 2 bits per 10 pixels at 30 fps: 1080p ≈ 4 Mbit/s, 720p ≈ 2 Mbit/s.
        ((pixels * u64::from(self.fps.clamp(5, 60)) / 15).clamp(500_000, 8_000_000)) as u32
    }
}

/// One encoded picture.
#[derive(Debug)]
pub struct Encoded {
    /// H.264 Annex B (start codes); SPS and PPS come before every key frame.
    pub data: Vec<u8>,
    pub key: bool,
    /// When it was captured, in microseconds (from any starting point).
    pub micros: i64,
    pub width: u32,
    pub height: u32,
}

/// Where encoded pictures (or the error that stopped the camera) go.
pub type Sink = Box<dyn Fn(Result<Encoded, String>) + Send + Sync>;

/// A running camera. Dropping it stops the camera.
pub struct Capture {
    key: Arc<AtomicBool>,
    _running: Box<dyn Send + Sync>,
}

impl Capture {
    /// Make the next picture a key frame (someone started watching, or a frame was lost).
    pub fn key_frame(&self) {
        self.key.store(true, Ordering::Relaxed);
    }

    /// The same request, for code that keeps it after the capture is gone.
    pub fn key_flag(&self) -> Arc<AtomicBool> {
        self.key.clone()
    }
}

/// Whether this computer can use USB cameras.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// The cameras on this computer. Blocking: call off the async runtime.
pub fn devices() -> Result<Vec<UsbDevice>, String> {
    #[cfg(target_os = "macos")]
    return mac::devices();
    #[cfg(windows)]
    return win::devices();
    #[allow(unreachable_code)]
    Ok(Vec::new())
}

/// Start a camera. Blocking (on a Mac it may wait for the user to allow camera
/// access): call off the async runtime.
pub fn open(device: &str, settings: Settings, sink: Sink) -> Result<Capture, String> {
    let key = Arc::new(AtomicBool::new(true));
    #[cfg(target_os = "macos")]
    return Ok(Capture { _running: Box::new(mac::open(device, settings, key.clone(), sink)?), key });
    #[cfg(windows)]
    return Ok(Capture { _running: Box::new(win::open(device, settings, key.clone(), sink)?), key });
    #[allow(unreachable_code)]
    {
        let _ = (device, settings, sink, key);
        Err("USB cameras work on a Mac or Windows computer running the show".into())
    }
}

/// Length-prefixed NAL units (as encoders hand them out) to Annex B.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn length_prefixed_to_annex_b(data: &[u8], len_size: usize, out: &mut Vec<u8>) {
    let mut i = 0;
    while i + len_size <= data.len() {
        let n = data[i..i + len_size].iter().fold(0usize, |a, &b| (a << 8) | usize::from(b));
        i += len_size;
        if n == 0 || i + n > data.len() {
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[i..i + n]);
        i += n;
    }
}

/// Whether Annex B data holds an SPS (NAL type 7).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn has_sps(data: &[u8]) -> bool {
    nal_types(data).any(|t| t == 7)
}

/// The H.264 profile (`profile_idc`: 66 baseline, 77 main, 100 high) from the SPS in Annex B data.
pub(crate) fn profile(data: &[u8]) -> u8 {
    nal_starts(data).find(|&i| data[i] & 0x1f == 7).and_then(|i| data.get(i + 1).copied()).unwrap_or(0)
}

/// Offsets of each NAL unit's header byte, after its start code.
fn nal_starts(data: &[u8]) -> impl Iterator<Item = usize> + '_ {
    // A start code is 00 00 01 (00 00 00 01 ends the same way); the header follows it.
    (3..data.len()).filter(move |&i| data[i - 3] == 0 && data[i - 2] == 0 && data[i - 1] == 1)
}

fn nal_types(data: &[u8]) -> impl Iterator<Item = u8> + '_ {
    nal_starts(data).map(move |i| data[i] & 0x1f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_from_length_prefixed() {
        // An SPS (7) and an IDR slice (5), each with a 4-byte length.
        let data = [0, 0, 0, 3, 0x67, 66, 0xc0, 0, 0, 0, 2, 0x65, 0x88];
        let mut out = Vec::new();
        length_prefixed_to_annex_b(&data, 4, &mut out);
        assert_eq!(out, [0, 0, 0, 1, 0x67, 66, 0xc0, 0, 0, 0, 1, 0x65, 0x88]);
        assert!(has_sps(&out));
        assert_eq!(profile(&out), 66);
        // Three-byte start codes count too; no SPS in a plain slice.
        assert!(!has_sps(&[0, 0, 1, 0x41, 0x9a]));
        assert_eq!(profile(&[0, 0, 1, 0x67, 100, 0]), 100);
    }

    #[test]
    fn bitrates_suit_the_picture() {
        let hd = Settings { width: 1920, height: 1080, fps: 30 }.bitrate();
        let sd = Settings { width: 1280, height: 720, fps: 30 }.bitrate();
        assert!((3_500_000..=4_500_000).contains(&hd), "{hd}");
        assert!((1_500_000..=2_200_000).contains(&sd), "{sd}");
    }
}
