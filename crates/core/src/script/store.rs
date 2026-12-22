//! The show's script and its cue marks, kept by the engine and shared with
//! every app.
//!
//! A cue mark puts a device cue (a QLab cue, an Eos cue, a TheatreMix cue
//! number) at a place in the script: a block and a character offset in its
//! text. Marks name cues the same way Deck Crew notes do, by show (`scope`)
//! and cue id, so the script follows the live show: when a marked cue fires,
//! that mark becomes the current place, and marks whose cue is on standby are
//! flagged. A TheatreMix cue's id is its number, so its marks work before the
//! cue has ever fired.
//!
//! Between cues, one app at a time can be the script follower: someone
//! moving through the script line by line (with keys or buttons) so every
//! app shows the line the show is on. A marked cue firing moves that line too.
//!
//! A mark can also be a Deck Crew cue that no device runs (`device_kind`
//! "crew", in the [`CREW_SCOPE`] show): a scene shift, a fly cue called by
//! the stage manager. It belongs to one of the show's Deck Crews (A, B…, each
//! with a name and a colour). Its Deck Crew notes go up when the show's line
//! reaches it, and the next crew cue is on standby, so the notes work like any
//! device's.
//!
//! Cue tags typed into the script file (`{LX 12}`, `{DA 3: …}`, see
//! [`super::tags`]) become marks on import. A device cue that can't be found
//! then (its device isn't connected) is placed unlinked, by number, holding
//! its note until it is linked to the device's cue.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Block, Script};
use crate::Emit;
use crate::device::{CueEvent, CueIndex, CueListener};
use crate::notes::Notes;

/// The show that Deck Crew cues in the script belong to (no device runs them).
pub const CREW_SCOPE: &str = "script";
/// `device_kind` of a Deck Crew cue mark.
pub const CREW_KIND: &str = "crew";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CueMark {
    pub id: String,
    pub block_id: u32,
    /// Character offset in the block's text where the cue is called (0 = the start).
    pub at: u32,
    /// The device's show: QLab workspace id, `eos:<host>` or `tmix:<show>`;
    /// [`CREW_SCOPE`] for a Deck Crew cue.
    pub scope: String,
    pub scope_name: String,
    pub cue_id: String,
    pub cue_number: String,
    pub cue_name: String,
    /// "qlab", "eos", "theatremix", or "crew" for a Deck Crew cue (whose
    /// `cue_id` is the mark's own id).
    pub device_kind: String,
    /// What the cue is called in the book, e.g. "LX", "SQ", "Fly".
    pub label: String,
    /// A Deck Crew cue's crew (its letter: A, B…).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub crew: String,
    /// A note waiting for an unlinked cue (placed from a tag, its device not
    /// connected): it goes on the device's cue once the mark is linked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<WaitingNote>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WaitingNote {
    pub title: String,
    pub body: String,
    pub standby: bool,
}

/// One of the show's Deck Crews: the people who take Deck Crew cues.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Crew {
    /// A, B, C…
    pub letter: String,
    /// e.g. "SL deck", "Fly rail"; may be empty.
    pub name: String,
    /// "#rrggbb".
    pub colour: String,
}

impl Default for Crew {
    fn default() -> Crew {
        Crew { letter: "A".into(), name: String::new(), colour: crew_colour(0).into() }
    }
}

/// The colours new crews get, in turn.
const CREW_COLOURS: [&str; 8] = ["#4aa3ff", "#f0a03c", "#5cc46a", "#d070d0", "#e8d44a", "#4ad0c8", "#ff6f61", "#a68cff"];
fn crew_colour(i: usize) -> &'static str {
    CREW_COLOURS[i % CREW_COLOURS.len()]
}

/// The crews a show starts with: A to D.
pub fn default_crews() -> Vec<Crew> {
    ["A", "B", "C", "D"].iter().enumerate().map(|(i, l)| Crew { letter: (*l).into(), name: String::new(), colour: crew_colour(i).into() }).collect()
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
    /// The Deck Crew cue the show has reached (the last one at or before `line`).
    pub crew: Option<String>,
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
    /// The Deck Crews; empty until changed, meaning [`default_crews`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crews: Vec<Crew>,
}

impl Saved {
    /// The show's Deck Crews.
    pub fn crews(&self) -> Vec<Crew> {
        if self.crews.is_empty() { default_crews() } else { self.crews.clone() }
    }
}

