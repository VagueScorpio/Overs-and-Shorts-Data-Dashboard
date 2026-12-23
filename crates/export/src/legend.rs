//! Markers such as [A12], and the Legend that explains them.
//!
//! The letter is the section and the number is the figure in it, like a seat
//! in a theater: row A, seat 12.

use crate::model::{Col, Meaning, Part, Report, Table, Value};

/// `A` to `Z`, then `AA`, `AB` and so on.
fn letters(mut n: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'A' + (n % 26) as u8));
        if n < 26 {
            return out;
        }
        n = n / 26 - 1;
    }
}

/// Gives every figure, table column and chart its marker.
pub fn mark(report: &mut Report) {
    let mut section = 0;
    for part in &mut report.parts {
        let letter = letters(section);
        match part {
            Part::Figures(_, all) => {
                for (i, f) in all.iter_mut().enumerate() {
                    f.mark = format!("{letter}{}", i + 1);
                }
            }
            Part::Table(t) => {
                for (i, c) in t.cols.iter_mut().enumerate() {
                    c.mark = format!("{letter}{}", i + 1);
                }
            }
            Part::Chart(c) => c.mark = format!("{letter}1"),
            Part::Heading(_) | Part::Text(_) => continue,
        }
        section += 1;
    }
}

/// The Legend for a report that has its markers.
pub fn legend(report: &Report) -> Report {
    let mut parts = Vec::new();
    let mut heading = String::new();
    for part in &report.parts {
        let (title, rows) = match part {
            Part::Heading(h) => {
                heading.clone_from(h);
                continue;
            }
            Part::Text(_) => continue,
            Part::Figures(title, all) => {
                (title, all.iter().map(|f| row(&f.mark, &f.name, &f.meaning)).collect::<Vec<_>>())
            }
            Part::Table(t) => (&t.title, t.cols.iter().map(|c| row(&c.mark, &c.name, &c.meaning)).collect()),
            Part::Chart(c) => (&c.title, vec![row(&c.mark, &c.title, &c.meaning)]),
        };
        let kind = match part {
            Part::Chart(_) => "chart",
            Part::Table(_) => "table",
            _ => "figures",
        };
        let place = if heading.is_empty() || heading == *title { String::new() } else { format!("{heading}: ") };
        let name = if title.is_empty() { &report.title } else { title };
        let col = |name: &str| Col::new(name, false, Meaning::default());
        let cols = ["Marker", "Name", "What it means", "How it is worked out", "Where it comes from"].map(col).into();
        parts.push(Part::Table(Table { title: format!("{place}{name} ({kind})"), cols, rows }));
    }
    if !report.sources.is_empty() {
        parts.push(Part::Heading("Files the figures were imported from".to_owned()));
        parts.extend(report.sources.iter().cloned().map(Part::Text));
    }
    let mut about = vec![
        "Each marker in the report has a row here. The letter is the section, and the number is the figure in it."
            .to_owned(),
    ];
    about.extend(report.about.iter().cloned());
    Report { title: format!("Legend: {}", report.title), about, parts, ..Report::default() }
}

fn row(mark: &str, name: &str, m: &Meaning) -> Vec<Value> {
    [format!("[{mark}]"), name.to_owned(), m.what.clone(), m.how.clone(), m.source.clone()].map(Value::Text).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Figure;

    #[test]
    fn letters_go_past_z() {
        assert_eq!([0, 25, 26, 51, 52, 701, 702].map(letters), ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
    }

    #[test]
    fn every_marker_is_explained_once() {
        let meaning = |t: &str| Meaning { what: t.to_owned(), how: "added up".to_owned(), source: "a file".to_owned() };
        let figure = |name: &str| Figure {
            name: name.to_owned(),
            value: Value::Count(1),
            note: String::new(),
            meaning: meaning(name),
            mark: String::new(),
        };
        let mut r = Report {
            title: "Test".to_owned(),
            parts: vec![
                Part::Text("words".to_owned()),
                Part::Figures("Totals".to_owned(), vec![figure("Errors"), figure("Net")]),
                Part::Table(Table {
                    title: "Months".to_owned(),
                    cols: vec![Col::new("Month", false, meaning("a month")), Col::new("Gross", true, meaning("sizes"))],
                    rows: vec![],
                }),
            ],
            ..Report::default()
        };
        mark(&mut r);
        let l = legend(&r);
        let marks: Vec<_> = l.tables().flat_map(|t| &t.rows).map(|r| (r[0].text(), r[2].text())).collect();
        let want = [("[A1]", "Errors"), ("[A2]", "Net"), ("[B1]", "a month"), ("[B2]", "sizes")];
        assert_eq!(marks, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
    }
}
