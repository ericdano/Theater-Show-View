//! QLab 4 & 5 over OSC/TCP (port 53000, SLIP framing).
//!
//! Flow on every (re)connection:
//! `/version`, `/workspaces` → for each workspace `/workspace/{id}/connect {passcode}`
//! → on success `updates 1` + `cueLists` + playhead query → `valuesForKeys` per cue (throttled).
//! While connected we poll running cues (to detect GOs and show elapsed times),
//! send `/thump` as a heartbeat, and re-list workspaces to catch newly opened ones.
//!
//! All requests use the `/workspace/{id}/…` form so replies carry the workspace
//! in their address on both QLab 4 and 5 (the old plugin misread QLab 5 replies).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscType};
use serde_json::{Value, json};

use crate::device::{CueEvent, CueIndex, DeviceConfig, Io, Protocol, TICK};
use crate::osc::{arg_str, msg};

const VALUE_KEYS: &str = r#"["uniqueID","number","name","displayName","listName","type","colorName","armed","flagged","isBroken","preWait","postWait","duration","continueMode","notes"]"#;
/// valuesForKeys requests sent per tick, so a 2000-cue show loads smoothly.
const VALUES_PER_TICK: usize = 100;
const MAX_ELAPSED_POLLS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Permission {
    Connecting,
    Ok,
    BadPass,
    Denied,
}

impl Permission {
    fn as_str(self) -> &'static str {
        match self {
            Permission::Connecting => "connecting",
            Permission::Ok => "ok",
            Permission::BadPass => "badpass",
            Permission::Denied => "denied",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Cue {
    id: String,
    number: String,
    name: String,
    kind: String,
    color: String,
    armed: bool,
    flagged: bool,
    broken: bool,
    parent: Option<String>,
    list_id: String,
    children: Vec<String>,
    pre_wait: f64,
    post_wait: f64,
    duration: f64,
    continue_mode: i64,
    notes: String,
}

impl Cue {
    fn is_container(&self) -> bool {
        matches!(self.kind.as_str(), "Group" | "Cue List" | "Cart")
    }
}

#[derive(Debug)]
struct Workspace {
    id: String,
    name: String,
    version: String,
    has_passcode: bool,
    permission: Permission,
    lists: Vec<String>,
    cues: HashMap<String, Cue>,
    playheads: HashMap<String, Option<String>>,
    running: HashSet<String>,
    paused: HashSet<String>,
    elapsed: HashMap<String, f64>,
    values_queue: VecDeque<String>,
    queued: HashSet<String>,
    refetch_lists_at: Option<Instant>,
    recently_fired: HashMap<String, Instant>,
    /// Access QLab granted on connect: "view", "edit", "control" (QLab 5), or "" (QLab 4).
    access: String,
    /// Whether QLab pushes `/update` messages to us. QLab 5 refuses updates to
    /// view-only connections (no passcode); then we poll instead.
    pushes_updates: Option<bool>,
    /// Next cue to re-read in the rolling refresh used while polling.
    refresh_cursor: usize,
}

impl Workspace {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            name: String::new(),
            version: String::new(),
            has_passcode: false,
            permission: Permission::Connecting,
            lists: Vec::new(),
            cues: HashMap::new(),
            playheads: HashMap::new(),
            running: HashSet::new(),
            paused: HashSet::new(),
            elapsed: HashMap::new(),
            values_queue: VecDeque::new(),
            queued: HashSet::new(),
            refetch_lists_at: None,
            recently_fired: HashMap::new(),
            access: String::new(),
            pushes_updates: None,
            refresh_cursor: 0,
        }
    }

    fn all_cue_ids(&self) -> Vec<String> {
        fn walk(ws: &Workspace, ids: &[String], out: &mut Vec<String>) {
            for id in ids {
                out.push(id.clone());
                if let Some(c) = ws.cues.get(id) {
                    walk(ws, &c.children, out);
                }
            }
        }
        let mut out = Vec::new();
        for l in &self.lists {
            if let Some(c) = self.cues.get(l) {
                walk(self, &c.children, &mut out);
            }
        }
        out
    }

