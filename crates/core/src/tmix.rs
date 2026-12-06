//! TheatreMix (theatremix.com) over OSC/UDP, port 32000.
//!
//! TheatreMix's OSC API is small: `/theatremix` returns the version and show
//! name, `/thump` is a heartbeat, and after `/subscribe` (renewed at half its
//! expiry) it sends `/cuefired {number} {text} [colour]` whenever a cue fires.
//! It does not report its cue list, the next cue, or which cue is current, so
//! Theater Show View shows the cues it has seen fire, most recent first, and the cue
//! that fired last. Cues are identified by number, so Stage Crew notes can be
//! attached to any cue number, seen or not.
//!
//! TheatreMix notifies at most five subscribers. A Theater Show View server uses one and
//! relays to every crew app.

use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rosc::{OscMessage, OscType};
use serde_json::{Value, json};

use crate::device::{CueEvent, CueIndex, DeviceConfig, Io, Protocol};
use crate::osc::{arg_f64, arg_text, msg};

const HEARTBEAT_EVERY: Duration = Duration::from_secs(2);
const SHOW_CHECK_EVERY: Duration = Duration::from_secs(15);
const RESUBSCRIBE_AFTER_FAIL: Duration = Duration::from_secs(10);
const HISTORY: usize = 100;
/// The only list: TheatreMix has one cue stack.
pub const LIST: &str = "cues";

#[derive(Debug, Clone, PartialEq)]
struct Fired {
    number: String,
    text: String,
    colour: String,
    /// Unix time in ms.
    at: u64,
}

