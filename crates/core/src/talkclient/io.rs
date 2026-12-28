//! This computer's microphone and speakers for talk, through cpal (from
//! TheaterTalk's desktop audio path). The streams aren't `Send` on every
//! platform, so they live on their own thread for as long as [`AudioIo`] does.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use mumble_audio::{FRAME_SAMPLES, Mixer, Resampler, SAMPLE_RATE, Transmitter};
use std::sync::mpsc as std_mpsc;
use std::thread::JoinHandle;
use tokio::sync::mpsc;

use mumble_core::Client;

/// The connection the microphone sends to. Shared so that a reconnect can
/// swap in the new connection while audio keeps running.
pub(super) type SharedClient = Arc<std::sync::RwLock<Client>>;

pub(super) struct AudioIo {
    stop: std_mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl AudioIo {
    /// Starts playback and, if possible, capture. Playback failing is an
    /// error; capture failing (no microphone permission, no input route) is
    /// returned as a warning so the user can still listen.
    pub fn start(
        client: SharedClient,
        mixer: Arc<Mutex<Mixer>>,
        tx: Arc<Mutex<Transmitter>>,
        rt: tokio::runtime::Handle,
    ) -> Result<(Self, Option<String>)> {
        let (stop, stop_rx) = std_mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std_mpsc::channel::<Result<Option<String>>>();
        let thread = std::thread::Builder::new().name("talk-audio".into()).spawn(move || {
            match open_streams(client, mixer, tx, &rt) {
                Ok((streams, warning)) => {
                    let _ = ready_tx.send(Ok(warning));
                    // Wait until told to stop (or the handle is dropped).
                    let _ = stop_rx.recv();
                    drop(streams);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
        let warning = ready_rx.recv().context("audio thread exited")??;
        Ok((Self { stop, thread: Some(thread) }, warning))
    }
}

impl Drop for AudioIo {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open_streams(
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
    let (pcm_tx, mut pcm_rx) = mpsc::unbounded_channel::<Vec<f32>>();
    let in_stream = match in_cfg.sample_format() {
        cpal::SampleFormat::F32 => build_input::<f32>(&input, &in_cfg, pcm_tx)?,
        cpal::SampleFormat::I16 => build_input::<i16>(&input, &in_cfg, pcm_tx)?,
        f => bail!("unsupported microphone sample format {f:?}"),
    };
    in_stream.play()?;
    rt.spawn(async move {
        while let Some(pcm) = pcm_rx.recv().await {
            let frames = tx.lock().unwrap().push(&pcm);
            // While reconnecting the old connection is closed and frames
            // are dropped; the new one is picked up as soon as it is in.
            let current = client.read().unwrap().clone();
            for f in frames {
                let _ = current.send_audio(f);
            }
        }
    });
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

