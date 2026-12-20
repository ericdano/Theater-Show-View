//! Word (.docx) -> script lines. Uses bold and italic (set on the text or by
//! its style), centred paragraphs, line breaks, the space between paragraphs,
//! two-column tables, and two-column page sections.

use super::{Item, Line, Run, speaker_label};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::Read;

/// Paragraphs closer than this (in twentieths of a point) are one block of text.
const JOIN_GAP: u32 = 80;

/// A paragraph as Word stores it.
#[derive(Default, Clone)]
struct Para {
    /// Runs; "\n" in a run's text is a line break.
    runs: Vec<Run>,
    centered: bool,
    /// Space before and after, in twentieths of a point.
    before: u32,
    after: u32,
    /// This paragraph ends a section with this many columns.
    section_cols: Option<u32>,
    /// A column break before this paragraph's text, or inside it (index into runs).
    column_break: Option<usize>,
}

enum Part {
    Para(Para),
    Table(Vec<Vec<Vec<Para>>>),
}

pub(super) fn items(bytes: &[u8]) -> Result<Vec<Item>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "this isn't a Word (.docx) file".to_string())?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| "this isn't a Word (.docx) file".to_string())?
        .read_to_string(&mut xml)
        .map_err(|e| format!("can't read this Word file: {e}"))?;
    let mut styles_xml = String::new();
    if let Ok(mut f) = zip.by_name("word/styles.xml") {
        let _ = f.read_to_string(&mut styles_xml);
    }
    let styles = Styles::read(&styles_xml);
    let (parts, last_cols) = read_body(&xml, &styles)?;

    // Group into sections; a section's column count is set at its end.
    let mut out = Vec::new();
    let mut section: Vec<Part> = Vec::new();
    let flush = |section: &mut Vec<Part>, cols: u32, out: &mut Vec<Item>| {
        let parts = std::mem::take(section);
        if cols == 2 {
            let paras: Vec<Para> = parts
                .into_iter()
                .flat_map(|p| match p {
                    Part::Para(p) => vec![p],
                    Part::Table(rows) => rows.into_iter().flatten().flatten().collect(),
                })
                .collect();
            out.push(two_columns(paras));
        } else {
            let mut prev: Option<u32> = None;
            for p in parts {
                match p {
                    Part::Para(p) => {
                        let ls = lines(&p, prev.is_some_and(|after| after.max(p.before) < JOIN_GAP));
                        // An empty paragraph is a blank line between blocks.
                        prev = if ls.is_empty() { None } else { Some(p.after) };
                        out.extend(ls.into_iter().map(Item::Line));
                    }
                    Part::Table(rows) => {
                        prev = None;
                        out.extend(table(rows));
                    }
                }
            }
        }
    };
    for p in parts {
        let cols = match &p {
            Part::Para(para) => para.section_cols,
            _ => None,
        };
        section.push(p);
        if let Some(c) = cols {
            flush(&mut section, c, &mut out);
        }
    }
    flush(&mut section, last_cols, &mut out);
    Ok(out)
}

/// A paragraph's lines: the first starts a paragraph, the rest follow line breaks.
fn lines(p: &Para, joins_first: bool) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    let mut cur: Vec<Run> = vec![];
    let push = |cur: &mut Vec<Run>, out: &mut Vec<Line>| {
        if cur.iter().any(|r| !r.text.trim().is_empty()) {
            let joins = if out.is_empty() { joins_first } else { true };
            out.push(Line { page: 0, runs: std::mem::take(cur), centered: p.centered, joins });
        }
        cur.clear();
    };
    for r in &p.runs {
        let mut pieces = r.text.split('\n').peekable();
        while let Some(piece) = pieces.next() {
            if !piece.is_empty() {
                cur.push(Run { text: piece.to_string(), ..r.clone() });
            }
            if pieces.peek().is_some() {
                push(&mut cur, &mut out);
            }
        }
    }
    push(&mut cur, &mut out);
    out
}

