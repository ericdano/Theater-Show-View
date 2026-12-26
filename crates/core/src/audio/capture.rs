//! Capture one input with the system's audio (Core Audio on the Mac, WASAPI
//! on Windows, through cpal), pick or mix its channels to mono, resample to
//! 48 kHz and encode 20 ms Opus packets.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::{AudioInput, InputDevice, PACKET_SAMPLES, Packet, SAMPLE_RATE};

/// The test tone's device id: a steady beep, to check listening works.
pub const TONE: &str = "tone";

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
            (channels > 0).then(|| InputDevice { default: default.as_deref() == Some(id.as_str()), id, name, channels })
        })
        .collect();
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
    #[cfg(target_os = "macos")]
    mac_allowed()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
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
            Err("the audio input didn't start".into())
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

fn find_device(input: &AudioInput) -> Result<cpal::Device, String> {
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
    let opened = (|| -> Result<(cpal::Stream, u32, opus::Encoder), String> {
        let device = find_device(&input)?;
        let cfg = device.default_input_config().map_err(|e| format!("could not read the audio input's settings: {e}"))?;
        let channels = cfg.channels() as usize;
        let pick = input.channel.map(usize::from).filter(|&c| c < channels);
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &cfg, channels, pick, pcm_tx, err_tx),
            SampleFormat::I16 => build::<i16>(&device, &cfg, channels, pick, pcm_tx, err_tx),
            SampleFormat::I32 => build::<i32>(&device, &cfg, channels, pick, pcm_tx, err_tx),
            SampleFormat::U16 => build::<u16>(&device, &cfg, channels, pick, pcm_tx, err_tx),
            f => Err(format!("the audio input sends {f:?} samples, which aren't supported")),
        }?;
        stream.play().map_err(|e| format!("could not start the audio input: {e}"))?;
        let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, application(bitrate))
            .map_err(|e| format!("Opus: {e}"))?;
        enc.set_bitrate(opus::Bitrate::Bits(bitrate as i32)).map_err(|e| format!("Opus: {e}"))?;
        // A little resilience to lost packets on Wi-Fi.
        let _ = enc.set_inband_fec(true);
        let _ = enc.set_packet_loss_perc(5);
        Ok((stream, cfg.sample_rate(), enc))
    })();
    let (stream, rate, mut enc) = match opened {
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
    while !stop.load(Ordering::Relaxed) {
        if let Ok(e) = err_rx.try_recv() {
            error = Some(e);
            break;
        }
        let chunk = match pcm_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(c) => {
                silent_for = Duration::ZERO;
                c
            }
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
    drop(stream);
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
