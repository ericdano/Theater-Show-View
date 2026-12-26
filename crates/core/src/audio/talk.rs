//! Send an audio source into a channel of a TheaterTalk (Mumble) server, as a
//! user named after the source, so anyone in that channel hears it, in the
//! TheaterTalk app (with the phone locked) or any Mumble app.
//!
//! The server's certificate is trusted the first time (it is on the show's
//! own network) and checked every time after.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use mumble_core::client::Error as MumbleError;
use mumble_core::{AudioFrame, Client, ConnectOptions, Event};
use tokio::sync::broadcast;

use super::{Packet, Shared};

pub(super) async fn run(shared: Weak<Shared>, id: String, stop: Arc<AtomicBool>, mut rx: broadcast::Receiver<Arc<Packet>>) {
    let mut attempt: u32 = 0;
    while !stop.load(Ordering::Relaxed) {
        let Some(s) = shared.upgrade() else { return };
        let Some(config) = s.config(&id) else { return };
        let Some(target) = config.talk.clone() else { return };
        s.set_status(&id, |st| {
            st.talk = "connecting";
            st.talk_detail.clear();
        });
        drop(s);

        let mut opts = ConnectOptions::new(target.host.clone(), config.name.clone());
        opts.port = target.port;
        opts.password = (!target.password.is_empty()).then(|| target.password.clone());
        opts.trusted_certificates = if target.fingerprint.is_empty() { vec![] } else { vec![target.fingerprint.clone()] };
        opts.release = concat!("Theater Show View ", env!("CARGO_PKG_VERSION")).into();

        let error = match Client::connect(opts).await {
            Err(MumbleError::UntrustedCertificate { certificate, .. }) if target.fingerprint.is_empty() => {
                // First connection: trust this server from now on.
                if let Some(s) = shared.upgrade() {
                    s.trust(&id, &certificate.sha256);
                }
                continue;
            }
            Err(MumbleError::UntrustedCertificate { .. }) => {
                "the TheaterTalk server's certificate changed; set the server again to trust the new one".to_string()
            }
            Err(e) => friendly(&e),
            Ok((client, events)) => {
                attempt = 0;
                send(&shared, &id, &target.channel, &stop, &client, events, &mut rx).await
            }
        };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        log::info!("audio: {} → TheaterTalk: {error}", config.name);
        if let Some(s) = shared.upgrade() {
            s.set_status(&id, |st| {
                st.talk = "waiting";
                st.talk_detail = error;
            });
        }
        attempt += 1;
        let wait = Duration::from_secs((2u64 << attempt.min(4)).min(30));
        let until = tokio::time::Instant::now() + wait;
        while tokio::time::Instant::now() < until && !stop.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    if let Some(s) = shared.upgrade() {
        s.set_status(&id, |st| {
            st.talk = "off";
            st.talk_detail.clear();
        });
    }
}

/// Join the channel and send packets until stopped or disconnected (the reason).
async fn send(
    shared: &Weak<Shared>,
    id: &str,
    channel: &str,
    stop: &AtomicBool,
    client: &Client,
    mut events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    rx: &mut broadcast::Receiver<Arc<Packet>>,
) -> String {
    let want = channel.trim().to_lowercase();
    let Some(ch) = client.state().channels.values().find(|c| c.name.trim().to_lowercase() == want).map(|c| c.id) else {
        client.disconnect();
        return format!("the TheaterTalk server has no channel called “{channel}”");
    };
    // Not self-deafened: Mumble servers drop the voice of deafened (muted) users.
    if client.join_channel(ch).is_err() {
        return "lost the connection to TheaterTalk".into();
    }
    if let Some(s) = shared.upgrade() {
        s.set_status(id, |st| {
            st.talk = "live";
            st.talk_detail.clear();
        });
    }
    // Mumble counts 10 ms frames.
    let mut frame: u64 = 0;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        tokio::select! {
            p = rx.recv() => match p {
                Ok(p) => {
                    let f = AudioFrame { target: 0, frame_number: frame, opus: p.data.to_vec(), is_terminator: false, position: None };
                    frame += 2;
                    if client.send_audio(f).is_err() {
                        return "lost the connection to TheaterTalk".into();
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    client.disconnect();
                    return "the audio source was removed".into();
                }
            },
            e = events.recv() => match e {
                Some(Event::Disconnected(why)) => return format!("TheaterTalk disconnected ({why:?})"),
                Some(Event::ChannelRemoved(c)) if c == ch => {
                    client.disconnect();
                    return format!("the channel “{channel}” was removed");
                }
                Some(_) => {}
                None => return "lost the connection to TheaterTalk".into(),
            },
            _ = tick.tick() => {
                if stop.load(Ordering::Relaxed) {
                    client.disconnect();
                    return "stopped".into();
                }
            }
        }
    }
}

fn friendly(e: &MumbleError) -> String {
    match e {
        MumbleError::Unreachable(_) | MumbleError::Timeout | MumbleError::Io(_) => {
            "can't reach the TheaterTalk server: is it running, and is the address right?".into()
        }
        MumbleError::Rejected { reason, .. } if !reason.is_empty() => format!("TheaterTalk refused: {reason}"),
        e => e.to_string(),
    }
}
