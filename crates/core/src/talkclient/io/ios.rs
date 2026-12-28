//! iOS audio through one Voice-Processing I/O unit.
//!
//! A single unit handles both the microphone (bus 1) and the speaker (bus 0),
//! which is what iOS expects for voice chat: it gives echo cancellation, noise
//! suppression and automatic gain, and avoids the silent-speaker problem of
//! running two separate RemoteIO units (cpal's approach).
//!
//! Both sides use Mumble's native format, 48 kHz mono f32; the unit converts
//! to and from the hardware format, so no resampling is needed here.
//! The app's `TalkBridge.swift` sets the `AVAudioSession` to `.playAndRecord`
//! / `.voiceChat` and asks for microphone access before this runs.

use std::any::Any;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use coreaudio::audio_unit::audio_format::LinearPcmFlags;
use coreaudio::audio_unit::render_callback::{Args, data};
use coreaudio::audio_unit::{AudioUnit, Element, IOType, SampleFormat, Scope, StreamFormat};
use mumble_audio::{Mixer, SAMPLE_RATE, Transmitter};
use super::SharedClient;

/// `kAudioOutputUnitProperty_EnableIO`.
const ENABLE_IO: u32 = 2003;

fn format() -> StreamFormat {
    StreamFormat {
        sample_rate: SAMPLE_RATE as f64,
        sample_format: SampleFormat::F32,
        flags: LinearPcmFlags::IS_FLOAT | LinearPcmFlags::IS_PACKED,
        channels: 1,
    }
}

pub(super) fn open_streams(
    client: SharedClient,
    mixer: Arc<Mutex<Mixer>>,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<(Box<dyn Any>, Option<String>)> {
    match open_duplex(client, mixer.clone(), tx, rt) {
        Ok(unit) => Ok((Box::new(unit), None)),
        Err(e) => {
            log::warn!("talk: voice-processing unit failed, playback only: {e:#}");
            let unit = open_playback_only(mixer).context("could not start audio playback")?;
            Ok((Box::new(unit), Some(format!("No microphone, so you can listen but not talk: {e:#}"))))
        }
    }
}

fn set_playback(unit: &mut AudioUnit, mixer: Arc<Mutex<Mixer>>) -> Result<()> {
    unit.set_stream_format(format(), Scope::Input, Element::Output).context("speaker format")?;
    unit.set_render_callback(move |args: Args<data::Interleaved<f32>>| {
        mixer.lock().unwrap().fill(args.data.buffer);
        Ok(())
    })
    .context("speaker callback")?;
    Ok(())
}

fn open_duplex(
    client: SharedClient,
    mixer: Arc<Mutex<Mixer>>,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<AudioUnit> {
    let mut unit = AudioUnit::new_uninitialized(IOType::VoiceProcessingIO).context("create voice-processing unit")?;
    unit.set_property(ENABLE_IO, Scope::Input, Element::Input, Some(&1u32)).context("enable microphone")?;
    unit.set_stream_format(format(), Scope::Output, Element::Input).context("microphone format")?;
    set_playback(&mut unit, mixer)?;

    // Captured audio goes to the network runtime, which encodes and sends it.
    let pcm_tx = super::send_captured(client, tx, rt);
    unit.set_input_callback(move |args: Args<data::Interleaved<f32>>| {
        let _ = pcm_tx.send(args.data.buffer.to_vec());
        Ok(())
    })
    .context("microphone callback")?;

    unit.initialize().context("initialise voice-processing unit")?;
    unit.start().context("start voice-processing unit")?;

    Ok(unit)
}

fn open_playback_only(mixer: Arc<Mutex<Mixer>>) -> Result<AudioUnit> {
    let mut unit = AudioUnit::new_uninitialized(IOType::RemoteIO).context("create RemoteIO unit")?;
    set_playback(&mut unit, mixer)?;
    unit.initialize().context("initialise RemoteIO unit")?;
    unit.start().context("start RemoteIO unit")?;
    Ok(unit)
}
