//! PDF -> script lines. Works on text PDFs (from Word, Pages, Google Docs…);
//! a scanned PDF has no text to read.

use super::{Item, Line, Run};
use pdf_oxide::PdfDocument;

/// A line with its position on the page.
#[derive(Clone)]
struct Placed {
    page: u32,
    y: f32,
    size: f32,
    /// (x, width, run)
    runs: Vec<(f32, f32, Run)>,
}

impl Placed {
    fn x0(&self) -> f32 {
        self.runs.first().map_or(0.0, |r| r.0)
    }
    fn x1(&self) -> f32 {
        self.runs.last().map_or(0.0, |r| r.0 + r.1)
    }
    fn split(&self, k: usize) -> (Placed, Placed) {
        let mut a = self.clone();
        let mut b = self.clone();
        a.runs.truncate(k);
        b.runs.drain(..k);
        (a, b)
    }
}

pub(super) fn items(bytes: Vec<u8>) -> Result<Vec<Item>, String> {
    let doc = PdfDocument::from_bytes(bytes).map_err(|e| format!("can't read this PDF: {e}"))?;
    let pages = doc.page_count().map_err(|e| format!("can't read this PDF: {e}"))?;
    let mut all: Vec<Vec<Placed>> = Vec::with_capacity(pages);
    for page in 0..pages {
        all.push(lines_of(&doc, page));
    }
    // The text area: margins shared by most lines, for spotting centred lines.
    let left = all.iter().flatten().map(Placed::x0).fold(f32::MAX, f32::min);
    let right = all.iter().flatten().map(Placed::x1).fold(0.0, f32::max);
    let centre = (left + right) / 2.0;

    let mut out = Vec::new();
    let mut prev: Option<(u32, f32)> = None;
    // Whether the last item was a side-by-side section ending its page.
    let mut columns_ended_page: Option<u32> = None;
    for lines in all {
        let mut i = 0;
        while i < lines.len() {
            if let Some((l, r, next)) = columns(&lines, i) {
                let page = lines[i].page;
                let continues = i == 0 && columns_ended_page == Some(page.saturating_sub(1));
                let conv = |v: &[Placed]| -> Vec<Line> {
                    let mut p = None;
                    v.iter().map(|x| convert(x, &mut p, centre, left)).collect()
                };
                out.push(Item::Columns { left: conv(&l), right: conv(&r), continues });
                columns_ended_page = (next == lines.len()).then_some(page);
                prev = None;
                i = next;
                continue;
            }
            columns_ended_page = None;
            out.push(Item::Line(convert(&lines[i], &mut prev, centre, left)));
            i += 1;
        }
    }
    Ok(out)
}

fn convert(p: &Placed, prev: &mut Option<(u32, f32)>, centre: f32, left: f32) -> Line {
    // Lines closer than ~1.45 line heights continue the paragraph above; so does
    // the first line of a page when the last page ended mid-paragraph.
    let joins = match *prev {
        Some((pg, y)) if pg == p.page => y - p.y < p.size * 1.45,
        Some((pg, _)) => pg + 1 == p.page,
        None => false,
    };
    *prev = Some((p.page, p.y));
    let mid = (p.x0() + p.x1()) / 2.0;
    let centered = (mid - centre).abs() < 40.0 && p.x0() > left + 30.0;
    let mut runs: Vec<Run> = Vec::new();
    let mut end: Option<f32> = None;
    for (x, w, r) in &p.runs {
        let mut r = r.clone();
        // Pieces drawn apart on the line are separate words.
        if end.is_some_and(|e| x - e > 1.0) && !r.text.starts_with(char::is_whitespace) {
            r.text.insert(0, ' ');
        }
        end = Some(x + w);
        runs.push(r);
    }
    Line { page: p.page, runs, centered, joins }
}

fn lines_of(doc: &PdfDocument, page: usize) -> Vec<Placed> {
    let mut spans: Vec<(f32, f32, f32, f32, Run)> = Vec::new();
    for s in doc.extract_spans(page).unwrap_or_default() {
        if s.text.trim().is_empty() {
            continue;
        }
        let f = &s.font_name;
        let bold = f.contains("Bold") || f.contains("Black") || f.contains("Heavy") || matches!(s.font_weight, pdf_oxide::layout::FontWeight::Bold);
        let italic = s.is_italic || f.contains("Italic") || f.contains("Oblique");
        spans.push((s.bbox.y, s.font_size, s.bbox.x, s.bbox.width, Run { text: s.text.replace(['\t', '\n'], " "), bold, italic }));
    }
    // Top of the page first; spans within 3pt of each other share a line.
    spans.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut lines: Vec<Placed> = Vec::new();
    for (y, size, x, w, r) in spans {
        match lines.last_mut() {
            Some(l) if (l.y - y).abs() < 3.0 => l.runs.push((x, w, r)),
            _ => lines.push(Placed { page: page as u32 + 1, y, size, runs: vec![(x, w, r)] }),
        }
    }
    for l in &mut lines {
        l.runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    lines
}

/// Where a right-hand column starts, if text sits on both sides of a wide gap.
fn gap(l: &Placed) -> Option<f32> {
    let mut end = None::<f32>;
    for (x, w, r) in &l.runs {
        if end.is_some_and(|e| x - e > 40.0) && *x > 250.0 && !r.text.trim().is_empty() {
            return Some(*x);
        }
        end = Some(x + w);
    }
    None
}

/// Splits a line at a column edge; None if text straddles it.
fn split_at(l: &Placed, edge: f32) -> Option<(Placed, Placed)> {
    let k = l.runs.iter().position(|r| r.0 >= edge - 15.0).unwrap_or(l.runs.len());
    if l.runs[..k].iter().any(|r| r.0 + r.1 > edge + 5.0 && !r.2.text.trim().is_empty()) {
        return None;
    }
    Some(l.split(k))
}

/// A side-by-side section starting at line `i`: (left, right, index after it).
/// It starts at a line with a wide gap, or at the label line just above one,
/// whose labels may sit further right than the text below them.
fn columns(lines: &[Placed], i: usize) -> Option<(Vec<Placed>, Vec<Placed>, usize)> {
    let own = gap(&lines[i]);
    let below = lines.get(i + 1).and_then(gap);
    let edge = match (own, below) {
        (Some(a), Some(b)) => a.min(b),
        (a, b) => a.or(b)?,
    };
    // The first line splits loosely (a long italic note may cross the edge), but
    // only at a real gap, never inside a word.
    let first = &lines[i];
    let k = first.runs.iter().position(|r| r.0 >= edge - 15.0)?;
    if k == 0 || first.runs[k].0 - (first.runs[k - 1].0 + first.runs[k - 1].1) < 8.0 {
        return None;
    }
    let (fa, fb) = first.split(k);
    let (mut left, mut right) = (vec![fa], vec![fb]);
    let mut j = i + 1;
    while j < lines.len() {
        if lines[j].page != lines[j - 1].page {
            break;
        }
        let Some((a, b)) = split_at(&lines[j], edge) else { break };
        // A line only on the left belongs if it follows the line above with no
        // paragraph space (the left column carries on while the right is empty),
        // or if the section carries on below it.
        let tight = lines[j - 1].y - lines[j].y < lines[j].size * 1.45;
        if b.runs.is_empty() && !tight && !lines.get(j + 1).is_some_and(|n| split_at(n, edge).is_some_and(|(_, nb)| !nb.runs.is_empty())) {
            break;
        }
        if !a.runs.is_empty() {
            left.push(a);
        }
        if !b.runs.is_empty() {
            right.push(b);
        }
        j += 1;
    }
    Some((left, right, j))
}