/// What became of the cue tags in an imported script.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TagsPlaced {
    /// Device cues found and linked.
    pub linked: usize,
    /// Deck Crew cues.
    pub crew: usize,
    /// Notes put on cues.
    pub notes: usize,
    /// Tags (as written) whose device cue wasn't found: placed unlinked.
    pub unlinked: Vec<String>,
    /// Already in the script (an earlier import of the same tags).
    pub skipped: usize,
    /// Tags (as written) on lines deleted while checking the script.
    pub dropped: Vec<String>,
}

/// A device cue found for a tag: (scope, scope name, cue id, cue number, cue name).
pub type Found = (String, String, String, String, String);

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
    /// Where Deck Crew cues send their notes.
    notes: OnceLock<Arc<Notes>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl ScriptStore {
    pub fn new(emit: Arc<dyn Emit>, path: Option<PathBuf>) -> Arc<ScriptStore> {
        let saved: Saved = path.as_deref().and_then(crate::store::load_json).unwrap_or_default();
        let store = Arc::new(ScriptStore { path, emit, inner: Mutex::new((saved, Live::default())), notes: OnceLock::new() });
        store.sync_crew();
        store
    }

    /// Send Deck Crew cues' notes to `notes` (the engine's notes).
    pub fn set_notes(&self, notes: Arc<Notes>) {
        let _ = self.notes.set(notes);
        self.sync_crew();
    }

    /// Deck Crew notes changed: put up the note of the crew cue the show is
    /// at now (a note just written on it goes up straight away).
    pub fn crew_notes_changed(&self) {
        self.sync_crew_with(true);
    }

    /// The Deck Crew cue the show is at, and the next one (on standby),
    /// worked out from the line; their notes follow. Call after the line or
    /// the marks change, with nothing locked.
    fn sync_crew(&self) {
        self.sync_crew_with(false);
    }

    /// `again`: fire the crew cue the show is at even if it hasn't changed.
    fn sync_crew_with(&self, again: bool) {
        let (index, changed) = {
            let mut inner = self.inner.lock().unwrap();
            let (saved, live) = &mut *inner;
            let index = CrewIndex::new(saved, live.line);
            let before = (live.crew.clone(), live.standby.get(CREW_SCOPE).cloned());
            live.crew = index.current.clone();
            match &index.next {
                Some(n) => live.standby.insert(CREW_SCOPE.to_string(), n.clone()),
                None => live.standby.remove(CREW_SCOPE),
            };
            let changed = before.0 != live.crew;
            if changed || before.1.as_ref() != live.standby.get(CREW_SCOPE) {
                self.emit_live(live);
            }
            (index, changed)
        };
        let Some(notes) = self.notes.get() else { return };
        if changed || again {
            match &index.current {
                Some(id) => notes.on_cue_events(
                    &[CueEvent::Fired { scope: CREW_SCOPE.into(), cue_id: id.clone() }],
                    &index,
                    &self.emit,
                ),
                None => notes.reset(CREW_SCOPE, &index, &self.emit),
            }
        }
        // Cue numbers and names on the notes, and the next note.
        notes.refresh_from(&index, &self.emit);
    }

    pub fn saved(&self) -> Saved {
        self.inner.lock().unwrap().0.clone()
    }

    pub fn state(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        json!({ "script": inner.0.script, "marks": inner.0.marks, "crews": inner.0.crews(), "live": inner.1 })
    }

    fn save(&self, saved: &Saved) {
        if let Some(p) = &self.path
            && let Err(e) = crate::store::save_json(p, saved)
        {
            log::error!("could not save the script: {e}");
        }
    }

    fn emit_script(&self, saved: &Saved) {
        self.emit.emit("script", json!({ "script": saved.script, "marks": saved.marks, "crews": saved.crews() }));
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
        drop(inner);
        self.sync_crew();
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
        drop(inner);
        self.sync_crew();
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
        drop(inner);
        self.sync_crew();
    }

    /// Add a mark (empty id) or change one.
    pub fn save_mark(&self, mut mark: CueMark) -> Result<CueMark, String> {
        let mut inner = self.inner.lock().unwrap();
        let saved = &mut inner.0;
        let script = saved.script.as_ref().ok_or("there's no script to mark")?;
        let block = script.blocks.iter().find(|b| b.id == mark.block_id).ok_or("that line isn't in the script")?;
        let crew = mark.device_kind == CREW_KIND;
        if crew {
            mark.scope = CREW_SCOPE.into();
            mark.scope_name = "Deck Crew".into();
            mark.cue_number = mark.cue_number.trim().chars().take(20).collect();
            mark.cue_name = mark.cue_name.trim().to_string();
            if mark.cue_number.is_empty() && mark.cue_name.is_empty() {
                return Err("give the Deck Crew cue a number or say what happens".into());
            }
            let crews = saved.crews();
            if mark.crew.is_empty() {
                mark.crew = crews[0].letter.clone();
            } else if !crews.iter().any(|c| c.letter == mark.crew) {
                return Err(format!("there's no Deck Crew {}", mark.crew));
            }
            mark.note = None;
        } else if mark.cue_id.trim().is_empty() || mark.scope.trim().is_empty() {
            // Unlinked (from a tag): only by number, until it's linked.
            if mark.cue_number.trim().is_empty() {
                return Err("choose a cue".into());
            }
            mark.cue_id.clear();
            mark.scope.clear();
            mark.crew.clear();
        } else {
            mark.crew.clear();
        }
        mark.at = mark.at.min(block.text.chars().count() as u32);
        mark.label = mark.label.trim().chars().take(12).collect();
        if mark.id.is_empty() {
            mark.id = uuid::Uuid::new_v4().to_string();
        }
        if crew {
            mark.cue_id = mark.id.clone();
        }
        mark.updated_at = now_ms();
        // Linked at last: a note waiting on the mark goes on the device's cue.
        let waiting = if mark.cue_id.is_empty() { None } else { mark.note.take() };
        match saved.marks.iter_mut().find(|m| m.id == mark.id) {
            Some(m) => *m = mark.clone(),
            None => saved.marks.push(mark.clone()),
        }
        order(saved);
        self.save(saved);
        self.emit_marks(saved);
        drop(inner);
        if let (Some(w), Some(notes)) = (waiting, self.notes.get()) {
            notes.upsert(note_for(&mark, w.title, w.body, w.standby), &self.emit);
        }
        self.sync_crew();
        Ok(mark)
    }

    /// Change the show's Deck Crews. A crew that still has cues can't go.
    pub fn save_crews(&self, mut crews: Vec<Crew>) -> Result<Vec<Crew>, String> {
        let mut inner = self.inner.lock().unwrap();
        let saved = &mut inner.0;
        if crews.is_empty() {
            return Err("keep at least one Deck Crew".into());
        }
        let mut seen = std::collections::HashSet::new();
        for (i, c) in crews.iter_mut().enumerate() {
            c.letter = c.letter.trim().to_uppercase();
            if c.letter.len() != 1 || !c.letter.as_bytes()[0].is_ascii_uppercase() {
                return Err("a Deck Crew's letter is one letter, A to Z".into());
            }
            if !seen.insert(c.letter.clone()) {
                return Err(format!("there are two Deck Crews {}", c.letter));
            }
            c.name = c.name.trim().chars().take(30).collect();
            let hex = c.colour.trim().trim_start_matches('#');
            c.colour = if hex.len() == 6 && hex.chars().all(|h| h.is_ascii_hexdigit()) {
                format!("#{}", hex.to_lowercase())
            } else {
                crew_colour(i).into()
            };
        }
        if let Some(m) = saved.marks.iter().find(|m| m.device_kind == CREW_KIND && !seen.contains(&m.crew)) {
            return Err(format!("Deck Crew {} still has cues in the script; move or remove them first", m.crew));
        }
        saved.crews = crews.clone();
        self.save(saved);
        self.emit.emit("script-crews", json!({ "crews": crews }));
        Ok(crews)
    }

    /// Place an imported script's cue tags as cue marks, with their notes.
    /// `find` looks a device cue up by its tag; a tag already in the script
    /// (same line, same cue) is skipped, so importing again adds only new ones.
    pub fn place_tags(&self, tags: &[super::tags::Tag], find: impl Fn(&super::tags::Tag) -> Option<Found>) -> TagsPlaced {
        let mut sum = TagsPlaced::default();
        let mut notes_to_add = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap();
            let saved = &mut inner.0;
            let Some(script) = &saved.script else { return sum };
            let lines: std::collections::HashSet<u32> = script.blocks.iter().map(|b| b.id).collect();
            for t in tags {
                if !lines.contains(&t.block_id) {
                    sum.dropped.push(t.text.clone());
                    continue;
                }
                let same = |m: &CueMark| {
                    m.block_id == t.block_id
                        && m.device_kind == t.kind
                        && m.cue_number == t.number
                        && m.crew == t.crew
                        && (t.kind != CREW_KIND || !t.number.is_empty() || m.cue_name == t.title)
                };
                if saved.marks.iter().any(same) {
                    sum.skipped += 1;
                    continue;
                }
                let id = uuid::Uuid::new_v4().to_string();
                let mut m = CueMark { id: id.clone(), block_id: t.block_id, at: t.at, label: t.label.clone(), updated_at: now_ms(), ..CueMark::default() };
                if t.kind == CREW_KIND {
                    if !saved.crews().iter().any(|c| c.letter == t.crew) {
                        // A crew the show doesn't have yet (DE…): add it.
                        let mut crews = saved.crews();
                        crews.push(Crew { letter: t.crew.clone(), name: String::new(), colour: crew_colour(crews.len()).into() });
                        saved.crews = crews;
                        self.emit.emit("script-crews", json!({ "crews": saved.crews }));
                    }
                    let first = if t.title.is_empty() { t.body.lines().next().unwrap_or_default() } else { &t.title };
                    m = CueMark {
                        scope: CREW_SCOPE.into(),
                        scope_name: "Deck Crew".into(),
                        cue_id: id,
                        cue_number: t.number.clone(),
                        cue_name: first.chars().take(60).collect(),
                        device_kind: CREW_KIND.into(),
                        crew: t.crew.clone(),
                        ..m
                    };
                    sum.crew += 1;
                } else {
                    m.device_kind = t.kind.clone();
                    match find(t) {
                        Some((scope, scope_name, cue_id, cue_number, cue_name)) => {
                            (m.scope, m.scope_name, m.cue_id, m.cue_number, m.cue_name) = (scope, scope_name, cue_id, cue_number, cue_name);
                            sum.linked += 1;
                        }
                        None => {
                            m.cue_number = t.number.clone();
                            if t.has_note() {
                                m.note = Some(WaitingNote { title: t.title.clone(), body: t.body.clone(), standby: t.standby });
                            }
                            sum.unlinked.push(t.text.clone());
                        }
                    }
                }
                if t.has_note() && !m.cue_id.is_empty() {
                    notes_to_add.push(note_for(&m, t.title.clone(), t.body.clone(), t.standby));
                }
                saved.marks.push(m);
            }
            clamp_marks(saved);
            order(saved);
            self.save(saved);
            self.emit_marks(saved);
        }
        if let Some(notes) = self.notes.get() {
            sum.notes = notes_to_add.len();
            for n in notes_to_add {
                notes.upsert(n, &self.emit);
            }
        }
        self.crew_notes_changed();
        sum
    }

    pub fn delete_mark(&self, id: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        let (saved, live) = &mut *inner;
        let Some(gone) = saved.marks.iter().position(|m| m.id == id).map(|i| saved.marks.remove(i)) else {
            return Err("no such cue mark".into());
        };
        self.save(saved);
        self.emit_marks(saved);
        if live.current.as_deref() == Some(id) {
            live.current = None;
            self.emit_live(live);
        }
        drop(inner);
        // A Deck Crew cue's notes have nothing else to hang on: they go with it.
        if gone.device_kind == CREW_KIND
            && let Some(notes) = self.notes.get()
        {
            for n in notes.list().into_iter().filter(|n| n.scope == CREW_SCOPE && n.cue_id == gone.cue_id) {
                notes.delete(&n.id, &self.emit);
            }
        }
        self.sync_crew();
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
        drop(inner);
        self.sync_crew();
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
            drop(inner);
            self.sync_crew();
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
            let moved = live.line != before.line;
            drop(inner);
            if moved {
                self.sync_crew();
            }
        }
    }
}

