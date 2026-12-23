//! The parts of an xlsx file that show how a figure looks, and its comments.
//! calamine reads values only, so this reads the file's XML directly.

use crate::book::{CellComment, Look, ReadError, Tab};
use osd_engine::CommentKind;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use zip::ZipArchive;
use zip::result::ZipError;

/// The most one part may unpack to. A tiny zip can claim to hold terabytes.
const MAX_PART: u64 = 512 << 20;

pub(crate) fn damaged(e: impl std::fmt::Display) -> ReadError {
    ReadError::Damaged(e.to_string())
}

pub fn zip_names(bytes: &[u8]) -> Result<Vec<String>, ReadError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    let mut names = Vec::new();
    let mut size = 0u64;
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).map_err(damaged)?;
        size = size.saturating_add(file.size());
        names.push(file.name().map_err(damaged)?.into_owned());
    }
    if size > 2 * MAX_PART { Err(ReadError::TooLarge) } else { Ok(names) }
}

/// One XML file inside a zip, as text.
pub fn zip_part(bytes: &[u8], path: &str) -> Result<Option<String>, ReadError> {
    part(&mut ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?, path)
}

fn part(zip: &mut ZipArchive<Cursor<&[u8]>>, path: &str) -> Result<Option<String>, ReadError> {
    let file = match zip.by_name(path) {
        Err(ZipError::FileNotFound) => return Ok(None),
        other => other.map_err(damaged)?,
    };
    let mut bytes = Vec::new();
    file.take(MAX_PART + 1).read_to_end(&mut bytes).map_err(damaged)?;
    if bytes.len() as u64 > MAX_PART {
        return Err(ReadError::TooLarge);
    }
    let (text, _, bad) = encoding_rs::UTF_8.decode(&bytes);
    if bad { Err(ReadError::Damaged(format!("{path} is not readable text"))) } else { Ok(Some(text.into_owned())) }
}

pub struct Marks<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// Tab name to the file inside the zip.
    sheets: HashMap<String, String>,
    people: HashMap<String, String>,
    styles: Vec<Style>,
}

#[derive(Clone, Debug, Default)]
struct Style {
    font_red: Option<bool>,
    format: String,
}

/// The style of each cell on one tab.
pub struct Styles<'a> {
    cells: HashMap<(u32, u16), usize>,
    styles: &'a [Style],
    pub no_result: Vec<(u32, u16)>,
}

impl Styles<'_> {
    fn style(&self, row: u32, col: u16) -> Option<&Style> {
        self.styles.get(self.cells.get(&(row, col)).copied().unwrap_or(0))
    }
    pub fn font_red(&self, row: u32, col: u16) -> Option<bool> {
        self.style(row, col)?.font_red
    }
    pub fn look(&self, row: u32, col: u16, value: f64) -> Look {
        let Some(style) = self.style(row, col) else { return Look::default() };
        let mut look = format_look(&style.format, value);
        look.red = match (look.red, style.font_red) {
            (Some(true), _) => Some(true),
            (_, font) => font,
        };
        look
    }
}