/// A table with two columns is a side-by-side section; others are read cell by cell.
fn table(rows: Vec<Vec<Vec<Para>>>) -> Vec<Item> {
    if rows.iter().all(|r| r.len() == 2) {
        let (mut left, mut right) = (vec![], vec![]);
        for (n, row) in rows.iter().enumerate() {
            for (col, out) in row.iter().zip([&mut left, &mut right]) {
                let mut prev: Option<u32> = None;
                for (k, p) in col.iter().enumerate() {
                    let joins = if k == 0 { n > 0 } else { prev.is_some_and(|a| a.max(p.before) < JOIN_GAP) };
                    let ls = lines(p, joins);
                    prev = if ls.is_empty() { None } else { Some(p.after) };
                    out.extend(ls);
                }
            }
        }
        return vec![Item::Columns { left, right, continues: false }];
    }
    rows.into_iter().flatten().flatten().flat_map(|p| lines(&p, false)).map(Item::Line).collect()
}

/// Splits a two-column page section. Word flows the text down the left column
/// and on into the right, so the split is a column break, or else the speaker
/// label nearest the middle (Word balances the two columns).
fn two_columns(paras: Vec<Para>) -> Item {
    let all: Vec<Vec<Line>> = paras.iter().map(|p| lines(p, false)).collect();
    let flat = |v: &[Vec<Line>]| v.iter().flatten().cloned().collect::<Vec<Line>>();
    let split = paras.iter().position(|p| p.column_break.is_some()).or_else(|| {
        let total: usize = all.iter().map(Vec::len).sum();
        let mut before: usize = 0;
        let mut best: Option<(usize, usize)> = None;
        for (k, ls) in all.iter().enumerate() {
            if k > 0 && ls.first().is_some_and(|l| speaker_label(l).is_some()) {
                let d = before.abs_diff(total / 2);
                if best.is_none_or(|b| d < b.1) {
                    best = Some((k, d));
                }
            }
            before += ls.len();
        }
        best.map(|b| b.0)
    });
    match split {
        Some(k) => Item::Columns { left: flat(&all[..k]), right: flat(&all[k..]), continues: false },
        None => Item::Columns { left: flat(&all), right: vec![], continues: false },
    }
}

/// What a style sets, as far as reading a script needs.
#[derive(Default, Clone)]
struct Style {
    based_on: Option<String>,
    centered: Option<bool>,
    before: Option<u32>,
    after: Option<u32>,
    bold: Option<bool>,
    italic: Option<bool>,
}

impl Style {
    /// Fills what this style leaves unset from `base`.
    fn or(self, base: &Style) -> Style {
        Style {
            based_on: None,
            centered: self.centered.or(base.centered),
            before: self.before.or(base.before),
            after: self.after.or(base.after),
            bold: self.bold.or(base.bold),
            italic: self.italic.or(base.italic),
        }
    }

    /// Reads w:jc, w:spacing, w:b and w:i (outside a paragraph's own run marks).
    fn take(&mut self, e: &BytesStart, in_ppr: bool, in_rpr: bool) {
        match e.name().as_ref() {
            "w:jc" if in_ppr && !in_rpr => self.centered = Some(attr(e, "w:val").as_deref() == Some("center")),
            "w:spacing" if in_ppr && !in_rpr => {
                let space = |n: &str, auto: &str| {
                    if attr(e, auto).is_some_and(|v| matches!(v.as_str(), "1" | "true" | "on")) {
                        // Word's "auto" spacing is 14pt.
                        Some(280)
                    } else {
                        attr(e, n).and_then(|v| v.parse().ok())
                    }
                };
                if let Some(v) = space("w:before", "w:beforeAutospacing") {
                    self.before = Some(v);
                }
                if let Some(v) = space("w:after", "w:afterAutospacing") {
                    self.after = Some(v);
                }
            }
            "w:b" if in_rpr && !in_ppr => self.bold = Some(val_on(e)),
            "w:i" if in_rpr && !in_ppr => self.italic = Some(val_on(e)),
            _ => {}
        }
    }
}

/// The document's styles, each resolved through the styles it is based on.
#[derive(Default)]
struct Styles {
    by_id: HashMap<String, Style>,
    defaults: Style,
    default_para: Option<String>,
}