/// Sort cue numbers numerically ("2" < "10", "1.5" < "2").
fn cue_key(n: &str) -> (i64, String) {
    let v: f64 = n.trim().parse().unwrap_or(f64::MAX / 4.0);
    ((v * 1000.0).round() as i64, n.to_string())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub struct TheatreMix {
    host: String,
    version: String,
    show: String,
    /// Cues seen firing this session, by cue number: latest text and colour.
    seen: BTreeMap<(i64, String), Fired>,
    history: Vec<Fired>,
    subscribed: bool,
    subscribe_failed: bool,
    next_subscribe: Option<Instant>,
    next_thump: Instant,
    next_show_check: Instant,
}

impl TheatreMix {
    pub fn new(cfg: &DeviceConfig) -> Self {
        let now = Instant::now();
        Self {
            host: cfg.host.clone(),
            version: String::new(),
            show: String::new(),
            seen: BTreeMap::new(),
            history: Vec::new(),
            subscribed: false,
            subscribe_failed: false,
            next_subscribe: None,
            next_thump: now,
            next_show_check: now,
        }
    }

    fn scope(&self) -> String {
        if self.show.is_empty() { format!("tmix:{}", self.host) } else { format!("tmix:{}", self.show) }
    }

    fn cue_json(f: &Fired) -> Value {
        json!({ "number": f.number, "text": f.text, "colour": f.colour, "at": f.at })
    }
}

impl Protocol for TheatreMix {
    fn on_connected(&mut self, io: &mut Io) {
        let now = Instant::now();
        self.subscribed = false;
        self.subscribe_failed = false;
        self.next_subscribe = None;
        self.next_thump = now + HEARTBEAT_EVERY;
        self.next_show_check = now + SHOW_CHECK_EVERY;
        io.send(msg("/theatremix", vec![]));
        io.send(msg("/subscribe", vec![]));
        io.send(msg("/thump", vec![]));
        io.live_dirty = true;
    }

    fn on_disconnected(&mut self, io: &mut Io) {
        self.subscribed = false;
        io.live_dirty = true;
    }

    fn on_message(&mut self, m: OscMessage, io: &mut Io) {
        let now = Instant::now();
        match m.addr.as_str() {
            "/theatremix" => {
                let version = arg_text(&m, 0).unwrap_or_default();
                let show = arg_text(&m, 1).unwrap_or_default();
                if show != self.show {
                    // A different show: what we saw fire belongs to the old one.
                    self.seen.clear();
                    self.history.clear();
                    self.show = show.clone();
                    io.default_name = Some(if show.is_empty() { "TheatreMix".into() } else { show });
                    io.live_dirty = true;
                }
                if version != self.version {
                    self.version = version;
                }
                io.structure_dirty = true;
            }
            "/subscribeok" => {
                let secs = arg_f64(&m, 0).unwrap_or(60.0).max(4.0);
                self.subscribed = true;
                self.subscribe_failed = false;
                self.next_subscribe = Some(now + Duration::from_secs_f64(secs / 2.0));
                io.live_dirty = true;
            }
            "/subscribefail" => {
                self.subscribed = false;
                self.subscribe_failed = true;
                self.next_subscribe = Some(now + RESUBSCRIBE_AFTER_FAIL);
                io.live_dirty = true;
            }
            "/cuefired" => {
                let Some(number) = arg_text(&m, 0).filter(|n| !n.trim().is_empty()) else { return };
                let fired = Fired {
                    number: number.trim().to_string(),
                    text: arg_text(&m, 1).unwrap_or_default(),
                    colour: arg_text(&m, 2).unwrap_or_default(),
                    at: now_ms(),
                };
                self.seen.insert(cue_key(&fired.number), fired.clone());
                self.history.insert(0, fired.clone());
                self.history.truncate(HISTORY);
                io.cue_events.push(CueEvent::Fired { scope: self.scope(), cue_id: fired.number });
                io.structure_dirty = true;
                io.live_dirty = true;
            }
            _ => {} // /thump, /ganglr, /recordoffsets: only keep the connection alive
        }
    }

    fn on_tick(&mut self, now: Instant, io: &mut Io) {
        if now >= self.next_thump {
            self.next_thump = now + HEARTBEAT_EVERY;
            io.send(msg("/thump", vec![]));
        }
        if now >= self.next_show_check {
            // Notices a different show being opened.
            self.next_show_check = now + SHOW_CHECK_EVERY;
            io.send(msg("/theatremix", vec![]));
        }
        if self.next_subscribe.is_some_and(|t| now >= t) {
            self.next_subscribe = None;
            io.send(msg("/subscribe", vec![]));
        }
    }

    fn heartbeat_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }

    fn structure(&self) -> Value {
        let cues: Vec<Value> = self
            .seen
            .values()
            .map(|f| json!({ "id": f.number, "number": f.number, "name": f.text, "color": f.colour, "depth": 0 }))
            .collect();
        json!({
            "kind": "theatremix", "version": self.version, "show": self.show, "scope": self.scope(),
            "lists": [{ "id": LIST, "name": "Cues seen this session", "cues": cues }],
        })
    }

    fn live(&self) -> Value {
        json!({
            "current": self.history.first().map(Self::cue_json),
            "history": self.history.iter().map(Self::cue_json).collect::<Vec<_>>(),
            "subscribed": self.subscribed,
            "subscribeFailed": self.subscribe_failed,
        })
    }
}

impl CueIndex for TheatreMix {
    fn owns(&self, scope: &str) -> bool {
        scope == self.scope()
    }

    /// Any numeric cue number has a place in the order, seen or not, so notes on
    /// cues that haven't fired yet still resolve correctly.
    fn locate(&self, scope: &str, cue_id: &str) -> Option<(String, usize)> {
        if scope != self.scope() {
            return None;
        }
        let (k, _) = cue_key(cue_id);
        (k >= 0 && cue_id.trim().parse::<f64>().is_ok()).then(|| (LIST.to_string(), k as usize))
    }

    /// TheatreMix doesn't report what's next.
    fn standby(&self, _scope: &str) -> Vec<String> {
        vec![]
    }

    fn describe(&self, scope: &str, cue_id: &str) -> Option<(String, String)> {
        if scope != self.scope() {
            return None;
        }
        let f = self.seen.get(&cue_key(cue_id))?;
        Some((f.number.clone(), f.text.clone()))
    }
}