impl<'a> Marks<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Marks<'a>, ReadError> {
        let mut m = Marks {
            zip: ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?,
            sheets: HashMap::new(),
            people: HashMap::new(),
            styles: Vec::new(),
        };
        let links = m.links("xl/workbook.xml")?;
        let mut tabs = Vec::new();
        if let Some(xml) = m.part("xl/workbook.xml")? {
            each_start(&xml, |e| {
                if e.local_name().as_ref() == "sheet" {
                    tabs.push((attr(e, "name"), attr(e, "id")));
                }
            })?;
        }
        for (name, id) in tabs {
            if let (Some(name), Some(link)) = (name, id.and_then(|id| links.iter().find(|l| l.id == id))) {
                m.sheets.insert(name, link.target.clone());
            }
        }
        for link in links.iter().filter(|l| l.kind == "person") {
            if let Some(xml) = m.part(&link.target)? {
                let people = &mut m.people;
                each_start(&xml, |e| {
                    if e.local_name().as_ref() == "person"
                        && let (Some(id), Some(name)) = (attr(e, "id"), attr(e, "displayName"))
                    {
                        people.insert(id, name);
                    }
                })?;
            }
        }
        if let Some(link) = links.iter().find(|l| l.kind == "styles")
            && let Some(xml) = m.part(&link.target)?
        {
            m.styles = read_styles(&xml)?;
        }
        Ok(m)
    }

    /// Reads one tab's comments into `tab` and returns its cell styles.
    pub fn sheet(&mut self, name: &str, tab: &mut Tab) -> Result<Styles<'_>, ReadError> {
        let mut styles = Styles { cells: HashMap::new(), styles: &[], no_result: Vec::new() };
        if let Some(path) = self.sheets.get(name).cloned() {
            self.read_comments(&path, tab)?;
            if let Some(xml) = self.part(&path)? {
                read_cell_styles(&xml, &mut styles)?;
            }
        }
        styles.styles = &self.styles;
        Ok(styles)
    }

    fn read_comments(&mut self, sheet: &str, tab: &mut Tab) -> Result<(), ReadError> {
        let links = self.links(sheet)?;
        let mut threads = HashSet::new();
        for link in links.iter().filter(|l| l.kind == "threadedComment") {
            let Some(xml) = self.part(&link.target)? else { continue };
            for c in read_comment_part(&xml, "threadedComment")?.0 {
                threads.extend(c.id);
                let author = c.author.and_then(|id| self.people.get(&id).cloned()).unwrap_or_default();
                add_comment(tab, &c.at, CommentKind::Threaded, author, c.text);
            }
        }
        for link in links.iter().filter(|l| l.kind == "comments") {
            let Some(xml) = self.part(&link.target)? else { continue };
            let (comments, authors) = read_comment_part(&xml, "comment")?;
            for c in comments {
                let author = c.author.and_then(|i| authors.get(i.parse::<usize>().ok()?).cloned()).unwrap_or_default();
                // For old versions of Excel, each thread also leaves a stand-in
                // note. Skip it only if the real thread was found.
                if author.strip_prefix("tc=").is_some_and(|id| threads.contains(id)) {
                    continue;
                }
                // Excel puts the author's name on the first line of a note.
                let text = match c.text.strip_prefix(&author).and_then(|t| t.strip_prefix(':')) {
                    Some(rest) if !author.is_empty() => rest.trim_start().to_owned(),
                    _ => c.text,
                };
                add_comment(tab, &c.at, CommentKind::Note, author, text);
            }
        }
        Ok(())
    }

    fn part(&mut self, path: &str) -> Result<Option<String>, ReadError> {
        part(&mut self.zip, path)
    }

    /// What one part of the file points to.
    fn links(&mut self, part: &str) -> Result<Vec<Link>, ReadError> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let mut links = Vec::new();
        if let Some(xml) = self.part(&format!("{folder}/_rels/{file}.rels"))? {
            each_start(&xml, |e| {
                if let (Some(id), Some(kind), Some(target)) = (attr(e, "Id"), attr(e, "Type"), attr(e, "Target")) {
                    let kind = kind.rsplit('/').next().unwrap_or_default().to_owned();
                    links.push(Link { id, kind, target: join(folder, &target) });
                }
            })?;
        }
        Ok(links)
    }
}

struct Link {
    id: String,
    kind: String,
    target: String,
}

fn join(folder: &str, target: &str) -> String {
    if let Some(from_top) = target.strip_prefix('/') {
        return from_top.to_owned();
    }
    let mut path: Vec<&str> = folder.split('/').collect();
    for step in target.split('/') {
        match step {
            ".." => drop(path.pop()),
            "." => {}
            s => path.push(s),
        }
    }
    path.join("/")
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    let found = e.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name)?;
    found.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned())
}

