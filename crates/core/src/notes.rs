//! Stage Crew notes bound to cues.
//!
//! A note is attached to one cue (by the cue's permanent id, so renumbering is
//! harmless) in a *scope*: a QLab workspace or an Eos show. The note in effect
//! is decided like this:
//!
//! * When any cue fires, the note in effect becomes the latest note at or
//!   before that cue in its cue list. Running forward this means "note from
//!   cue 3 stays up until cue 9 (the next note) fires"; it also stays correct
//!   when the operator jumps back in rehearsal.
//! * The next note (the first at or after the standby cue) is offered as
//!   "up next". A note marked **standby** is one the crew must act on *before*
//!   the GO: the UI flags it when its cue reaches standby. It still only
//!   becomes the note in effect when its cue fires, so it never hides the note
//!   for the cue that is running.
//! * When Cue View connects mid-show and nothing has fired yet, the note is
//!   inferred from the playhead (marked `inferred`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Emit;
use crate::device::{CueEvent, CueIndex};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    #[default]
    Go,
    Standby,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    #[serde(default)]
    pub id: String,
    pub scope: String,
    /// Workspace / show name, for display when the device is offline.
    #[serde(default)]
    pub scope_name: String,
    pub cue_id: String,
    #[serde(default)]
    pub cue_number: String,
    #[serde(default)]
    pub cue_name: String,
    #[serde(default)]
    pub trigger: Trigger,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveNote {
    pub note_id: Option<String>,
    /// The cue whose GO/standby put this note up.
    pub cue_id: Option<String>,
    /// True when worked out from the playhead rather than an observed GO.
    pub inferred: bool,
    /// True when chosen by hand in the UI.
    pub manual: bool,
    pub next_note_id: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub imported: usize,
    /// Re-attached by cue number because the cue's id was not in this show.
    pub by_number: usize,
    /// Cue numbers (or titles) of notes whose cue was not found at all.
    pub unmatched: Vec<String>,
    /// Identical to a note already there.
    pub skipped: usize,
    /// Removed first (replace mode).
    pub removed: usize,
}

#[derive(Default)]
struct Inner {
    notes: Vec<Note>,
    active: HashMap<String, ActiveNote>,
}

pub struct Notes {
    inner: Mutex<Inner>,
    path: Option<PathBuf>,
}

impl Notes {
    pub fn new(path: Option<PathBuf>) -> Arc<Self> {
        let notes = path.as_ref().and_then(|p| crate::store::load_json(p)).unwrap_or_default();
        Arc::new(Self { inner: Mutex::new(Inner { notes, active: HashMap::new() }), path })
    }

    fn save(&self, inner: &Inner) {
        if let Some(p) = &self.path
            && let Err(e) = crate::store::save_json(p, &inner.notes) {
                log::error!("could not save notes: {e}");
            }
    }

    pub fn state(&self) -> serde_json::Value {
        let inner = self.inner.lock().unwrap();
        json!({ "notes": inner.notes, "active": inner.active })
    }

    fn emit_notes(&self, inner: &Inner, emit: &Arc<dyn Emit>) {
        emit.emit("notes-changed", json!({ "notes": inner.notes }));
    }

    fn emit_active(&self, inner: &Inner, emit: &Arc<dyn Emit>) {
        emit.emit("notes-active", json!({ "active": inner.active }));
    }

    pub fn upsert(&self, mut note: Note, emit: &Arc<dyn Emit>) -> Note {
        let mut inner = self.inner.lock().unwrap();
        if note.id.is_empty() {
            note.id = uuid::Uuid::new_v4().to_string();
        }
        note.updated_at = now_secs();
        match inner.notes.iter_mut().find(|n| n.id == note.id) {
            Some(n) => *n = note.clone(),
            None => inner.notes.push(note.clone()),
        }
        self.save(&inner);
        self.emit_notes(&inner, emit);
        note
    }

    pub fn delete(&self, id: &str, emit: &Arc<dyn Emit>) {
        let mut inner = self.inner.lock().unwrap();
        inner.notes.retain(|n| n.id != id);
        for a in inner.active.values_mut() {
            if a.note_id.as_deref() == Some(id) {
                a.note_id = None;
            }
            if a.next_note_id.as_deref() == Some(id) {
                a.next_note_id = None;
            }
        }
        self.save(&inner);
        self.emit_notes(&inner, emit);
        self.emit_active(&inner, emit);
    }