/// A Deck Crew note on a mark's cue.
fn note_for(m: &CueMark, title: String, body: String, standby: bool) -> crate::notes::Note {
    crate::notes::Note {
        id: String::new(),
        scope: m.scope.clone(),
        scope_name: m.scope_name.clone(),
        cue_id: m.cue_id.clone(),
        cue_number: m.cue_number.clone(),
        cue_name: m.cue_name.clone(),
        trigger: if standby { crate::notes::Trigger::Standby } else { crate::notes::Trigger::Go },
        title,
        body,
        at: None,
        updated_at: 0,
    }
}

/// The Deck Crew cues in script order, as a cue list for the notes engine:
/// the one the show has reached and the next one.
struct CrewIndex {
    /// (mark id, number, what happens)
    cues: Vec<(String, String, String)>,
    current: Option<String>,
    next: Option<String>,
}

impl CrewIndex {
    fn new(saved: &Saved, line: Option<u32>) -> CrewIndex {
        let blocks = saved.script.as_ref().map(|s| &s.blocks[..]).unwrap_or(&[]);
        let pos = |id: u32| blocks.iter().position(|b| b.id == id);
        let here = line.and_then(pos);
        let crew: Vec<&CueMark> = saved.marks.iter().filter(|m| m.device_kind == CREW_KIND).collect();
        // Marks are in script order: reached = on or before the show's line.
        let reached = crew.iter().take_while(|m| here.is_some_and(|h| pos(m.block_id).is_some_and(|p| p <= h))).count();
        CrewIndex {
            cues: crew.iter().map(|m| (m.id.clone(), m.cue_number.clone(), m.cue_name.clone())).collect(),
            current: reached.checked_sub(1).map(|i| crew[i].id.clone()),
            next: crew.get(reached).map(|m| m.id.clone()),
        }
    }
}

