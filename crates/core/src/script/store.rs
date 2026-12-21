//! The show's script and its cue marks, kept by the engine and shared with
//! every app.
//!
//! A cue mark puts a device cue (a QLab cue, an Eos cue, a TheatreMix cue
//! number) at a place in the script: a block and a character offset in its
//! text. Marks name cues the same way Stage Crew notes do, by show (`scope`)
//! and cue id, so the script follows the live show: when a marked cue fires,
//! that mark becomes the current place, and marks whose cue is on standby are
//! flagged. A TheatreMix cue's id is its number, so its marks work before the
//! cue has ever fired.
//!
//! Between cues, one app at a time can be the script follower: someone
//! moving through the script line by line (with keys or buttons) so every
//! app shows the line the show is on. A marked cue firing moves that line too.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Block, Script};
use crate::Emit;
use crate::device::{CueEvent, CueListener};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CueMark {
    pub id: String,
    pub block_id: u32,
    /// Character offset in the block's text where the cue is called (0 = the start).
    pub at: u32,
    /// The device's show: QLab workspace id, `eos:<host>` or `tmix:<show>`.
    pub scope: String,
    pub scope_name: String,
    pub cue_id: String,
    pub cue_number: String,
    pub cue_name: String,
    /// "qlab", "eos" or "theatremix", for showing the mark.
    pub device_kind: String,
    /// What the cue is called in the book, e.g. "LX", "SQ", "Fly".
    pub label: String,
    pub updated_at: u64,
}

/// Where the show is in the script.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    /// The mark whose cue fired last.
    pub current: Option<String>,
    /// Unix time in ms when it fired.
    pub fired_at: u64,
    /// The cue on standby in each show (scope → cue id).
    pub standby: BTreeMap<String, String>,
    /// The app moving through the script by hand, if any. Only one at a time.
    pub follower: Option<Follower>,
    /// The line (block id) the show is on: moved by the follower, and by marked cues firing.
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Follower {
    /// Which connection: `local` for the app running the engine, `app<n>` for a connected app.
    pub holder: String,
    /// The name of the device, for others to see who it is.
    pub name: String,
    pub since: u64,
}

/// What is saved: `script.json` in the data folder, and in show files.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    pub script: Option<Script>,
    pub marks: Vec<CueMark>,
}

/// How many marks found their place again after a new import.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Placed {
    pub kept: usize,
    /// Cue numbers of marks whose line isn't in the new script.
    pub dropped: Vec<String>,
}

pub struct ScriptStore {
    path: Option<PathBuf>,
    emit: Arc<dyn Emit>,
    inner: Mutex<(Saved, Live)>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl ScriptStore {
    pub fn new(emit: Arc<dyn Emit>, path: Option<PathBuf>) -> Arc<ScriptStore> {
        let saved: Saved = path.as_deref().and_then(crate::store::load_json).unwrap_or_default();
        Arc::new(ScriptStore { path, emit, inner: Mutex::new((saved, Live::default())) })
    }

    pub fn saved(&self) -> Saved {
        self.inner.lock().unwrap().0.clone()
    }

    pub fn state(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        json!({ "script": inner.0.script, "marks": inner.0.marks, "live": inner.1 })
    }

    fn save(&self, saved: &Saved) {
        if let Some(p) = &self.path
            && let Err(e) = crate::store::save_json(p, saved)
        {
            log::error!("could not save the script: {e}");
        }
    }

    fn emit_script(&self, saved: &Saved) {
        self.emit.emit("script", json!({ "script": saved.script, "marks": saved.marks }));
    }

    fn emit_marks(&self, saved: &Saved) {
        self.emit.emit("script-marks", json!({ "marks": saved.marks }));
    }

    fn emit_live(&self, live: &Live) {
        self.emit.emit("script-live", json!({ "live": live }));
    }

    /// A newly imported script. Marks are moved to the same line in it (same
    /// kind, speaker and text), nearest where they were; the rest are dropped.
    pub fn import(&self, mut script: Script) -> Result<Placed, String> {
        check(&mut script)?;
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        let mut placed = Placed::default();
        if let Some(old) = &saved.script {
            let old_pos: BTreeMap<u32, (usize, &Block)> = old.blocks.iter().enumerate().map(|(i, b)| (b.id, (i, b))).collect();
            let (old_n, new_n) = (old.blocks.len().max(1) as f64, script.blocks.len().max(1) as f64);
            saved.marks.retain_mut(|m| {
                let target = old_pos.get(&m.block_id).and_then(|(i, ob)| {
                    let want = *i as f64 / old_n * new_n;
                    script
                        .blocks
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.text == ob.text && b.kind == ob.kind && b.speaker == ob.speaker)
                        .min_by(|a, b| (a.0 as f64 - want).abs().total_cmp(&(b.0 as f64 - want).abs()))
                        .map(|(_, b)| b.id)
                });
                match target {
                    Some(id) => {
                        m.block_id = id;
                        placed.kept += 1;
                        true
                    }
                    None => {
                        placed.dropped.push(m.cue_number.clone());
                        false
                    }
                }
            });
        } else {
            placed.dropped = saved.marks.drain(..).map(|m| m.cue_number).collect();
        }
        saved.script = Some(script);
        clamp_marks(saved);
        live.current = live.current.take().filter(|id| saved.marks.iter().any(|m| &m.id == id));
        keep_line(saved, live);
        self.save(saved);
        self.emit_script(saved);
        self.emit_live(live);
        Ok(placed)
    }

