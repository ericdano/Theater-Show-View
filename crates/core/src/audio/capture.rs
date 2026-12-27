//! Capture one input with the system's audio (Core Audio on the Mac, WASAPI
//! on Windows, through cpal), pick or mix its channels to mono, resample to
//! 48 kHz and encode 20 ms Opus packets.
//!
//! Besides real inputs, a source can capture:
//! * `app:<app>`: what one app plays (Mac: bundle id, macOS 14.2+; Windows:
//!   program file name, Windows 10 2004+), see `apptap_*.rs`;
//! * `out:<device>` (Windows): everything playing on an output (loopback);
//! * `tone`: a test beep.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::{AudioInput, InputDevice, PACKET_SAMPLES, Packet, SAMPLE_RATE};

/// The test tone's device id: a steady beep, to check listening works.
pub const TONE: &str = "tone";
/// Prefix of an app's sound (`app:com.apple.Music`, `app:AppleMusic.exe`).
pub const APP: &str = "app:";
/// How the Mac names the devices it reads an app's sound through.
pub const TAP_DEVICE: &str = "Theater Show View: ";
/// Prefix of everything playing on an output (Windows loopback).
#[cfg(windows)]
pub const OUT: &str = "out:";

pub fn inputs() -> Result<Vec<InputDevice>, String> {
    let tone = InputDevice { id: TONE.into(), name: "Test tone (to check listening)".into(), channels: 1, default: false };
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let devices = host.input_devices().map_err(|e| format!("could not list audio inputs: {e}"))?;
    let mut list: Vec<InputDevice> = devices
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let name = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| id.clone());
            let channels = d.default_input_config().map(|c| c.channels()).unwrap_or(0);
            // Skip the private devices app capture makes ("Theater Show View: Music").
            (channels > 0 && !name.starts_with(TAP_DEVICE)).then(|| InputDevice { default: default.as_deref() == Some(id.as_str()), id, name, channels })
        })
        .collect();
    #[cfg(windows)]
    if let Ok(outs) = host.output_devices() {
        for d in outs {
            let Ok(id) = d.id() else { continue };
            let name = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| id.to_string());
            let channels = d.default_output_config().map(|c| c.channels()).unwrap_or(0);
            if channels > 0 {
                list.push(InputDevice { id: format!("{OUT}{id}"), name: format!("Everything playing on {name}"), channels, default: false });
            }
        }
    }
    #[cfg(target_os = "macos")]
    let apps = super::apptap_mac::apps();
    #[cfg(windows)]
    let apps = super::apptap_win::apps();
    for (id, name) in apps {
        list.push(InputDevice { id: format!("{APP}{id}"), name: format!("App: {name}"), channels: 1, default: false });
    }
    list.push(tone);
    Ok(list)
}

/// A running capture; dropping it stops it.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start capturing. `out` gets each packet; `level` the peak since it was last
/// reset (f32 bits); `failed` is called once if the input stops working.
/// Returns once the input is open, or with why it couldn't be.
pub fn start(
    input: &AudioInput,
    bitrate: u32,
    base_ts: u64,
    out: impl FnMut(Packet) + Send + 'static,
    level: Arc<AtomicU32>,
    failed: impl FnOnce(String) + Send + 'static,
) -> Result<Capture, String> {
    if input.device == TONE {
        return Ok(tone(bitrate, base_ts, out, level));
    }
    // An app's sound needs no microphone access (the Mac asks about system audio recording instead).
    #[cfg(target_os = "macos")]
    if !input.device.starts_with(APP) {
        mac_allowed()?;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let silent = not_started(input);
    let input = input.clone();
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || run(input, bitrate, base_ts, out, level, failed, stop, ready_tx))
            .map_err(|e| e.to_string())?
    };
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok(Capture { stop, thread: Some(thread) }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(silent)
        }
    }
}

