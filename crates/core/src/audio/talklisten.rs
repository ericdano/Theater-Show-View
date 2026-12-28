//! A talk channel as an audio source (`talk:<channel id>`): the server joins
//! its own talk server as a muted listener in that channel, mixes what it
//! hears, and encodes it like any input. So Listen panels, TV screens (which
//! can't speak Mumble) and paired cameras can play a talk channel.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mumble_audio::Mixer;
use mumble_core::{Client, ConnectOptions, Event};

use super::{PACKET_SAMPLES, Packet, SAMPLE_RATE};
use crate::intercom::Intercom;

/// Prefix of a talk channel's input id.
pub const TALK: &str = "talk:";

/// Listening; dropping it leaves the channel.
pub struct Listen {
    stop: Arc<AtomicBool>,
    client: Client,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Listen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.client.disconnect();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Join `channel` as `name` and start sending what's said there to `out`.
/// `failed` is called once if the connection is lost.
#[allow(clippy::too_many_arguments)]
pub async fn start(
    intercom: &Intercom,
    channel: u32,
    name: &str,
    bitrate: u32,
    base_ts: u64,
    mut out: impl FnMut(Packet) + Send + 'static,
    level: Arc<AtomicU32>,
    failed: impl FnOnce(String) + Send + 'static,
) -> Result<Listen, String> {
    let (port, fingerprint, password) = intercom.local_target().ok_or("talk is off on this server")?;
    let mut opts = ConnectOptions::new("127.0.0.1", format!("{name} (listening)"));
    opts.port = port;
    opts.password = password;
    opts.trusted_certificates = vec![fingerprint];
    opts.release = concat!("Theater Show View ", env!("CARGO_PKG_VERSION"), " (listen)").into();
    let (client, mut events) = Client::connect(opts).await.map_err(|e| format!("couldn't join talk: {e}"))?;
    if !client.state().channels.contains_key(&channel) {
        client.disconnect();
        return Err("that talk channel was removed".into());
    }
    client.join_channel(channel).map_err(|e| e.to_string())?;
    // It only listens: everyone sees it muted.
    let _ = client.set_self_mute(true);

    let mixer = Arc::new(Mutex::new(Mixer::default()));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mixer = mixer.clone();
        let stop = stop.clone();
        crate::spawn(async move {
            let why = loop {
                match events.recv().await {
                    Some(Event::Audio(a)) => mixer.lock().unwrap().push(&a),
                    Some(Event::UserRemoved { session, .. }) => mixer.lock().unwrap().remove_user(session),
                    Some(Event::Disconnected(r)) => break format!("left talk: {r:?}"),
                    Some(_) => {}
                    None => break "left talk".to_string(),
                }
            };
            if !stop.load(Ordering::Relaxed) {
                failed(why);
            }
        });
    }

    let mut enc = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip).map_err(|e| format!("Opus: {e}"))?;
    enc.set_bitrate(opus::Bitrate::Bits(bitrate as i32)).map_err(|e| format!("Opus: {e}"))?;
    let _ = enc.set_inband_fec(true);
    let _ = enc.set_packet_loss_perc(5);
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("talk-listen".into())
            .spawn(move || {
                let mut frame = vec![0f32; PACKET_SAMPLES];
                let start = Instant::now();
                let mut n: u64 = 0;
                while !stop.load(Ordering::Relaxed) {
                    mixer.lock().unwrap().fill(&mut frame);
                    let peak = frame.iter().fold(0f32, |m, s| m.max(s.abs()));
                    if peak > f32::from_bits(level.load(Ordering::Relaxed)) {
                        level.store(peak.to_bits(), Ordering::Relaxed);
                    }
                    if let Ok(data) = enc.encode_vec_float(&frame, 1275) {
                        out(Packet { data: data.into(), ts: base_ts + n * PACKET_SAMPLES as u64 });
                    }
                    n += 1;
                    let due = start + Duration::from_millis(n * 20);
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                }
            })
            .map_err(|e| e.to_string())?
    };
    Ok(Listen { stop, client, thread: Some(thread) })
}