    /// The same script, corrected (block ids kept). Marks stay on their
    /// blocks; marks on deleted blocks go.
    pub fn update(&self, mut script: Script) -> Result<(), String> {
        check(&mut script)?;
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        saved.marks.retain(|m| script.blocks.iter().any(|b| b.id == m.block_id));
        saved.script = Some(script);
        clamp_marks(saved);
        live.current = live.current.take().filter(|id| saved.marks.iter().any(|m| &m.id == id));
        keep_line(saved, live);
        self.save(saved);
        self.emit_script(saved);
        self.emit_live(live);
        Ok(())
    }

    /// Remove the script and every mark.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.0 = Saved::default();
        inner.1.current = None;
        inner.1.line = None;
        inner.1.follower = None;
        self.save(&inner.0);
        self.emit_script(&inner.0);
        self.emit_live(&inner.1);
    }

    /// Add a mark (empty id) or change one.
    pub fn save_mark(&self, mut mark: CueMark) -> Result<CueMark, String> {
        let mut inner = self.inner.lock().unwrap();
        let saved = &mut inner.0;
        let script = saved.script.as_ref().ok_or("there's no script to mark")?;
        let block = script.blocks.iter().find(|b| b.id == mark.block_id).ok_or("that line isn't in the script")?;
        if mark.cue_id.trim().is_empty() || mark.scope.trim().is_empty() {
            return Err("choose a cue".into());
        }
        mark.at = mark.at.min(block.text.chars().count() as u32);
        mark.label = mark.label.trim().chars().take(12).collect();
        if mark.id.is_empty() {
            mark.id = uuid::Uuid::new_v4().to_string();
        }
        mark.updated_at = now_ms();
        match saved.marks.iter_mut().find(|m| m.id == mark.id) {
            Some(m) => *m = mark.clone(),
            None => saved.marks.push(mark.clone()),
        }
        order(saved);
        self.save(saved);
        self.emit_marks(saved);
        Ok(mark)
    }

    pub fn delete_mark(&self, id: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        let before = saved.marks.len();
        saved.marks.retain(|m| m.id != id);
        if saved.marks.len() == before {
            return Err("no such cue mark".into());
        }
        self.save(saved);
        self.emit_marks(saved);
        if live.current.as_deref() == Some(id) {
            live.current = None;
            self.emit_live(live);
        }
        Ok(())
    }
}