    fn queue_values(&mut self, id: &str) {
        if self.queued.insert(id.to_string()) {
            self.values_queue.push_back(id.to_string());
        }
    }

    fn schedule_refetch(&mut self) {
        let due = Instant::now() + Duration::from_millis(200);
        self.refetch_lists_at.get_or_insert(due);
    }

    /// Top-level ancestor of a cue (the cue directly inside its cue list).
    fn top_level(&self, cue_id: &str) -> Option<&Cue> {
        let mut cue = self.cues.get(cue_id)?;
        for _ in 0..64 {
            match &cue.parent {
                Some(p) if p != &cue.list_id => cue = self.cues.get(p)?,
                _ => return Some(cue),
            }
        }
        None
    }

    fn flatten_rows(&self, ids: &[String], depth: usize, rows: &mut Vec<Value>) {
        for id in ids {
            let Some(c) = self.cues.get(id) else { continue };
            rows.push(json!({
                "id": c.id, "number": c.number, "name": c.name, "type": c.kind,
                "color": c.color, "armed": c.armed, "flagged": c.flagged, "broken": c.broken,
                "depth": depth, "preWait": c.pre_wait, "postWait": c.post_wait,
                "duration": c.duration, "continueMode": c.continue_mode, "notes": c.notes,
                "isGroup": c.is_container(),
            }));
            if c.kind == "Group" {
                self.flatten_rows(&c.children, depth + 1, rows);
            }
        }
    }
}

pub struct Qlab {
    passcode: String,
    app_version: String,
    workspaces: Vec<Workspace>,
    ticks: u64,
}

impl Qlab {
    pub fn new(cfg: &DeviceConfig) -> Self {
        Self {
            passcode: cfg.fields.get("passcode").cloned().unwrap_or_default(),
            app_version: String::new(),
            workspaces: Vec::new(),
            ticks: 0,
        }
    }

    fn ws(&mut self, id: &str) -> Option<&mut Workspace> {
        self.workspaces.iter_mut().find(|w| w.id == id)
    }

    fn ws_ref(&self, id: &str) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    fn connect_msg(&self, ws: &str) -> OscMessage {
        let args = if self.passcode.is_empty() { vec![] } else { vec![OscType::String(self.passcode.clone())] };
        msg(format!("/workspace/{ws}/connect"), args)
    }

    fn request_playheads(ws: &Workspace, io: &mut Io) {
        // QLab 5 spells it `playbackPositionID`; QLab 4 `playbackPositionId`
        // (QLab 5 still answers the old forms but marks them deprecated).
        let key = if ws.version.starts_with('4') { "playbackPositionId" } else { "playbackPositionID" };
        for list in &ws.lists {
            io.send(msg(format!("/workspace/{}/cue_id/{list}/{key}", ws.id), vec![]));
        }
    }

