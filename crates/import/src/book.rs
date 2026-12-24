//! A spreadsheet file in memory: values, how they look, and comments.

use crate::marks::{self, Marks};
use calamine::{Data, Reader, SheetType, SheetVisible, Xlsx};
use chrono::NaiveDate;
use osd_engine::CommentKind;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub(crate) const MAX_FILE: usize = 200 << 20;
/// Far more than any real cash sheet. It stops a broken or hostile file from
/// using up the PC's memory.
const MAX_CELLS: usize = 3_000_000;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("This file is protected with a password. Open it in Excel, remove the password, save it, and try again.")]
    Password,
    #[error("This is not a spreadsheet the app can read. It reads xlsx, xlsm, xlsb, xls, ods and csv.")]
    NotASpreadsheet,
    #[error("This file is damaged or incomplete, so it was not read. ({0})")]
    Damaged(String),
    #[error("This file is too large for the app to read safely.")]
    TooLarge,
    #[error("Cancelled")]
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Text(String),
    Day(NaiveDate),
    /// A spreadsheet error such as `#REF!`.
    Error(String),
    /// A formula the file holds no answer for.
    NoResult,
}

/// How a cell shows its sign. `None` means it could not be worked out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub red: Option<bool>,
    pub parentheses: Option<bool>,
    pub minus: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub value: Value,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellComment {
    pub row: u32,
    pub col: u16,
    pub kind: CommentKind,
    pub author: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Tab {
    pub name: String,
    pub hidden: bool,
    pub cells: BTreeMap<(u32, u16), Cell>,
    pub comments: Vec<CellComment>,
    /// Comments whose position made no sense.
    pub lost_comments: usize,
    pub rows: u32,
    pub cols: u16,
}

impl Tab {
    pub fn cell(&self, row: u32, col: u16) -> Option<&Cell> {
        self.cells.get(&(row, col))
    }

    fn put(&mut self, row: u32, col: u16, value: Value, look: Look) -> Result<(), ReadError> {
        if self.cells.len() >= MAX_CELLS {
            return Err(ReadError::TooLarge);
        }
        self.rows = self.rows.max(row + 1);
        self.cols = self.cols.max(col.saturating_add(1));
        self.cells.insert((row, col), Cell { value, look });
        Ok(())
    }
}

#[derive(Debug)]
pub struct Book {
    pub name: String,
    pub bytes: Vec<u8>,
    pub tabs: Vec<Tab>,
    /// False for formats whose colors and comments cannot be read.
    pub has_marks: bool,
}

impl Book {
    /// `keep_going` returns false to cancel.
    pub fn read(name: &str, bytes: Vec<u8>, mut keep_going: impl FnMut() -> bool) -> Result<Book, ReadError> {
        if bytes.len() > MAX_FILE {
            return Err(ReadError::TooLarge);
        }
        // Spreadsheet libraries can panic on badly broken files. Report that
        // as a damaged file instead.
        let read = catch_unwind(AssertUnwindSafe(|| read_tabs(name, &bytes, &mut keep_going)));
        let (tabs, has_marks) = read.unwrap_or_else(|_| Err(ReadError::Damaged("unreadable contents".into())))?;
        Ok(Book { name: name.to_owned(), bytes, tabs, has_marks })
    }

    /// One tab of plain text, such as a table read from a scanned page.
    pub fn from_rows(name: &str, tab: &str, rows: &[Vec<String>]) -> Result<Book, ReadError> {
        let mut t = Tab { name: tab.to_owned(), ..Tab::default() };
        for (row, texts) in (0u32..).zip(rows) {
            for (col, text) in (0u16..=u16::MAX).zip(texts).filter(|(_, t)| !t.trim().is_empty()) {
                t.put(row, col, Value::Text(text.trim().to_owned()), Look::default())?;
            }
        }
        Ok(Book { name: name.to_owned(), bytes: Vec::new(), tabs: vec![t], has_marks: false })
    }

    /// The file name without its ending.
    pub fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(&self.name, |(stem, _)| stem)
    }
}

fn damaged(e: impl std::fmt::Display) -> ReadError {
    ReadError::Damaged(e.to_string())
}

