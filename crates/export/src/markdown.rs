//! Reports as Markdown. A chart is written as its figures.

use crate::model::{Part, Report, Table, as_table, marked, some_rows};

/// Keeps signs in names and comments from being read as Markdown.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '|' | '~' | '#' => out.extend(['\\', c]),
            '<' => out += "&lt;",
            '&' => out += "&amp;",
            '\r' => {}
            '\n' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn table(out: &mut String, t: &Table) {
    let (rows, cut) = some_rows(t);
    if !t.title.is_empty() {
        *out += &format!("### {}\n\n", plain(&t.title));
    }
    if rows.is_empty() {
        *out += "Nothing here.\n\n";
        return;
    }
    let mut line = |cells: Vec<String>| *out += &format!("| {} |\n", cells.join(" | "));
    line(t.cols.iter().map(|c| plain(&c.title())).collect());
    line(t.cols.iter().map(|c| if c.number { "---:" } else { "---" }.to_owned()).collect());
    for row in rows {
        line(row.iter().map(|v| plain(&v.text())).collect());
    }
    out.push('\n');
    if let Some(cut) = cut {
        *out += &format!("{cut}\n\n");
    }
}

pub fn markdown(r: &Report) -> String {
    let mut out = format!("# {}\n\n", plain(&r.title));
    for line in r.opening() {
        out += &format!("{}\n\n", plain(&line));
    }
    for part in &r.parts {
        match part {
            Part::Heading(h) => out += &format!("## {}\n\n", plain(h)),
            Part::Text(t) => out += &format!("{}\n\n", plain(t)),
            Part::Figures(title, all) => table(&mut out, &as_table(title, all)),
            Part::Table(t) => table(&mut out, t),
            Part::Chart(c) if c.listed => {
                let name = plain(&marked(&c.title, &c.mark));
                out += &format!("**Chart: {name}.** The table with it has the same figures.\n\n");
            }
            Part::Chart(c) => {
                let mut t = c.table();
                t.title = marked(&c.title, &c.mark);
                table(&mut out, &t);
            }
        }
    }
    out
}