    fn handle_reply(&mut self, path: &str, body: Value, io: &mut Io) {
        let status = body.get("status").and_then(Value::as_str).unwrap_or("ok");
        let data = body.get("data").cloned().unwrap_or(Value::Null);
        let (ws_id, rest) = split_workspace(path, body.get("workspace_id").and_then(Value::as_str));

        if status == "denied" {
            // A refused command is not a refused connection: without a passcode
            // QLab 5 grants view access and refuses only some commands (notably
            // `/updates`). Only a refused `/connect` means a passcode is needed.
            let Some(ws) = ws_id.as_deref().and_then(|id| self.ws(id)) else { return };
            match rest.as_str() {
                "/connect" if ws.permission != Permission::BadPass => {
                    ws.permission = Permission::Denied;
                    io.structure_dirty = true;
                }
                "/updates" => {
                    log::info!("QLab workspace {} refuses live updates (view-only access); polling instead", ws.name);
                    ws.pushes_updates = Some(false);
                    io.structure_dirty = true;
                }
                other => log::debug!("QLab refused {other}"),
            }
            return;
        }
        if status == "error" {
            log::debug!("QLab error reply for {path}");
            return;
        }

        match (ws_id, rest.as_str()) {
            (_, "/version") => {
                if let Some(v) = data.as_str() {
                    self.app_version = v.to_string();
                }
            }
            // Some QLab versions tag this reply with a workspace id; it is app-wide either way.
            (_, "/workspaces") => self.on_workspaces(&data, io),
            (Some(ws), "/connect") => {
                let reply = data.as_str().unwrap_or("");
                let ok = reply.starts_with("ok");
                if let Some(w) = self.ws(&ws) {
                    w.permission = if ok { Permission::Ok } else { Permission::BadPass };
                    w.access = reply.strip_prefix("ok:").unwrap_or("").to_string();
                    w.pushes_updates = None;
                    io.structure_dirty = true;
                }
                if ok {
                    io.send(msg(format!("/workspace/{ws}/updates"), vec![OscType::Int(1)]));
                    io.send(msg(format!("/workspace/{ws}/cueLists"), vec![]));
                }
            }
            (Some(ws), "/updates") => {
                if let Some(w) = self.ws(&ws) {
                    w.pushes_updates = Some(true);
                    io.structure_dirty = true;
                }
            }
            (Some(ws), "/cueLists") => self.on_cue_lists(&ws, &data, io),
            (Some(ws), "/runningCues") => self.on_running(&ws, &data, false, io),
            (Some(ws), "/runningOrPausedCues") => self.on_running(&ws, &data, true, io),
            (Some(ws), r) if r.starts_with("/cue_id/") => {
                let mut parts = r["/cue_id/".len()..].splitn(2, '/');
                let cue = parts.next().unwrap_or_default().to_string();
                let key = parts.next().unwrap_or_default();
                self.on_cue_reply(&ws, &cue, key, &data, io);
            }
            _ => {}
        }
    }

    fn on_workspaces(&mut self, data: &Value, io: &mut Io) {
        let Some(list) = data.as_array() else { return };
        let mut seen = Vec::new();
        for w in list {
            let Some(id) = w.get("uniqueID").and_then(Value::as_str) else { continue };
            seen.push(id.to_string());
            let is_new = self.ws_ref(id).is_none();
            if is_new {
                self.workspaces.push(Workspace::new(id));
            }
            let ws = self.ws(id).unwrap();
            ws.name = w.get("displayName").and_then(Value::as_str).unwrap_or("Untitled").to_string();
            ws.version = w.get("version").and_then(Value::as_str).unwrap_or_default().to_string();
            ws.has_passcode = w.get("hasPasscode").and_then(Value::as_bool).unwrap_or(false);
            if is_new || ws.permission != Permission::Ok {
                let m = self.connect_msg(id);
                io.send(m);
            }
            io.structure_dirty = true;
        }
        let before = self.workspaces.len();
        self.workspaces.retain(|w| seen.contains(&w.id));
        if self.workspaces.len() != before {
            io.structure_dirty = true;
        }
        if let Some(first) = self.workspaces.first() {
            let name = if self.workspaces.len() == 1 { first.name.clone() } else { "QLab".into() };
            io.default_name = Some(name);
        }
    }

    fn on_cue_lists(&mut self, ws_id: &str, data: &Value, io: &mut Io) {
        let Some(ws) = self.ws(ws_id) else { return };
        let Some(lists) = data.as_array() else { return };
        let mut seen = HashSet::new();
        let mut new_lists = Vec::new();
        for list in lists {
            if let Some(id) = ingest_cue(ws, list, None, None, &mut seen) {
                new_lists.push(id);
            }
        }
        ws.lists = new_lists;
        ws.cues.retain(|id, _| seen.contains(id));
        ws.playheads.retain(|id, _| seen.contains(id));
        Self::request_playheads(ws, io);
        io.structure_dirty = true;
    }

    fn on_cue_reply(&mut self, ws_id: &str, cue_id: &str, key: &str, data: &Value, io: &mut Io) {
        let Some(ws) = self.ws(ws_id) else { return };
        match key {
            "valuesForKeys" => {
                if let Some(c) = ws.cues.get_mut(cue_id) {
                    apply_values(c, data);
                    io.structure_dirty = true;
                }
            }
            "actionElapsed" => {
                if let Some(v) = data.as_f64() {
                    let before = ws.elapsed.insert(cue_id.to_string(), v);
                    if before != Some(v) {
                        io.cue_events.push(CueEvent::Progress { scope: ws.id.clone(), cue_id: cue_id.to_string(), before, after: v });
                    }
                    io.live_dirty = true;
                }
            }
            "playheadId" | "playbackPositionId" | "playbackPositionID" => {
                let pos = data.as_str().filter(|s| !s.is_empty() && *s != "none").map(str::to_string);
                set_playhead(ws, cue_id, pos, io);
            }
            _ => {}
        }
    }