/// A beep (1 kHz, half a second each second, at -20 dBFS), paced in real time.
fn tone(bitrate: u32, base_ts: u64, mut out: impl FnMut(Packet) + Send + 'static, level: Arc<AtomicU32>) -> Capture {
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let Ok(mut enc) = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, application(bitrate)) else { return };
            let _ = enc.set_bitrate(opus::Bitrate::Bits(bitrate as i32));
            let start = std::time::Instant::now();
            let mut n: u64 = 0;
            while !stop.load(Ordering::Relaxed) {
                let frame: Vec<f32> = (0..PACKET_SAMPLES as u64)
                    .map(|i| {
                        let t = n * PACKET_SAMPLES as u64 + i;
                        let on = (t % SAMPLE_RATE as u64) < (SAMPLE_RATE as u64 / 2);
                        if on { (t as f32 * 1000.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.1 } else { 0.0 }
                    })
                    .collect();
                let peak = frame.iter().fold(0f32, |m, s| m.max(s.abs()));
                if peak > f32::from_bits(level.load(Ordering::Relaxed)) {
                    level.store(peak.to_bits(), Ordering::Relaxed);
                }
                if let Ok(data) = enc.encode_vec_float(&frame, 1275) {
                    out(Packet { data: data.into(), ts: base_ts + n * PACKET_SAMPLES as u64 });
                }
                n += 1;
                let due = start + Duration::from_millis(n * 20);
                if let Some(wait) = due.checked_duration_since(std::time::Instant::now()) {
                    std::thread::sleep(wait);
                }
            }
        })
    };
    Capture { stop, thread: Some(thread) }
}

/// Why nothing came: an app's sound on a Mac waits for the system audio
/// recording permission, so say where to give it.
fn not_started(input: &AudioInput) -> String {
    if cfg!(target_os = "macos") && input.device.starts_with(APP) {
        return "no sound came from the app: allow this app to record system audio in System Settings ▸ Privacy & Security ▸ Screen & System Audio Recording".into();
    }
    "the audio input didn't start".into()
}

/// Everything playing on an output (Windows).
fn loopback(device: &str) -> bool {
    #[cfg(windows)]
    return device.starts_with(OUT);
    #[cfg(not(windows))]
    {
        let _ = device;
        false
    }
}

/// What is being captured; dropping it stops it.
enum Source {
    Device(#[allow(dead_code)] cpal::Stream),
    #[cfg(target_os = "macos")]
    App(super::apptap_mac::Tap),
    #[cfg(windows)]
    App(super::apptap_win::Tap),
}

impl Source {
    /// Why it stopped, if it did (the app quit).
    fn gone(&self) -> Option<String> {
        match self {
            Source::Device(_) => None,
            Source::App(t) => (!t.alive()).then(|| "the app quit".to_string()),
        }
    }
}

/// Open the input: what to keep alive, and its sample rate. Samples (mono) go to `pcm`.
fn open(
    input: &AudioInput,
    pcm: mpsc::SyncSender<Vec<f32>>,
    err: mpsc::Sender<String>,
) -> Result<(Source, u32), String> {
    if let Some(app) = input.device.strip_prefix(APP) {
        let on_pcm = Box::new(move |s: &[f32]| {
            let _ = pcm.try_send(s.to_vec());
        });
        #[cfg(target_os = "macos")]
        let (tap, rate) = super::apptap_mac::start(app, on_pcm)?;
        #[cfg(windows)]
        let (tap, rate) = super::apptap_win::start(app, on_pcm)?;
        let _ = err;
        return Ok((Source::App(tap), rate));
    }
    let (device, cfg) = find_device(input)?;
    let channels = cfg.channels() as usize;
    let pick = input.channel.map(usize::from).filter(|&c| c < channels);
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &cfg, channels, pick, pcm, err),
        SampleFormat::I16 => build::<i16>(&device, &cfg, channels, pick, pcm, err),
        SampleFormat::I32 => build::<i32>(&device, &cfg, channels, pick, pcm, err),
        SampleFormat::U16 => build::<u16>(&device, &cfg, channels, pick, pcm, err),
        f => Err(format!("the audio input sends {f:?} samples, which aren't supported")),
    }?;
    stream.play().map_err(|e| format!("could not start the audio input: {e}"))?;
    Ok((Source::Device(stream), cfg.sample_rate()))
}