impl Styles {
    fn read(xml: &str) -> Styles {
        let mut out = Styles::default();
        let mut reader = Reader::from_str(xml);
        let mut cur: Option<(String, Style)> = None;
        let mut in_defaults = false;
        let (mut in_ppr, mut in_rpr) = (false, false);
        loop {
            let ev = match reader.read_event() {
                Ok(Event::Eof) | Err(_) => break,
                Ok(ev) => ev,
            };
            match ev {
                Event::Start(ref e) | Event::Empty(ref e) => {
                    let empty = matches!(ev, Event::Empty(_));
                    match e.name().as_ref() {
                        "w:docDefaults" => in_defaults = !empty,
                        "w:style" => {
                            let id = attr(e, "w:styleId").unwrap_or_default();
                            if attr(e, "w:type").as_deref() == Some("paragraph") && attr(e, "w:default").is_some_and(|v| v == "1") {
                                out.default_para = Some(id.clone());
                            }
                            cur = Some((id, Style::default()));
                        }
                        "w:basedOn" => {
                            if let Some((_, s)) = &mut cur {
                                s.based_on = attr(e, "w:val");
                            }
                        }
                        // Defaults are written as w:pPrDefault/w:pPr and w:rPrDefault/w:rPr.
                        "w:pPr" => in_ppr = !empty,
                        "w:rPr" => in_rpr = !empty,
                        _ => {
                            if let Some((_, s)) = &mut cur {
                                s.take(e, in_ppr, in_rpr);
                            } else if in_defaults {
                                out.defaults.take(e, in_ppr, in_rpr);
                            }
                        }
                    }
                }
                Event::End(ref e) => match e.name().as_ref() {
                    "w:docDefaults" => in_defaults = false,
                    "w:pPr" => in_ppr = false,
                    "w:rPr" => in_rpr = false,
                    "w:style" => {
                        if let Some((id, s)) = cur.take() {
                            out.by_id.insert(id, s);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        out
    }

    /// A style with everything it inherits; `None` is the default paragraph style.
    fn get(&self, id: Option<&str>) -> Style {
        let mut id = id.map(str::to_string).or_else(|| self.default_para.clone());
        let mut s = Style::default();
        for _ in 0..16 {
            let Some(st) = id.as_ref().and_then(|i| self.by_id.get(i)) else { break };
            s = s.or(st);
            id = st.based_on.clone();
        }
        s.or(&self.defaults)
    }
}

fn val_on(e: &BytesStart) -> bool {
    match attr(e, "w:val") {
        Some(v) => !matches!(v.as_str(), "0" | "false" | "off" | "none"),
        None => true,
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.as_ref() == name).map(|a| a.value.to_string())
}

/// Paragraphs and tables in order, and the column count of the last section.
fn read_body(xml: &str, styles: &Styles) -> Result<(Vec<Part>, u32), String> {
    let mut reader = Reader::from_str(xml);
    let mut parts: Vec<Part> = vec![];
    // Open tables: rows of cells of paragraphs.
    let mut tables: Vec<Vec<Vec<Vec<Para>>>> = vec![];
    let mut para: Option<Para> = None;
    // This paragraph's own settings, and its style.
    let mut own = Style::default();
    let mut pstyle: Option<String> = None;
    // This run's own settings, and its character style.
    let mut run = Style::default();
    let mut rstyle: Option<String> = None;
    let (mut bold, mut italic) = (false, false);
    let mut in_rpr = false;
    let mut in_ppr = false;
    let mut in_text = false;
    let mut in_deleted = 0;
    let mut sect_cols: Option<u32> = None;
    let mut in_sect = false;
    let mut last_cols = 1;
    let text = |para: &mut Option<Para>, t: &str, bold: bool, italic: bool| {
        if let Some(p) = para {
            match p.runs.last_mut() {
                Some(r) if r.bold == bold && r.italic == italic => r.text.push_str(t),
                _ => p.runs.push(Run { text: t.to_string(), bold, italic }),
            }
        }
    };
    loop {
        let ev = reader.read_event().map_err(|e| format!("can't read this Word file: {e}"))?;
        match ev {
            Event::Eof => break,
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                match e.name().as_ref() {
                    "w:p" => {
                        own = Style::default();
                        pstyle = None;
                        let s = styles.get(None);
                        let p = Para { centered: s.centered.unwrap_or(false), before: s.before.unwrap_or(0), after: s.after.unwrap_or(0), ..Para::default() };
                        para = Some(p.clone());
                        if empty {
                            // An empty paragraph still separates the ones around it.
                            match tables.last_mut().and_then(|t| t.last_mut()).and_then(|r| r.last_mut()) {
                                Some(cell) => cell.push(p),
                                None => parts.push(Part::Para(p)),
                            }
                            para = None;
                        }
                    }
                    "w:pPr" => in_ppr = !empty,
                    "w:pStyle" if in_ppr && !in_rpr => pstyle = attr(e, "w:val"),
                    "w:rStyle" if in_rpr && !in_ppr => rstyle = attr(e, "w:val"),
                    "w:jc" | "w:spacing" if in_ppr => own.take(e, in_ppr, in_rpr),
                    "w:sectPr" => {
                        in_sect = !empty;
                        sect_cols = Some(1);
                    }
                    "w:cols" if in_sect => {
                        sect_cols = Some(attr(e, "w:num").and_then(|n| n.parse().ok()).unwrap_or(1));
                    }
                    "w:r" => {
                        run = Style::default();
                        rstyle = None;
                        let p = styles.get(pstyle.as_deref());
                        bold = p.bold.unwrap_or(false);
                        italic = p.italic.unwrap_or(false);
                    }
                    "w:rPr" => in_rpr = !empty,
                    "w:b" | "w:i" if in_rpr && !in_ppr => {
                        run.take(e, in_ppr, in_rpr);
                        let p = styles.get(pstyle.as_deref());
                        let r = rstyle.as_deref().map(|id| styles.get(Some(id))).unwrap_or_default();
                        bold = run.bold.or(r.bold).or(p.bold).unwrap_or(false);
                        italic = run.italic.or(r.italic).or(p.italic).unwrap_or(false);
                    }
                    "w:del" => in_deleted += usize::from(!empty),
                    "w:t" => in_text = !empty,
                    "w:tab" if !in_ppr && in_deleted == 0 => text(&mut para, " ", bold, italic),
                    "w:br" | "w:cr" if in_deleted == 0 => {
                        if attr(e, "w:type").as_deref() == Some("column") {
                            if let Some(p) = &mut para {
                                p.column_break = Some(p.runs.len());
                            }
                        } else {
                            text(&mut para, "\n", bold, italic);
                        }
                    }
                    "w:tbl" => tables.push(vec![]),
                    "w:tr" => {
                        if let Some(t) = tables.last_mut() {
                            t.push(vec![]);
                        }
                    }
                    "w:tc" => {
                        if let Some(row) = tables.last_mut().and_then(|t| t.last_mut()) {
                            row.push(vec![]);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(ref e) => match e.name().as_ref() {
                "w:t" => in_text = false,
                "w:rPr" => {
                    in_rpr = false;
                    if !in_ppr {
                        // The run's character style, if it set one, applies now.
                        let p = styles.get(pstyle.as_deref());
                        let r = rstyle.as_deref().map(|id| styles.get(Some(id))).unwrap_or_default();
                        bold = run.bold.or(r.bold).or(p.bold).unwrap_or(false);
                        italic = run.italic.or(r.italic).or(p.italic).unwrap_or(false);
                    }
                }
                "w:pPr" => {
                    in_ppr = false;
                    let s = own.clone().or(&styles.get(pstyle.as_deref()));
                    if let Some(p) = &mut para {
                        p.centered = s.centered.unwrap_or(false);
                        p.before = s.before.unwrap_or(0);
                        p.after = s.after.unwrap_or(0);
                    }
                }
                "w:del" => in_deleted = in_deleted.saturating_sub(1),
                "w:sectPr" => {
                    in_sect = false;
                    // A section break inside a paragraph ends that section; one at
                    // the end of the body describes the last section.
                    match &mut para {
                        Some(p) => p.section_cols = sect_cols,
                        None => last_cols = sect_cols.unwrap_or(1),
                    }
                    sect_cols = None;
                }
                "w:p" => {
                    if let Some(p) = para.take() {
                        match tables.last_mut().and_then(|t| t.last_mut()).and_then(|r| r.last_mut()) {
                            Some(cell) => cell.push(p),
                            None => parts.push(Part::Para(p)),
                        }
                    }
                }
                "w:tbl" => {
                    if let Some(t) = tables.pop() {
                        match tables.last_mut().and_then(|t| t.last_mut()).and_then(|r| r.last_mut()) {
                            // A table inside a table: keep its text in the cell.
                            Some(cell) => cell.extend(t.into_iter().flatten().flatten()),
                            None => parts.push(Part::Table(t)),
                        }
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text && in_deleted == 0 => {
                let s = t.xml10_content().into_owned();
                text(&mut para, &s, bold, italic);
            }
            Event::GeneralRef(r) if in_text && in_deleted == 0 => {
                let s = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match r.xml10_content().as_ref() {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        _ => String::new(),
                    },
                };
                text(&mut para, &s, bold, italic);
            }
            _ => {}
        }
    }
    Ok((parts, last_cols))
}
