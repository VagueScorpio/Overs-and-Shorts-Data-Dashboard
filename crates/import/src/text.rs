//! Finds the text in an attached file, so it can be searched.

use crate::book::{Book, MAX_FILE, ReadError};
use crate::marks::{damaged, zip_names, zip_part};
use crate::reading::show;
use quick_xml::events::Event;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What was found in a file. `problem` says why there is no text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub text: String,
    pub problem: String,
    /// For each page of a PDF, whether it has text. Later pages may be missing.
    pub pages: Vec<bool>,
}

/// File endings that can be attached.
pub const ATTACHABLE: [&str; 20] = [
    "pdf", "docx", "doc", "xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv", "txt", "rtf", "log", "md", "png", "jpg",
    "jpeg", "bmp", "tif", "tiff",
];
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "tif", "tiff"];
const TABLES: [&str; 7] = ["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv"];

pub fn ending(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// True if the file is made of pages that Windows can show as pictures.
pub fn has_pages(name: &str) -> bool {
    let kind = ending(name);
    kind == "pdf" || PICTURES.contains(&kind.as_str())
}

/// True if the file can be read as a table.
pub fn is_table(name: &str) -> bool {
    TABLES.contains(&ending(name).as_str())
}

/// Fails only for files that cannot be attached at all.
pub fn find_text(name: &str, bytes: &[u8]) -> Result<Found, String> {
    let kind = ending(name);
    if !ATTACHABLE.contains(&kind.as_str()) {
        return Err("Only PDF, Word, spreadsheet, CSV, text and picture files can be attached.".to_owned());
    }
    if bytes.len() > MAX_FILE {
        return Err(ReadError::TooLarge.to_string());
    }
    let problem = |text: &str| Found { problem: text.to_owned(), ..Found::default() };
    if PICTURES.contains(&kind.as_str()) {
        return Ok(Found::default());
    }
    // The libraries that read these can panic on badly broken files.
    let mut pages = Vec::new();
    let read = catch_unwind(AssertUnwindSafe(|| match kind.as_str() {
        "pdf" => pdf(bytes).map(|all| {
            pages = all.iter().map(|t| t.chars().any(char::is_alphanumeric)).collect();
            all.join("\n")
        }),
        "docx" => word(bytes).map_err(|e| e.to_string()),
        "doc" => Err("This is the older Word format. Save it as .docx in Word to make its text searchable.".to_owned()),
        "rtf" => Err("Text in this type of file cannot be read. Save it as .docx to make it searchable.".to_owned()),
        "txt" | "log" | "md" => plain(bytes),
        _ => sheets(name, bytes),
    }));
    let read = read.unwrap_or_else(|_| Err("The file is damaged, so its text could not be read.".to_owned()));
    Ok(match read {
        Ok(text) => {
            let text = tidy(&text);
            // A PDF without text is a scan, and its pages can be read.
            let empty = text.is_empty() && kind != "pdf";
            Found { problem: if empty { "No text was found.".to_owned() } else { String::new() }, text, pages }
        }
        Err(why) => problem(&why),
    })
}

/// Drops blank lines, extra spaces and characters that cannot be shown.
fn tidy(text: &str) -> String {
    let lines = text.lines().map(|l| {
        let clean: String = l.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        clean.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The text of each page.
fn pdf(bytes: &[u8]) -> Result<Vec<String>, String> {
    use pdf_extract::{Error, OutputError, extract_text_from_mem, extract_text_from_mem_by_pages};
    // By pages, it stops at the first page it cannot read and does not say why.
    let read = extract_text_from_mem_by_pages(bytes)
        .and_then(|pages| if pages.is_empty() { extract_text_from_mem(bytes).map(|t| vec![t]) } else { Ok(pages) });
    read.map_err(|e| match e {
        OutputError::PdfError(Error::InvalidPassword | Error::Decryption(_) | Error::UnsupportedSecurityHandler(_)) => {
            "This PDF is protected with a password, so its text could not be read.".to_owned()
        }
        e => format!("The text could not be read. ({e})"),
    })
}

fn plain(bytes: &[u8]) -> Result<String, String> {
    let (text, _, bad) = encoding_rs::UTF_8.decode(bytes);
    let text = if bad { encoding_rs::WINDOWS_1252.decode(bytes).0 } else { text };
    if text.contains('\0') { Err("This is not a text file.".to_owned()) } else { Ok(text.into_owned()) }
}

fn sheets(name: &str, bytes: &[u8]) -> Result<String, String> {
    let book = Book::read(name, bytes.to_vec(), || true).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for tab in &book.tabs {
        out += &tab.name;
        let mut row = None;
        for ((r, _), cell) in &tab.cells {
            out.push(if row == Some(*r) { ' ' } else { '\n' });
            row = Some(*r);
            out += &show(cell).unwrap_or_default();
        }
        for c in &tab.comments {
            out.push('\n');
            out += &c.text;
        }
        out.push('\n');
    }
    Ok(out)
}

/// The body of a Word file, then its headers, footers and notes.
fn word(bytes: &[u8]) -> Result<String, ReadError> {
    let names = zip_names(bytes)?;
    let body = "word/document.xml";
    if !names.iter().any(|n| n == body) {
        return Err(ReadError::Damaged("there is no Word text in it".to_owned()));
    }
    let extra = |n: &&String| {
        ["word/header", "word/footer", "word/footnotes", "word/endnotes", "word/comments"]
            .iter()
            .any(|start| n.starts_with(start) && n.ends_with(".xml"))
    };
    let mut out = String::new();
    for name in std::iter::once(body).chain(names.iter().filter(extra).map(String::as_str)) {
        let Some(xml) = zip_part(bytes, name)? else { continue };
        let mut reader = quick_xml::Reader::from_str(&xml);
        let mut in_text = false;
        loop {
            match reader.read_event().map_err(damaged)? {
                Event::Start(e) => in_text |= e.local_name().as_ref() == "t",
                Event::End(e) => match e.local_name().as_ref() {
                    "t" => in_text = false,
                    "p" => out.push('\n'),
                    "tc" => out.push(' '),
                    _ => {}
                },
                Event::Empty(e) => match e.local_name().as_ref() {
                    "tab" => out.push(' '),
                    "br" | "cr" => out.push('\n'),
                    _ => {}
                },
                Event::Text(t) if in_text => out += &t.xml10_content(),
                Event::GeneralRef(r) if in_text => match r.resolve_char_ref().map_err(damaged)? {
                    Some(c) => out.push(c),
                    None => out += quick_xml::escape::resolve_predefined_entity(&r.xml10_content()).unwrap_or(""),
                },
                Event::Eof => break,
                _ => {}
            }
        }
        out.push('\n');
    }
    Ok(out)
}