/// The device and the settings to capture with. An output (Windows) is
/// captured as loopback: everything playing on it.
fn find_device(input: &AudioInput) -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let settings = |e: cpal::Error| format!("could not read the audio input's settings: {e}");
    #[cfg(windows)]
    if let Some(id) = input.device.strip_prefix(OUT) {
        let host = cpal::default_host();
        let found = id.parse::<cpal::DeviceId>().ok().and_then(|i| host.device_by_id(&i)).or_else(|| {
            let want = input.device_name.strip_prefix("Everything playing on ").unwrap_or(&input.device_name);
            host.output_devices().ok()?.find(|d| d.description().is_ok_and(|x| x.name() == want))
        });
        let d = found.ok_or_else(|| format!("{} isn't plugged in", input.device_name))?;
        let cfg = d.default_output_config().map_err(settings)?;
        return Ok((d, cfg));
    }
    let d = find_input(input)?;
    let cfg = d.default_input_config().map_err(settings)?;
    Ok((d, cfg))
}

fn find_input(input: &AudioInput) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if input.device.is_empty() {
        return host.default_input_device().ok_or_else(|| "this computer has no audio input".into());
    }
    if let Ok(id) = input.device.parse::<cpal::DeviceId>()
        && let Some(d) = host.device_by_id(&id)
    {
        return Ok(d);
    }
    // Ids can change when a device moves to another port: try the name.
    if !input.device_name.is_empty()
        && let Ok(mut list) = host.input_devices()
        && let Some(d) = list.find(|d| d.description().is_ok_and(|x| x.name() == input.device_name))
    {
        return Ok(d);
    }
    let name = if input.device_name.is_empty() { "The audio input" } else { &input.device_name };
    Err(format!("{name} isn't plugged in"))
}

#[allow(clippy::too_many_arguments)]
fn run(
    input: AudioInput,
    bitrate: u32,
    base_ts: u64,
    mut out: impl FnMut(Packet),
    level: Arc<AtomicU32>,
    failed: impl FnOnce(String),
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<f32>>(100);
    let (err_tx, err_rx) = mpsc::channel::<String>();
    let opened = (|| -> Result<(Source, u32, opus::Encoder), String> {
        let (source, rate) = open(&input, pcm_tx, err_tx)?;
        let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, application(bitrate))
            .map_err(|e| format!("Opus: {e}"))?;
        enc.set_bitrate(opus::Bitrate::Bits(bitrate as i32)).map_err(|e| format!("Opus: {e}"))?;
        // A little resilience to lost packets on Wi-Fi.
        let _ = enc.set_inband_fec(true);
        let _ = enc.set_packet_loss_perc(5);
        Ok((source, rate, enc))
    })();
    let (source, rate, mut enc) = match opened {
        Ok(o) => o,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));

    let mut rs = Resampler::new(rate, SAMPLE_RATE);
    let mut buf: Vec<f32> = Vec::with_capacity(PACKET_SAMPLES * 4);
    let mut ts = base_ts;
    let mut silent_for = Duration::ZERO;
    let mut error = None;
    let mut checked = std::time::Instant::now();
    let quiet_is_silence = input.device.starts_with(APP) || loopback(&input.device);
    while !stop.load(Ordering::Relaxed) {
        if let Ok(e) = err_rx.try_recv() {
            error = Some(e);
            break;
        }
        if checked.elapsed() >= Duration::from_secs(2) {
            checked = std::time::Instant::now();
            if let Some(e) = source.gone() {
                error = Some(e);
                break;
            }
        }
        let chunk = match pcm_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(c) => {
                silent_for = Duration::ZERO;
                c
            }
            // Apps and outputs send nothing while quiet (Windows loopback): that is silence, not a fault.
            Err(mpsc::RecvTimeoutError::Timeout) if quiet_is_silence => vec![0.0; rate as usize / 5],
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // A device that stops delivering (unplugged without an error).
                silent_for += Duration::from_millis(200);
                if silent_for >= Duration::from_secs(3) {
                    error = Some("the audio input stopped sending sound".into());
                    break;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        rs.process(&chunk, &mut buf);
        while buf.len() >= PACKET_SAMPLES {
            let frame: Vec<f32> = buf.drain(..PACKET_SAMPLES).collect();
            let peak = frame.iter().fold(0f32, |m, s| m.max(s.abs())).min(1.0);
            // Only this thread raises it; the meter resets it to 0.
            if peak > f32::from_bits(level.load(Ordering::Relaxed)) {
                level.store(peak.to_bits(), Ordering::Relaxed);
            }
            match enc.encode_vec_float(&frame, 1275) {
                Ok(data) => out(Packet { data: data.into(), ts }),
                Err(e) => log::warn!("audio: Opus encode failed: {e}"),
            }
            ts += PACKET_SAMPLES as u64;
        }
    }
    drop(source);
    if let Some(e) = error {
        failed(e);
    }
}