/// Recognise a reply to `/theatremix`: (version, show).
pub fn hello_reply(m: &OscMessage) -> Option<(String, String)> {
    (m.addr == "/theatremix").then(|| (arg_text(m, 0).unwrap_or_default(), arg_text(m, 1).unwrap_or_default()))
}

/// The probe sent to find TheatreMix: asks for version and show name only.
pub fn hello() -> OscMessage {
    msg("/theatremix", Vec::<OscType>::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosc::OscType::{Int, String as Str};
    use std::collections::HashMap;

    fn tm() -> TheatreMix {
        TheatreMix::new(&DeviceConfig {
            id: "t".into(),
            kind: crate::device::DeviceKind::Theatremix,
            name: String::new(),
            host: "127.0.0.1".into(),
            port: 32000,
            fields: HashMap::new(),
            enabled: true,
            group: String::new(),
        })
    }

    fn m(addr: &str, args: Vec<OscType>) -> OscMessage {
        OscMessage { addr: addr.into(), args }
    }

    #[test]
    fn hello_subscribe_and_fire() {
        let mut t = tm();
        let mut io = Io::default();
        t.on_connected(&mut io);
        let sent: Vec<_> = io.out.iter().map(|m| m.addr.as_str()).collect();
        assert_eq!(sent, ["/theatremix", "/subscribe", "/thump"]);

        let mut io = Io::default();
        t.on_message(m("/theatremix", vec![Str("3.6".into()), Str("Into The Woods".into())]), &mut io);
        assert_eq!(io.default_name.as_deref(), Some("Into The Woods"));
        assert_eq!(t.scope(), "tmix:Into The Woods");

        t.on_message(m("/subscribeok", vec![Int(60)]), &mut io);
        assert!(t.subscribed);

        let mut io = Io::default();
        t.on_message(m("/cuefired", vec![Str("14".into()), Str("Witch enters".into()), Str("green".into())]), &mut io);
        assert_eq!(io.cue_events, vec![CueEvent::Fired { scope: "tmix:Into The Woods".into(), cue_id: "14".into() }]);
        assert_eq!(t.live()["current"]["text"], "Witch enters");
        assert_eq!(t.live()["current"]["colour"], "green");
        // Colour is optional.
        t.on_message(m("/cuefired", vec![Str("15".into()), Str("".into())]), &mut io);
        assert_eq!(t.live()["current"]["number"], "15");
        assert_eq!(t.describe("tmix:Into The Woods", "14"), Some(("14".into(), "Witch enters".into())));
    }

    #[test]
    fn notes_order_by_cue_number_even_unseen() {
        let t = tm();
        let s = t.scope();
        let (_, a) = t.locate(&s, "2").unwrap();
        let (_, b) = t.locate(&s, "10").unwrap();
        let (_, c) = t.locate(&s, "10.5").unwrap();
        assert!(a < b && b < c);
        assert!(t.locate(&s, "intro").is_none());
    }

    #[test]
    fn resubscribes_before_expiry_and_after_refusal() {
        let mut t = tm();
        let mut io = Io::default();
        t.on_connected(&mut io);
        t.on_message(m("/subscribeok", vec![Int(10)]), &mut io);
        let mut io = Io::default();
        t.on_tick(Instant::now() + Duration::from_secs(6), &mut io);
        assert!(io.out.iter().any(|m| m.addr == "/subscribe"));

        t.on_message(m("/subscribefail", vec![]), &mut io);
        assert!(t.live()["subscribeFailed"].as_bool().unwrap());
        let mut io = Io::default();
        t.on_tick(Instant::now() + Duration::from_secs(11), &mut io);
        assert!(io.out.iter().any(|m| m.addr == "/subscribe"));
    }

    #[test]
    fn new_show_forgets_old_cues() {
        let mut t = tm();
        let mut io = Io::default();
        t.on_message(m("/theatremix", vec![Str("3.6".into()), Str("A".into())]), &mut io);
        t.on_message(m("/cuefired", vec![Str("1".into()), Str("x".into())]), &mut io);
        t.on_message(m("/theatremix", vec![Str("3.6".into()), Str("B".into())]), &mut io);
        assert!(t.live()["current"].is_null());
    }
}
