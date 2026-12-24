//! A script with its cue marks as a Word (.docx) file, each mark written as a
//! cue tag (`{LX 12}`, `{DA 3: Scene change | Tables on}`) where it is called.
//!
//! The file is laid out the way docs/preparing-scripts.md asks for, so it
//! imports again as the same script: speakers in bold with a colon, stage
//! directions in italics, headings and transitions in bold, side-by-side
//! sections as two-column tables. A stage manager can mark it up offline and
//! import it again; marks already in the script are not placed twice.

use std::io::Write;

use serde::Serialize;

use super::store::{CREW_KIND, CREW_SCOPE, CueMark};
use super::{Block, BlockKind, Script, tags};
use crate::notes::{Note, Trigger};

/// What went into the file.
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    /// Cue tags written.
    pub tags: usize,
    /// Notes written in the tags.
    pub notes: usize,
    /// Notes left out: a tag holds one note, and timed notes have no tag.
    pub notes_left_out: usize,
    /// Marks that can't be written as a tag (a device cue with no number).
    pub marks_left_out: usize,
}

/// The tag for a cue mark, with the note it carries (if any), and how many of
/// its cue's other notes didn't fit.
fn tag_for(m: &CueMark, notes: &[Note]) -> (Option<String>, bool, usize) {
    let crew = m.device_kind == CREW_KIND;
    let label = if crew {
        format!("D{}", m.crew)
    } else {
        let known = |l: &str| matches!(l, "LX" | "SQ" | "VX" | "TM");
        let upper = m.label.trim().to_uppercase();
        let default = match m.device_kind.as_str() {
            "eos" => "LX",
            "qlab" => "SQ",
            "theatremix" => "TM",
            _ => return (None, false, 0),
        };
        // VX only for QLab; anything else the book calls it becomes the default.
        if known(&upper) && (upper != "VX" || default == "SQ") && (upper == "VX" || upper == default) { upper } else { default.to_string() }
    };
    let mine: Vec<&Note> = if crew {
        notes.iter().filter(|n| n.scope == CREW_SCOPE && n.cue_id == m.cue_id).collect()
    } else if m.cue_id.is_empty() {
        vec![]
    } else {
        notes.iter().filter(|n| n.scope == m.scope && n.cue_id == m.cue_id).collect()
    };
    // The note: an untimed one on the cue (a note that is up from the GO, or
    // its standby), or the one waiting for an unlinked cue.
    let untimed: Vec<&&Note> = mine.iter().filter(|n| !n.timed()).collect();
    let (title, body, standby) = match (untimed.first(), &m.note) {
        (Some(n), _) => (n.title.clone(), n.body.clone(), n.trigger == Trigger::Standby),
        (None, Some(w)) => (w.title.clone(), w.body.clone(), w.standby),
        // A Deck Crew cue with no number goes by what it says.
        (None, None) if crew && m.cue_number.is_empty() => (m.cue_name.clone(), String::new(), false),
        _ => Default::default(),
    };
    let has_note = !title.trim().is_empty() || !body.trim().is_empty();
    let left_out = mine.len() - usize::from(has_note && !untimed.is_empty());
    (tags::write(&label, &m.cue_number, standby, &title, &body), has_note, left_out)
}

