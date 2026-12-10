//! Demo show: a simulated QLab workspace and ETC Eos console, inside the app.
//!
//! Both listen on the loopback interface (no network access, no Local Network
//! prompt) and speak the same OSC the real ones do, so the demo runs through
//! the normal device connections, cue lists, timed notes and Stage view.
//! A scripted stage manager calls GOs on both every few seconds and starts the
//! show again after the last cue. Notes added in the demo live in memory only.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscType};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::device::DeviceKind;
use crate::notes::{Note, Trigger};
use crate::osc::{SlipDecoder, msg, slip_encode};
use crate::{Core, Emit};

pub const SHOW: &str = "The Storm (demo)";
const WORKSPACE: &str = "demo-workspace";
const LIST: &str = "demo-main-list";
const EOS_LIST: &str = "1";

struct QCue {
    number: &'static str,
    name: &'static str,
    kind: &'static str,
    color: &'static str,
    /// Seconds; 0 for cues that end at once (Memo).
    duration: f64,
    /// A Fade cue: the cue number it fades out (stops when the fade ends).
    stops: &'static str,
}

const fn q(number: &'static str, name: &'static str, kind: &'static str, color: &'static str, duration: f64, stops: &'static str) -> QCue {
    QCue { number, name, kind, color, duration, stops }
}

const QLAB: &[QCue] = &[
    q("1", "Preshow: house open", "Memo", "none", 0.0, ""),
    q("2", "Preshow music", "Audio", "green", 75.0, ""),
    q("3", "Fade out preshow music", "Fade", "none", 6.0, "2"),
    q("4", "Wind ambience", "Audio", "blue", 90.0, ""),
    q("5", "Thunder crack", "Audio", "red", 7.0, ""),
    q("6", "Projection: storm clouds", "Video", "purple", 40.0, ""),
    q("7", "Thunder roll", "Audio", "red", 12.0, ""),
    q("8", "Fade out wind", "Fade", "none", 8.0, "4"),
    q("9", "Scene shift: beach", "Memo", "orange", 0.0, ""),
    q("10", "Waves and gulls", "Audio", "blue", 60.0, ""),
    q("11", "Song: Over the Water", "Audio", "green", 95.0, ""),
    q("12", "Door slam", "Audio", "red", 3.0, ""),
    q("13", "Fade out waves", "Fade", "none", 6.0, "10"),
    q("14", "Bows music", "Audio", "green", 45.0, ""),
    q("15", "House lights up", "Memo", "none", 0.0, ""),
];

struct ECue {
    number: &'static str,
    label: &'static str,
    /// Fade time in seconds.
    time: f64,
    scene: &'static str,
}

const fn e(number: &'static str, label: &'static str, time: f64, scene: &'static str) -> ECue {
    ECue { number, label, time, scene }
}

const EOS: &[ECue] = &[
    e("1", "Preset", 3.0, "Preshow"),
    e("2", "House to half", 5.0, "Preshow"),
    e("3", "House out", 3.0, "Preshow"),
    e("4", "Storm: cool blue wash", 8.0, "The storm"),
    e("4.5", "Lightning flash", 1.0, "The storm"),
    e("5", "Storm build", 6.0, "The storm"),
    e("6", "Shift: blackout", 2.0, "The storm"),
    e("7", "Beach: warm morning", 10.0, "The beach"),
    e("8", "Sunset special", 12.0, "The beach"),
    e("9", "Door: shaft of light", 3.0, "The beach"),
    e("10", "Bows", 3.0, "Bows"),
    e("11", "House up", 5.0, "Bows"),
];

/// (seconds after the previous step, GO in QLab, GO on Eos).
const SCRIPT: &[(u64, bool, bool)] = &[
    (3, true, true),
    (6, true, false),
    (14, false, true),
    (8, true, true),
    (6, true, true),
    (10, true, true),
    (8, true, true),
    (14, true, false),
    (12, true, true),
    (5, true, false),
    (6, true, true),
    (14, true, true),
    (30, true, true),
    (10, true, false),
    (12, true, true),
    (20, true, true),
];
/// Pause after the last cue before the show starts again.
const RESTART_AFTER: Duration = Duration::from_secs(15);

fn q_id(i: usize) -> String {
    format!("demo-q{}", QLAB[i].number)
}

struct Running {
    cue: usize,
    started: Instant,
    /// When a Fade cue stops it.
    stop_at: Option<Instant>,
}

impl Running {
    fn is_running(&self, now: Instant) -> bool {
        now.duration_since(self.started).as_secs_f64() < QLAB[self.cue].duration && self.stop_at.is_none_or(|t| now < t)
    }
}

#[derive(Default)]
struct Show {
    /// Index into QLAB of the cue standing by (QLAB.len(): none).
    playhead: usize,
    running: Vec<Running>,
    /// Index into EOS of the pending cue (EOS.len(): none).
    pending: usize,
    /// Index into EOS and when it was fired.
    active: Option<(usize, Instant)>,
}

