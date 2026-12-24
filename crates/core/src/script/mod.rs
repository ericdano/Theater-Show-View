//! Scripts: a play or musical as a list of blocks (headings, speeches, lyrics,
//! stage directions), imported from PDF or Word and marked with cues.
//!
//! The model and the parser are always built (every client shows scripts);
//! reading PDF and Word files needs the `script-import` feature (computers only).
//! docs/preparing-scripts.md tells people how to format a script for this parser.

// Without the import feature only the tests drive the parser.
#![cfg_attr(not(feature = "script-import"), allow(dead_code))]

use serde::{Deserialize, Serialize};

pub mod store;
pub mod tags;

#[cfg(feature = "script-import")]
mod docx;
#[cfg(feature = "script-import")]
pub mod export;
#[cfg(feature = "script-import")]
mod pdf;

/// A whole script.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    pub title: String,
    /// The file it was imported from.
    pub source: String,
    pub blocks: Vec<Block>,
    /// Cue tags typed into the file (`{LX 12}`, `{DA 3: …}`), taken out of the
    /// text on import and placed as cue marks when the script is saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<tags::Tag>,
}

/// One paragraph of the script.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    /// Stable: cues point at it, and editing the text keeps it.
    pub id: u32,
    pub kind: BlockKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Lyric lines are separated by '\n'.
    pub text: String,
    /// Page in the source PDF; 0 when unknown (Word files).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub page: u32,
    /// Blocks with the same number were printed side by side (sung or spoken at once).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel: Option<u32>,
    /// In a side-by-side group: 0 for the left column, 1 for the right.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub column: u8,
    /// Song number ("Song #12").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum BlockKind {
    /// Title page, before the first act or scene.
    Title,
    Act,
    Scene,
    Song,
    /// Underscore or incidental music.
    Underscore,
    /// "Blackout", "Lighting shift, scene change".
    Transition,
    Direction,
    Dialogue,
    Lyric,
}

/// A character (or group) with how many blocks they speak or sing.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Character {
    pub name: String,
    pub blocks: usize,
}

impl Script {
    /// Everyone who speaks, most lines first. Group labels ("Ivy, Rose and Pearl")
    /// count for each person as well as for the group; spellings that differ only
    /// in capitals are one character, named the commonest way.
    pub fn characters(&self) -> Vec<Character> {
        use std::collections::HashMap;
        let mut counts: HashMap<String, (HashMap<String, usize>, usize)> = HashMap::new();
        let mut add = |name: &str| {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            let e = counts.entry(name.to_lowercase()).or_default();
            *e.0.entry(name.to_string()).or_default() += 1;
            e.1 += 1;
        };
        for b in &self.blocks {
            let Some(label) = &b.speaker else { continue };
            let names = split_names(label);
            if names.len() > 1 {
                add(label);
            }
            for n in names {
                add(&n);
            }
        }
        let mut out: Vec<Character> = counts
            .into_values()
            .map(|(spellings, n)| {
                let name = spellings.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|s| s.0).unwrap_or_default();
                Character { name, blocks: n }
            })
            .collect();
        out.sort_by(|a, b| b.blocks.cmp(&a.blocks).then(a.name.cmp(&b.name)));
        out
    }
}

/// "Ivy, Rose and Pearl" -> [Ivy, Rose, Pearl]; "Felix (as Hazel)" -> [Felix].
pub fn split_names(label: &str) -> Vec<String> {
    let mut s = String::new();
    let mut depth = 0;
    for c in label.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => s.push(c),
            _ => {}
        }
    }
    s.replace(" and ", ",").replace(" & ", ",").replace('/', ",")
        .split(',')
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// Reads a PDF or Word (.docx) file, picked by the file name.
#[cfg(feature = "script-import")]
pub fn import(file_name: &str, bytes: Vec<u8>) -> Result<Script, String> {
    let lower = file_name.to_lowercase();
    let items = if lower.ends_with(".pdf") {
        pdf::items(bytes)?
    } else if lower.ends_with(".docx") {
        docx::items(&bytes)?
    } else {
        return Err("choose a PDF or Word (.docx) file".into());
    };
    let mut script = parse(items);
    script.source = file_name.to_string();
    script.tags = tags::take(&mut script);
    if script.blocks.iter().all(|b| b.kind == BlockKind::Title) {
        return Err(if lower.ends_with(".pdf") {
            "no script text found; if this PDF is a scan, ask for the original file".into()
        } else {
            "no script text found in this file".into()
        });
    }
    Ok(script)
}