fn read_tabs(name: &str, bytes: &[u8], go: &mut dyn FnMut() -> bool) -> Result<(Vec<Tab>, bool), ReadError> {
    let ending = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    if bytes.starts_with(b"PK") {
        let inside = marks::zip_names(bytes)?;
        if inside.iter().any(|n| n == "xl/workbook.xml") {
            return Ok((read_xlsx(bytes, go)?, true));
        }
        return if inside.iter().any(|n| n == "xl/workbook.bin") {
            Ok((read_xlsb(bytes, go)?, false))
        } else if inside.iter().any(|n| n == "content.xml") {
            Ok((read_other(calamine::Ods::new(Cursor::new(bytes)).map_err(damaged)?, go)?, false))
        } else {
            Err(ReadError::NotASpreadsheet)
        };
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        // Excel wraps password-protected files in the old container format.
        let label: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
        if bytes.windows(label.len()).any(|w| w == label) {
            return Err(ReadError::Password);
        }
        let book = calamine::Xls::new(Cursor::new(bytes)).map_err(|e| match e {
            calamine::XlsError::Password => ReadError::Password,
            e => damaged(e),
        })?;
        return Ok((read_other(book, go)?, false));
    }
    if matches!(ending.as_str(), "csv" | "tsv" | "txt") {
        return Ok((vec![read_csv(name, bytes)?], false));
    }
    Err(ReadError::NotASpreadsheet)
}

fn read_xlsx(bytes: &[u8], go: &mut dyn FnMut() -> bool) -> Result<Vec<Tab>, ReadError> {
    let mut marks = Marks::open(bytes)?;
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|e| match e {
        calamine::XlsxError::Password => ReadError::Password,
        e => damaged(e),
    })?;
    let mut tabs = Vec::new();
    for sheet in book.sheets_metadata().to_vec() {
        if !go() {
            return Err(ReadError::Cancelled);
        }
        if sheet.typ != SheetType::WorkSheet {
            continue;
        }
        let mut tab = Tab { hidden: sheet.visible != SheetVisible::Visible, ..Tab::default() };
        let styles = marks.sheet(&sheet.name, &mut tab)?;
        // Read cell by cell. A stray cell at the far corner of a sheet would
        // make a full grid too big for memory.
        let mut cells = book.worksheet_cells_reader(&sheet.name).map_err(damaged)?;
        while let Some(cell) = cells.next_cell().map_err(damaged)? {
            let (row, col) = cell.get_position();
            let Ok(col) = u16::try_from(col) else { continue };
            let Some(value) = value(&Data::from(cell.get_value().clone())) else { continue };
            let look = match value {
                Value::Number(n) => styles.look(row, col, n),
                _ => Look { red: styles.font_red(row, col), ..Look::default() },
            };
            tab.put(row, col, value, look)?;
        }
        for (row, col) in styles.no_result {
            if tab.cell(row, col).is_none() {
                tab.put(row, col, Value::NoResult, Look::default())?;
            }
        }
        tab.name = sheet.name;
        tabs.push(tab);
    }
    Ok(tabs)
}

/// Cell by cell, for the same reason as xlsx.
fn read_xlsb(bytes: &[u8], go: &mut dyn FnMut() -> bool) -> Result<Vec<Tab>, ReadError> {
    let mut book = calamine::Xlsb::new(Cursor::new(bytes)).map_err(damaged)?;
    let mut tabs = Vec::new();
    for sheet in book.sheets_metadata().to_vec() {
        if !go() {
            return Err(ReadError::Cancelled);
        }
        if sheet.typ != SheetType::WorkSheet {
            continue;
        }
        let mut tab = Tab { hidden: sheet.visible != SheetVisible::Visible, ..Tab::default() };
        let mut cells = book.worksheet_cells_reader(&sheet.name).map_err(damaged)?;
        while let Some(cell) = cells.next_cell().map_err(damaged)? {
            let (row, col) = cell.get_position();
            let Ok(col) = u16::try_from(col) else { continue };
            if let Some(value) = value(&Data::from(cell.get_value().clone())) {
                tab.put(row, col, value, Look::default())?;
            }
        }
        tab.name = sheet.name;
        tabs.push(tab);
    }
    Ok(tabs)
}