fn build<T>(
    device: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    channels: usize,
    pick: Option<usize>,
    pcm: mpsc::SyncSender<Vec<f32>>,
    err: mpsc::Sender<String>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    device
        .build_input_stream::<T, _, _>(
            cfg.config(),
            move |data: &[T], _| {
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|f| match pick {
                        Some(c) => f32::from_sample_(f[c]),
                        None => f.iter().map(|&s| f32::from_sample_(s)).sum::<f32>() / channels as f32,
                    })
                    .collect();
                // Full means the encoder fell behind: drop rather than block the audio thread.
                let _ = pcm.try_send(mono);
            },
            move |e| {
                let _ = err.send(format!("the audio input failed: {e}"));
            },
            None,
        )
        .map_err(|e| format!("could not open the audio input: {e}"))
}

/// Opus mode by bitrate, as Mumble's desktop client chooses it.
fn application(bitrate: u32) -> opus::Application {
    if bitrate >= 64_000 {
        opus::Application::LowDelay
    } else if bitrate >= 32_000 {
        opus::Application::Audio
    } else {
        opus::Application::Voip
    }
}

/// Streaming linear resampler, for inputs that don't run at 48 kHz (from TheaterTalk).
struct Resampler {
    step: f64,
    pos: f64,
    prev: f32,
}

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        Self { step: from as f64 / to as f64, pos: 0.0, prev: 0.0 }
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < f64::EPSILON {
            out.extend_from_slice(input);
            return;
        }
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.prev } else { input[i - 1] };
            out.push(a + (input[i] - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(&last) = input.last() {
            self.prev = last;
        }
    }
}

/// Ask for microphone access if the Mac hasn't been told yet; wait for the answer.
#[cfg(target_os = "macos")]
fn mac_allowed() -> Result<(), String> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

    let audio = unsafe { AVMediaTypeAudio }.ok_or("This Mac has no audio capture")?;
    let denied = || {
        "The Mac isn't letting Theater Show View use audio inputs: turn it on in System Settings → Privacy & Security → Microphone"
            .to_string()
    };
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => Ok(()),
        AVAuthorizationStatus::NotDetermined => {
            let (tx, rx) = mpsc::channel();
            let block = RcBlock::new(move |ok: Bool| {
                let _ = tx.send(ok.as_bool());
            });
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &block) };
            match rx.recv_timeout(Duration::from_secs(120)) {
                Ok(true) => Ok(()),
                Ok(false) => Err(denied()),
                Err(_) => Err("No answer to the Mac's microphone access question".into()),
            }
        }
        _ => Err(denied()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_ratio() {
        let mut rs = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..100 {
            rs.process(&[0.5; 441], &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 1, "{}", out.len());
    }

    #[test]
    fn encodes_opus_packets() {
        let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, application(40_000)).unwrap();
        enc.set_bitrate(opus::Bitrate::Bits(40_000)).unwrap();
        let tone: Vec<f32> =
            (0..PACKET_SAMPLES).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let pkt = enc.encode_vec_float(&tone, 1275).unwrap();
        // 40 kbit/s × 20 ms ≈ 100 bytes.
        assert!((20..=200).contains(&pkt.len()), "{}", pkt.len());
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).unwrap();
        let mut pcm = vec![0f32; PACKET_SAMPLES];
        assert_eq!(dec.decode_float(&pkt, &mut pcm, false).unwrap(), PACKET_SAMPLES);
    }
}
