//! Cue tags typed into a script before it is imported, so a stage manager can
//! mark it up offline in Word, Google Docs or Pages (or a PDF made from them).
//!
//! A tag sits where the cue is called, in curly braces:
//!
//! * `{LX 12}` a lightboard (Eos) cue, `{SQ 4}` a QLab cue, `{VX 2}` a QLab
//!   video cue, `{TM 14}` a TheatreMix cue;
//! * `{DA 3}` Deck Crew A's cue 3 (`DB`, `DC`… for crews B, C…), a cue no
//!   device runs.
//!
//! A Deck Crew note can follow a colon: `{DA 3: Scene change | Bring out the
//! tables}` (title, then the note after `|`; with no `|` it is all title).
//! `standby` after the number flags the note before the GO:
//! `{SQ 4 standby: Get ready | Mic off}`.
//!
//! On import the tags are taken out of the text and kept with the script
//! ([`Script::tags`](super::Script)), each at its block and character offset;
//! the engine then places them as cue marks (see `ScriptStore::place_tags`).
//! Anything in braces that isn't a tag stays in the text.

use serde::{Deserialize, Serialize};

use super::Script;

/// A cue tag found in the script.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Tag {
    pub block_id: u32,
    /// Character offset in the block's text (after the tags are taken out).
    pub at: u32,
    /// As typed, upper case: LX, SQ, VX, TM, DA, DB…
    pub label: String,
    /// "eos", "qlab", "theatremix", or "crew" for a Deck Crew cue.
    pub kind: String,
    /// The Deck Crew's letter (A, B…), for a crew cue.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub crew: String,
    pub number: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub standby: bool,
    /// The tag as written, for messages.
    pub text: String,
}

impl Tag {
    pub fn has_note(&self) -> bool {
        !self.title.is_empty() || !self.body.is_empty()
    }
}

/// Read one tag's inside (without the braces), or `None` if it isn't a tag.
fn read(inside: &str) -> Option<Tag> {
    let (head, note) = match inside.split_once(':') {
        Some((h, n)) => (h.trim(), Some(n.trim())),
        None => (inside.trim(), None),
    };
    let mut words = head.split_whitespace();
    let first = words.next()?.to_uppercase();
    // "LX12" as well as "LX 12".
    let (label, mut number) = match first.find(|c: char| c.is_ascii_digit()) {
        Some(i) if i > 0 => (first[..i].to_string(), first[i..].to_string()),
        _ => (first, String::new()),
    };
    let (kind, crew) = match label.as_str() {
        "LX" => ("eos", String::new()),
        "SQ" | "VX" => ("qlab", String::new()),
        "TM" => ("theatremix", String::new()),
        l if l.len() == 2 && l.starts_with('D') && l.as_bytes()[1].is_ascii_uppercase() => ("crew", l[1..].to_string()),
        _ => return None,
    };
    let mut standby = false;
    for w in words {
        if w.eq_ignore_ascii_case("standby") {
            standby = true;
        } else if number.is_empty() {
            number = w.to_string();
        } else {
            return None; // more words than a tag has: ordinary text in braces
        }
    }
    // A device cue needs its number; a Deck Crew cue can go by its note alone.
    if number.is_empty() && (kind != "crew" || note.is_none_or(str::is_empty)) {
        return None;
    }
    let (title, body) = match note {
        Some(n) => match n.split_once('|') {
            Some((t, b)) => (t.trim().to_string(), b.trim().to_string()),
            None => (n.to_string(), String::new()),
        },
        None => Default::default(),
    };
    Some(Tag { label, kind: kind.into(), crew, number, title, body, standby, ..Tag::default() })
}

/// The text with its cue tags taken out (for telling what kind of line it is).
pub(super) fn untagged(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|c| open + c) else { break };
        out.push_str(&rest[..open]);
        if read(&rest[open + 1..close]).is_none() {
            out.push_str(&rest[open..=close]);
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    if out.len() == text.len() { out } else { super::tidy_keep_lines(&out) }
}

