//! Tables as Excel and CSV files.

use crate::model::{Report, Table, Value};
use crate::words::is_small;
use crate::{Progress, Result, failed, report};
use rust_xlsxwriter::{Color, DocProperties, Format, FormatAlign, Workbook, Worksheet};
use std::collections::HashSet;

/// Excel allows 31 letters in a tab's name, and not these.
fn tab_name(title: &str, used: &mut HashSet<String>) -> String {
    let clean: String =
        title.chars().map(|c| if "[]:*?/\\'".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if clean.is_empty() || clean.eq_ignore_ascii_case("history") { "Table".to_owned() } else { clean };
    for n in 1.. {
        let end = if n == 1 { String::new() } else { format!(" {n}") };
        let name: String = base.chars().take(31 - end.len()).collect::<String>().trim_end().to_owned() + &end;
        if used.insert(name.to_lowercase()) {
            return name;
        }
    }
    base
}

/// A cell in Excel holds this many letters.
const MOST_LETTERS: usize = 32_767;

fn fits(text: &str) -> String {
    // Excel counts the two halves of an emoji, so leave plenty of room.
    if text.encode_utf16().count() <= MOST_LETTERS {
        return text.to_owned();
    }
    text.chars().take(16_000).collect::<String>() + " (cut, because an Excel cell holds no more)"
}

/// One tab for each table, and one that says what the columns mean.
pub fn xlsx(r: &Report, progress: Progress<'_>) -> Result<Vec<u8>> {
    let mut book = Workbook::new();
    book.set_properties(&DocProperties::new().set_title(&r.title));
    let bold = Format::new().set_bold();
    let head = bold.clone().set_text_wrap().set_align(FormatAlign::Top);
    let right = head.clone().set_align(FormatAlign::Right);
    let wrap = Format::new().set_text_wrap().set_align(FormatAlign::Top);
    let day = Format::new().set_num_format("ddd mmm d, yyyy").set_align(FormatAlign::Left);
    let amount = Format::new().set_num_format("#,##0.00_);(#,##0.00)");
    // Excel's own red is too bright to read well, so shorts get their own.
    let short = Format::new().set_num_format("#,##0.00_);(#,##0.00)").set_font_color(Color::RGB(0xB3261E));
    let number = Format::new().set_num_format("#,##0");
    let (share, small) = (Format::new().set_num_format("0.0%"), Format::new().set_num_format("0.000%"));
    let rate = Format::new().set_num_format("0.00");
    let words = Format::new().set_align(FormatAlign::Right);
    let mut used = HashSet::from(["about".to_owned()]);
    let rows: usize = r.tables().map(|t| t.rows.len()).sum();
    let mut done = 0;
    for t in r.tables() {
        let sheet = book.add_worksheet();
        sheet.set_name(tab_name(&t.title, &mut used)).map_err(failed)?;
        let mut wide: Vec<usize> = t.cols.iter().map(|c| c.name.chars().count() + 3).collect();
        for (c, col) in t.cols.iter().enumerate() {
            let f = if col.number { &right } else { &head };
            sheet.write_with_format(0, c as u16, col.name.as_str(), f).map_err(failed)?;
        }
        for (n, row) in t.rows.iter().enumerate() {
            if n.is_multiple_of(500) {
                report(progress, done, rows + 1)?;
            }
            done += 1;
            let at = n as u32 + 1;
            for (c, v) in row.iter().enumerate() {
                let i = c as u16;
                wide[c] = wide[c].max(v.text().chars().count() + 2);
                let wrote = match v {
                    Value::Text(t) if t.is_empty() => continue,
                    // Written as text, so nothing in it can run as a formula.
                    Value::Text(t) => sheet.write_string(at, i, fits(t)),
                    Value::Day(d) => sheet.write_with_format(at, i, d, &day),
                    Value::Money(m) if m.is_short() => sheet.write_with_format(at, i, m.dollars(), &short),
                    Value::Money(m) => sheet.write_with_format(at, i, m.dollars(), &amount),
                    Value::Count(k) => sheet.write_with_format(at, i, *k as f64, &number),
                    Value::Share(Some(s)) => {
                        sheet.write_with_format(at, i, *s, if is_small(*s) { &small } else { &share })
                    }
                    Value::Rate(Some(x)) => sheet.write_with_format(at, i, *x, &rate),
                    Value::Share(None) | Value::Rate(None) | Value::Few => {
                        sheet.write_with_format(at, i, v.text(), &words)
                    }
                };
                wrote.map_err(failed)?;
            }
        }
        finish(sheet, t, &wide)?;
    }
    let about = book.add_worksheet();
    about.set_name("About").map_err(failed)?;
    about.set_column_width(0, 28).map_err(failed)?;
    about.set_column_width(1, 60).map_err(failed)?;
    about.set_column_width(2, 60).map_err(failed)?;
    about.write_with_format(0, 0, r.title.as_str(), &bold).map_err(failed)?;
    let mut at = 1;
    for line in &r.about {
        about.write_string(at, 0, line).map_err(failed)?;
        at += 1;
    }
    for t in r.tables() {
        at += 1;
        for (c, name) in [t.title.as_str(), "What it means", "How it is worked out"].into_iter().enumerate() {
            about.write_with_format(at, c as u16, name, &head).map_err(failed)?;
        }
        for col in &t.cols {
            at += 1;
            for (c, text) in [&col.name, &col.meaning.what, &col.meaning.how].into_iter().enumerate() {
                about.write_with_format(at, c as u16, text.as_str(), &wrap).map_err(failed)?;
            }
        }
        at += 1;
    }
    report(progress, rows, rows + 1)?;
    book.save_to_buffer().map_err(failed)
}

fn finish(sheet: &mut Worksheet, t: &Table, wide: &[usize]) -> Result<()> {
    for (c, w) in wide.iter().enumerate() {
        sheet.set_column_width(c as u16, (*w).clamp(8, 60) as f64).map_err(failed)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(failed)?;
    if !t.rows.is_empty() && !t.cols.is_empty() {
        sheet.autofilter(0, 0, t.rows.len() as u32, t.cols.len() as u16 - 1).map_err(failed)?;
    }
    Ok(())
}

/// Text that a spreadsheet would run as a formula gets an apostrophe in front.
fn safe(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_owned() }
}

fn quoted(text: &str) -> String {
    if text.contains(['"', ',', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// Shorts keep their parentheses, which Excel reads as less than zero.
/// Amounts have no thousands commas, and dates are written 2024-03-01.
pub fn csv(t: &Table, progress: Progress<'_>) -> Result<Vec<u8>> {
    // Excel needs this mark to read letters such as é.
    let mut out = "\u{feff}".to_owned();
    let mut line = |cells: Vec<String>| {
        out.push_str(&cells.iter().map(|c| quoted(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    };
    line(t.cols.iter().map(|c| safe(&c.name)).collect());
    for (n, row) in t.rows.iter().enumerate() {
        if n.is_multiple_of(500) {
            report(progress, n, t.rows.len())?;
        }
        let cell = |v: &Value| match v {
            Value::Text(t) => safe(t),
            Value::Day(d) => d.to_string(),
            Value::Money(_) | Value::Count(_) => v.text().replace(',', ""),
            _ => v.text(),
        };
        line(row.iter().map(cell).collect());
    }
    Ok(out.into_bytes())
}