/// The block's text with its tags put in at their places.
fn tagged(b: &Block, marks: &[(u32, String)]) -> Vec<(String, bool)> {
    // (text, is a tag) pieces.
    let chars: Vec<char> = b.text.chars().collect();
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut from = 0usize;
    for (at, tag) in marks {
        let at = (*at as usize).min(chars.len());
        if at > from {
            out.push((chars[from..at].iter().collect(), false));
            from = at;
        }
        // A space between the tag and the word it is called on.
        let before = out.last().is_some_and(|(t, is_tag)| *is_tag || !(t.ends_with([' ', '\n'])));
        let text = if before && at > 0 { format!(" {tag}") } else { tag.clone() };
        out.push((text, true));
    }
    let rest: String = chars[from..].iter().collect();
    if !rest.is_empty() {
        let sep = if out.is_empty() || rest.starts_with([' ', '\n']) { "" } else { " " };
        out.push((format!("{sep}{rest}"), false));
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// One run; "\n" becomes a line break.
fn run(text: &str, bold: bool, italic: bool, tag: bool) -> String {
    let mut props = String::new();
    if bold {
        props.push_str("<w:b/>");
    }
    if italic {
        props.push_str("<w:i/>");
    }
    if tag {
        // Easy to spot on the page; colour isn't read on import.
        props.push_str(r#"<w:color w:val="C00000"/><w:highlight w:val="yellow"/>"#);
    }
    let mut out = String::new();
    for (i, piece) in text.split('\n').enumerate() {
        let br = if i > 0 { "<w:br/>" } else { "" };
        out.push_str(&format!(r#"<w:r><w:rPr>{props}</w:rPr>{br}<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(piece)));
    }
    out
}

fn para(runs: &str, centered: bool) -> String {
    let jc = if centered { r#"<w:jc w:val="center"/>"# } else { "" };
    format!(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="200"/>{jc}</w:pPr>{runs}</w:p>"#)
}

/// One block as a paragraph.
fn block(b: &Block, marks: &[(u32, String)]) -> String {
    let pieces = tagged(b, marks);
    let (bold, italic, centered) = match b.kind {
        BlockKind::Title => (false, false, true),
        BlockKind::Act | BlockKind::Scene | BlockKind::Song | BlockKind::Underscore => (true, false, false),
        BlockKind::Transition => (true, false, true),
        BlockKind::Direction => (false, true, false),
        BlockKind::Dialogue | BlockKind::Lyric => (false, false, false),
    };
    let mut runs = String::new();
    if let (BlockKind::Dialogue | BlockKind::Lyric, Some(who)) = (b.kind, &b.speaker) {
        runs.push_str(&run(&format!("{who}:"), true, false, false));
        runs.push_str(&run(" ", false, false, false));
    }
    for (text, is_tag) in &pieces {
        runs.push_str(&run(text, bold, italic, *is_tag));
    }
    para(&runs, centered)
}

/// A side-by-side section as a two-column table with no borders.
fn columns(group: &[&Block], marks_for: &dyn Fn(u32) -> Vec<(u32, String)>) -> String {
    let cell = |col: u8| -> String {
        let ps: String = group.iter().filter(|b| b.column == col).map(|b| block(b, &marks_for(b.id))).collect();
        // A cell needs a paragraph, even an empty one.
        let ps = if ps.is_empty() { "<w:p/>".to_string() } else { ps };
        format!(r#"<w:tc><w:tcPr><w:tcW w:w="4680" w:type="dxa"/></w:tcPr>{ps}</w:tc>"#)
    };
    format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="9360" w:type="dxa"/><w:tblBorders><w:top w:val="nil"/><w:left w:val="nil"/><w:bottom w:val="nil"/><w:right w:val="nil"/><w:insideH w:val="nil"/><w:insideV w:val="nil"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="4680"/><w:gridCol w:w="4680"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>"#,
        cell(0),
        cell(1)
    )
}

/// The script as a Word file, with a cue tag for each mark.
pub fn docx(script: &Script, marks: &[CueMark], notes: &[Note]) -> Result<(Vec<u8>, Exported), String> {
    let mut sum = Exported::default();
    // Block id → (offset, tag), in script order.
    let mut by_block: std::collections::HashMap<u32, Vec<(u32, String)>> = Default::default();
    let mut sorted: Vec<&CueMark> = marks.iter().collect();
    sorted.sort_by_key(|m| (m.block_id, m.at));
    for m in sorted {
        let (tag, has_note, left_out) = tag_for(m, notes);
        sum.notes_left_out += left_out;
        match tag {
            Some(t) => {
                sum.tags += 1;
                sum.notes += usize::from(has_note);
                by_block.entry(m.block_id).or_default().push((m.at, t));
            }
            None => sum.marks_left_out += 1,
        }
    }
    let marks_for = |id: u32| by_block.get(&id).cloned().unwrap_or_default();

    let mut body = String::new();
    let mut k = 0;
    let blocks = &script.blocks;
    while k < blocks.len() {
        let b = &blocks[k];
        match b.parallel {
            Some(g) => {
                let end = blocks[k..].iter().position(|x| x.parallel != Some(g)).map_or(blocks.len(), |n| k + n);
                let group: Vec<&Block> = blocks[k..end].iter().collect();
                body.push_str(&columns(&group, &marks_for));
                k = end;
            }
            None => {
                body.push_str(&block(b, &marks_for(b.id)));
                k += 1;
            }
        }
    }

    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELS),
        ("word/_rels/document.xml.rels", DOC_RELS),
        ("word/styles.xml", STYLES),
        ("word/document.xml", document.as_str()),
    ] {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    Ok((bytes, sum))
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

const DOC_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman"/><w:sz w:val="24"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="200"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::store::WaitingNote;

    fn blk(id: u32, kind: BlockKind, speaker: Option<&str>, text: &str) -> Block {
        Block { id, kind, speaker: speaker.map(Into::into), text: text.into(), page: 0, parallel: None, column: 0, number: None }
    }

    fn mark(block_id: u32, at: u32, kind: &str, number: &str) -> CueMark {
        CueMark {
            id: format!("m{block_id}-{at}-{number}"),
            block_id,
            at,
            device_kind: kind.into(),
            cue_number: number.into(),
            cue_id: format!("c{number}"),
            scope: if kind == CREW_KIND { CREW_SCOPE.into() } else { "ws".into() },
            ..CueMark::default()
        }
    }

    fn sample() -> Script {
        let mut lyric = blk(9, BlockKind::Lyric, Some("Ivy"), "OH THE BREAD\nIS RISING NOW");
        lyric.number = None;
        let mut left = blk(10, BlockKind::Lyric, Some("All"), "RISE AND SHINE");
        left.parallel = Some(1);
        let mut right = blk(11, BlockKind::Dialogue, Some("Ruby"), "Is it morning already?");
        right.parallel = Some(1);
        right.column = 1;
        Script {
            title: "The Bakery".into(),
            source: "bakery.docx".into(),
            blocks: vec![
                blk(1, BlockKind::Title, None, "The Bakery"),
                blk(2, BlockKind::Act, None, "ACT ONE"),
                blk(3, BlockKind::Scene, None, "SCENE 1"),
                blk(4, BlockKind::Direction, None, "(A bakery at dawn.)"),
                blk(5, BlockKind::Dialogue, Some("Ruby"), "She lied to me. She told me he was a burglar."),
                blk(6, BlockKind::Transition, None, "Blackout"),
                Block { number: Some(2), ..blk(7, BlockKind::Song, None, "Song #2 Rise") },
                blk(8, BlockKind::Dialogue, Some("Walt"), "It's late."),
                lyric,
                left,
                right,
            ],
            tags: vec![],
        }
    }

    /// Export, import again: the same script, and a tag for every mark at its place.
    #[test]
    fn round_trips_through_import() {
        let script = sample();
        let mut crew = mark(8, 0, CREW_KIND, "3");
        crew.crew = "B".into();
        let mut unlinked = mark(5, 16, "qlab", "4");
        unlinked.cue_id.clear();
        unlinked.note = Some(WaitingNote { title: "Slap".into(), body: "Mic {off}".into(), standby: true });
        let marks = vec![
            mark(5, 16, "eos", "12"),
            unlinked,
            mark(3, 0, "eos", "1"),
            crew,
            mark(9, 12, "qlab", "5"),
            mark(11, 0, "theatremix", "14"),
            mark(10, 14, "eos", "13"),
        ];
        let note = |scope: &str, cue: &str, title: &str, body: &str, at: Option<f64>| Note {
            id: String::new(),
            scope: scope.into(),
            scope_name: String::new(),
            cue_id: cue.into(),
            cue_number: String::new(),
            cue_name: String::new(),
            trigger: Trigger::Go,
            title: title.into(),
            body: body.into(),
            at,
            updated_at: 0,
        };
        let notes = vec![note(CREW_SCOPE, "c3", "Scene change", "Tables on", None), note("ws", "c12", "Timed", "", Some(2.0))];
        let (bytes, sum) = docx(&script, &marks, &notes).unwrap();
        assert_eq!(sum, Exported { tags: 7, notes: 2, notes_left_out: 1, marks_left_out: 0 });

        let again = crate::script::import("again.docx", bytes).unwrap();
        let shape = |s: &Script| s.blocks.iter().map(|b| (b.kind, b.speaker.clone(), b.text.clone(), b.parallel, b.column)).collect::<Vec<_>>();
        assert_eq!(shape(&again), shape(&script));
        let got: Vec<(u32, u32, String)> = again.tags.iter().map(|t| (t.block_id, t.at, t.text.clone())).collect();
        let want = [
            (3, 0, "{LX 1}"),
            (5, 16, "{LX 12}"),
            (5, 16, "{SQ 4 standby: Slap | Mic (off)}"),
            (8, 0, "{DB 3: Scene change | Tables on}"),
            (9, 12, "{SQ 5}"),
            (10, 14, "{LX 13}"),
            (11, 0, "{TM 14}"),
        ];
        assert_eq!(got, want.map(|(b, a, t)| (b, a, t.to_string())));
    }

    #[test]
    fn leaves_out_what_isnt_a_tag() {
        let script = sample();
        let (_, sum) = docx(&script, &[mark(5, 0, "eos", ""), mark(5, 0, "nothing", "1")], &[]).unwrap();
        assert_eq!(sum.marks_left_out, 2);
    }

    /// A real script (kept out of the repo), exported with a cue on every line
    /// and imported again. Run with
    /// SCRIPT_TEST_FILE=/path/to/script.docx cargo test -p cueview-core --features script-import export -- --ignored --nocapture
    #[test]
    #[ignore]
    fn local_round_trip() {
        let Ok(path) = std::env::var("SCRIPT_TEST_FILE") else { return };
        let script = crate::script::import(&path, std::fs::read(&path).unwrap()).unwrap();
        let mut marks = Vec::new();
        let mut notes = Vec::new();
        for (k, b) in script.blocks.iter().enumerate() {
            // Marks sit at the start of a word: the middle one here.
            let chars: Vec<char> = b.text.chars().collect();
            let mid = (chars.len() / 2..chars.len()).find(|&i| i > 0 && chars[i - 1].is_whitespace()).unwrap_or(0) as u32;
            let mut m = mark(b.id, if k % 2 == 0 { 0 } else { mid }, ["eos", "qlab", "theatremix", CREW_KIND][k % 4], &k.to_string());
            m.crew = "A".into();
            if k % 4 == 3 {
                notes.push(Note {
                    id: String::new(), scope: CREW_SCOPE.into(), scope_name: String::new(), cue_id: m.cue_id.clone(),
                    cue_number: String::new(), cue_name: String::new(), trigger: Trigger::Go,
                    title: "Scene change".into(), body: "Bring on the table, then the chairs".into(), at: None, updated_at: 0,
                });
            }
            marks.push(m);
        }
        let (bytes, sum) = docx(&script, &marks, &notes).unwrap();
        if let Ok(out) = std::env::var("SCRIPT_EXPORT_FILE") {
            std::fs::write(out, &bytes).unwrap();
        }
        let again = crate::script::import("again.docx", bytes).unwrap();
        println!("{} blocks, {sum:?}; again {} blocks, {} tags", script.blocks.len(), again.blocks.len(), again.tags.len());
        let shape = |s: &Script| s.blocks.iter().map(|b| format!("{:?} {:?} {:?}/{} {:?}", b.kind, b.speaker, b.parallel.is_some(), b.column, b.text)).collect::<Vec<_>>();
        let (a, b) = (shape(&script), shape(&again));
        let mut shown = 0;
        for (k, (x, y)) in a.iter().zip(&b).enumerate() {
            if x != y && shown < 15 {
                println!("#{k}\n  was {x}\n  now {y}");
                shown += 1;
            }
        }
        // Lines by their place in the script (ids can differ: an imported file
        // may have had lines that held only tags).
        let place = |s: &Script, id: u32| s.blocks.iter().position(|b| b.id == id).unwrap() as u32;
        let tags_at: Vec<(u32, u32)> = again.tags.iter().map(|t| (place(&again, t.block_id), t.at)).collect();
        let mut want: Vec<(u32, u32)> = marks.iter().map(|m| (place(&script, m.block_id), m.at)).collect();
        want.sort();
        let mut got = tags_at.clone();
        got.sort();
        println!("tags at the same places: {}", got == want);
        for (g, w) in got.iter().zip(&want).filter(|(g, w)| g != w).take(5) {
            println!("  got {g:?} want {w:?}: {:?}", script.blocks[w.0 as usize].text);
        }
        assert_eq!(a, b);
        assert_eq!(got, want);
    }
}
