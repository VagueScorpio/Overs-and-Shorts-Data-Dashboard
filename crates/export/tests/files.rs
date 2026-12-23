//! Makes each kind of file from made-up figures and reads it back.
//! Set OSD_FILES to a folder to keep the files for a look.

use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use chrono::NaiveDate;
use osd_engine::{Cents, Spread};
use osd_export::*;
use std::io::Cursor;

fn fonts() -> Fonts {
    let read = |name: &str| std::fs::read(format!("C:/Windows/Fonts/{name}")).unwrap();
    Fonts::new(read("segoeui.ttf"), read("segoeuib.ttf"), vec![read("seguisym.ttf")])
}

fn keep(name: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("OSD_FILES") {
        std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
    }
}

fn go(_: f32) -> bool {
    true
}

fn day(n: u64) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 1, 1).unwrap() + chrono::Days::new(n)
}

fn col(name: &str, number: bool) -> Col {
    let text = |t: &str| format!("{t} {}", name.to_lowercase());
    Col::new(name, number, Meaning { what: text("About"), how: text("Working of"), source: text("Source of") })
}

const TRICKY: &str = "=1+1 <b>&\"quoted\", comma | pipe *star* Zoë 😀\nsecond line";

fn table(rows: usize) -> Table {
    let row = |i: usize| {
        let amount = Cents([1250, -725, 0, -123_456, 99][i % 5]);
        vec![
            Value::Day(day(i as u64)),
            Value::Text(["Avery Fern", "Zoë Quill", TRICKY][i % 3].to_owned()),
            Value::Money(amount),
            Value::Count(1234 + i as u64),
            Value::Share([Some(0.1234), Some(0.00123), None][i % 3]),
            Value::Rate(Some(1.5)),
            [Value::Few, Value::Text(String::new())][i % 2].clone(),
        ]
    };
    Table {
        title: "Records".to_owned(),
        cols: vec![
            col("Date", false),
            col("Attendant", false),
            col("Amount", true),
            col("Transactions", true),
            col("Error share", true),
            col("Per 100", true),
            col("Average size", true),
        ],
        rows: (0..rows).map(row).collect(),
    }
}

fn bars(n: usize, line: bool) -> Bars {
    let bar = |i: usize| Bar {
        label: day(i as u64 * 31).format("%b %Y").to_string(),
        up: (i as i64 * 7919) % 4000,
        down: -((i as i64 * 6101) % 5000),
        red: false,
        known: i != 3,
    };
    let line = line.then(|| ("7-day average, net".to_owned(), (0..n).map(|i| (i > 5).then_some(i as f64)).collect()));
    Bars {
        bars: (0..n).map(bar).collect(),
        line,
        ink: Ink::OverShort,
        unit: Unit::Money,
        values: n < 13,
        joined: false,
        scale: None,
    }
}

fn chart(title: &str, drawing: Drawing) -> Chart {
    Chart { title: title.to_owned(), drawing, listed: false, meaning: Meaning::default(), mark: String::new() }
}

fn charts() -> Vec<Chart> {
    let days = (0..366).map(|i| Day {
        day: day(i),
        shade: [Shade::Unknown, Shade::Zero, Shade::Over(1), Shade::Short(3), Shade::Short(0)][i as usize % 5],
        value: i as i64 - 100,
    });
    let spread = |n: i64| Spread::of((0..60).map(|i| Cents((i * n) % 2300 - 1100)));
    vec![
        chart("Overs and shorts by month", Drawing::Bars(bars(12, false))),
        chart("Overs and shorts by day", Drawing::Bars(bars(900, true))),
        chart(
            "Net each day",
            Drawing::Calendar(Calendar {
                years: vec![(2024, days.collect())],
                key: vec![
                    (vec![Shade::Unknown], "Not in view".to_owned()),
                    (vec![Shade::Over(1), Shade::Short(1)], "0.01 to 5.00".to_owned()),
                ],
                unit: Unit::Money,
            }),
        ),
        chart(
            "Spread of errors",
            Drawing::Boxes(Boxes {
                rows: vec![("Zoë Quill".to_owned(), 60, spread(37)), ("Avery Fern".to_owned(), 3, None)],
            }),
        ),
    ]
}

fn sample(rows: usize) -> Report {
    let figure = |name: &str, value: Value| Figure {
        name: name.to_owned(),
        value,
        note: "12 errors".to_owned(),
        meaning: Meaning { what: "Meaning".to_owned(), how: "Working".to_owned(), source: "Source".to_owned() },
        mark: String::new(),
    };
    let mut r = Report {
        title: "Test report for Zoë <Quill> & others".to_owned(),
        about: vec!["January 1, 2024 to December 31, 2024".to_owned()],
        parts: vec![
            Part::Heading("Summary".to_owned()),
            Part::Figures(
                "Totals".to_owned(),
                vec![figure("Errors", Value::Count(1234)), figure("Net", Value::Money(Cents(-4500)))],
            ),
        ],
        sources: vec!["made-up.xlsx: tab “2024”".to_owned()],
        legend: "Test Legend.pdf".to_owned(),
    };
    r.parts.extend(charts().into_iter().map(Part::Chart));
    r.parts.push(Part::Table(table(rows)));
    mark(&mut r);
    r
}