    fn on_running(&mut self, ws_id: &str, data: &Value, or_paused: bool, io: &mut Io) {
        let Some(ws) = self.ws(ws_id) else { return };
        let ids: HashSet<String> = data
            .as_array()
            .map(|a| a.iter().filter_map(|c| c.get("uniqueID")?.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if or_paused {
            let paused: HashSet<String> = ids.difference(&ws.running).cloned().collect();
            if paused != ws.paused {
                ws.paused = paused;
                io.live_dirty = true;
            }
            return;
        }
        if ids == ws.running {
            return;
        }
        let now = Instant::now();
        let started: Vec<String> = ids.difference(&ws.running).cloned().collect();
        for id in &started {
            // A cue that was paused and resumes is not a new GO.
            if ws.paused.remove(id) {
                continue;
            }
            fire(ws, id, now, io);
        }
        ws.elapsed.retain(|id, _| ids.contains(id));
        ws.running = ids;
        io.live_dirty = true;
    }

    fn handle_update(&mut self, m: &OscMessage, io: &mut Io) {
        // /update/workspace/{ws}[/rest]
        let path = &m.addr["/update".len()..];
        let (Some(ws_id), rest) = split_workspace(path, None) else { return };
        if rest == "/disconnect" {
            self.workspaces.retain(|w| w.id != ws_id);
            io.structure_dirty = true;
            io.send(msg("/workspaces", vec![]));
            return;
        }
        let Some(ws) = self.ws(&ws_id) else {
            io.send(msg("/workspaces", vec![]));
            return;
        };
        if rest.is_empty() {
            ws.schedule_refetch();
        } else if let Some(cue) = rest.strip_prefix("/cue_id/") {
            let cue = cue.split('/').next().unwrap_or_default().to_string();
            match ws.cues.get(&cue) {
                Some(c) if !c.is_container() => ws.queue_values(&cue),
                // New cue, or a list/group changed: its children may have changed.
                _ => {
                    ws.queue_values(&cue);
                    ws.schedule_refetch();
                }
            }
        } else if let Some(r) = rest.strip_prefix("/cueList/") {
            let mut parts = r.split('/');
            let list = parts.next().unwrap_or_default().to_string();
            if parts.next() == Some("playbackPosition") {
                let pos = arg_str(m, 0).filter(|s| !s.is_empty() && *s != "none").map(str::to_string);
                set_playhead(ws, &list, pos, io);
            }
        } else if rest == "/dashboard" {
            io.send(msg(format!("/workspace/{ws_id}/runningCues"), vec![]));
            io.send(msg(format!("/workspace/{ws_id}/runningOrPausedCues"), vec![]));
        }
    }
}

/// Split "/workspace/{id}/rest" into (Some(id), "/rest"). Falls back to `json_ws`.
fn split_workspace(path: &str, json_ws: Option<&str>) -> (Option<String>, String) {
    if let Some(r) = path.strip_prefix("/workspace/") {
        let (id, rest) = r.split_once('/').map(|(a, b)| (a, format!("/{b}"))).unwrap_or((r, String::new()));
        return (Some(id.to_string()), rest);
    }
    (json_ws.map(str::to_string), path.to_string())
}

fn fire(ws: &mut Workspace, id: &str, now: Instant, io: &mut Io) {
    ws.recently_fired.retain(|_, t| now.duration_since(*t) < Duration::from_secs(2));
    if ws.recently_fired.contains_key(id) {
        return;
    }
    ws.recently_fired.insert(id.to_string(), now);
    io.cue_events.push(CueEvent::Fired { scope: ws.id.clone(), cue_id: id.to_string() });
}

fn set_playhead(ws: &mut Workspace, list: &str, pos: Option<String>, io: &mut Io) {
    let prev = ws.playheads.get(list).cloned().flatten();
    if prev == pos && ws.playheads.contains_key(list) {
        return;
    }
    // GO on a zero-length cue (e.g. a Memo) never shows up as running, but the
    // playhead steps from it to the next cue. Treat that step as a GO.
    if let (Some(p), Some(n)) = (&prev, &pos)
        && let Some(l) = ws.cues.get(list)
            && let Some(i) = l.children.iter().position(|c| c == p)
                && l.children.get(i + 1) == Some(n) {
                    let p = p.clone();
                    fire(ws, &p, Instant::now(), io);
                }
    ws.playheads.insert(list.to_string(), pos.clone());
    io.cue_events.push(CueEvent::Standby { scope: ws.id.clone(), cue_id: pos });
    io.live_dirty = true;
}

/// Insert a cue (and its children) from a `cueLists` reply. Returns its id.
fn ingest_cue(
    ws: &mut Workspace,
    v: &Value,
    parent: Option<&str>,
    list_id: Option<&str>,
    seen: &mut HashSet<String>,
) -> Option<String> {
    let id = v.get("uniqueID")?.as_str()?.to_string();
    let kind = v.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
    let list = list_id.map(str::to_string).unwrap_or_else(|| id.clone());
    let is_new = !ws.cues.contains_key(&id);
    let mut children = Vec::new();
    if let Some(kids) = v.get("cues").and_then(Value::as_array) {
        for k in kids {
            if let Some(cid) = ingest_cue(ws, k, Some(&id), Some(&list), seen) {
                children.push(cid);
            }
        }
    }
    let c = ws.cues.entry(id.clone()).or_default();
    c.id = id.clone();
    c.kind = kind;
    c.parent = parent.map(str::to_string);
    c.list_id = list;
    c.children = children;
    if let Some(n) = v.get("number").and_then(Value::as_str) {
        c.number = n.to_string();
    }
    let name = v.get("listName").or(v.get("name")).and_then(Value::as_str).unwrap_or_default();
    if !name.is_empty() || c.name.is_empty() {
        c.name = name.to_string();
    }
    if let Some(s) = v.get("colorName").and_then(Value::as_str) {
        c.color = s.to_string();
    }
    if let Some(b) = v.get("armed").and_then(Value::as_bool) {
        c.armed = b;
    }
    if let Some(b) = v.get("flagged").and_then(Value::as_bool) {
        c.flagged = b;
    }
    seen.insert(id.clone());
    if is_new {
        ws.queue_values(&id);
    }
    Some(id)
}

fn apply_values(c: &mut Cue, d: &Value) {
    let s = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_string);
    let f = |k: &str| d.get(k).and_then(Value::as_f64);
    let b = |k: &str| d.get(k).and_then(Value::as_bool);
    if let Some(v) = s("number") {
        c.number = v;
    }
    if let Some(v) = s("displayName").filter(|v| !v.is_empty()).or_else(|| s("listName")).or_else(|| s("name")) {
        c.name = v;
    }
    if let Some(v) = s("type") {
        c.kind = v;
    }
    if let Some(v) = s("colorName") {
        c.color = v;
    }
    if let Some(v) = b("armed") {
        c.armed = v;
    }
    if let Some(v) = b("flagged") {
        c.flagged = v;
    }
    if let Some(v) = b("isBroken") {
        c.broken = v;
    }
    if let Some(v) = f("preWait") {
        c.pre_wait = v;
    }
    if let Some(v) = f("postWait") {
        c.post_wait = v;
    }
    if let Some(v) = f("duration") {
        c.duration = v;
    }
    if let Some(v) = d.get("continueMode").and_then(Value::as_i64) {
        c.continue_mode = v;
    }
    if let Some(v) = s("notes") {
        c.notes = v;
    }
}

impl Protocol for Qlab {
    fn on_connected(&mut self, io: &mut Io) {
        self.ticks = 0;
        for ws in &mut self.workspaces {
            ws.permission = Permission::Connecting;
            ws.running.clear();
            ws.paused.clear();
            ws.elapsed.clear();
            ws.values_queue.clear();
            ws.queued.clear();
        }
        io.send(msg("/version", vec![]));
        io.send(msg("/workspaces", vec![]));
        io.structure_dirty = true;
    }