fn each_start(xml: &str, mut f: impl FnMut(&BytesStart<'_>)) -> Result<(), ReadError> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event().map_err(damaged)? {
            Event::Start(e) | Event::Empty(e) => f(&e),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

/// `B5` is row 4, column 1.
pub fn parse_cell(at: &str) -> Option<(u32, u16)> {
    let at = at.split(':').next()?;
    let split = at.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = at.split_at(split);
    let row: u32 = digits.parse().ok()?;
    Some((row.checked_sub(1)?, parse_col(letters)?))
}

/// `A` is 0. Excel stops at `XFD`.
pub fn parse_col(letters: &str) -> Option<u16> {
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let n = letters.bytes().try_fold(0u32, |n, b| {
        b.is_ascii_alphabetic().then(|| n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1)
    })?;
    u16::try_from(n - 1).ok().filter(|c| *c < 16_384)
}

fn read_cell_styles(xml: &str, out: &mut Styles<'_>) -> Result<(), ReadError> {
    let mut reader = Reader::from_str(xml);
    let (mut row, mut col) = (0u32, 0u32);
    // The cell being read, and whether it has a formula and an answer.
    let mut open: Option<(u32, u16)> = None;
    let (mut formula, mut answer) = (false, false);
    loop {
        let event = reader.read_event().map_err(damaged)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "row" => {
                    row = attr(e, "r").and_then(|r| r.parse().ok()).unwrap_or(row + 1);
                    col = 0;
                }
                "c" => {
                    let at = attr(e, "r").and_then(|r| parse_cell(&r));
                    let at = at.or_else(|| Some((row.checked_sub(1)?, u16::try_from(col).ok()?)));
                    if let Some((r, c)) = at {
                        col = u32::from(c) + 1;
                        if let Some(s) = attr(e, "s").and_then(|s| s.parse().ok()) {
                            out.cells.insert((r, c), s);
                        }
                    }
                    open = at.filter(|_| matches!(event, Event::Start(_)));
                    (formula, answer) = (false, false);
                }
                "f" => formula = true,
                "v" | "is" => answer = matches!(event, Event::Start(_)),
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == "c" => {
                if let Some(at) = open.take()
                    && formula
                    && !answer
                {
                    out.no_result.push(at);
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

#[derive(Default)]
struct RawComment {
    at: String,
    author: Option<String>,
    id: Option<String>,
    text: String,
}

fn add_comment(tab: &mut Tab, at: &str, kind: CommentKind, author: String, text: String) {
    match parse_cell(at) {
        Some((row, col)) => tab.comments.push(CellComment { row, col, kind, author, text }),
        None => tab.lost_comments += 1,
    }
}

fn read_comment_part(xml: &str, element: &str) -> Result<(Vec<RawComment>, Vec<String>), ReadError> {
    let mut reader = Reader::from_str(xml);
    let (mut comments, mut authors) = (Vec::new(), Vec::new());
    let mut now: Option<RawComment> = None;
    let mut author: Option<String> = None;
    // Text counts inside <t> for notes and <text> for threads. Phonetic
    // guides (<rPh>) repeat the text, so they are left out.
    let (mut in_text, mut phonetic) = (false, false);
    let holder = if element == "comment" { "t" } else { "text" };
    loop {
        match reader.read_event().map_err(damaged)? {
            Event::Start(e) => match e.local_name().as_ref() {
                n if n == element => now = Some(raw_comment(&e)),
                "author" => author = Some(String::new()),
                "rPh" => phonetic = true,
                n if n == holder => in_text = true,
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                n if n == element => comments.push(raw_comment(&e)),
                "author" => authors.push(String::new()),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                n if n == element => comments.extend(now.take().map(|mut c| {
                    c.text = c.text.replace("_x000D_", "").trim().to_owned();
                    c
                })),
                "author" => authors.extend(author.take()),
                "rPh" => phonetic = false,
                n if n == holder => in_text = false,
                _ => {}
            },
            Event::Text(t) => push(&mut now, &mut author, in_text && !phonetic, &t.xml10_content()),
            Event::CData(t) => push(&mut now, &mut author, in_text && !phonetic, &t.xml10_content()),
            Event::GeneralRef(r) => {
                let text = match r.resolve_char_ref().map_err(damaged)? {
                    Some(c) => c.to_string(),
                    None => quick_xml::escape::resolve_predefined_entity(&r.xml10_content()).unwrap_or("").to_owned(),
                };
                push(&mut now, &mut author, in_text && !phonetic, &text);
            }
            Event::Eof => return Ok((comments, authors)),
            _ => {}
        }
    }
}

fn raw_comment(e: &BytesStart<'_>) -> RawComment {
    RawComment {
        at: attr(e, "ref").unwrap_or_default(),
        author: attr(e, "authorId").or_else(|| attr(e, "personId")),
        id: attr(e, "id"),
        text: String::new(),
    }
}

fn push(comment: &mut Option<RawComment>, author: &mut Option<String>, in_text: bool, text: &str) {
    if let Some(a) = author {
        a.push_str(text);
    } else if let Some(c) = comment
        && in_text
    {
        c.text.push_str(text);
    }
}

fn read_styles(xml: &str) -> Result<Vec<Style>, ReadError> {
    let mut reader = Reader::from_str(xml);
    let mut formats: HashMap<u32, String> = HashMap::new();
    let mut fonts: Vec<Option<bool>> = Vec::new();
    let mut styles = Vec::new();
    let mut inside = String::new();
    loop {
        match reader.read_event().map_err(damaged)? {
            ref event @ (Event::Start(ref e) | Event::Empty(ref e)) => match e.local_name().as_ref() {
                n @ ("fonts" | "cellXfs" | "cellStyleXfs" | "dxfs") if matches!(event, Event::Start(_)) => {
                    inside = n.to_owned();
                }
                "numFmt" if inside != "dxfs" => {
                    if let (Some(id), Some(code)) = (attr(e, "numFmtId"), attr(e, "formatCode")) {
                        formats.extend(id.parse().ok().map(|id: u32| (id, code)));
                    }
                }
                "font" if inside == "fonts" => fonts.push(Some(false)),
                "color" if inside == "fonts" => {
                    if let Some(font) = fonts.last_mut() {
                        *font = is_red(e);
                    }
                }
                "xf" if inside == "cellXfs" => {
                    let id = |name| attr(e, name).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                    let format = id("numFmtId");
                    styles.push(Style {
                        font_red: fonts.get(id("fontId") as usize).copied().flatten(),
                        format: formats.get(&format).cloned().unwrap_or_else(|| built_in(format).to_owned()),
                    });
                }
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == inside => inside.clear(),
            Event::Eof => return Ok(styles),
            _ => {}
        }
    }
}

fn is_red(color: &BytesStart<'_>) -> Option<bool> {
    if let Some(rgb) = attr(color, "rgb") {
        let n = u32::from_str_radix(&rgb, 16).ok()?;
        let (r, g, b) = ((n >> 16) & 255, (n >> 8) & 255, n & 255);
        return Some(r >= 0x90 && g <= 0x50 && b <= 0x50);
    }
    if let Some(i) = attr(color, "indexed") {
        return Some(matches!(i.as_str(), "2" | "10" | "16"));
    }
    match attr(color, "theme").as_deref() {
        // Background and text colors. The accents depend on the theme.
        Some("0" | "1" | "2" | "3") => Some(false),
        Some(_) => None,
        None => Some(false),
    }
}

/// Excel's built-in formats that matter for signs.
fn built_in(id: u32) -> &'static str {
    match id {
        5 | 7 => "$#,##0.00_);($#,##0.00)",
        6 | 8 => "$#,##0.00_);[Red]($#,##0.00)",
        37 | 39 | 41..=44 => "#,##0.00_);(#,##0.00)",
        38 | 40 => "#,##0.00_);[Red](#,##0.00)",
        _ => "General",
    }
}

/// How a number format shows a value's sign.
fn format_look(format: &str, value: f64) -> Look {
    let sections = sections(format);
    if sections.iter().any(|s| s.conditional) {
        return Look::default();
    }
    let has_own = value < 0.0 && sections.len() > 1;
    let Some(s) = sections.get(usize::from(has_own)) else { return Look::default() };
    // With no section of its own, a negative gets a minus sign by itself.
    let minus = s.minus || (value < 0.0 && !has_own);
    Look { red: Some(s.red), parentheses: Some(s.parentheses), minus: Some(minus) }
}

#[derive(Default)]
struct Section {
    red: bool,
    parentheses: bool,
    minus: bool,
    conditional: bool,
}

fn sections(format: &str) -> Vec<Section> {
    let mut all = vec![Section::default()];
    let mut chars = format.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let Some(s) = all.last_mut() else { break };
        match c {
            '"' => quoted = !quoted,
            '(' => s.parentheses = true,
            '-' | '\u{2212}' => s.minus = true,
            _ if quoted => {}
            // A space as wide as the next character, or that character repeated.
            '_' | '*' => drop(chars.next()),
            '[' => {
                let tag: String = chars.by_ref().take_while(|c| *c != ']').collect();
                let tag = tag.to_ascii_lowercase();
                s.red |= matches!(tag.as_str(), "red" | "color3" | "color 3");
                s.conditional |= tag.starts_with(['<', '>', '=']);
            }
            ';' => all.push(Section::default()),
            _ => {}
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_show_signs() {
        let look = |f, v| {
            let l = format_look(f, v);
            (l.red, l.parentheses, l.minus)
        };
        let (y, n) = (Some(true), Some(false));
        assert_eq!(look("General", -5.0), (n, n, y));
        assert_eq!(look("0.00", 5.0), (n, n, n));
        assert_eq!(look("#,##0.00_);(#,##0.00)", -5.0), (n, y, n));
        assert_eq!(look("#,##0.00_);(#,##0.00)", 5.0), (n, n, n), "_) is a space, not a parenthesis");
        assert_eq!(look("#,##0.00_);[Red](#,##0.00)", -5.0), (y, y, n));
        assert_eq!(look("0.00;0.00", -5.0), (n, n, n), "this format hides the sign");
        assert_eq!(look("0.00;\\-0.00", -5.0), (n, n, y));
        assert_eq!(look("[<0](0.00);0.00", -5.0), (None, None, None));
    }

    #[test]
    fn cell_positions() {
        assert_eq!(parse_cell("A1"), Some((0, 0)));
        assert_eq!(parse_cell("AD38:AE40"), Some((37, 29)));
        for bad in ["", "A", "5", "A0", "XFE1", "A1B", "ZZZZ1", "é1"] {
            assert_eq!(parse_cell(bad), None, "{bad}");
        }
    }

    #[test]
    fn links_resolve() {
        assert_eq!(join("xl/worksheets", "../comments1.xml"), "xl/comments1.xml");
        assert_eq!(join("xl", "/xl/a.xml"), "xl/a.xml");
        assert_eq!(join("xl", "worksheets/sheet1.xml"), "xl/worksheets/sheet1.xml");
    }
}