// ----- The parser ---------------------------------------------------------
//
// The PDF and Word readers turn a file into `Item`s: lines of styled text, and
// side-by-side sections. The parser works out what each line is.

/// A piece of a line in one style.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub page: u32,
    pub runs: Vec<Run>,
    /// Centred on the page.
    pub centered: bool,
    /// Continues the paragraph above (a wrapped line, or a line break in Word).
    pub joins: bool,
}

impl Line {
    fn text(&self) -> String {
        tidy(&self.runs.iter().map(|r| r.text.as_str()).collect::<String>())
    }
    fn all_bold(&self) -> bool {
        self.runs.iter().filter(|r| !r.text.trim().is_empty()).all(|r| r.bold)
    }
}

pub(crate) enum Item {
    Line(Line),
    /// Two columns read at the same time. `continues` when it carries on the
    /// previous section across a page break.
    Columns { left: Vec<Line>, right: Vec<Line>, continues: bool },
}

/// Collapses white space and undoes typographic ligatures.
pub(crate) fn tidy(s: &str) -> String {
    let s = s.replace('ﬂ', "fl").replace('ﬁ', "fi").replace('ﬀ', "ff").replace('ﬃ', "ffi").replace('ﬄ', "ffl");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn heading(text: &str) -> Option<(BlockKind, Option<u32>)> {
    let up = tags::untagged(text).to_uppercase();
    if up.starts_with("ACT ") || up == "INTERMISSION" {
        return Some((BlockKind::Act, None));
    }
    if let Some(n) = up.strip_prefix("SCENE ")
        && !n.trim().is_empty()
        && n.trim().chars().all(|c| c.is_ascii_digit())
    {
        return Some((BlockKind::Scene, n.trim().parse().ok()));
    }
    let (kind, rest) = match up.strip_prefix("UNDERSCORE") {
        Some(r) => (BlockKind::Underscore, r.trim_start()),
        None => (BlockKind::Song, up.as_str()),
    };
    let r = rest.strip_prefix("SONG")?.trim_start().strip_prefix('#')?;
    let number = r.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok());
    number.map(|n| (kind, Some(n)))
}

fn is_lyric(text: &str) -> bool {
    // A cue tag's note ("{DA 3: Tables on}") says nothing about the line.
    let letters: Vec<char> = tags::untagged(text).chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 3 && letters.iter().filter(|c| c.is_uppercase()).count() * 100 > letters.len() * 85
}

/// "Ruby:", "Felix (as Hazel):", "Marigold (to Otto):", "Walt: It's late".
/// Returns the name, any italic note inside the label, and the rest of the line.
fn speaker_label(l: &Line) -> Option<(String, String, Vec<Run>)> {
    let mut name = String::new();
    let mut note = String::new();
    let mut i = 0;
    let mut colon = false;
    while i < l.runs.len() && !colon {
        let r = &l.runs[i];
        let t = r.text.as_str();
        if t.trim().is_empty() && !name.trim().is_empty() {
            // A space between the name and a note, in the regular font.
            if !r.italic && !r.bold {
                name.push(' ');
            }
        } else if r.italic {
            // A note: only inside the label if a bold part follows.
            if !l.runs[i + 1..].iter().any(|n| n.bold && !n.italic) && !t.trim_end().ends_with(':') {
                break;
            }
            match t.find(':') {
                Some(k) => {
                    note.push_str(&t[..k]);
                    colon = true;
                }
                None => note.push_str(t),
            }
        } else if r.bold || (t.trim_start().starts_with(':') && !name.trim().is_empty()) {
            match t.find(':') {
                Some(k) => {
                    name.push_str(&t[..k]);
                    colon = true;
                    let after = &t[k + 1..];
                    if !after.trim().is_empty() {
                        // "Walt: It's late" in one bold run is rare; keep what follows.
                        let mut rest = vec![Run { text: after.to_string(), ..r.clone() }];
                        rest.extend(l.runs[i + 1..].iter().cloned());
                        return finish(name, note, rest);
                    }
                }
                None => name.push_str(t),
            }
        } else {
            break;
        }
        i += 1;
    }
    if !colon {
        return None;
    }
    finish(name, note, l.runs[i..].to_vec())
}

