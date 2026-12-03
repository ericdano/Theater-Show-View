//! ETC Eos family over OSC/TCP (port 3037, SLIP framing; "OSC TCP" in Eos shell settings).
//!
//! On connect: subscribe, ask for version and every cue list → every cue in each list.
//! Eos then pushes `/eos/out/notify/cue/{list}/…` when cues change (we re-fetch
//! those cues), `/eos/out/active|pending/cue/{list}/{cue}` for playback, and
//! `/eos/out/event/cue/{list}/{cue}/fire` when a cue is fired.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscType};
use serde_json::{Value, json};

use crate::device::{CueEvent, CueIndex, DeviceConfig, Io, Protocol};
use crate::osc::{arg_f64, arg_text, msg};

#[derive(Debug, Clone, Default)]
struct Cue {
    list: String,
    number: String,
    label: String,
    /// Longest of up/down/focus/color/beam time, in ms.
    duration_ms: f64,
    follow_ms: f64,
    hang_ms: f64,
    mark: String,
    block: String,
    assert: String,
    scene: String,
    notes: String,
    parts: u32,
}

/// Sort cue numbers numerically ("2" < "10", "1.5" < "2").
fn cue_key(n: &str) -> (i64, String) {
    let v: f64 = n.parse().unwrap_or(f64::MAX / 4.0);
    ((v * 1000.0).round() as i64, n.to_string())
}

pub struct Eos {
    host: String,
    version: String,
    show: String,
    list_labels: BTreeMap<(i64, String), String>,
    /// list number → (sort key → cue)
    cues: HashMap<String, BTreeMap<(i64, String), Cue>>,
    active: Option<(String, String, f64)>,
    pending: Option<(String, String)>,
    ticks: u64,
    refetch: HashMap<String, Instant>,
}

impl Eos {
    pub fn new(cfg: &DeviceConfig) -> Self {
        Self {
            host: cfg.host.clone(),
            version: String::new(),
            show: String::new(),
            list_labels: BTreeMap::new(),
            cues: HashMap::new(),
            active: None,
            pending: None,
            ticks: 0,
            refetch: HashMap::new(),
        }
    }

    fn scope(&self) -> String {
        if self.show.is_empty() { format!("eos:{}", self.host) } else { format!("eos:{}", self.show) }
    }

    fn cue_id(list: &str, cue: &str) -> String {
        format!("{list}/{cue}")
    }