impl ScriptStore {
    /// Become the script follower. Refused (with who has it) when another app
    /// is following, unless `take_over`. Starts on the line the show is on.
    pub fn follow(&self, holder: &str, name: &str, take_over: bool) -> Result<Value, String> {
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        let script = saved.script.as_ref().ok_or("there's no script to follow")?;
        if let Some(f) = &live.follower
            && f.holder != holder
            && !take_over
        {
            return Ok(json!({ "following": false, "by": f.name }));
        }
        let name = name.trim();
        live.follower = Some(Follower {
            holder: holder.to_string(),
            name: if name.is_empty() { "Another device".into() } else { name.chars().take(60).collect() },
            since: now_ms(),
        });
        if live.line.is_none() {
            let at_cue = live.current.as_ref().and_then(|c| saved.marks.iter().find(|m| &m.id == c)).map(|m| m.block_id);
            live.line = at_cue.or(script.blocks.first().map(|b| b.id));
        }
        self.emit_live(live);
        Ok(json!({ "following": true, "holder": holder }))
    }

    /// Stop being the script follower (nothing happens if `holder` isn't it).
    pub fn unfollow(&self, holder: &str) {
        let mut inner = self.inner.lock().unwrap();
        let live = &mut inner.1;
        if live.follower.as_ref().is_some_and(|f| f.holder == holder) {
            live.follower = None;
            self.emit_live(live);
        }
    }

    /// The follower moves to a line.
    pub fn set_line(&self, holder: &str, block_id: u32) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        match &live.follower {
            Some(f) if f.holder == holder => {}
            Some(f) => return Err(format!("{} is following the script now", f.name)),
            None => return Err("follow the script first".into()),
        }
        let script = saved.script.as_ref().ok_or("there's no script to follow")?;
        if !script.blocks.iter().any(|b| b.id == block_id) {
            return Err("that line isn't in the script".into());
        }
        if live.line != Some(block_id) {
            live.line = Some(block_id);
            self.emit_live(live);
        }
        Ok(())
    }
}

impl CueListener for ScriptStore {
    fn on_cue_events(&self, events: &[CueEvent]) {
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        let before = live.clone();
        for e in events {
            match e {
                CueEvent::Fired { scope, cue_id } => {
                    // A cue may be marked more than once (a repeated cue): the
                    // first mark after the current place, else the first.
                    let here = live.current.as_ref().and_then(|c| saved.marks.iter().position(|m| &m.id == c));
                    let hits: Vec<usize> =
                        saved.marks.iter().enumerate().filter(|(_, m)| m.scope == *scope && m.cue_id == *cue_id).map(|(i, _)| i).collect();
                    let pick = hits.iter().find(|&&i| here.is_none_or(|h| i > h)).or(hits.first());
                    if let Some(&i) = pick {
                        live.current = Some(saved.marks[i].id.clone());
                        live.fired_at = now_ms();
                        live.line = Some(saved.marks[i].block_id);
                    }
                }
                CueEvent::Standby { scope, cue_id } => match cue_id {
                    Some(c) => {
                        live.standby.insert(scope.clone(), c.clone());
                    }
                    None => {
                        live.standby.remove(scope);
                    }
                },
                CueEvent::Progress { .. } => {}
            }
        }
        if *live != before {
            self.emit_live(live);
        }
    }
}