#[test]
fn excel_keeps_values_and_runs_no_formula() {
    let r = sample(40);
    let bytes = xlsx(&r, &mut go).unwrap();
    keep("table.xlsx", &bytes);
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    assert_eq!(book.sheet_names(), ["Records", "About"]);
    let sheet = book.worksheet_range("Records").unwrap();
    assert_eq!(sheet.get_size(), (41, 7));
    assert_eq!(sheet.get((2, 2)), Some(&Data::Float(-7.25)));
    assert_eq!(sheet.get((4, 2)), Some(&Data::Float(-1234.56)));
    assert_eq!(sheet.get((3, 1)), Some(&Data::String(TRICKY.to_owned())), "kept as text");
    assert!(matches!(sheet.get((1, 0)), Some(Data::DateTime(_))), "a real date");
    assert!(book.worksheet_formula("Records").unwrap().is_empty());
}

#[test]
fn csv_reads_back() {
    let bytes = csv(&table(6), &mut go).unwrap();
    keep("table.csv", &bytes);
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.starts_with('\u{feff}'));
    assert!(text.contains("2024-01-02,Zoë Quill,(7.25),1235,0.123%,1.50,\r\n"), "{text}");
    assert!(text.contains("(1234.56)"), "no thousands commas");
    assert!(text.contains("\"'=1+1 <b>&\"\"quoted\"\", comma"), "a formula is made harmless");
}

#[test]
fn pdf_has_every_row_and_a_key_on_each_page() {
    let r = sample(400);
    let bytes = pdf(&r, &fonts(), &mut go).unwrap();
    keep("report.pdf", &bytes);
    let text = osd_import::find_text("report.pdf", &bytes).unwrap().text;
    for part in ["Test report for Zoë <Quill> & others", "[A1]", "Overs and shorts by month [B1]", "Amount [F3]"] {
        assert!(text.contains(part), "{part}");
    }
    assert_eq!(text.matches("Avery Fern").count(), 134 + 1, "each row once, and the box plot");
    let pages = text.matches("   Page ").count().max(text.matches("Page ").count());
    assert!(pages > 5, "{pages}");
    assert_eq!(text.matches("Key:").count(), pages);
    let l = pdf(&legend(&r), &fonts(), &mut go).unwrap();
    keep("legend.pdf", &l);
    assert!(osd_import::find_text("legend.pdf", &l).unwrap().text.contains("[F3]"));
}

#[test]
fn long_tables_say_what_is_left_out() {
    let mut r = sample(0);
    r.parts = vec![Part::Table(table(MOST_ROWS + 1))];
    let text = markdown(&r);
    assert!(text.contains("Only the first 5,000 of 5,001 rows are here."));
    assert_eq!(text.lines().filter(|l| l.starts_with("| ")).count(), MOST_ROWS + 2);
}

#[test]
fn a_table_wider_than_the_page_is_split() {
    let mut t = table(3);
    let more: Vec<_> = (0..40).map(|i| col(&format!("Week {i}"), true)).collect();
    t.cols.extend(more);
    t.rows.iter_mut().for_each(|r| r.extend(vec![Value::Money(Cents(-123_456)); 40]));
    let r = Report { title: "Wide".to_owned(), parts: vec![Part::Table(t)], ..Report::default() };
    let bytes = pdf(&r, &fonts(), &mut go).unwrap();
    keep("wide.pdf", &bytes);
    let text = osd_import::find_text("wide.pdf", &bytes).unwrap().text;
    assert!((0..40).all(|i| text.contains(&format!("Week {i}"))));
    keep("wide.docx", &docx(&r, &fonts(), &mut go).unwrap());
}

#[test]
fn word_and_markdown_hold_the_same_words() {
    let r = sample(60);
    let bytes = docx(&r, &fonts(), &mut go).unwrap();
    keep("report.docx", &bytes);
    let text = osd_import::find_text("report.docx", &bytes).unwrap().text;
    let md = markdown(&r);
    keep("report.md", md.as_bytes());
    keep("legend.docx", &docx(&legend(&r), &fonts(), &mut go).unwrap());
    for part in ["Totals", "Net [A2]", "(45.00)", "Amount [F3]", "Zoë Quill", "(1,234.56)", "Not enough data"] {
        assert!(text.contains(part), "Word: {part}");
        assert!(md.contains(part), "Markdown: {part}");
    }
    assert!(md.contains("\\|") && md.contains("&lt;b>"));
}

#[test]
fn charts_become_pictures() {
    for (i, c) in charts().iter().enumerate() {
        let svg = c.svg(&fonts()).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains(&c.title) && !svg.contains("NaN"));
        let png = c.png(&fonts()).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        keep(&format!("chart{i}.svg"), svg.as_bytes());
        keep(&format!("chart{i}.png"), &png);
        assert!(!c.table().rows.is_empty());
    }
}

#[test]
fn stopping_makes_nothing() {
    let r = sample(3000);
    for made in [pdf(&r, &fonts(), &mut |f| f < 0.4), docx(&r, &fonts(), &mut |f| f < 0.4), xlsx(&r, &mut |f| f < 0.4)]
    {
        assert!(matches!(made, Err(ExportError::Cancelled)));
    }
}