    /// Load notes into a show (`scope`), re-attaching each to a cue:
    /// by the cue's permanent id when the show is the same file, otherwise by
    /// cue number. `replace` first removes the show's existing notes; otherwise
    /// notes identical to one already there are skipped.
    pub fn import(
        &self,
        incoming: Vec<Note>,
        scope: &str,
        scope_name: &str,
        cues: &[(String, String, String)],
        replace: bool,
        emit: &Arc<dyn Emit>,
    ) -> ImportSummary {
        let mut sum = ImportSummary::default();
        let mut inner = self.inner.lock().unwrap();
        if replace {
            let before = inner.notes.len();
            inner.notes.retain(|n| n.scope != scope);
            sum.removed = before - inner.notes.len();
            if let Some(a) = inner.active.get_mut(scope) {
                *a = ActiveNote::default();
            }
        }
        for mut n in incoming {
            if let Some((id, num, name)) = cues.iter().find(|(id, _, _)| *id == n.cue_id) {
                (n.cue_id, n.cue_number, n.cue_name) = (id.clone(), num.clone(), name.clone());
            } else if let Some((id, num, name)) =
                cues.iter().find(|(_, num, _)| !num.is_empty() && *num == n.cue_number)
            {
                (n.cue_id, n.cue_number, n.cue_name) = (id.clone(), num.clone(), name.clone());
                sum.by_number += 1;
            } else {
                sum.unmatched.push(if n.cue_number.is_empty() { n.title.clone() } else { n.cue_number.clone() });
            }
            n.scope = scope.to_string();
            n.scope_name = scope_name.to_string();
            let dup = inner.notes.iter().any(|m| {
                m.scope == n.scope && m.cue_id == n.cue_id && m.title == n.title && m.body == n.body && m.trigger == n.trigger
            });
            if dup {
                sum.skipped += 1;
                continue;
            }
            n.id = uuid::Uuid::new_v4().to_string();
            n.updated_at = now_secs();
            inner.notes.push(n);
            sum.imported += 1;
        }
        self.save(&inner);
        self.emit_notes(&inner, emit);
        self.emit_active(&inner, emit);
        sum
    }

    /// Put a note up by hand (or clear with `None`) until the next cue changes it.
    pub fn activate(&self, scope: &str, note_id: Option<String>, emit: &Arc<dyn Emit>) {
        let mut inner = self.inner.lock().unwrap();
        let cue_id = note_id.as_ref().and_then(|id| inner.notes.iter().find(|n| &n.id == id)).map(|n| n.cue_id.clone());
        let a = inner.active.entry(scope.to_string()).or_default();
        a.note_id = note_id;
        a.cue_id = cue_id;
        a.inferred = false;
        a.manual = true;
        self.emit_active(&inner, emit);
    }

    pub fn on_cue_events(&self, events: &[CueEvent], index: &dyn CueIndex, emit: &Arc<dyn Emit>) {
        let mut inner = self.inner.lock().unwrap();
        let before = inner.active.clone();
        for e in events {
            match e {
                CueEvent::Fired { scope, cue_id } => {
                    if let Some(note) = resolve_fired(&inner.notes, scope, cue_id, index) {
                        let a = inner.active.entry(scope.clone()).or_default();
                        a.note_id = note;
                        a.cue_id = Some(cue_id.clone());
                        a.inferred = false;
                        a.manual = false;
                    }
                }
                // Standby only moves the "up next" preview (update_derived).
                CueEvent::Standby { .. } => {}
            }
            let scope = match e {
                CueEvent::Fired { scope, .. } | CueEvent::Standby { scope, .. } => scope,
            };
            update_derived(&mut inner, scope, index);
        }
        if inner.active != before {
            self.emit_active(&inner, emit);
        }
    }