    fn handle(&mut self, p: &[&str], m: &OscMessage, io: &mut Io) {
        match p {
            ["show", "name"] => {
                let name = arg_text(m, 0).unwrap_or_default();
                if name != self.show {
                    self.show = name.clone();
                    io.default_name = Some(if name.is_empty() { "ETC Eos".into() } else { name });
                    io.structure_dirty = true;
                }
            }
            ["show", "cleared"] | ["show", "loaded"] => {
                self.cues.clear();
                self.list_labels.clear();
                io.send(msg("/eos/get/cuelist/count", vec![]));
                io.structure_dirty = true;
            }
            ["get", "version"] => self.version = arg_text(m, 0).unwrap_or_default(),
            ["get", "cuelist", "count"] => {
                let n = arg_f64(m, 0).unwrap_or(0.0) as usize;
                for i in 0..n {
                    io.send(msg(format!("/eos/get/cuelist/index/{i}"), vec![]));
                }
            }
            ["get", "cuelist", list, "list", _, _] => {
                let label = arg_text(m, 2).unwrap_or_default();
                self.list_labels.insert(cue_key(list), label);
                self.cues.entry(list.to_string()).or_default();
                io.send(msg(format!("/eos/get/cue/{list}/count"), vec![]));
                io.structure_dirty = true;
            }
            ["get", "cue", list, "count"] => {
                let n = arg_f64(m, 0).unwrap_or(0.0) as usize;
                for i in 0..n {
                    io.send(msg(format!("/eos/get/cue/{list}/index/{i}"), vec![]));
                }
            }
            ["get", "cue", list, cue, part, "list", _, _] => {
                if *part != "0" && !part.is_empty() {
                    // Parts are folded into their cue; count them only.
                    if let Some(c) = self.cues.get_mut(*list).and_then(|l| l.get_mut(&cue_key(cue))) {
                        c.parts = c.parts.max(part.parse().unwrap_or(0));
                    }
                    return;
                }
                let t = |i| arg_f64(m, i).unwrap_or(-1.0);
                let s = |i| arg_text(m, i).unwrap_or_default();
                let cue = Cue {
                    list: list.to_string(),
                    number: cue.to_string(),
                    label: s(2),
                    duration_ms: [t(3), t(5), t(7), t(9), t(11)].into_iter().fold(0.0, f64::max),
                    follow_ms: t(20),
                    hang_ms: t(21),
                    mark: s(16),
                    block: s(17),
                    assert: s(18),
                    parts: arg_f64(m, 26).unwrap_or(0.0) as u32,
                    notes: s(27),
                    scene: s(28),
                };
                self.cues.entry(list.to_string()).or_default().insert(cue_key(&cue.number), cue);
                self.list_labels.entry(cue_key(list)).or_default();
                io.structure_dirty = true;
            }
            // A bare reply for a cue means it no longer exists.
            ["get", "cue", list, cue] if m.args.is_empty() => {
                if let Some(l) = self.cues.get_mut(*list) {
                    l.remove(&cue_key(cue));
                    io.structure_dirty = true;
                }
            }
            ["notify", "cue", list, ..] => {
                // args: [index, cue numbers…]; refetch those cues shortly (batches edits).
                let numbers: Vec<String> = (1..m.args.len()).filter_map(|i| arg_text(m, i)).collect();
                if numbers.is_empty() {
                    self.refetch.insert(list.to_string(), Instant::now() + Duration::from_millis(300));
                }
                for n in numbers {
                    io.send(msg(format!("/eos/get/cue/{list}/{n}"), vec![]));
                }
            }
            ["notify", "cuelist", ..] => {
                io.send(msg("/eos/get/cuelist/count", vec![]));
            }
            ["active", "cue", list, cue] => {
                let pct = arg_f64(m, 0).unwrap_or(0.0);
                self.active = Some((list.to_string(), cue.to_string(), pct));
                io.live_dirty = true;
            }
            ["active", "cue"] if m.args.is_empty() => {
                self.active = None;
                io.live_dirty = true;
            }
            ["pending", "cue", list, cue] => {
                let p = Some((list.to_string(), cue.to_string()));
                if self.pending != p {
                    self.pending = p;
                    io.cue_events.push(CueEvent::Standby {
                        scope: self.scope(),
                        cue_id: Some(Self::cue_id(list, cue)),
                    });
                    io.live_dirty = true;
                }
            }
            ["pending", "cue"] if m.args.is_empty() => {
                if self.pending.take().is_some() {
                    io.cue_events.push(CueEvent::Standby { scope: self.scope(), cue_id: None });
                    io.live_dirty = true;
                }
            }
            ["event", "cue", list, cue, "fire"] => {
                io.cue_events.push(CueEvent::Fired { scope: self.scope(), cue_id: Self::cue_id(list, cue) });
                self.active = Some((list.to_string(), cue.to_string(), 0.0));
                io.live_dirty = true;
            }
            _ => {}
        }
    }
}

impl Protocol for Eos {
    fn on_connected(&mut self, io: &mut Io) {
        self.ticks = 0;
        io.send(msg("/eos/subscribe", vec![OscType::Int(1)]));
        io.send(msg("/eos/get/version", vec![]));
        io.send(msg("/eos/get/cuelist/count", vec![]));
    }

    fn on_disconnected(&mut self, io: &mut Io) {
        self.active = None;
        io.live_dirty = true;
    }

    fn on_message(&mut self, m: OscMessage, io: &mut Io) {
        let Some(rest) = m.addr.strip_prefix("/eos/out/") else { return };
        let parts: Vec<&str> = rest.split('/').collect();
        let parts = parts.clone();
        self.handle(&parts, &m, io);
    }

    fn on_tick(&mut self, now: Instant, io: &mut Io) {
        self.ticks += 1;
        if self.ticks.is_multiple_of(20) {
            io.send(msg("/eos/ping", vec![]));
        }
        let due: Vec<String> = self.refetch.iter().filter(|(_, t)| now >= **t).map(|(l, _)| l.clone()).collect();
        for list in due {
            self.refetch.remove(&list);
            io.send(msg(format!("/eos/get/cue/{list}/count"), vec![]));
        }
    }