fn finish(name: String, note: String, rest: Vec<Run>) -> Option<(String, String, Vec<Run>)> {
    let name = without_contd(&tidy(&name));
    if name.is_empty() || name.chars().count() > 60 || heading(&name).is_some() {
        return None;
    }
    Some((name, tidy(&note), rest))
}

/// "RUBY (CONT'D)" and "Ruby [continued]" are Ruby.
fn without_contd(name: &str) -> String {
    let lower = name.to_lowercase().replace('’', "'");
    for open in ['(', '['] {
        if let Some(k) = lower.rfind(open) {
            let inner = lower[k + 1..].trim_end_matches([')', ']']).trim();
            if matches!(inner, "cont'd" | "contd" | "cont" | "cont." | "continued" | "continuing") {
                return name[..k].trim_end().to_string();
            }
        }
    }
    name.to_string()
}

struct Parser {
    blocks: Vec<Block>,
    speaker: Option<String>,
    started: bool,
    parallel: Option<u32>,
    column: u8,
    groups: u32,
    /// A bold line without a colon: maybe the first half of a wrapped speaker label.
    pending: Option<Line>,
}

impl Parser {
    fn push(&mut self, page: u32, kind: BlockKind, text: String, number: Option<u32>, join: bool) {
        let text = tidy_keep_lines(&text);
        if text.is_empty() {
            return;
        }
        let kind = if self.started { kind } else { BlockKind::Title };
        let speaker = match kind {
            BlockKind::Dialogue | BlockKind::Lyric => self.speaker.clone(),
            _ => None,
        };
        if join
            && let Some(b) = self.blocks.last_mut()
            && b.kind == kind
            // Each title-page line (title, authors, credits) is its own block.
            && kind != BlockKind::Title
            && b.speaker == speaker
            && b.parallel == self.parallel
            && b.column == self.column
            && number.is_none()
        {
            b.text.push(if matches!(kind, BlockKind::Lyric | BlockKind::Title) { '\n' } else { ' ' });
            b.text.push_str(&text);
            return;
        }
        let id = self.blocks.len() as u32 + 1;
        self.blocks.push(Block { id, kind, speaker, text, page, parallel: self.parallel, column: self.column, number });
    }

    fn line(&mut self, l: &Line) {
        let held = self.pending.take();
        if let Some(first) = held {
            let mut both = first.clone();
            if let Some(r) = both.runs.last_mut()
                && !r.text.ends_with(char::is_whitespace)
            {
                r.text.push(' ');
            }
            both.runs.extend(l.runs.iter().cloned());
            if speaker_label(&both).is_some() {
                return self.line_inner(&both, false);
            }
            self.line_inner(&first, true);
        }
        self.line_inner(l, false);
    }

    fn line_inner(&mut self, l: &Line, flushing: bool) {
        let text = l.text();
        if text.is_empty() {
            return;
        }
        if let Some((kind, number)) = heading(&text) {
            match kind {
                BlockKind::Act | BlockKind::Scene => {
                    self.started = true;
                    self.speaker = None;
                }
                // Songs often begin with new singers; underscores run under a speech.
                BlockKind::Song => self.speaker = None,
                _ => {}
            }
            // "Song #3 Flour on My Hands (in Hazel's dream)": the italic tail is a direction.
            let plain = tidy(&l.runs.iter().filter(|r| !r.italic).map(|r| r.text.as_str()).collect::<String>());
            let note = tidy(&l.runs.iter().filter(|r| r.italic).map(|r| r.text.as_str()).collect::<String>());
            let (title, note) = if heading(&plain).is_some() { (plain, note) } else { (text.clone(), String::new()) };
            self.push(l.page, kind, title, number, false);
            if !note.is_empty() {
                self.push(l.page, BlockKind::Direction, note, None, false);
            }
            return;
        }
        if l.centered && l.all_bold() && self.started {
            self.push(l.page, BlockKind::Transition, text.trim_end_matches(':').to_string(), None, l.joins);
            return;
        }
        if let Some((name, note, rest)) = speaker_label(l) {
            self.speaker = Some(name);
            if !note.is_empty() {
                self.push(l.page, BlockKind::Direction, note, None, false);
            }
            return self.content(l.page, &rest, false);
        }
        if !flushing && l.all_bold() && !text.ends_with(':') && text.chars().count() < 80 && self.started {
            self.pending = Some(l.clone());
            return;
        }
        if flushing || (l.all_bold() && text.ends_with(':') && self.started) {
            // A bold line that names no one: a heading of some sort.
            return self.push(l.page, BlockKind::Transition, text.trim_end_matches(':').to_string(), None, false);
        }
        self.content(l.page, &l.runs, l.joins);
    }