/// Block ids must be unique; a script needs at least one block.
fn check(script: &mut Script) -> Result<(), String> {
    if script.blocks.is_empty() {
        return Err("the script is empty".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut next = script.blocks.iter().map(|b| b.id).max().unwrap_or(0) + 1;
    for b in &mut script.blocks {
        if b.id == 0 || !seen.insert(b.id) {
            b.id = next;
            seen.insert(next);
            next += 1;
        }
    }
    Ok(())
}

/// The show's line must still be in the script.
fn keep_line(saved: &Saved, live: &mut Live) {
    let blocks = saved.script.as_ref().map(|s| &s.blocks[..]).unwrap_or(&[]);
    if let Some(l) = live.line
        && !blocks.iter().any(|b| b.id == l)
    {
        live.line = None;
    }
}

/// Keep each mark inside its block's text, and marks in script order.
fn clamp_marks(saved: &mut Saved) {
    if let Some(s) = &saved.script {
        for m in &mut saved.marks {
            if let Some(b) = s.blocks.iter().find(|b| b.id == m.block_id) {
                m.at = m.at.min(b.text.chars().count() as u32);
            }
        }
    }
    order(saved);
}

fn order(saved: &mut Saved) {
    let Some(s) = &saved.script else { return };
    let pos: BTreeMap<u32, usize> = s.blocks.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
    saved.marks.sort_by_key(|m| (pos.get(&m.block_id).copied().unwrap_or(usize::MAX), m.at));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::BlockKind;

    struct Log(Mutex<Vec<(String, Value)>>);
    impl Emit for Log {
        fn emit(&self, event: &str, payload: Value) {
            self.0.lock().unwrap().push((event.to_string(), payload));
        }
    }

    fn block(id: u32, kind: BlockKind, speaker: Option<&str>, text: &str) -> Block {
        Block { id, kind, speaker: speaker.map(str::to_string), text: text.into(), page: 0, parallel: None, column: 0, number: None }
    }

    fn script(blocks: Vec<Block>) -> Script {
        Script { title: "Midnight".into(), source: String::new(), blocks }
    }

    fn mark(block_id: u32, at: u32, scope: &str, cue: &str) -> CueMark {
        CueMark { block_id, at, scope: scope.into(), cue_id: cue.into(), cue_number: cue.into(), label: "LX".into(), ..CueMark::default() }
    }

    fn store() -> (Arc<ScriptStore>, Arc<Log>) {
        let log = Arc::new(Log(Mutex::default()));
        (ScriptStore::new(log.clone(), None), log)
    }

    #[test]
    fn marks_follow_their_lines_into_a_new_import() {
        let (s, _) = store();
        s.import(script(vec![
            block(1, BlockKind::Scene, None, "SCENE 1"),
            block(2, BlockKind::Dialogue, Some("Otto"), "Sorry."),
            block(3, BlockKind::Dialogue, Some("Marigold"), "We'll enter."),
        ]))
        .unwrap();
        let a = s.save_mark(mark(2, 3, "eos:1", "1/5")).unwrap();
        s.save_mark(mark(3, 0, "eos:1", "1/6")).unwrap();
        // Out of range offsets are pulled back into the line.
        assert_eq!(s.save_mark(mark(1, 99, "eos:1", "1/4")).unwrap().at, 7);
        assert!(s.save_mark(mark(42, 0, "eos:1", "1/7")).is_err());

        // The new file has a line added before, and Marigold's line is gone.
        let placed = s
            .import(script(vec![
                block(1, BlockKind::Title, None, "MIDNIGHT"),
                block(2, BlockKind::Scene, None, "SCENE 1"),
                block(3, BlockKind::Dialogue, Some("Otto"), "Sorry."),
            ]))
            .unwrap();
        assert_eq!(placed, Placed { kept: 2, dropped: vec!["1/6".into()] });
        let marks = s.saved().marks;
        assert_eq!(marks.iter().find(|m| m.id == a.id).unwrap().block_id, 3);
        // In script order.
        assert_eq!(marks.iter().map(|m| m.block_id).collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn corrections_keep_marks_and_drop_those_on_deleted_lines() {
        let (s, _) = store();
        s.import(script(vec![block(1, BlockKind::Dialogue, Some("Otto"), "Sory."), block(2, BlockKind::Direction, None, "(exit)")]))
            .unwrap();
        s.save_mark(mark(1, 0, "W", "c1")).unwrap();
        s.save_mark(mark(2, 0, "W", "c2")).unwrap();
        s.update(script(vec![block(1, BlockKind::Dialogue, Some("Otto"), "Sorry.")])).unwrap();
        let marks = s.saved().marks;
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].cue_id, "c1");
    }

    #[test]
    fn the_script_follows_fired_cues_and_standby() {
        let (s, log) = store();
        s.import(script(vec![
            block(1, BlockKind::Dialogue, Some("Otto"), "One."),
            block(2, BlockKind::Dialogue, Some("Otto"), "Two."),
            block(3, BlockKind::Dialogue, Some("Otto"), "Three."),
        ]))
        .unwrap();
        // TheatreMix: the cue id is the cue number, marked before it ever fired.
        let m1 = s.save_mark(mark(1, 0, "tmix:Midnight", "14")).unwrap();
        let m2 = s.save_mark(mark(2, 0, "W", "c9")).unwrap();
        // The same QLab cue used again later in the script.
        let m3 = s.save_mark(mark(3, 0, "W", "c9")).unwrap();
        log.0.lock().unwrap().clear();

        s.on_cue_events(&[CueEvent::Fired { scope: "tmix:Midnight".into(), cue_id: "14".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(m1.id));
        s.on_cue_events(&[CueEvent::Fired { scope: "W".into(), cue_id: "c9".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(m2.id));
        s.on_cue_events(&[CueEvent::Fired { scope: "W".into(), cue_id: "c9".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(m3.id));
        // Unmarked cues leave the place alone.
        s.on_cue_events(&[CueEvent::Fired { scope: "W".into(), cue_id: "other".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(m3.id));

        s.on_cue_events(&[CueEvent::Standby { scope: "W".into(), cue_id: Some("c9".into()) }]);
        assert_eq!(s.state()["live"]["standby"]["W"], "c9");
        s.on_cue_events(&[CueEvent::Standby { scope: "W".into(), cue_id: None }]);
        assert!(s.state()["live"]["standby"].get("W").is_none());
        assert!(log.0.lock().unwrap().iter().all(|(e, _)| e == "script-live"));

        s.delete_mark(&m3.id).unwrap();
        assert!(s.state()["live"]["current"].is_null());
    }

    #[test]
    fn one_script_follower_at_a_time() {
        let (s, _) = store();
        assert!(s.follow("local", "Booth", false).is_err(), "no script yet");
        s.import(script(vec![
            block(1, BlockKind::Dialogue, Some("Otto"), "One."),
            block(2, BlockKind::Dialogue, Some("Otto"), "Two."),
            block(3, BlockKind::Dialogue, Some("Otto"), "Three."),
        ]))
        .unwrap();
        let m3 = s.save_mark(mark(3, 0, "W", "c3")).unwrap();

        // Nobody follows: moving is refused.
        assert!(s.set_line("app1", 2).is_err());
        // The first app to ask follows, starting at the top.
        assert_eq!(s.follow("app1", "SM iPad", false).unwrap()["following"], true);
        assert_eq!(s.state()["live"]["line"], 1);
        assert_eq!(s.state()["live"]["follower"]["name"], "SM iPad");
        // Another app is told who has it, and can't move the line.
        assert_eq!(s.follow("app2", "Booth", false).unwrap(), json!({ "following": false, "by": "SM iPad" }));
        assert!(s.set_line("app2", 3).is_err());
        s.set_line("app1", 2).unwrap();
        assert_eq!(s.state()["live"]["line"], 2);
        assert!(s.set_line("app1", 99).is_err(), "not a line in the script");

        // A marked cue firing moves the line to it.
        s.on_cue_events(&[CueEvent::Fired { scope: "W".into(), cue_id: "c3".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(m3.id));
        assert_eq!(s.state()["live"]["line"], 3);

        // Taking over, then the old follower letting go changes nothing.
        assert_eq!(s.follow("app2", "Booth", true).unwrap()["following"], true);
        s.unfollow("app1");
        assert_eq!(s.state()["live"]["follower"]["holder"], "app2");
        s.unfollow("app2");
        assert!(s.state()["live"]["follower"].is_null());
        // The line stays where the show was.
        assert_eq!(s.state()["live"]["line"], 3);

        // A correction that drops the line clears it.
        s.update(script(vec![block(1, BlockKind::Dialogue, Some("Otto"), "One.")])).unwrap();
        assert!(s.state()["live"]["line"].is_null());
    }

    #[test]
    fn duplicate_block_ids_are_renumbered() {
        let (s, _) = store();
        s.import(script(vec![block(1, BlockKind::Direction, None, "a"), block(1, BlockKind::Direction, None, "b")])).unwrap();
        let ids: Vec<u32> = s.saved().script.unwrap().blocks.iter().map(|b| b.id).collect();
        assert_eq!(ids, vec![1, 2]);
        assert!(s.import(script(vec![])).is_err());
    }
}