impl Show {
    fn prune(&mut self, now: Instant) {
        self.running.retain(|r| r.is_running(now));
    }

    fn elapsed(&self, id: &str, now: Instant) -> Option<f64> {
        let r = self.running.iter().find(|r| q_id(r.cue) == id)?;
        Some(now.duration_since(r.started).as_secs_f64().min(QLAB[r.cue].duration))
    }

    fn active_percent(&self, now: Instant) -> Option<(usize, f64)> {
        let (i, at) = self.active?;
        let t = EOS[i].time.max(0.1);
        Some((i, (now.duration_since(at).as_secs_f64() / t * 100.0).min(100.0)))
    }
}

/// The running demo. Dropping or stopping it ends the simulation.
pub struct Demo {
    tasks: Vec<JoinHandle<()>>,
}

impl Demo {
    pub fn stop(&self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the simulated devices, add them to `core` and load the demo notes.
pub async fn start(core: &Arc<Core>) -> Result<Demo, String> {
    let bind = || TcpListener::bind(("127.0.0.1", 0));
    let qlab = bind().await.map_err(|e| format!("demo: {e}"))?;
    let eos = bind().await.map_err(|e| format!("demo: {e}"))?;
    let (qport, eport) = (qlab.local_addr().map_err(|e| e.to_string())?.port(), eos.local_addr().map_err(|e| e.to_string())?.port());

    let show = Arc::new(Mutex::new(Show::default()));
    let (qpush, _) = broadcast::channel::<OscMessage>(256);
    let (epush, _) = broadcast::channel::<OscMessage>(256);

    let tasks = vec![
        accept(qlab, show.clone(), qpush.clone(), Sim::Qlab),
        accept(eos, show.clone(), epush.clone(), Sim::Eos),
        crate::spawn(director(show.clone(), qpush, epush.clone())),
        crate::spawn(fades(show, epush)),
    ];

    for n in demo_notes() {
        let emit: Arc<dyn Emit> = core.emit.clone();
        core.notes.upsert(n, &emit);
    }
    let host = || "127.0.0.1".to_string();
    core.devices.add(DeviceKind::Qlab, host(), Some(qport), "Sound · QLab".into(), String::new())?;
    core.devices.add(DeviceKind::Eos, host(), Some(eport), "Lighting · Eos".into(), String::new())?;
    Ok(Demo { tasks })
}

#[derive(Clone, Copy)]
enum Sim {
    Qlab,
    Eos,
}

fn accept(listener: TcpListener, show: Arc<Mutex<Show>>, push: broadcast::Sender<OscMessage>, sim: Sim) -> JoinHandle<()> {
    crate::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            crate::spawn(connection(s, show.clone(), push.subscribe(), sim));
        }
    })
}