fn read_other<R: Reader<Cursor<B>>, B: AsRef<[u8]>>(
    mut book: R,
    go: &mut dyn FnMut() -> bool,
) -> Result<Vec<Tab>, ReadError>
where
    R::Error: std::fmt::Display,
{
    let mut tabs = Vec::new();
    for sheet in book.sheets_metadata().to_vec() {
        if !go() {
            return Err(ReadError::Cancelled);
        }
        if sheet.typ != SheetType::WorkSheet {
            continue;
        }
        let range = book.worksheet_range(&sheet.name).map_err(damaged)?;
        let (top, left) = range.start().unwrap_or_default();
        let mut tab = Tab { hidden: sheet.visible != SheetVisible::Visible, name: sheet.name, ..Tab::default() };
        for (row, col, data) in range.used_cells() {
            let Ok(col) = u16::try_from(left as usize + col) else { continue };
            if let Some(value) = value(data) {
                tab.put(top + row as u32, col, value, Look::default())?;
            }
        }
        tabs.push(tab);
    }
    Ok(tabs)
}

fn value(data: &Data) -> Option<Value> {
    Some(match data {
        Data::Empty => return None,
        Data::Int(i) => Value::Number(*i as f64),
        Data::Float(f) => Value::Number(*f),
        Data::String(s) if s.trim().is_empty() => return None,
        Data::String(s) => Value::Text(s.clone()),
        Data::Bool(b) => Value::Text(if *b { "TRUE" } else { "FALSE" }.to_owned()),
        Data::DateTime(d) if d.is_datetime() => match d.as_datetime() {
            Some(t) => Value::Day(t.date()),
            None => Value::Number(d.as_f64()),
        },
        Data::DateTime(d) => Value::Text(format!("a length of time ({})", d.as_f64())),
        Data::DateTimeIso(s) => match s.get(..10).and_then(|d| d.parse().ok()) {
            Some(day) => Value::Day(day),
            None => Value::Text(s.clone()),
        },
        Data::DurationIso(s) => Value::Text(s.clone()),
        Data::Error(e) => Value::Error(e.to_string()),
    })
}

fn read_csv(name: &str, bytes: &[u8]) -> Result<Tab, ReadError> {
    // Honors a byte order mark. Otherwise UTF-8, or the older Windows
    // encoding that Excel still uses for plain "CSV".
    let (text, _, bad) = encoding_rs::UTF_8.decode(bytes);
    let text = if bad { encoding_rs::WINDOWS_1252.decode(bytes).0 } else { text };
    if text.contains('\0') {
        return Err(ReadError::NotASpreadsheet);
    }
    let head: String = text.lines().take(20).collect();
    let delimiter = b",\t;".iter().copied().rev().max_by_key(|d| head.bytes().filter(|b| b == d).count());
    let mut tab = Tab { name: name.rsplit_once('.').map_or(name, |(s, _)| s).to_owned(), ..Tab::default() };
    let delimiter = char::from(delimiter.unwrap_or(b','));
    for (row, fields) in (0u32..).zip(csv_rows(&text, delimiter)) {
        for (col, field) in (0u16..=u16::MAX).zip(&fields) {
            let field = field.trim();
            if field.is_empty() {
                continue;
            }
            let plain = field.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'));
            let value = match field.parse::<f64>() {
                Ok(n) if plain => Value::Number(n),
                _ => Value::Text(field.to_owned()),
            };
            tab.put(row, col, value, Look::default())?;
        }
    }
    Ok(tab)
}

/// Splits CSV text the way Excel does. Blank lines stay as empty rows, so
/// every cell keeps its true position. The csv crate drops them.
fn csv_rows(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let Some(row) = rows.last_mut() else { break };
        let Some(field) = row.last_mut() else { break };
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
            }
            _ if quoted => field.push(c),
            _ if c == delimiter => row.push(String::new()),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\n' => rows.push(vec![String::new()]),
            _ => field.push(c),
        }
    }
    rows
}