    fn content(&mut self, page: u32, runs: &[Run], joins: bool) {
        // Split into italic (direction) and regular (spoken or sung) stretches.
        let mut parts: Vec<(bool, String)> = Vec::new();
        for r in runs {
            match parts.last_mut() {
                Some((it, s)) if *it == r.italic => s.push_str(&r.text),
                _ => parts.push((r.italic, r.text.clone())),
            }
        }
        // A lone "(" or ")" in the regular font belongs to the italic direction beside it.
        let mut k = 0;
        while k < parts.len() {
            let t = parts[k].1.trim();
            if parts.len() > 1 && !parts[k].0 && !t.is_empty() && t.chars().all(|c| "()[]".contains(c)) {
                let (_, t) = parts.remove(k);
                if k < parts.len() {
                    parts[k].1.insert_str(0, &t);
                } else {
                    parts[k - 1].1.push_str(&t);
                }
                continue;
            }
            k += 1;
        }
        let mut first = true;
        for (italic, s) in parts {
            let s = tidy(&s);
            if s.is_empty() {
                continue;
            }
            let bare = tags::untagged(&s);
            let kind = if italic || (bare.starts_with('(') && bare.ends_with(')')) {
                BlockKind::Direction
            } else if is_lyric(&s) {
                BlockKind::Lyric
            } else if self.speaker.is_none() {
                // Text nobody speaks: "A small river town" under a scene heading.
                BlockKind::Direction
            } else {
                BlockKind::Dialogue
            };
            self.push(page, kind, s, None, joins && first);
            first = false;
        }
    }

    fn flush(&mut self) {
        if let Some(l) = self.pending.take() {
            self.line_inner(&l, true);
        }
    }
}

/// Like `tidy`, but keeps line breaks.
fn tidy_keep_lines(s: &str) -> String {
    s.lines().map(tidy).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

pub(crate) fn parse(items: Vec<Item>) -> Script {
    let mut p = Parser { blocks: vec![], speaker: None, started: false, parallel: None, column: 0, groups: 0, pending: None };
    // Speakers at the end of the last side-by-side section, for one that carries on.
    let mut last_columns: Option<(u32, Option<String>, Option<String>)> = None;
    for item in items {
        match item {
            Item::Line(l) => {
                p.line(&l);
                last_columns = None;
            }
            Item::Columns { left, right, continues } => {
                p.flush();
                let (group, start) = match (&last_columns, continues) {
                    (Some((g, ls, rs)), true) => (*g, [ls.clone(), rs.clone()]),
                    _ => {
                        p.groups += 1;
                        (p.groups, [p.speaker.clone(), p.speaker.clone()])
                    }
                };
                let mut ended = vec![];
                for (side, (col, who)) in [left, right].into_iter().zip(start).enumerate() {
                    p.parallel = Some(group);
                    p.column = side as u8;
                    p.speaker = who;
                    for (n, l) in col.iter().enumerate() {
                        // A bold line heading a column names its singers, colon or not.
                        let mut l = l.clone();
                        if n == 0 && l.all_bold() && !l.text().ends_with(':') && heading(&l.text()).is_none() {
                            l.runs.push(Run { text: ":".into(), bold: true, italic: false });
                        }
                        p.line(&l);
                    }
                    p.flush();
                    ended.push(p.speaker.clone());
                }
                p.parallel = None;
                p.column = 0;
                // Text after the section usually continues the right-hand speaker.
                last_columns = Some((group, ended[0].clone(), ended[1].clone()));
            }
        }
    }
    p.flush();
    let title = p.blocks.iter().find(|b| b.kind == BlockKind::Title).map(|b| b.text.lines().next().unwrap_or("").to_string()).unwrap_or_default();
    Script { title, source: String::new(), blocks: p.blocks, tags: Vec::new() }
}

#[cfg(test)]
mod tests;
