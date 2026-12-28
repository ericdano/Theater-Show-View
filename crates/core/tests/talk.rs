//! Talk end to end: the server started for sharing runs the talk server too,
//! Mumble clients join it with the view or edit passcode, hear each other,
//! and the engine reports who is on and who is talking.

#![cfg(not(any(target_os = "ios", target_os = "android")))]

use std::time::Duration;

use cueview_core::server::{self, ServerConfig};
use cueview_core::{Core, CoreConfig, Request, Role};
use mumble_core::client::RejectKind;
use mumble_core::{AudioFrame, Client, ConnectOptions, Error, Event};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

async fn join(port: u16, fingerprint: &str, name: &str, passcode: &str) -> Result<(Client, UnboundedReceiver<Event>), Error> {
    let mut opts = ConnectOptions::new("127.0.0.1", name);
    opts.port = port;
    opts.password = Some(passcode.into());
    opts.trusted_certificates = vec![fingerprint.into()];
    Client::connect(opts).await
}

async fn until(core: &Core, what: &str, f: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    timeout(WAIT, async {
        loop {
            let st = core.intercom.state();
            if f(&st) {
                return st;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}: {}", core.intercom.state()))
}

#[tokio::test(flavor = "multi_thread")]
async fn crew_talk_through_the_shared_server() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let srv = server::start(
        core.clone(),
        ServerConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            view_passcode: "crew".into(),
            edit_passcode: "sm".into(),
            name: "Booth".into(),
            talk_port: Some(free),
        },
    )
    .await
    .unwrap();

    // Apps find talk in the engine state.
    let st = core.state()["intercom"].clone();
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["port"], free);
    let fp = st["fingerprint"].as_str().unwrap().to_string();
    let lighting = st["channels"].as_array().unwrap().iter().find(|c| c["name"] == "Lighting").unwrap()["id"].as_u64().unwrap() as u32;

    // The view passcode talks; the edit passcode works too; others are refused.
    let (deck, mut deck_rx) = join(free, &fp, "Deck", "crew").await.unwrap();
    let (sm, _sm_rx) = join(free, &fp, "SM", "sm").await.unwrap();
    let err = join(free, &fp, "Nobody", "wrong").await.err().expect("a wrong passcode is refused");
    assert!(matches!(err, Error::Rejected { kind: RejectKind::WrongServerPassword, .. }), "{err:?}");

    // Both in Lighting; the SM talks and the deck hears it.
    deck.join_channel(lighting).unwrap();
    sm.join_channel(lighting).unwrap();
    until(&core, "both in Lighting", |s| s["users"].as_array().unwrap().iter().filter(|u| u["channel"] == lighting).count() == 2).await;
    let talker = tokio::spawn(async move {
        for n in 0..100u64 {
            let f = AudioFrame { target: 0, frame_number: n, opus: vec![0xF8, 0xFF, 0xFE, n as u8], is_terminator: false, position: None };
            let _ = sm.send_audio(f);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        sm
    });
    let heard = timeout(WAIT, async {
        loop {
            if let Some(Event::Audio(a)) = deck_rx.recv().await {
                return a.session;
            }
        }
    })
    .await
    .expect("the deck hears the SM");
    let st = until(&core, "the SM shown talking", |s| s["users"].as_array().unwrap().iter().any(|u| u["name"] == "SM" && u["talking"] == true)).await;
    let sm_session = st["users"].as_array().unwrap().iter().find(|u| u["name"] == "SM").unwrap()["session"].as_u64().unwrap() as u32;
    assert_eq!(heard, sm_session);
    let sm = talker.await.unwrap();

    // Managing talk needs the edit passcode.
    let add = Request::TalkAddChannel { name: "Wardrobe".into() };
    assert!(core.handle(add.clone(), Role::View).await.is_err());
    core.handle(add, Role::Edit).await.unwrap();
    until(&core, "Wardrobe", |s| s["channels"].as_array().unwrap().iter().any(|c| c["name"] == "Wardrobe")).await;
    core.handle(Request::TalkMuteUser { session: sm_session, mute: true }, Role::Edit).await.unwrap();
    until(&core, "the SM muted", |s| s["users"].as_array().unwrap().iter().any(|u| u["name"] == "SM" && u["serverMuted"] == true)).await;
    core.handle(Request::TalkKickUser { session: sm_session }, Role::Edit).await.unwrap();
    until(&core, "the SM gone", |s| !s["users"].as_array().unwrap().iter().any(|u| u["name"] == "SM")).await;
    drop(sm);

    // Sharing stops: talk stops.
    srv.stop();
    assert_eq!(core.intercom.state()["running"], false);
    drop(deck);
}

/// A talk channel as an audio source: what's said there reaches Listen
/// panels (and TV screens), with a level.
#[cfg(any(target_os = "macos", windows))]
#[tokio::test(flavor = "multi_thread")]
async fn a_talk_channel_is_an_audio_source() {
    use std::sync::{Arc, Mutex};

    use cueview_core::Emit;
    use cueview_core::audio::AudioInput;

    struct Levels(Mutex<Vec<f64>>);
    impl Emit for Levels {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            if event == "audio-level" {
                self.0.lock().unwrap().push(payload["db"].as_f64().unwrap_or(-100.0));
            }
        }
    }

    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let levels = Arc::new(Levels(Mutex::default()));
    let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![levels.clone()]);
    let srv = server::start(
        core.clone(),
        ServerConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            view_passcode: "crew".into(),
            edit_passcode: String::new(),
            name: "Booth".into(),
            talk_port: Some(free),
        },
    )
    .await
    .unwrap();
    let st = core.intercom.state();
    let fp = st["fingerprint"].as_str().unwrap().to_string();
    let sound = st["channels"].as_array().unwrap().iter().find(|c| c["name"] == "Sound").unwrap()["id"].as_u64().unwrap();

    // Talk channels are offered as inputs.
    let inputs = core.handle(Request::ListAudioInputs, Role::Edit).await.unwrap();
    assert!(inputs["devices"].as_array().unwrap().iter().any(|d| d["id"] == format!("talk:{sound}") && d["name"] == "Talk: Sound"), "{inputs}");

    let input = AudioInput { device: format!("talk:{sound}"), device_name: "Talk: Sound".into(), channel: None };
    let src = core.audio.add("Sound talk".into(), input, 40_000, None).unwrap();
    core.audio.listener_joined(&src.id);
    let listening = until(&core, "the source listening in Sound", |s| {
        s["users"].as_array().unwrap().iter().any(|u| u["name"] == "Sound talk (listening)" && u["channel"] == sound && u["muted"] == true)
    })
    .await;
    assert!(listening["running"] == true);

    // Someone talks in Sound: a 440 Hz tone at -12 dBFS.
    let (op, _rx) = join(free, &fp, "Sound op", "crew").await.unwrap();
    op.join_channel(sound as u32).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut enc = mumble_audio::codec::Encoder::new(20, 40_000).unwrap();
    for n in 0..150u64 {
        let pcm: Vec<f32> = (0..960).map(|i| ((n * 960 + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.25).collect();
        let opus = enc.encode(&pcm).unwrap();
        let _ = op.send_audio(AudioFrame { target: 0, frame_number: n * 2, opus, is_terminator: false, position: None });
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let loudest = levels.0.lock().unwrap().iter().cloned().fold(-100.0, f64::max);
    assert!(loudest > -20.0, "the tone should come through near -12 dBFS, loudest was {loudest}");

    core.audio.listener_left(&src.id);
    srv.stop();
}

/// The SM's all call reaches every channel; someone listening to a channel
/// hears it from their own.
#[tokio::test(flavor = "multi_thread")]
async fn all_call_and_listening() {
    use mumble_core::proto::mumble::voice_target::Target;

    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let core = Core::start(CoreConfig { data_dir: None, networks: vec![], discovery: false }, vec![]);
    let srv = server::start(
        core.clone(),
        ServerConfig { listen: "127.0.0.1:0".parse().unwrap(), view_passcode: "crew".into(), edit_passcode: "sm".into(), name: "Booth".into(), talk_port: Some(free) },
    )
    .await
    .unwrap();
    let st = core.intercom.state();
    let fp = st["fingerprint"].as_str().unwrap().to_string();
    let id = |name: &str| st["channels"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_u64().unwrap() as u32;
    let (sm_ch, lighting, fly) = (id("Stage Manager"), id("Lighting"), id("Fly"));

    let (sm, _sm_rx) = join(free, &fp, "SM", "sm").await.unwrap();
    let (lx, mut lx_rx) = join(free, &fp, "LX", "crew").await.unwrap();
    let (rail, mut rail_rx) = join(free, &fp, "Rail", "crew").await.unwrap();
    sm.join_channel(sm_ch).unwrap();
    lx.join_channel(lighting).unwrap();
    rail.join_channel(fly).unwrap();
    until(&core, "everyone placed", |s| s["users"].as_array().unwrap().iter().filter(|u| u["channel"] != 0).count() == 3).await;

    async fn hears(rx: &mut UnboundedReceiver<Event>) -> bool {
        timeout(Duration::from_secs(2), async {
            loop {
                if let Some(Event::Audio(_)) = rx.recv().await {
                    return;
                }
            }
        })
        .await
        .is_ok()
    }
    fn send(c: &Client, target: u8) {
        for n in 0..10u64 {
            let _ = c.send_audio(AudioFrame { target, frame_number: n, opus: vec![0xF8, 0xFF, 0xFE, n as u8], is_terminator: n == 9, position: None });
        }
    }

    // All call: everyone hears the SM, whatever their channel.
    sm.set_voice_target(1, vec![Target { channel_id: Some(0), children: Some(true), ..Default::default() }]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    send(&sm, 1);
    assert!(hears(&mut lx_rx).await, "Lighting hears the all call");
    assert!(hears(&mut rail_rx).await, "Fly hears the all call");

    // The rail listens to Lighting and hears it from Fly.
    rail.start_listening(vec![lighting]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    while rail_rx.try_recv().is_ok() {}
    send(&lx, 0);
    assert!(hears(&mut rail_rx).await, "the rail hears Lighting while listening");
    rail.stop_listening(vec![lighting]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    while rail_rx.try_recv().is_ok() {}
    send(&lx, 0);
    assert!(!hears(&mut rail_rx).await, "and not once it stops");

    srv.stop();
}