async fn connection(mut s: TcpStream, show: Arc<Mutex<Show>>, mut push: broadcast::Receiver<OscMessage>, sim: Sim) {
    let mut dec = SlipDecoder::default();
    let mut buf = [0u8; 8192];
    loop {
        let out: Vec<OscMessage> = tokio::select! {
            r = s.read(&mut buf) => match r {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let show = show.lock().unwrap();
                    let now = Instant::now();
                    dec.feed(&buf[..n]).iter().flat_map(|m| match sim {
                        Sim::Qlab => qlab_reply(m, &show, now),
                        Sim::Eos => eos_reply(m, &show, now),
                    }).collect()
                }
            },
            m = push.recv() => match m {
                Ok(m) => vec![m],
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            },
        };
        let bytes: Vec<u8> = out.iter().flat_map(slip_encode).collect();
        if !bytes.is_empty() && s.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

fn qlab_reply(m: &OscMessage, show: &Show, now: Instant) -> Vec<OscMessage> {
    let addr = m.addr.as_str();
    let ws = format!("/workspace/{WORKSPACE}");
    let data: Value = if addr == "/version" {
        json!("5.4.1")
    } else if addr == "/workspaces" {
        json!([{ "uniqueID": WORKSPACE, "displayName": SHOW, "version": "5.4.1", "hasPasscode": false }])
    } else if addr == "/thump" {
        json!("thump")
    } else if let Some(rest) = addr.strip_prefix(&ws) {
        match rest {
            "/connect" => json!("ok:control"),
            "/updates" => Value::Null,
            "/cueLists" => json!([{
                "uniqueID": LIST, "type": "Cue List", "number": "", "listName": "Main Cue List",
                "cues": (0..QLAB.len()).map(|i| json!({
                    "uniqueID": q_id(i), "type": QLAB[i].kind, "number": QLAB[i].number,
                    "listName": QLAB[i].name, "colorName": QLAB[i].color, "armed": true, "flagged": false,
                })).collect::<Vec<_>>(),
            }]),
            "/runningCues" | "/runningOrPausedCues" => json!(
                show.running
                    .iter()
                    .filter(|r| r.is_running(now))
                    .map(|r| json!({ "uniqueID": q_id(r.cue) }))
                    .collect::<Vec<_>>()
            ),
            r => {
                let Some(r) = r.strip_prefix("/cue_id/") else { return vec![] };
                let (id, key) = r.split_once('/').unwrap_or((r, ""));
                match key {
                    "valuesForKeys" => match (0..QLAB.len()).find(|&i| q_id(i) == id) {
                        Some(i) => {
                            let c = &QLAB[i];
                            json!({
                                "uniqueID": id, "number": c.number, "name": c.name, "displayName": c.name,
                                "listName": c.name, "type": c.kind, "colorName": c.color, "armed": true,
                                "flagged": false, "isBroken": false, "preWait": 0.0, "postWait": 0.0,
                                "duration": c.duration, "continueMode": 0, "notes": "",
                            })
                        }
                        None if id == LIST => json!({ "uniqueID": LIST, "type": "Cue List", "listName": "Main Cue List" }),
                        None => return vec![],
                    },
                    "playbackPositionID" | "playbackPositionId" | "playheadId" => {
                        json!(if show.playhead < QLAB.len() { q_id(show.playhead) } else { "none".into() })
                    }
                    "actionElapsed" => json!(show.elapsed(id, now).unwrap_or(0.0)),
                    _ => return vec![],
                }
            }
        }
    } else {
        return vec![];
    };
    let body = json!({ "workspace_id": WORKSPACE, "address": addr, "status": "ok", "data": data });
    vec![msg(format!("/reply{addr}"), vec![OscType::String(body.to_string())])]
}

fn s(v: &str) -> OscType {
    OscType::String(v.into())
}

fn eos_pending(show: &Show) -> OscMessage {
    match EOS.get(show.pending) {
        Some(c) => msg(format!("/eos/out/pending/cue/{EOS_LIST}/{}", c.number), vec![]),
        None => msg("/eos/out/pending/cue", vec![]),
    }
}

fn eos_active(show: &Show, now: Instant) -> OscMessage {
    match show.active_percent(now) {
        Some((i, pct)) => msg(format!("/eos/out/active/cue/{EOS_LIST}/{}", EOS[i].number), vec![OscType::Float(pct as f32)]),
        None => msg("/eos/out/active/cue", vec![]),
    }
}

fn eos_reply(m: &OscMessage, show: &Show, now: Instant) -> Vec<OscMessage> {
    let n = EOS.len() as i32;
    match m.addr.as_str() {
        "/eos/subscribe" => vec![msg("/eos/out/show/name", vec![s(SHOW)]), eos_pending(show), eos_active(show, now)],
        "/eos/ping" => vec![msg("/eos/out/ping", vec![])],
        "/eos/get/version" => vec![msg("/eos/out/get/version", vec![s("3.2.10")])],
        "/eos/get/cuelist/count" => vec![msg("/eos/out/get/cuelist/count", vec![OscType::Int(1)])],
        "/eos/get/cuelist/index/0" => {
            vec![msg(format!("/eos/out/get/cuelist/{EOS_LIST}/list/0/1"), vec![OscType::Int(0), s("demo-list-1"), s("Main")])]
        }
        a if a == format!("/eos/get/cue/{EOS_LIST}/count") => {
            vec![msg(format!("/eos/out/get/cue/{EOS_LIST}/count"), vec![OscType::Int(n)])]
        }
        a => {
            let Some(i) = a.strip_prefix(&format!("/eos/get/cue/{EOS_LIST}/index/")).and_then(|i| i.parse::<usize>().ok()) else {
                return vec![];
            };
            let Some(c) = EOS.get(i) else { return vec![] };
            let ms = OscType::Int((c.time * 1000.0) as i32);
            let none = OscType::Int(-1);
            // Argument positions as Eos sends them (see eos.rs).
            let mut args = vec![s(""); 29];
            args[0] = OscType::Int(i as i32);
            args[1] = s(&format!("demo-cue-{}", c.number));
            args[2] = s(c.label);
            for t in [3, 5, 7, 9, 11] {
                args[t] = ms.clone();
            }
            for t in [4, 6, 8, 10, 12] {
                args[t] = OscType::Int(0);
            }
            args[20] = none.clone();
            args[21] = none;
            args[26] = OscType::Int(0);
            args[28] = s(c.scene);
            vec![msg(format!("/eos/out/get/cue/{EOS_LIST}/{}/0/list/{i}/{n}", c.number), args)]
        }
    }
}

/// The stage manager: calls the GOs in [`SCRIPT`], then starts over.
async fn director(show: Arc<Mutex<Show>>, qpush: broadcast::Sender<OscMessage>, epush: broadcast::Sender<OscMessage>) {
    let playhead = |s: &Show| {
        let id = if s.playhead < QLAB.len() { q_id(s.playhead) } else { "none".into() };
        msg(format!("/update/workspace/{WORKSPACE}/cueList/{LIST}/playbackPosition"), vec![OscType::String(id)])
    };
    loop {
        {
            let mut s = show.lock().unwrap();
            *s = Show::default();
            let _ = qpush.send(playhead(&s));
            let _ = epush.send(eos_pending(&s));
            let _ = epush.send(eos_active(&s, Instant::now()));
        }
        for &(wait, go_q, go_e) in SCRIPT {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let now = Instant::now();
            let mut s = show.lock().unwrap();
            s.prune(now);
            if go_q && s.playhead < QLAB.len() {
                let i = s.playhead;
                let c = &QLAB[i];
                if !c.stops.is_empty() {
                    let fade_end = now + Duration::from_secs_f64(c.duration);
                    for r in s.running.iter_mut().filter(|r| QLAB[r.cue].number == c.stops) {
                        r.stop_at = Some(fade_end);
                    }
                }
                if c.duration > 0.0 {
                    s.running.push(Running { cue: i, started: now, stop_at: None });
                }
                s.playhead += 1;
                let _ = qpush.send(playhead(&s));
                let _ = qpush.send(msg(format!("/update/workspace/{WORKSPACE}/dashboard"), vec![]));
            }
            if go_e && s.pending < EOS.len() {
                let i = s.pending;
                let _ = epush.send(msg(format!("/eos/out/event/cue/{EOS_LIST}/{}/fire", EOS[i].number), vec![]));
                s.active = Some((i, now));
                s.pending += 1;
                let _ = epush.send(eos_active(&s, now));
                let _ = epush.send(eos_pending(&s));
            }
        }
        tokio::time::sleep(RESTART_AFTER).await;
    }
}

/// Eos reports a fading cue's progress; send it while a fade runs.
async fn fades(show: Arc<Mutex<Show>>, epush: broadcast::Sender<OscMessage>) {
    let mut last = None;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tick.tick().await;
        let s = show.lock().unwrap();
        let now = Instant::now();
        let cur = s.active_percent(now).map(|(i, p)| (i, p.round() as i64));
        if cur != last {
            last = cur;
            let _ = epush.send(eos_active(&s, now));
        }
    }
}

