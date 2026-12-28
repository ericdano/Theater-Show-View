//! Android audio through AAudio, set up for voice calls.
//!
//! The microphone stream uses the `VoiceCommunication` input preset, which
//! turns on the platform's echo cancellation and noise suppression, and the
//! speaker stream uses the `VoiceCommunication` usage, so both belong to the
//! call. `TalkService.kt` switches the `AudioManager` to communication mode
//! and routes to the loudspeaker (or a headset) before this runs.
//!
//! Streams ask for Mumble's native format, 48 kHz mono f32. Devices may hand
//! back another rate, channel count or sample format, so the callbacks read
//! what was actually granted and convert.

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use mumble_audio::{FRAME_SAMPLES, Mixer, Resampler, SAMPLE_RATE, Transmitter};
use ndk::audio::{
    AudioCallbackResult, AudioContentType, AudioDirection, AudioFormat, AudioInputPreset, AudioPerformanceMode,
    AudioSharingMode, AudioStream, AudioStreamBuilder, AudioUsage,
};
use super::SharedClient;

pub(super) fn open_streams(
    client: SharedClient,
    mixer: Arc<Mutex<Mixer>>,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<(Box<dyn Any>, Option<String>)> {
    let output = open_output(mixer).context("could not start audio playback")?;
    log::info!("talk: {}", describe("out", &output));
    let (input, warning) = match open_input(client, tx, rt) {
        Ok(s) => {
            log::info!("talk: {}", describe("in", &s));
            (Some(s), None)
        }
        Err(e) => {
            log::warn!("talk: microphone unavailable: {e:#}");
            (None, Some(format!("No microphone, so you can listen but not talk: {e:#}")))
        }
    };
    Ok((Box::new(Streams { input, output }), warning))
}

/// Stops both streams when dropped (closing happens in `AudioStream`'s drop).
struct Streams {
    input: Option<AudioStream>,
    output: AudioStream,
}

impl Drop for Streams {
    fn drop(&mut self) {
        if let Some(i) = &self.input {
            let _ = i.request_stop();
        }
        let _ = self.output.request_stop();
    }
}

fn builder(direction: AudioDirection) -> Result<AudioStreamBuilder> {
    Ok(AudioStreamBuilder::new()
        .context("AAudio unavailable")?
        .direction(direction)
        .sharing_mode(AudioSharingMode::Shared)
        .performance_mode(AudioPerformanceMode::LowLatency)
        .format(AudioFormat::PCM_Float)
        .sample_rate(SAMPLE_RATE as i32)
        .channel_count(1))
}

/// Converts one callback's worth of interleaved samples to mono f32.
///
/// # Safety
/// `data` must point to `frames * channels` samples of `format`.
unsafe fn read_mono(data: *const c_void, frames: usize, channels: usize, format: AudioFormat, out: &mut Vec<f32>) {
    out.clear();
    let n = frames * channels;
    match format {
        AudioFormat::PCM_I16 => {
            let s = unsafe { std::slice::from_raw_parts(data as *const i16, n) };
            out.extend(s.chunks(channels).map(|f| f.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / channels as f32));
        }
        _ => {
            let s = unsafe { std::slice::from_raw_parts(data as *const f32, n) };
            out.extend(s.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
        }
    }
}

fn check_format(stream: &AudioStream) -> Result<(AudioFormat, usize, u32)> {
    let format = stream.format();
    if !matches!(format, AudioFormat::PCM_Float | AudioFormat::PCM_I16) {
        bail!("unsupported sample format {format:?}");
    }
    let channels = stream.channel_count().max(1) as usize;
    Ok((format, channels, stream.sample_rate() as u32))
}

/// The speaker or headset to play talk on (an `AudioDeviceInfo` id), chosen
/// by the app; 0 leaves it to Android. Voice-call audio otherwise goes to the
/// earpiece unless the system's call mode takes effect, and some tablets
/// report an earpiece they don't have.
static OUTPUT_DEVICE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn set_output_device(id: i32) {
    OUTPUT_DEVICE.store(id, std::sync::atomic::Ordering::Relaxed);
}

fn open_output(mixer: Arc<Mutex<Mixer>>) -> Result<AudioStream> {
    // The format the device grants is only known once the stream is open, but
    // the callback is set before that: it reads the format from the stream.
    let mut setup: Option<(AudioFormat, usize, Resampler)> = None;
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut block = vec![0.0f32; FRAME_SAMPLES];
    let mut resampled = Vec::new();
    let stream = builder(AudioDirection::Output)?
        .device_id(OUTPUT_DEVICE.load(std::sync::atomic::Ordering::Relaxed))
        .usage(AudioUsage::VoiceCommunication)
        .content_type(AudioContentType::Speech)
        .data_callback(Box::new(move |stream, data, frames| {
            let (format, channels, rs) = setup.get_or_insert_with(|| {
                let channels = stream.channel_count().max(1) as usize;
                (stream.format(), channels, Resampler::new(SAMPLE_RATE, stream.sample_rate() as u32))
            });
            let frames = frames.max(0) as usize;
            while pending.len() < frames {
                mixer.lock().unwrap().fill(&mut block);
                resampled.clear();
                rs.process(&block, &mut resampled);
                pending.extend(&resampled);
            }
            let n = frames * *channels;
            match format {
                AudioFormat::PCM_I16 => {
                    let out = unsafe { std::slice::from_raw_parts_mut(data as *mut i16, n) };
                    for f in out.chunks_mut(*channels) {
                        let v = pending.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0);
                        f.fill((v * 32767.0) as i16);
                    }
                }
                _ => {
                    let out = unsafe { std::slice::from_raw_parts_mut(data as *mut f32, n) };
                    for f in out.chunks_mut(*channels) {
                        f.fill(pending.pop_front().unwrap_or(0.0));
                    }
                }
            }
            AudioCallbackResult::Continue
        }))
        .error_callback(Box::new(|_, e| log::warn!("talk: speaker error: {e:?}")))
        .open_stream()
        .context("open speaker stream")?;
    check_format(&stream)?;
    stream.request_start().context("start speaker stream")?;
    Ok(stream)
}

fn open_input(
    client: SharedClient,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<AudioStream> {
    // Captured audio goes to the network runtime, which encodes and sends it.
    let pcm_tx = super::send_captured(client, tx, rt);
    let mut setup: Option<(AudioFormat, usize, Resampler)> = None;
    let mut mono = Vec::new();
    let stream = builder(AudioDirection::Input)?
        .input_preset(AudioInputPreset::VoiceCommunication)
        .data_callback(Box::new(move |stream, data, frames| {
            let (format, channels, rs) = setup.get_or_insert_with(|| {
                let channels = stream.channel_count().max(1) as usize;
                (stream.format(), channels, Resampler::new(stream.sample_rate() as u32, SAMPLE_RATE))
            });
            unsafe { read_mono(data, frames.max(0) as usize, *channels, *format, &mut mono) };
            let mut out = Vec::with_capacity(mono.len() + 8);
            rs.process(&mono, &mut out);
            let _ = pcm_tx.send(out);
            AudioCallbackResult::Continue
        }))
        .error_callback(Box::new(|_, e| log::warn!("talk: microphone error: {e:?}")))
        .open_stream()
        .context("open microphone stream (is microphone access allowed?)")?;
    check_format(&stream)?;
    stream.request_start().context("start microphone stream")?;

    Ok(stream)
}

fn describe(dir: &str, s: &AudioStream) -> String {
    format!("{dir} AAudio {}ch {} Hz {:?} {:?}", s.channel_count(), s.sample_rate(), s.format(), s.performance_mode())
}
