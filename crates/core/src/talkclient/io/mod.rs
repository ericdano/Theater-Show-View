//! The microphone and speakers for talk. Computers use cpal (`cpal.rs`);
//! iPhone and iPad one Voice-Processing I/O unit (`ios.rs`), and Android
//! AAudio voice-call streams (`android.rs`), both with echo cancellation.
//! All from TheaterTalk's audio paths.
//!
//! Audio objects aren't `Send` on every platform, so they live on their own
//! thread for as long as [`AudioIo`] does.

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "macos", windows))]
mod cpal;
#[cfg(target_os = "ios")]
mod ios;

#[cfg(target_os = "android")]
use android::open_streams;
#[cfg(target_os = "android")]
pub use android::set_output_device;
#[cfg(any(target_os = "macos", windows))]
use cpal::open_streams;
#[cfg(target_os = "ios")]
use ios::open_streams;

use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use mumble_audio::{Mixer, Transmitter};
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

/// Sends what the microphone captured (48 kHz mono) to the connection,
/// encoded, from the network runtime.
pub(super) fn send_captured(
    client: SharedClient,
    tx: Arc<Mutex<Transmitter>>,
    rt: &tokio::runtime::Handle,
) -> tokio::sync::mpsc::UnboundedSender<Vec<f32>> {
    let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<f32>>();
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
    pcm_tx
}