/// Write a cue tag, the way [`take`] reads it: `{LX 12}`,
/// `{DA 3 standby: Title | text}`. `None` if it can't be written as a tag
/// (a device cue with no number, a Deck Crew cue with neither number nor note).
pub fn write(label: &str, number: &str, standby: bool, title: &str, body: &str) -> Option<String> {
    // Braces end the tag, and a tag sits in one line of text.
    let clean = |s: &str| tidy(&s.replace('{', "(").replace('}', ")"));
    let number: String = number.chars().filter(|c| !c.is_whitespace() && !matches!(c, ':' | '{' | '}' | '|')).collect();
    let title = clean(title).replace('|', "/");
    let body = clean(body);
    let mut out = format!("{{{label}");
    if !number.is_empty() {
        out.push(' ');
        out.push_str(&number);
    }
    if standby && !(title.is_empty() && body.is_empty()) {
        out.push_str(" standby");
    }
    match (title.is_empty(), body.is_empty()) {
        (true, true) => {}
        (false, true) => out.push_str(&format!(": {title}")),
        // No title: the reader takes text with no "|" as the title.
        (true, false) => out.push_str(&format!(": {body}")),
        (false, false) => out.push_str(&format!(": {title} | {body}")),
    }
    out.push('}');
    // Read it back: anything that doesn't read as the same tag isn't written.
    let t = read(&out[1..out.len() - 1])?;
    (t.label == label && t.number == number).then_some(out)
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Take the cue tags out of a script's text. A block that held only tags is
/// removed, and its tags go to the start of the next block (or the end of the
/// one before, at the end of the script).
pub fn take(script: &mut Script) -> Vec<Tag> {
    let mut tags = Vec::new();
    // Tags from tag-only blocks, waiting for the next block.
    let mut waiting: Vec<Tag> = Vec::new();
    let mut keep = Vec::with_capacity(script.blocks.len());
    for mut b in std::mem::take(&mut script.blocks) {
        let mut found = Vec::new();
        let mut out = String::with_capacity(b.text.len());
        let mut rest = b.text.as_str();
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}').map(|c| open + c) else { break };
            out.push_str(&rest[..open]);
            let inside = &rest[open + 1..close];
            match read(inside) {
                Some(mut t) => {
                    t.text = format!("{{{inside}}}");
                    // The cue is called at the next word.
                    // A tag at the end of a lyric line: no space before the break.
                    if out.ends_with(' ') && rest[close + 1..].starts_with('\n') {
                        out.pop();
                    }
                    t.at = out.chars().count() as u32;
                    found.push(t);
                    // Two spaces would meet where the tag was: keep one. (A
                    // tag at the start of a lyric line follows a line break.)
                    if (out.is_empty() || out.ends_with([' ', '\n'])) && rest[close + 1..].starts_with(' ') {
                        rest = &rest[close + 2..];
                        continue;
                    }
                }
                None => out.push_str(&rest[open..=close]),
            }
            rest = &rest[close + 1..];
        }
        out.push_str(rest);
        let text = out.trim().to_string();
        // Offsets were counted before trimming the start.
        let lead = out.chars().count() - out.trim_start().chars().count();
        if text.is_empty() && !found.is_empty() {
            waiting.extend(found);
            continue;
        }
        let len = text.chars().count() as u32;
        for mut t in waiting.drain(..) {
            t.block_id = b.id;
            t.at = 0;
            tags.push(t);
        }
        for mut t in found {
            t.block_id = b.id;
            t.at = (t.at.saturating_sub(lead as u32)).min(len);
            tags.push(t);
        }
        b.text = text;
        keep.push(b);
    }
    if let Some(last) = keep.last() {
        let len = last.text.chars().count() as u32;
        for mut t in waiting {
            t.block_id = last.id;
            t.at = len;
            tags.push(t);
        }
    }
    script.blocks = keep;
    tags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{Block, BlockKind};

    fn block(id: u32, text: &str) -> Block {
        Block { id, kind: BlockKind::Dialogue, speaker: Some("AMOS".into()), text: text.into(), page: 0, parallel: None, column: 0, number: None }
    }

    #[test]
    fn reads_every_kind_of_tag() {
        let t = read("LX 12").unwrap();
        assert_eq!((t.kind.as_str(), t.label.as_str(), t.number.as_str()), ("eos", "LX", "12"));
        assert_eq!(read("sq4").unwrap().number, "4");
        assert_eq!(read("VX 2").unwrap().kind, "qlab");
        assert_eq!(read("TM 14.5").unwrap().kind, "theatremix");
        let d = read("DA 3: Scene change | Bring out the tables").unwrap();
        assert_eq!((d.kind.as_str(), d.crew.as_str(), d.number.as_str()), ("crew", "A", "3"));
        assert_eq!((d.title.as_str(), d.body.as_str()), ("Scene change", "Bring out the tables"));
        let s = read("SQ 4 standby: Mic off").unwrap();
        assert!(s.standby);
        assert_eq!((s.title.as_str(), s.body.as_str()), ("Mic off", ""));
        assert_eq!(read("DB: Fly out the drop").unwrap().number, "", "a crew cue can go by its note");
        // Not tags: ordinary text in braces stays.
        for not in ["LX", "pause", "LX 12 13", "QQ 4", "D 3", "SQ: note"] {
            assert!(read(not).is_none(), "{not}");
        }
    }

    #[test]
    fn takes_tags_out_of_the_text() {
        let mut s = Script {
            blocks: vec![
                block(1, "She lied to me. {LX 12} She told me he was a burglar."),
                block(2, "{SQ 4: Slap} Fred Casely? {a note in braces}"),
                block(3, "{DA 3: Scene change | Tables on}"),
                block(4, "Gone."),
                block(5, "{DB 1}"),
            ],
            ..Script::default()
        };
        let tags = take(&mut s);
        let texts: Vec<&str> = s.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["She lied to me. She told me he was a burglar.", "Fred Casely? {a note in braces}", "Gone."]);
        let at: Vec<(u32, u32, &str)> = tags.iter().map(|t| (t.block_id, t.at, t.label.as_str())).collect();
        // LX 12 before "She told", SQ 4 at the start, DA 3 moved to the next line, DB 1 at the end.
        assert_eq!(at, [(1, 16, "LX"), (2, 0, "SQ"), (4, 0, "DA"), (4, 5, "DB")]);
        assert_eq!(&s.blocks[0].text[16..], "She told me he was a burglar.");
        assert_eq!(tags[2].text, "{DA 3: Scene change | Tables on}");
    }
}