    fn on_disconnected(&mut self, io: &mut Io) {
        for ws in &mut self.workspaces {
            ws.running.clear();
            ws.paused.clear();
            ws.elapsed.clear();
        }
        io.live_dirty = true;
    }

    fn on_message(&mut self, m: OscMessage, io: &mut Io) {
        if let Some(path) = m.addr.strip_prefix("/reply") {
            let body = arg_str(&m, 0).and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
            // Prefer the address QLab echoes in the body: it is the exact address we sent.
            let sent = body.get("address").and_then(Value::as_str).map(str::to_string);
            let path = sent.unwrap_or_else(|| path.to_string());
            self.handle_reply(&path, body, io);
        } else if m.addr.starts_with("/update/") {
            self.handle_update(&m, io);
        }
    }

    fn on_tick(&mut self, now: Instant, io: &mut Io) {
        self.ticks += 1;
        let t = self.ticks;
        if t.is_multiple_of(10) {
            io.send(msg("/thump", vec![]));
        }
        if t.is_multiple_of(50) {
            io.send(msg("/workspaces", vec![]));
        }
        for ws in &mut self.workspaces {
            if ws.permission != Permission::Ok {
                continue;
            }
            if ws.refetch_lists_at.is_some_and(|due| now >= due) {
                ws.refetch_lists_at = None;
                io.send(msg(format!("/workspace/{}/cueLists", ws.id), vec![]));
            }
            for _ in 0..VALUES_PER_TICK {
                let Some(id) = ws.values_queue.pop_front() else { break };
                ws.queued.remove(&id);
                io.send(msg(
                    format!("/workspace/{}/cue_id/{id}/valuesForKeys", ws.id),
                    vec![OscType::String(VALUE_KEYS.into())],
                ));
            }
            // Poll running cues every 200 ms: drives GO detection and elapsed display.
            if t.is_multiple_of(2) {
                io.send(msg(format!("/workspace/{}/runningCues", ws.id), vec![]));
                io.send(msg(format!("/workspace/{}/runningOrPausedCues", ws.id), vec![]));
            }
            // Without pushed updates, poll for what updates would have told us.
            if ws.pushes_updates == Some(false) {
                if t.is_multiple_of(2) {
                    Self::request_playheads(ws, io);
                }
                if t.is_multiple_of(30) {
                    io.send(msg(format!("/workspace/{}/cueLists", ws.id), vec![]));
                }
                // Re-read cue details on a rolling cycle (~40 cues a second).
                if t.is_multiple_of(5) && ws.values_queue.is_empty() {
                    let ids = ws.all_cue_ids();
                    for _ in 0..20.min(ids.len()) {
                        let i = ws.refresh_cursor % ids.len();
                        ws.refresh_cursor = i + 1;
                        ws.queue_values(&ids[i]);
                    }
                }
            }
            for id in ws.running.iter().take(MAX_ELAPSED_POLLS) {
                io.send(msg(format!("/workspace/{}/cue_id/{id}/actionElapsed", ws.id), vec![]));
            }
        }
        let _ = TICK;
    }