    fn heartbeat_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }

    fn structure(&self) -> Value {
        let lists: Vec<Value> = self
            .list_labels
            .iter()
            .map(|((_, list), label)| {
                let cues: Vec<Value> = self
                    .cues
                    .get(list)
                    .map(|l| {
                        l.values()
                            .map(|c| {
                                json!({
                                    "id": Self::cue_id(&c.list, &c.number), "number": c.number,
                                    "name": c.label, "duration": c.duration_ms / 1000.0,
                                    "follow": c.follow_ms / 1000.0, "hang": c.hang_ms / 1000.0,
                                    "mark": c.mark, "block": c.block, "assert": c.assert,
                                    "scene": c.scene, "notes": c.notes, "parts": c.parts, "depth": 0,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                json!({ "id": list, "name": if label.is_empty() { format!("Cue List {list}") } else { label.clone() }, "cues": cues })
            })
            .collect();
        json!({
            "kind": "eos", "version": self.version, "show": self.show,
            "scope": self.scope(), "lists": lists,
        })
    }

    fn live(&self) -> Value {
        json!({
            "active": self.active.as_ref().map(|(l, c, p)| json!({ "id": Self::cue_id(l, c), "percent": p })),
            "pending": self.pending.as_ref().map(|(l, c)| Self::cue_id(l, c)),
        })
    }
}

impl CueIndex for Eos {
    fn owns(&self, scope: &str) -> bool {
        scope == self.scope()
    }

    fn locate(&self, scope: &str, cue_id: &str) -> Option<(String, usize)> {
        if scope != self.scope() {
            return None;
        }
        let (list, cue) = cue_id.split_once('/')?;
        let pos = self.cues.get(list)?.keys().position(|k| k == &cue_key(cue))?;
        Some((list.to_string(), pos))
    }

    fn standby(&self, scope: &str) -> Vec<String> {
        if scope != self.scope() {
            return vec![];
        }
        self.pending.iter().map(|(l, c)| Self::cue_id(l, c)).collect()
    }

    fn describe(&self, scope: &str, cue_id: &str) -> Option<(String, String)> {
        if scope != self.scope() {
            return None;
        }
        let (list, cue) = cue_id.split_once('/')?;
        let c = self.cues.get(list)?.get(&cue_key(cue))?;
        Some((format!("{list}/{cue}"), c.label.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosc::OscType::{Int, String as Str};

    fn eos() -> Eos {
        Eos::new(&DeviceConfig {
            id: "e".into(),
            kind: crate::device::DeviceKind::Eos,
            name: String::new(),
            host: "10.101.100.101".into(),
            port: 3037,
            fields: HashMap::new(),
            enabled: true,
            group: String::new(),
        })
    }

    fn cue_msg(list: &str, cue: &str, label: &str) -> OscMessage {
        let mut args = vec![Int(0), Str(format!("uid{cue}")), Str(label.into())];
        args.extend([Int(3000), Int(0), Int(5000), Int(0)]);
        args.resize(29, Str(String::new()));
        args[26] = Int(1);
        args[27] = Str("check fog".into());
        msg(format!("/eos/out/get/cue/{list}/{cue}/0/list/0/1"), args)
    }

    #[test]
    fn loads_and_sorts_cues_numerically() {
        let mut e = eos();
        let mut io = Io::default();
        e.on_message(msg("/eos/out/show/name", vec![Str("Hamlet".into())]), &mut io);
        assert_eq!(io.default_name.as_deref(), Some("Hamlet"));
        for c in ["10", "2", "1.5"] {
            e.on_message(cue_msg("1", c, "x"), &mut io);
        }
        let s = e.structure();
        let nums: Vec<&str> = s["lists"][0]["cues"].as_array().unwrap().iter().map(|c| c["number"].as_str().unwrap()).collect();
        assert_eq!(nums, ["1.5", "2", "10"]);
        assert_eq!(s["lists"][0]["cues"][0]["duration"], 5.0);
        assert_eq!(s["lists"][0]["cues"][0]["notes"], "check fog");
        assert_eq!(e.locate("eos:Hamlet", "1/10"), Some(("1".into(), 2)));
    }

    #[test]
    fn fire_and_pending_events() {
        let mut e = eos();
        let mut io = Io::default();
        e.on_message(msg("/eos/out/event/cue/1/5/fire", vec![]), &mut io);
        e.on_message(msg("/eos/out/pending/cue/1/6", vec![]), &mut io);
        assert_eq!(
            io.cue_events,
            vec![
                CueEvent::Fired { scope: "eos:10.101.100.101".into(), cue_id: "1/5".into() },
                CueEvent::Standby { scope: "eos:10.101.100.101".into(), cue_id: Some("1/6".into()) },
            ]
        );
    }

    #[test]
    fn deleted_cue_is_removed() {
        let mut e = eos();
        let mut io = Io::default();
        e.on_message(cue_msg("1", "4", "x"), &mut io);
        e.on_message(msg("/eos/out/get/cue/1/4", vec![]), &mut io);
        assert!(e.structure()["lists"][0]["cues"].as_array().unwrap().is_empty());
    }
}
