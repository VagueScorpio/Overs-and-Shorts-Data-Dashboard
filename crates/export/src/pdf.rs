//! Reports as PDF. Pages are laid out as shapes first, then written.

use crate::columns::{PAD, fit, wish};
use crate::fonts::{BOLD, Fonts, REGULAR, Ruler};
use crate::model::{Part, Report, Table, as_table, some_rows};
use crate::picture::{Anchor, Color, RED, Shape, TEXT, gray};
use crate::{Progress, Result, failed, report};
use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect};
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};

/// US Letter, in points.
const SHORT_SIDE: f32 = 612.0;
const LONG_SIDE: f32 = 792.0;
const EDGE: f32 = 40.0;
/// Room for the marker key and the page number.
const FOOT: f32 = 46.0;
const BODY: f32 = 10.0;
const CELL: f32 = 8.5;
const LINE: f32 = 1.35;

#[derive(Default)]
struct PageOf {
    shapes: Vec<Shape>,
    /// Markers on this page and what they are called.
    key: Vec<(String, String)>,
}

struct Layout<'a> {
    ruler: &'a Ruler<'a>,
    width: f32,
    height: f32,
    pages: Vec<PageOf>,
    y: f32,
}

impl Layout<'_> {
    fn room(&self) -> f32 {
        self.width - 2.0 * EDGE
    }
    fn bottom(&self) -> f32 {
        self.height - EDGE - FOOT
    }
    fn page(&mut self) -> &mut PageOf {
        if self.pages.is_empty() {
            self.new_page();
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }
    fn new_page(&mut self) {
        self.pages.push(PageOf::default());
        self.y = EDGE;
    }
    /// Starts a new page unless this much fits on the one in use.
    fn need(&mut self, height: f32) {
        if self.y + height > self.bottom() && self.y > EDGE {
            self.new_page();
        }
    }
    fn note(&mut self, mark: &str, name: &str) {
        let key = &mut self.page().key;
        if !mark.is_empty() && !key.iter().any(|(m, _)| m == mark) {
            key.push((mark.to_owned(), name.to_owned()));
        }
    }

    fn words(&mut self, text: &str, size: f32, bold: bool, after: f32) {
        for line in self.ruler.wrap(text, size, bold, self.room()) {
            self.need(size * LINE);
            let at = [EDGE, self.y + size];
            let shape = Shape::Text { at, size, bold, anchor: Anchor::Start, color: TEXT, text: line };
            self.page().shapes.push(shape);
            self.y += size * LINE;
        }
        self.y += after;
    }

    fn title(&mut self, text: &str, with: f32) {
        if !text.is_empty() {
            self.need(with + 24.0);
            self.y += 4.0;
            self.words(text, 11.5, true, 3.0);
        }
    }

    /// The marks of a figure list sit in its rows, not its headings.
    fn table(
        &mut self,
        t: &Table,
        marks: &[(String, String)],
        tick: &mut dyn FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        let (rows, cut) = some_rows(t);
        let title = if t.title.is_empty() { None } else { Some(t.title.as_str()) };
        self.title(title.unwrap_or_default(), 60.0);
        if rows.is_empty() {
            self.words("Nothing here.", BODY, false, 8.0);
            return Ok(());
        }
        let pieces = fit(self.ruler, t, rows, CELL, self.room());
        for (n, piece) in pieces.iter().enumerate() {
            if n > 0 {
                self.need(60.0);
                self.words("More columns of the same table:", CELL, false, 2.0);
            }
            let heads: Vec<Vec<String>> = piece
                .cols
                .iter()
                .zip(&piece.widths)
                .map(|(c, w)| self.ruler.wrap(&t.cols[*c].title(), CELL, true, w - 2.0 * PAD))
                .collect();
            let head_height = heads.iter().map(Vec::len).max().unwrap_or(1) as f32 * CELL * LINE + 6.0;
            let wide: f32 = piece.widths.iter().sum();
            let mut open = false;
            for (r, row) in rows.iter().enumerate() {
                if r.is_multiple_of(100) {
                    tick(if n == 0 { r } else { rows.len() })?;
                }
                let mut cells: Vec<Vec<String>> = piece
                    .cols
                    .iter()
                    .zip(&piece.widths)
                    .map(|(c, w)| self.ruler.wrap(&row[*c].text(), CELL, false, w - 2.0 * PAD))
                    .collect();
                // A very long comment goes on over the page.
                while cells.iter().any(|c| !c.is_empty()) {
                    let most = ((self.bottom() - EDGE - head_height - 6.0) / (CELL * LINE)) as usize;
                    let lines = cells.iter().map(Vec::len).max().unwrap_or(1).min(most.max(1));
                    let height = lines as f32 * CELL * LINE + 5.0;
                    let before = self.pages.len();
                    self.need(height + if open { 0.0 } else { head_height });
                    if !open || self.pages.len() != before {
                        open = true;
                        self.head(t, piece.cols.as_slice(), &piece.widths, &heads, head_height, wide);
                    }
                    if r % 2 == 1 {
                        let at = [EDGE, self.y, wide, height];
                        self.page().shapes.push(Shape::Box { at, round: 0.0, fill: gray(244) });
                    }
                    let mut x = EDGE;
                    for ((c, w), all) in piece.cols.iter().zip(&piece.widths).zip(&mut cells) {
                        let now: Vec<String> = all.drain(..lines.min(all.len())).collect();
                        let color = if row[*c].is_short() { RED } else { TEXT };
                        self.cell(x, *w, 3.0, &now, t.cols[*c].number, false, color);
                        x += w;
                    }
                    if let Some((m, name)) = marks.get(r) {
                        self.note(m, name);
                    }
                    self.y += height;
                }
            }
            self.y += 8.0;
        }
        if let Some(cut) = cut {
            self.words(&cut, BODY, false, 8.0);
        }
        Ok(())
    }

    fn head(&mut self, t: &Table, cols: &[usize], widths: &[f32], heads: &[Vec<String>], height: f32, wide: f32) {
        let at = [EDGE, self.y, wide, height];
        self.page().shapes.push(Shape::Box { at, round: 0.0, fill: gray(226) });
        let mut x = EDGE;
        for ((c, w), lines) in cols.iter().zip(widths).zip(heads) {
            self.cell(x, *w, 3.5, lines, t.cols[*c].number, true, TEXT);
            self.note(&t.cols[*c].mark, &t.cols[*c].name);
            x += w;
        }
        self.y += height;
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(&mut self, x: f32, w: f32, top: f32, lines: &[String], number: bool, bold: bool, color: Color) {
        let y = self.y + top;
        // Shorts end in a parenthesis. Other numbers get the same room.
        let bracket = self.ruler.width(")", CELL, bold);
        let ruler = self.ruler;
        let shapes = lines.iter().enumerate().filter(|(_, l)| !l.is_empty()).map(|(i, line)| {
            let y = y + CELL * 0.95 + i as f32 * CELL * LINE;
            let gap = if line.ends_with(')') { 0.0 } else { bracket };
            // Placed from the left, because only a drawing knows its own end.
            let x = if number { x + w - PAD - gap - ruler.width(line, CELL, bold) } else { x + PAD };
            Shape::Text { at: [x, y], size: CELL, bold, anchor: Anchor::Start, color, text: line.clone() }
        });
        let shapes: Vec<_> = shapes.collect();
        self.page().shapes.extend(shapes);
    }
}

/// `[A1] Errors   [A2] Net` on up to two lines, for the foot of a page.
fn key_lines(ruler: &Ruler<'_>, key: &[(String, String)], width: f32) -> Vec<String> {
    const MORE: &str = "   and more in the Legend";
    let mut lines = vec![String::from("Key:")];
    for (n, (mark, name)) in key.iter().enumerate() {
        let short: String = name.chars().take(28).collect();
        let item = format!("  [{mark}] {short}");
        let last = lines.len() - 1;
        let tail = if last == 1 && n + 1 < key.len() { MORE } else { "" };
        if ruler.width(&format!("{}{item}{tail}", lines[last]), 7.5, false) <= width {
            lines[last] += &item;
        } else if last == 0 {
            lines.push(item.trim_start().to_owned());
        } else {
            lines[last] += MORE;
            break;
        }
    }
    lines
}

pub fn pdf(r: &Report, fonts: &Fonts, progress: Progress<'_>) -> Result<Vec<u8>> {
    let ruler = fonts.ruler()?;
    let across = SHORT_SIDE - 2.0 * EDGE;
    let wide = r.tables().any(|t| wish(&ruler, t, some_rows(t).0, CELL) > across);
    let (width, height) = if wide { (LONG_SIDE, SHORT_SIDE) } else { (SHORT_SIDE, LONG_SIDE) };
    let mut l = Layout { ruler: &ruler, width, height, pages: Vec::new(), y: EDGE };
    l.words(&r.title, 18.0, true, 4.0);
    for line in r.opening() {
        l.words(&line, BODY, false, 1.0);
    }
    l.y += 8.0;
    let all: usize = r.tables().map(|t| some_rows(t).0.len()).sum::<usize>() + r.parts.len();
    let mut done = 0;
    for part in &r.parts {
        // Laying out is the longer half of the work.
        let mut tick = |rows: usize| report(progress, done + rows, all * 3 / 2 + 1);
        tick(0)?;
        match part {
            Part::Heading(h) => {
                l.need(90.0);
                l.y += 6.0;
                l.words(h, 14.0, true, 4.0);
            }
            Part::Text(t) => l.words(t, BODY, false, 5.0),
            Part::Figures(title, figures) => {
                let marks: Vec<_> = figures.iter().map(|f| (f.mark.clone(), f.name.clone())).collect();
                l.table(&as_table(title, figures), &marks, &mut tick)?;
            }
            Part::Table(t) => {
                l.table(t, &[], &mut tick)?;
                done += some_rows(t).0.len();
            }
            Part::Chart(c) => {
                let mut p = c.picture(&ruler, false);
                let least = 60.0;
                let title = if c.mark.is_empty() { c.title.clone() } else { format!("{} [{}]", c.title, c.mark) };
                let full = l.bottom() - EDGE - least;
                // A tall chart is made to fit on one page.
                let by = (l.room() / p.width).min(1.0).min(full / p.height);
                l.title(&title, p.height * by);
                l.note(&c.mark, &c.title);
                let (x, y) = (EDGE, l.y);
                p.shapes.iter_mut().for_each(|s| s.place(by, x, y));
                l.page().shapes.extend(p.shapes);
                l.y += p.height * by + 10.0;
            }
        }
        done += 1;
    }
    let count = l.pages.len();
    let (room, foot) = (l.room(), height - EDGE - FOOT + 14.0);
    for (n, page) in l.pages.iter_mut().enumerate() {
        let mut lines = if page.key.is_empty() { Vec::new() } else { key_lines(&ruler, &page.key, room) };
        lines.resize(2, String::new());
        let title: String = r.title.chars().take(90).collect();
        lines.push(format!("{title}   Page {} of {count}", n + 1));
        page.shapes.push(Shape::Line {
            points: vec![[EDGE, foot - 4.0], [width - EDGE, foot - 4.0]],
            width: 0.5,
            color: gray(190),
        });
        for (i, text) in lines.into_iter().enumerate() {
            let at = [EDGE, foot + 7.5 + i as f32 * 10.5];
            page.shapes.push(Shape::Text { at, size: 7.5, bold: false, anchor: Anchor::Start, color: gray(70), text });
        }
    }
    write(r, fonts, &ruler, &l.pages, [width, height], progress)
}

fn write(
    r: &Report,
    fonts: &Fonts,
    ruler: &Ruler<'_>,
    pages: &[PageOf],
    size: [f32; 2],
    progress: Progress<'_>,
) -> Result<Vec<u8>> {
    let load =
        |f: &std::sync::Arc<Vec<u8>>| Font::new(f.to_vec().into(), 0).ok_or_else(|| failed("a font could not be read"));
    let faces = fonts.files().iter().map(load).collect::<Result<Vec<_>>>()?;
    debug_assert!(faces.len() > BOLD && REGULAR == 0);
    let mut doc = Document::new();
    let about = Metadata::new().title(r.title.clone()).language("en-US".to_owned());
    doc.set_metadata(about.creator("Overs and Shorts Data Dashboard".to_owned()));
    for (n, page) in pages.iter().enumerate() {
        report(progress, pages.len() * 2 + n, pages.len() * 3)?;
        let settings = PageSettings::from_wh(size[0], size[1]).ok_or_else(|| failed("bad page size"))?;
        let mut out = doc.start_page_with(settings);
        let mut surface = out.surface();
        for shape in &page.shapes {
            paint(&mut surface, shape, &faces, ruler);
        }
        surface.finish();
        out.finish();
    }
    doc.finish().map_err(|e| failed(format!("{e:?}")))
}

fn paint(s: &mut Surface<'_>, shape: &Shape, faces: &[Font], ruler: &Ruler<'_>) {
    let ink = |[r, g, b]: Color| rgb::Color::new(r, g, b);
    let fill = |s: &mut Surface<'_>, c: Color| {
        s.set_stroke(None);
        s.set_fill(Some(Fill { paint: ink(c).into(), ..Fill::default() }));
    };
    let stroke = |s: &mut Surface<'_>, c: Color, width: f32| {
        s.set_fill(None);
        s.set_stroke(Some(Stroke { paint: ink(c).into(), width, ..Stroke::default() }));
    };
    let mut path = PathBuilder::new();
    match shape {
        Shape::Box { at: [x, y, w, h], fill: c, .. } => {
            fill(s, *c);
            path.push_rect_at(*x, *y, *w, *h);
        }
        Shape::Outline { at: [x, y, w, h], line, .. } => {
            stroke(s, *line, 0.6);
            path.push_rect_at(*x, *y, *w, *h);
        }
        Shape::Line { points, width, color } => {
            stroke(s, *color, *width);
            for (i, [x, y]) in points.iter().enumerate() {
                if i == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) }
            }
        }
        Shape::Dot { at: [x, y], radius: r, color, filled } => {
            if *filled {
                fill(s, *color)
            } else {
                stroke(s, *color, 0.75)
            }
            // Four curves make a circle. This is how far their handles reach.
            let k = r * 0.5523;
            path.move_to(x + r, *y);
            path.cubic_to(x + r, y + k, x + k, y + r, *x, y + r);
            path.cubic_to(x - k, y + r, x - r, y + k, x - r, *y);
            path.cubic_to(x - r, y - k, x - k, y - r, *x, y - r);
            path.cubic_to(x + k, y - r, x + r, y - k, x + r, *y);
            path.close();
        }
        Shape::Text { at: [x, y], size, bold, anchor, color, text } => {
            fill(s, *color);
            let wide = ruler.width(text, *size, *bold);
            let mut x = match anchor {
                Anchor::Start => *x,
                Anchor::Middle => x - wide / 2.0,
                Anchor::End => x - wide,
            };
            for (font, part) in ruler.runs(text, *bold) {
                s.draw_text(Point::from_xy(x, *y), faces[font].clone(), *size, part, false, TextDirection::Auto);
                x += ruler.width(part, *size, *bold);
            }
            return;
        }
    }
    if let Some(path) = path.finish() {
        s.draw_path(&path);
    }
}

trait RectAt {
    fn push_rect_at(&mut self, x: f32, y: f32, w: f32, h: f32);
}

impl RectAt for PathBuilder {
    fn push_rect_at(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            self.push_rect(r);
        }
    }
}