    fn heartbeat_timeout(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn set_field(&mut self, key: &str, value: &str, io: &mut Io) {
        if key == "passcode" {
            self.passcode = value.to_string();
            let ids: Vec<String> = self.workspaces.iter().map(|w| w.id.clone()).collect();
            for id in ids {
                let m = self.connect_msg(&id);
                io.send(m);
            }
        }
    }

    fn structure(&self) -> Value {
        let workspaces: Vec<Value> = self
            .workspaces
            .iter()
            .map(|ws| {
                let lists: Vec<Value> = ws
                    .lists
                    .iter()
                    .filter_map(|lid| {
                        let l = ws.cues.get(lid)?;
                        let mut rows = Vec::new();
                        ws.flatten_rows(&l.children, 0, &mut rows);
                        Some(json!({ "id": l.id, "name": l.name, "type": l.kind, "cues": rows }))
                    })
                    .collect();
                json!({
                    "id": ws.id, "name": ws.name, "version": ws.version,
                    "permission": ws.permission.as_str(), "hasPasscode": ws.has_passcode,
                    "access": ws.access, "polling": ws.pushes_updates == Some(false),
                    "loading": ws.values_queue.len(), "lists": lists,
                })
            })
            .collect();
        json!({ "kind": "qlab", "version": self.app_version, "workspaces": workspaces })
    }

    fn live(&self) -> Value {
        let mut out = serde_json::Map::new();
        for ws in &self.workspaces {
            out.insert(
                ws.id.clone(),
                json!({
                    "playheads": ws.playheads,
                    "running": ws.running,
                    "paused": ws.paused,
                    "elapsed": ws.elapsed,
                }),
            );
        }
        json!({ "workspaces": out })
    }
}

impl CueIndex for Qlab {
    fn owns(&self, scope: &str) -> bool {
        self.ws_ref(scope).is_some()
    }