    /// Called when a device's cue structure changes: refresh cue numbers/names
    /// shown on notes, the next-note preview, and mid-show inference.
    pub fn refresh_from(&self, index: &dyn CueIndex, emit: &Arc<dyn Emit>) {
        let mut inner = self.inner.lock().unwrap();
        let mut changed = false;
        for n in &mut inner.notes {
            if let Some((num, name)) = index.describe(&n.scope, &n.cue_id)
                && (n.cue_number != num || n.cue_name != name) {
                    n.cue_number = num;
                    n.cue_name = name;
                    changed = true;
                }
        }
        if changed {
            self.save(&inner);
            self.emit_notes(&inner, emit);
        }
        let before = inner.active.clone();
        // Only this device's shows: another device's cues aren't in `index`,
        // and recomputing them here would wipe their next-note preview.
        let scopes: Vec<String> = {
            let mut s: Vec<String> = inner.notes.iter().map(|n| n.scope.clone()).filter(|s| index.owns(s)).collect();
            s.sort();
            s.dedup();
            s
        };
        for scope in scopes {
            update_derived(&mut inner, &scope, index);
        }
        if inner.active != before {
            self.emit_active(&inner, emit);
        }
    }
}

/// Which GO note is in effect after `cue_id` fires. `None` = no change
/// (the cue is not in a list that has notes); `Some(None)` = no note.
/// The note in effect after `cue_id` fires: the latest note at or before it in
/// its list. `None` when that list has no notes (leave the current note alone).
fn resolve_fired(notes: &[Note], scope: &str, cue_id: &str, index: &dyn CueIndex) -> Option<Option<String>> {
    let go = || notes.iter().filter(|n| n.scope == scope);
    if let Some(n) = go().find(|n| n.cue_id == cue_id) {
        return Some(Some(n.id.clone()));
    }
    let (list, pos) = index.locate(scope, cue_id)?;
    let mut in_list = go().filter_map(|n| index.locate(scope, &n.cue_id).filter(|(l, _)| *l == list).map(|(_, p)| (p, n)));
    let mut any = false;
    let mut best: Option<(usize, &Note)> = None;
    for (p, n) in in_list.by_ref() {
        any = true;
        if p <= pos && best.is_none_or(|(bp, _)| p >= bp) {
            best = Some((p, n));
        }
    }
    if !any {
        return None;
    }
    Some(best.map(|(_, n)| n.id.clone()))
}

