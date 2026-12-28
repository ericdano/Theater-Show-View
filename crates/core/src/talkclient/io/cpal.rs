//! This computer's microphone and speakers for talk, through cpal (from
//! TheaterTalk's desktop audio path).

use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use mumble_audio::{FRAME_SAMPLES, Mixer, Resampler, SAMPLE_RATE, Transmitter};
use tokio::sync::mpsc;

use super::SharedClient;

pub(super) fn open_streams(
    client: SharedClient,
    mixer: Arc<Mutex<Mixer>>,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<(Box<dyn Any>, Option<String>)> {
    let host = cpal::default_host();
    let output = host.default_output_device().context("no audio output found")?;
    let out_cfg = output.default_output_config()?;
    let out_stream = match out_cfg.sample_format() {
        cpal::SampleFormat::F32 => build_output::<f32>(&output, &out_cfg, mixer)?,
        cpal::SampleFormat::I16 => build_output::<i16>(&output, &out_cfg, mixer)?,
        f => bail!("unsupported speaker sample format {f:?}"),
    };
    out_stream.play()?;

    let (in_stream, warning) = match open_input(&host, client, tx, rt) {
        Ok(s) => (Some(s), None),
        Err(e) => {
            log::warn!("talk: microphone unavailable: {e:#}");
            (None, Some(format!("No microphone, so you can listen but not talk: {e:#}")))
        }
    };
    Ok((Box::new((out_stream, in_stream)), warning))
}

fn open_input(
    host: &cpal::Host,
    client: SharedClient,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> Result<cpal::Stream> {
    let input = host.default_input_device().context("no microphone found")?;
    let in_cfg = input.default_input_config()?;
    if in_cfg.channels() == 0 {
        bail!("no input channels (is microphone access allowed in System Settings?)");
    }

    // Captured audio goes to the network runtime, which encodes and sends it.
    let pcm_tx = super::send_captured(client, tx, rt);
    let in_stream = match in_cfg.sample_format() {
        cpal::SampleFormat::F32 => build_input::<f32>(&input, &in_cfg, pcm_tx)?,
        cpal::SampleFormat::I16 => build_input::<i16>(&input, &in_cfg, pcm_tx)?,
        f => bail!("unsupported microphone sample format {f:?}"),
    };
    in_stream.play()?;
    Ok(in_stream)
}

fn build_input<T>(
    device: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    pcm_tx: mpsc::UnboundedSender<Vec<f32>>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = cfg.channels() as usize;
    let mut rs = Resampler::new(cfg.sample_rate(), SAMPLE_RATE);
    let stream = device.build_input_stream(
        cfg.config(),
        move |data: &[T], _| {
            let mono: Vec<f32> = data
                .chunks(channels)
                .map(|f| f.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32)
                .collect();
            let mut out = Vec::with_capacity(mono.len() + 8);
            rs.process(&mono, &mut out);
            let _ = pcm_tx.send(out);
        },
        |e| log::warn!("talk: microphone error: {e}"),
        None,
    )?;
    Ok(stream)
}

fn build_output<T>(
    device: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    mixer: Arc<Mutex<Mixer>>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = cfg.channels() as usize;
    let mut rs = Resampler::new(SAMPLE_RATE, cfg.sample_rate());
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut block = vec![0.0f32; FRAME_SAMPLES];
    let mut resampled = Vec::new();
    let stream = device.build_output_stream(
        cfg.config(),
        move |data: &mut [T], _| {
            let needed = data.len() / channels;
            while pending.len() < needed {
                mixer.lock().unwrap().fill(&mut block);
                resampled.clear();
                rs.process(&block, &mut resampled);
                pending.extend(&resampled);
            }
            for frame in data.chunks_mut(channels) {
                frame.fill(T::from_sample(pending.pop_front().unwrap_or(0.0)));
            }
        },
        |e| log::warn!("talk: speaker error: {e}"),
        None,
    )?;
    Ok(stream)
}