    fn locate(&self, scope: &str, cue_id: &str) -> Option<(String, usize)> {
        let ws = self.ws_ref(scope)?;
        let top = ws.top_level(cue_id)?;
        let list = ws.cues.get(&top.list_id)?;
        let pos = list.children.iter().position(|c| c == &top.id)?;
        Some((list.id.clone(), pos))
    }

    fn elapsed(&self, scope: &str, cue_id: &str) -> Option<f64> {
        let ws = self.ws_ref(scope)?;
        (ws.running.contains(cue_id) || ws.paused.contains(cue_id)).then(|| ws.elapsed.get(cue_id).copied()).flatten()
    }

    fn standby(&self, scope: &str) -> Vec<String> {
        self.ws_ref(scope)
            .map(|ws| ws.lists.iter().filter_map(|l| ws.playheads.get(l).cloned().flatten()).collect())
            .unwrap_or_default()
    }

    fn describe(&self, scope: &str, cue_id: &str) -> Option<(String, String)> {
        let c = self.ws_ref(scope)?.cues.get(cue_id)?;
        Some((c.number.clone(), c.name.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(addr: &str, body: Value) -> OscMessage {
        msg(format!("/reply{addr}"), vec![OscType::String(body.to_string())])
    }

    fn cfg() -> DeviceConfig {
        DeviceConfig {
            id: "d".into(),
            kind: crate::device::DeviceKind::Qlab,
            name: String::new(),
            host: "127.0.0.1".into(),
            port: 53000,
            fields: HashMap::from([("passcode".into(), "1234".into())]),
            enabled: true,
            group: String::new(),
        }
    }

    fn loaded() -> Qlab {
        let mut q = Qlab::new(&cfg());
        let mut io = Io::default();
        q.on_connected(&mut io);
        q.on_message(
            reply("/workspaces", json!({"status":"ok","data":[{"uniqueID":"W","displayName":"Show","version":"5.4.1","hasPasscode":true}]})),
            &mut io,
        );
        assert!(io.out.iter().any(|m| m.addr == "/workspace/W/connect" && m.args == vec![OscType::String("1234".into())]));
        q.on_message(reply("/workspace/W/connect", json!({"workspace_id":"W","status":"ok","data":"ok:control"})), &mut io);
        q.on_message(
            reply(
                "/workspace/W/cueLists",
                json!({"workspace_id":"W","status":"ok","data":[{"uniqueID":"L","type":"Cue List","listName":"Main","number":"","cues":[
                    {"uniqueID":"c1","type":"Memo","number":"1","listName":"Preset","cues":[]},
                    {"uniqueID":"g","type":"Group","number":"2","listName":"Grp","cues":[
                        {"uniqueID":"g1","type":"Audio","number":"2.1","listName":"Music"}]},
                    {"uniqueID":"c3","type":"Audio","number":"3","listName":"Thunder"}
                ]}]}),
            ),
            &mut io,
        );
        q
    }

    #[test]
    fn connects_and_builds_tree() {
        let q = loaded();
        let s = q.structure();
        let ws = &s["workspaces"][0];
        assert_eq!(ws["permission"], "ok");
        let rows = ws["lists"][0]["cues"].as_array().unwrap();
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["c1", "g", "g1", "c3"]);
        assert_eq!(rows[2]["depth"], 1);
        assert_eq!(q.locate("W", "g1"), Some(("L".into(), 1)));
        assert_eq!(q.locate("W", "c3"), Some(("L".into(), 2)));
    }

    #[test]
    fn bad_passcode_is_reported() {
        let mut q = Qlab::new(&cfg());
        let mut io = Io::default();
        q.on_message(reply("/workspaces", json!({"data":[{"uniqueID":"W","displayName":"S","version":"5.0"}]})), &mut io);
        q.on_message(reply("/workspace/W/connect", json!({"workspace_id":"W","data":"badpass"})), &mut io);
        assert_eq!(q.structure()["workspaces"][0]["permission"], "badpass");
    }

    #[test]
    fn view_only_access_polls_instead_of_asking_for_a_passcode() {
        let mut q = loaded();
        let mut io = Io::default();
        q.on_message(reply("/workspace/W/updates", json!({"workspace_id":"W","status":"denied"})), &mut io);
        let ws = &q.structure()["workspaces"][0];
        assert_eq!(ws["permission"], "ok");
        assert_eq!(ws["polling"], true);
        let mut io = Io::default();
        for _ in 0..30 {
            q.on_tick(Instant::now(), &mut io);
        }
        assert!(io.out.iter().any(|m| m.addr == "/workspace/W/cue_id/L/playbackPositionID"));
        assert!(io.out.iter().any(|m| m.addr == "/workspace/W/cueLists"));
        // A refused connect still means a passcode is needed.
        q.on_message(reply("/workspace/W/connect", json!({"workspace_id":"W","status":"denied"})), &mut io);
        assert_eq!(q.structure()["workspaces"][0]["permission"], "denied");
    }

    #[test]
    fn running_cue_fires_once_and_resume_is_not_a_go() {
        let mut q = loaded();
        let mut io = Io::default();
        q.on_message(reply("/workspace/W/runningCues", json!({"workspace_id":"W","data":[{"uniqueID":"c3"}]})), &mut io);
        assert_eq!(io.cue_events, vec![CueEvent::Fired { scope: "W".into(), cue_id: "c3".into() }]);
        io.cue_events.clear();
        // paused: drops out of running, present in runningOrPaused
        q.on_message(reply("/workspace/W/runningCues", json!({"workspace_id":"W","data":[]})), &mut io);
        q.on_message(reply("/workspace/W/runningOrPausedCues", json!({"workspace_id":"W","data":[{"uniqueID":"c3"}]})), &mut io);
        q.on_message(reply("/workspace/W/runningCues", json!({"workspace_id":"W","data":[{"uniqueID":"c3"}]})), &mut io);
        assert!(io.cue_events.is_empty());
    }

    #[test]
    fn playhead_step_counts_as_go_for_memo_cues() {
        let mut q = loaded();
        let mut io = Io::default();
        let ph = |c: &str| msg("/update/workspace/W/cueList/L/playbackPosition", vec![OscType::String(c.into())]);
        q.on_message(ph("c1"), &mut io);
        io.cue_events.clear();
        q.on_message(ph("g"), &mut io);
        assert_eq!(
            io.cue_events,
            vec![
                CueEvent::Fired { scope: "W".into(), cue_id: "c1".into() },
                CueEvent::Standby { scope: "W".into(), cue_id: Some("g".into()) },
            ]
        );
        // jumping (not a single step) is not a GO
        io.cue_events.clear();
        q.on_message(ph("c1"), &mut io);
        assert!(!io.cue_events.iter().any(|e| matches!(e, CueEvent::Fired { .. })));
    }

    #[test]
    fn qlab4_reply_without_workspace_prefix_uses_body() {
        let mut q = loaded();
        let mut io = Io::default();
        q.on_message(
            reply("/cue_id/c3/valuesForKeys", json!({"workspace_id":"W","address":"/workspace/W/cue_id/c3/valuesForKeys","data":{"duration":12.5,"notes":"Cue thunder"}})),
            &mut io,
        );
        let rows = q.structure()["workspaces"][0]["lists"][0]["cues"].clone();
        assert_eq!(rows[3]["duration"], 12.5);
        assert_eq!(rows[3]["notes"], "Cue thunder");
    }
}