/// Recompute next-note preview and, if nothing has fired yet, infer the current note.
fn update_derived(inner: &mut Inner, scope: &str, index: &dyn CueIndex) {
    let standby = index.standby(scope);
    let mut positions: Vec<(String, usize)> = standby.iter().filter_map(|c| index.locate(scope, c)).collect();
    positions.sort();

    let located: Vec<(&Note, String, usize)> = inner
        .notes
        .iter()
        .filter(|n| n.scope == scope)
        .filter_map(|n| index.locate(scope, &n.cue_id).map(|(l, p)| (n, l, p)))
        .collect();

    // Next note: first note at/after the standby cue in the same list.
    let mut next: Option<(usize, String)> = None;
    for (list, pos) in &positions {
        for (n, l, p) in &located {
            if l == list && p >= pos && next.as_ref().is_none_or(|(bp, _)| p < bp) {
                next = Some((*p, n.id.clone()));
            }
        }
    }

    // Inference: latest note strictly before the standby cue.
    let mut inferred: Option<(usize, String)> = None;
    for (list, pos) in &positions {
        for (n, l, p) in &located {
            if l == list && p < pos && inferred.as_ref().is_none_or(|(bp, _)| p >= bp) {
                inferred = Some((*p, n.id.clone()));
            }
        }
    }

    // No standby cue (e.g. TheatreMix, which never reports one): the next note
    // is the first one after the cue that fired last.
    if positions.is_empty()
        && let Some((list, pos)) = inner.active.get(scope).and_then(|a| a.cue_id.as_ref()).and_then(|c| index.locate(scope, c))
    {
        for (n, l, p) in &located {
            if *l == list && *p > pos && next.as_ref().is_none_or(|(bp, _)| p < bp) {
                next = Some((*p, n.id.clone()));
            }
        }
    }

    let had_note_entry = inner.active.contains_key(scope);
    if !had_note_entry && positions.is_empty() {
        return;
    }
    let a = inner.active.entry(scope.to_string()).or_default();
    a.next_note_id = next.map(|(_, id)| id).filter(|id| a.note_id.as_ref() != Some(id));
    let nothing_observed = a.cue_id.is_none() && !a.manual;
    if nothing_observed {
        a.note_id = inferred.map(|(_, id)| id);
        a.inferred = a.note_id.is_some();
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One cue list: cues "1".."12" in order; standby is settable.
    struct List {
        standby: Option<String>,
    }
    impl CueIndex for List {
        fn owns(&self, scope: &str) -> bool {
            scope == "W"
        }
        fn locate(&self, scope: &str, cue: &str) -> Option<(String, usize)> {
            if scope != "W" {
                return None;
            }
            // "cart" cues live outside the main list
            if cue.starts_with("cart") {
                return Some(("CART".into(), 0));
            }
            cue.parse::<usize>().ok().map(|n| ("L".into(), n))
        }
        fn standby(&self, _: &str) -> Vec<String> {
            self.standby.iter().cloned().collect()
        }
        fn describe(&self, _: &str, cue: &str) -> Option<(String, String)> {
            Some((cue.into(), format!("Cue {cue}")))
        }
    }

    struct Null;
    impl Emit for Null {
        fn emit(&self, _: &str, _: serde_json::Value) {}
    }

    fn setup() -> (Arc<Notes>, Arc<dyn Emit>) {
        let emit: Arc<dyn Emit> = Arc::new(Null);
        let notes = Notes::new(None);
        for (id, cue) in [("n3", "3"), ("n9", "9")] {
            notes.upsert(
                Note {
                    id: id.into(),
                    scope: "W".into(),
                    scope_name: String::new(),
                    cue_id: cue.into(),
                    cue_number: String::new(),
                    cue_name: String::new(),
                    trigger: Trigger::Go,
                    title: format!("note {cue}"),
                    body: String::new(),
                    updated_at: 0,
                },
                &emit,
            );
        }
        (notes, emit)
    }

    fn fire(n: &Notes, e: &Arc<dyn Emit>, idx: &List, cue: &str) -> Option<String> {
        n.on_cue_events(&[CueEvent::Fired { scope: "W".into(), cue_id: cue.into() }], idx, e);
        n.inner.lock().unwrap().active.get("W").and_then(|a| a.note_id.clone())
    }

    #[test]
    fn note_holds_until_next_note_cue() {
        let (n, e) = setup();
        let idx = List { standby: None };
        assert_eq!(fire(&n, &e, &idx, "1"), None);
        assert_eq!(fire(&n, &e, &idx, "3").as_deref(), Some("n3"));
        for c in ["4", "5", "6", "7", "8"] {
            assert_eq!(fire(&n, &e, &idx, c).as_deref(), Some("n3"), "after cue {c}");
        }
        assert_eq!(fire(&n, &e, &idx, "9").as_deref(), Some("n9"));
        assert_eq!(fire(&n, &e, &idx, "12").as_deref(), Some("n9"));
        // rehearsal jump back
        assert_eq!(fire(&n, &e, &idx, "5").as_deref(), Some("n3"));
        // a cart cue elsewhere does not disturb the note
        assert_eq!(fire(&n, &e, &idx, "cart1").as_deref(), Some("n3"));
    }

    #[test]
    fn infers_mid_show_and_previews_next() {
        let (n, e) = setup();
        let idx = List { standby: Some("6".into()) };
        n.refresh_from(&idx, &e);
        let a = n.inner.lock().unwrap().active.get("W").cloned().unwrap();
        assert_eq!(a.note_id.as_deref(), Some("n3"));
        assert!(a.inferred);
        assert_eq!(a.next_note_id.as_deref(), Some("n9"));
    }

    #[test]
    fn note_added_on_the_standby_cue_shows_as_next_after_refresh() {
        let (n, e) = setup();
        let idx = List { standby: Some("9".into()) };
        n.delete("n9", &e);
        n.refresh_from(&idx, &e);
        assert_eq!(n.inner.lock().unwrap().active["W"].next_note_id, None);
        // Add a note on the cue that's already on standby (what SaveNote does,
        // followed by each device refreshing).
        let mut nine = n.inner.lock().unwrap().notes[0].clone();
        nine.id = "n9".into();
        nine.cue_id = "9".into();
        n.upsert(nine, &e);
        n.refresh_from(&idx, &e);
        assert_eq!(n.inner.lock().unwrap().active["W"].next_note_id.as_deref(), Some("n9"));
    }

    #[test]
    fn refresh_from_one_device_leaves_other_devices_notes_alone() {
        let (n, e) = setup();
        // A note in another device's show, with its next-note preview set.
        let mut other = n.inner.lock().unwrap().notes[0].clone();
        other.id = "x10".into();
        other.scope = "eos:Show".into();
        other.cue_id = "1/10".into();
        n.upsert(other, &e);
        n.inner.lock().unwrap().active.insert(
            "eos:Show".into(),
            ActiveNote { next_note_id: Some("x10".into()), ..Default::default() },
        );
        // A refresh from the device holding scope "W" must not touch it.
        n.refresh_from(&List { standby: Some("6".into()) }, &e);
        assert_eq!(n.inner.lock().unwrap().active["eos:Show"].next_note_id.as_deref(), Some("x10"));
    }

    #[test]
    fn without_standby_next_note_follows_last_fired_cue() {
        let (n, e) = setup();
        let idx = List { standby: None };
        assert_eq!(fire(&n, &e, &idx, "4").as_deref(), Some("n3"));
        let a = n.inner.lock().unwrap().active["W"].clone();
        assert_eq!(a.next_note_id.as_deref(), Some("n9"));
    }

    #[test]
    fn standby_note_is_up_next_until_its_cue_fires() {
        let (n, e) = setup();
        let mut note = n.inner.lock().unwrap().notes[1].clone();
        note.trigger = Trigger::Standby;
        n.upsert(note, &e);
        let idx = List { standby: Some("9".into()) };
        assert_eq!(fire(&n, &e, &idx, "3").as_deref(), Some("n3"));
        // Cue 9 on standby: its note is up next, and cue 3's note stays in effect.
        n.on_cue_events(&[CueEvent::Standby { scope: "W".into(), cue_id: Some("9".into()) }], &idx, &e);
        let a = n.inner.lock().unwrap().active["W"].clone();
        assert_eq!((a.note_id.as_deref(), a.next_note_id.as_deref()), (Some("n3"), Some("n9")));
        assert_eq!(fire(&n, &e, &idx, "9").as_deref(), Some("n9"));
    }

    #[test]
    fn import_rebinds_by_id_then_number() {
        let (n, e) = setup();
        let file = n.inner.lock().unwrap().notes.clone(); // notes on cues "3" and "9" in scope W
        let mut stray = file[0].clone();
        stray.cue_id = "gone".into();
        stray.cue_number = "42".into();
        // Target show: cue 3 has the same id; cue 9 has a new id but the same number.
        let cues = vec![
            ("3".to_string(), "3".to_string(), "Three".to_string()),
            ("new9".to_string(), "9".to_string(), "Nine".to_string()),
        ];
        let mut incoming = file.clone();
        incoming[1].cue_number = "9".into();
        incoming.push(stray);
        let sum = n.import(incoming, "W2", "Copy", &cues, false, &e);
        assert_eq!(sum.imported, 3);
        assert_eq!(sum.by_number, 1);
        assert_eq!(sum.unmatched, vec!["42".to_string()]);
        let notes = n.inner.lock().unwrap().notes.clone();
        let w2: Vec<&Note> = notes.iter().filter(|x| x.scope == "W2").collect();
        assert!(w2.iter().any(|x| x.cue_id == "new9" && x.cue_name == "Nine"));
        // Loading the same file again adds nothing; replace swaps the show's notes.
        let again = n.import(w2.iter().map(|x| (*x).clone()).collect(), "W2", "Copy", &cues, false, &e);
        assert_eq!((again.imported, again.skipped), (0, 3));
        let rep = n.import(vec![file[0].clone()], "W2", "Copy", &cues, true, &e);
        assert_eq!((rep.removed, rep.imported), (3, 1));
    }

    #[test]
    fn renumbered_cue_updates_note_label() {
        let (n, e) = setup();
        n.refresh_from(&List { standby: None }, &e);
        let notes = n.inner.lock().unwrap().notes.clone();
        assert_eq!(notes[0].cue_name, "Cue 3");
    }
}