impl CueIndex for CrewIndex {
    fn owns(&self, scope: &str) -> bool {
        scope == CREW_SCOPE
    }
    fn locate(&self, scope: &str, cue_id: &str) -> Option<(String, usize)> {
        if scope != CREW_SCOPE {
            return None;
        }
        self.cues.iter().position(|c| c.0 == cue_id).map(|i| (CREW_SCOPE.to_string(), i))
    }
    fn standby(&self, scope: &str) -> Vec<String> {
        if scope == CREW_SCOPE { self.next.iter().cloned().collect() } else { Vec::new() }
    }
    fn describe(&self, scope: &str, cue_id: &str) -> Option<(String, String)> {
        if scope != CREW_SCOPE {
            return None;
        }
        self.cues.iter().find(|c| c.0 == cue_id).map(|c| (c.1.clone(), c.2.clone()))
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
        Script { title: "Midnight".into(), source: String::new(), blocks, tags: Vec::new() }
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

    fn crew(block_id: u32, number: &str, what: &str) -> CueMark {
        CueMark {
            block_id,
            device_kind: CREW_KIND.into(),
            cue_number: number.into(),
            cue_name: what.into(),
            label: "Crew".into(),
            ..CueMark::default()
        }
    }

    fn crew_note(n: &Notes, emit: &Arc<dyn Emit>, cue: &CueMark, title: &str) -> String {
        let note = crate::notes::Note {
            id: String::new(),
            scope: CREW_SCOPE.into(),
            scope_name: "Deck Crew".into(),
            cue_id: cue.cue_id.clone(),
            cue_number: cue.cue_number.clone(),
            cue_name: cue.cue_name.clone(),
            trigger: Default::default(),
            title: title.into(),
            body: String::new(),
            at: None,
            updated_at: 0,
        };
        n.upsert(note, emit).id
    }

    #[test]
    fn stage_crew_cues_need_no_device() {
        let (s, log) = store();
        let emit: Arc<dyn Emit> = log.clone();
        let notes = Notes::new(None);
        s.set_notes(notes.clone());
        s.import(script(vec![
            block(1, BlockKind::Scene, None, "SCENE 1"),
            block(2, BlockKind::Dialogue, Some("Otto"), "Sorry."),
            block(3, BlockKind::Direction, None, "(The wagon rolls off.)"),
            block(4, BlockKind::Dialogue, Some("Otto"), "Gone."),
            block(5, BlockKind::Scene, None, "SCENE 2"),
        ]))
        .unwrap();
        assert!(s.save_mark(crew(3, "", "")).is_err(), "a number or what happens");
        let shift = s.save_mark(crew(3, "A", "SL wagon off")).unwrap();
        assert_eq!((shift.scope.as_str(), shift.cue_id.as_str()), (CREW_SCOPE, shift.id.as_str()), "its own cue");
        let fly = s.save_mark(crew(5, "B", "Fly out the drop")).unwrap();
        let lx = s.save_mark(mark(4, 0, "eos:1", "1/7")).unwrap();
        let n_shift = crew_note(&notes, &emit, &shift, "Wagon off SL");
        let n_fly = crew_note(&notes, &emit, &fly, "Drop out");
        let active = || notes.state()["active"][CREW_SCOPE].clone();

        // Before the show: the first crew cue is on standby, its note next.
        s.set_notes(notes.clone());
        assert_eq!(s.state()["live"]["standby"][CREW_SCOPE], json!(shift.id));
        assert_eq!(active()["nextNoteId"], json!(n_shift));
        assert!(active()["noteId"].is_null());

        // The follower reaches the shift: its note goes up; the fly is next.
        s.follow("app1", "SM", false).unwrap();
        s.set_line("app1", 3).unwrap();
        assert_eq!(s.state()["live"]["crew"], json!(shift.id));
        assert_eq!(active()["noteId"], json!(n_shift));
        assert_eq!(active()["nextNoteId"], json!(n_fly));
        assert_eq!(s.state()["live"]["standby"][CREW_SCOPE], json!(fly.id));

        // A device cue firing moves the line too (to line 4, before the fly cue).
        s.on_cue_events(&[CueEvent::Fired { scope: "eos:1".into(), cue_id: "1/7".into() }]);
        assert_eq!(s.state()["live"]["current"], json!(lx.id));
        assert_eq!(active()["noteId"], json!(n_shift), "still the shift's note");
        s.set_line("app1", 5).unwrap();
        assert_eq!(active()["noteId"], json!(n_fly));
        assert!(s.state()["live"]["standby"].get(CREW_SCOPE).is_none(), "no crew cue after the last");

        // Back to the top in rehearsal: nothing in effect, the shift next again.
        s.set_line("app1", 1).unwrap();
        assert!(active()["noteId"].is_null());
        assert_eq!(active()["nextNoteId"], json!(n_shift));

        // Renaming the cue renames its notes; removing it removes them.
        s.save_mark(CueMark { cue_number: "A1".into(), ..shift.clone() }).unwrap();
        assert!(notes.list().iter().any(|n| n.id == n_shift && n.cue_number == "A1"));
        s.delete_mark(&shift.id).unwrap();
        assert!(notes.list().iter().all(|n| n.id != n_shift));
        assert!(notes.list().iter().any(|n| n.id == n_fly), "other crew cues keep theirs");
    }

    #[test]
    fn crew_note_written_on_the_cue_the_show_is_at_goes_up() {
        let (s, log) = store();
        let emit: Arc<dyn Emit> = log.clone();
        let notes = Notes::new(None);
        s.set_notes(notes.clone());
        s.import(script(vec![
            block(1, BlockKind::Dialogue, Some("Otto"), "One."),
            block(2, BlockKind::Direction, None, "(Shift.)"),
            block(3, BlockKind::Dialogue, Some("Otto"), "Three."),
            block(4, BlockKind::Direction, None, "(Fly.)"),
        ]))
        .unwrap();
        s.follow("app1", "SM", false).unwrap();
        // The crew cue goes in with no note yet, and the show passes it.
        let shift = s.save_mark(crew(2, "A", "Shift")).unwrap();
        s.set_line("app1", 3).unwrap();
        assert_eq!(s.state()["live"]["crew"], json!(shift.id));
        let active = || notes.state()["active"][CREW_SCOPE].clone();

        // Its note, written now, goes up at once; the next cue's note is next.
        let n_shift = crew_note(&notes, &emit, &shift, "Wagon off");
        s.crew_notes_changed();
        assert_eq!(active()["noteId"], json!(n_shift));
        let fly = s.save_mark(crew(4, "B", "Fly")).unwrap();
        let n_fly = crew_note(&notes, &emit, &fly, "Drop out");
        s.crew_notes_changed();
        assert_eq!(active()["noteId"], json!(n_shift));
        assert_eq!(active()["nextNoteId"], json!(n_fly));
        // Deleting it takes it down.
        notes.delete(&n_shift, &emit);
        s.crew_notes_changed();
        assert!(active()["noteId"].is_null());
    }

    #[test]
    fn cue_tags_become_marks_and_notes() {
        let (s, _) = store();
        let notes = Notes::new(None);
        s.set_notes(notes.clone());
        let mut sc = script(vec![
            block(1, BlockKind::Dialogue, Some("Amos"), "She lied to me. {LX 12} She told me."),
            block(2, BlockKind::Dialogue, Some("Roxie"), "{SQ 4 standby: Slap | Mic off} Fred Casely?"),
            block(3, BlockKind::Direction, None, "{DA 3: Scene change | Tables on}"),
            block(4, BlockKind::Dialogue, Some("Amos"), "Gone. {DE: Fly out}"),
        ]);
        let tags = crate::script::tags::take(&mut sc);
        s.import(sc).unwrap();
        // Only QLab is connected: its cue 4 is found, the lightboard's isn't.
        let find = |t: &crate::script::tags::Tag| {
            (t.kind == "qlab" && t.number == "4").then(|| ("W".into(), "Show".into(), "q4".into(), "4".into(), "Slap".into()))
        };
        let sum = s.place_tags(&tags, find);
        assert_eq!((sum.linked, sum.crew, sum.notes, sum.unlinked.clone()), (1, 2, 3, vec!["{LX 12}".to_string()]));
        let marks = s.saved().marks;
        let lx = marks.iter().find(|m| m.label == "LX").unwrap();
        assert_eq!((lx.cue_id.as_str(), lx.cue_number.as_str(), lx.at), ("", "12", 16), "unlinked, by number");
        let sq = marks.iter().find(|m| m.label == "SQ").unwrap();
        let sq_note = notes.list().into_iter().find(|n| n.cue_id == "q4").unwrap();
        assert_eq!((sq.scope.as_str(), sq_note.title.as_str(), sq_note.trigger), ("W", "Slap", crate::notes::Trigger::Standby));
        let da = marks.iter().find(|m| m.label == "DA").unwrap();
        assert_eq!((da.crew.as_str(), da.block_id, da.cue_name.as_str()), ("A", 4, "Scene change"), "tag-only line: next line");
        assert!(notes.list().iter().any(|n| n.scope == CREW_SCOPE && n.cue_id == da.id && n.body == "Tables on"));
        // DE: a crew the show didn't have is added.
        assert_eq!(s.saved().crews().iter().map(|c| c.letter.as_str()).collect::<String>(), "ABCDE");

        // The same tags again (import again) add nothing.
        assert_eq!(s.place_tags(&tags, find).skipped, 4);

        // An unlinked cue with a note: linking it puts the note on the device's cue.
        let lx_tag = crate::script::tags::Tag { block_id: 1, at: 0, label: "LX".into(), kind: "eos".into(), number: "7".into(), title: "Blackout".into(), text: "{LX 7: Blackout}".into(), ..Default::default() };
        s.place_tags(&[lx_tag], |_| None);
        let waiting = s.saved().marks.into_iter().find(|m| m.cue_number == "7").unwrap();
        assert_eq!(waiting.note.as_ref().unwrap().title, "Blackout");
        let linked = s.save_mark(CueMark { scope: "eos:1".into(), scope_name: "Eos".into(), cue_id: "1/7".into(), cue_number: "1/7".into(), ..waiting }).unwrap();
        assert!(linked.note.is_none());
        assert!(notes.list().iter().any(|n| n.scope == "eos:1" && n.cue_id == "1/7" && n.title == "Blackout"));
    }

    #[test]
    fn deck_crews_have_letters_names_and_colours() {
        let (s, _) = store();
        s.import(script(vec![block(1, BlockKind::Direction, None, "(Shift.)")])).unwrap();
        assert_eq!(s.saved().crews().len(), 4, "A to D to start");
        let a = s.save_mark(crew(1, "1", "Shift")).unwrap();
        assert_eq!(a.crew, "A", "the first crew when none is chosen");
        assert!(s.save_mark(CueMark { crew: "Q".into(), ..crew(1, "2", "x") }).is_err());
        let named = vec![Crew { letter: "a".into(), name: "SL deck".into(), colour: "#FF0000".into() }, Crew { letter: "B".into(), name: String::new(), colour: "red".into() }];
        let saved = s.save_crews(named).unwrap();
        assert_eq!((saved[0].letter.as_str(), saved[0].colour.as_str()), ("A", "#ff0000"));
        assert!(saved[1].colour.starts_with('#'), "a bad colour gets a default");
        assert!(s.save_crews(vec![Crew { letter: "B".into(), ..Crew::default() }]).is_err(), "crew A still has a cue");
        assert!(s.save_crews(vec![]).is_err());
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