fn note(scope: &str, cue_id: String, number: &str, name: &str, title: &str, body: &str, at: Option<f64>) -> Note {
    Note {
        id: String::new(),
        scope: scope.into(),
        scope_name: SHOW.into(),
        cue_id,
        cue_number: number.into(),
        cue_name: name.into(),
        trigger: Trigger::Go,
        title: title.into(),
        body: body.into(),
        at,
        updated_at: 0,
    }
}

fn demo_notes() -> Vec<Note> {
    let qn = |num: &str, title: &str, body: &str, at: Option<f64>| {
        let i = QLAB.iter().position(|c| c.number == num).expect("demo cue");
        note(WORKSPACE, q_id(i), num, QLAB[i].name, title, body, at)
    };
    let eos_scope = format!("eos:{SHOW}");
    let en = |num: &str, title: &str, body: &str| {
        let c = EOS.iter().find(|c| c.number == num).expect("demo cue");
        note(&eos_scope, format!("{EOS_LIST}/{num}"), num, c.label, title, body, None)
    };
    vec![
        qn("2", "Preshow", "Crew in position by places. Headset check with the stage manager.", None),
        qn("4", "Storm sequence", "Fly rail: stand by to lower the sail flat.", None),
        qn("4", "Sail flat in", "Fly rail: lower the sail flat now, slowly, to the white spike.", Some(15.0)),
        qn("9", "Scene shift: beach", "SL: strike the rocks, set two beach chairs. SR: hand the parasol to Miranda.", None),
        qn("11", "Song", "A2: stand by to swap mic 3 if it drops.", None),
        qn("11", "Door effect", "SR: hold the door. Slam it on the next GO.", Some(25.0)),
        qn("14", "Bows", "Clear the deck. Curtain flies out on the GO.", None),
        en("3", "House out", "Ushers: close the house doors."),
        en("6", "Blackout shift", "Watch the glow tape on the SL stairs."),
        en("8", "Sunset", "Follow spot: pick up Prospero DSC."),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_calls_every_cue_once() {
        assert_eq!(SCRIPT.iter().filter(|s| s.1).count(), QLAB.len());
        assert_eq!(SCRIPT.iter().filter(|s| s.2).count(), EOS.len());
    }

    #[test]
    fn notes_point_at_demo_cues() {
        assert_eq!(demo_notes().len(), 10);
    }
}
