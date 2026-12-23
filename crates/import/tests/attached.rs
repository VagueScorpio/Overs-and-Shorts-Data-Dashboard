//! Text from attached files, and tables of counts and fields.

use chrono::NaiveDate;
use osd_engine::{Cents, Custom, FieldKind, Given, Scope, Val};
use osd_import::{Book, Role, TableMap, find_text, guess_heading, has_pages, read_table};
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// The smallest PDF that says something, with a correct index.
fn pdf(says: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 720 Td ({says}) Tj ET");
    let parts = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
    ];
    let mut out = "%PDF-1.4\n".to_owned();
    let mut starts = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        starts.push(out.len());
        out += &format!("{} 0 obj\n{p}\nendobj\n", i + 1);
    }
    let index = out.len();
    out += "xref\n0 6\n0000000000 65535 f \n";
    for s in starts {
        out += &format!("{s:010} 00000 n \n");
    }
    out += &format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{index}\n%%EOF\n");
    out.into_bytes()
}

fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn text_is_found_in_each_kind_of_file() {
    let text = |name: &str, bytes: &[u8]| find_text(name, bytes).unwrap();
    let p = text("memo.PDF", &pdf("Drawer count was late"));
    assert_eq!((p.text.as_str(), p.problem.as_str()), ("Drawer count was late", ""));

    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let body = format!(
        "<w:document xmlns:w=\"{w}\"><w:body><w:p><w:r><w:t>Tom &amp; Jan&#8217;s</w:t></w:r><w:r><w:tab/><w:t>till</w:t></w:r></w:p>\
         <w:p><w:r><w:t>Second line</w:t></w:r></w:p><w:instrText>HIDDEN</w:instrText></w:body></w:document>"
    );
    let foot = format!("<w:ftr xmlns:w=\"{w}\"><w:p><w:r><w:t>Page foot</w:t></w:r></w:p></w:ftr>");
    let docx = zipped(&[("word/document.xml", &body), ("word/footer1.xml", &foot)]);
    assert_eq!(text("a.docx", &docx).text, "Tom & Jan’s till\nSecond line\nPage foot");

    assert_eq!(text("a.csv", b"Day,Count\n3/1/2024,12").text, "a\nDay Count\n3/1/2024 12");
    assert_eq!(text("a.txt", b"one\r\n\r\n  two\t2 ").text, "one\ntwo 2");
}

#[test]
fn files_without_text_say_why() {
    let why = |name: &str, bytes: &[u8]| {
        let f = find_text(name, bytes).unwrap();
        assert_eq!(f.text, "", "{name}");
        f.problem
    };
    // Scans have no problem. Their pages can be read.
    let scan = find_text("scan.pdf", &pdf("")).unwrap();
    assert_eq!((scan.text.as_str(), scan.problem.as_str(), scan.pages), ("", "", vec![false]));
    assert_eq!(find_text("memo.pdf", &pdf("Late")).unwrap().pages, [true]);
    assert_eq!(why("a.png", b"\x89PNG"), "");
    assert!(has_pages("a.TIFF") && has_pages("b.pdf") && !has_pages("c.docx"));
    assert!(why("a.doc", b"\xd0\xcf\x11\xe0").contains("older Word"));
    assert!(why("a.txt", b"").contains("No text"));
    for name in ["a.pdf", "a.docx", "a.xlsx", "a.txt"] {
        assert!(!why(name, b"\x00\x01broken").is_empty(), "{name} is reported, not a crash");
    }
    let good = pdf("Drawer count was late");
    for cut in (0..good.len()).step_by(7) {
        find_text("a.pdf", &good[..cut]).unwrap();
    }
    assert!(find_text("run.exe", b"MZ").is_err());
    assert!(find_text("noending", b"x").is_err());
}

fn fields() -> Vec<Custom> {
    let f = |id, name: &str, kind, scope| Custom { id, name: name.into(), kind, scope };
    vec![
        f(1, "Lanes", FieldKind::Number, Scope::Record),
        f(2, "Shift", FieldKind::Text, Scope::Attendant),
        f(3, "Sale", FieldKind::YesNo, Scope::Day),
    ]
}

fn map(roles: &[(u16, Role)], heading: u32) -> TableMap {
    TableMap { heading, roles: roles.iter().copied().collect(), site: Some("Elm".into()) }
}

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 3, day).unwrap()
}

#[test]
fn a_spreadsheet_of_counts() {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet().set_name("March").unwrap();
    sheet.write_string(0, 0, "Counts for March").unwrap();
    for (c, h) in ["Date", "Name", "Transactions", "Volume", "Lanes"].iter().enumerate() {
        sheet.write_string(1, c as u16, *h).unwrap();
    }
    let dates = Format::new().set_num_format("m/d/yyyy");
    for (r, day, name, n, vol, lanes) in
        [(2, 1, "Ann  Lee", 120.0, 900.5, 2.5), (3, 1, "Bo", 80.0, 0.1 + 0.2, 0.1 + 0.2), (4, 2, "Bo", 81.5, -4.0, 1.0)]
    {
        sheet.write_datetime_with_format(r, 0, ExcelDateTime::from_ymd(2024, 3, day).unwrap(), &dates).unwrap();
        sheet.write_string(r, 1, name).unwrap();
        for (c, v) in [(2, n), (3, vol), (4, lanes)] {
            sheet.write_number(r, c, v).unwrap();
        }
    }
    sheet.write_string(5, 0, "Total").unwrap();
    sheet.write_number(5, 2, 281.5).unwrap();
    let book = Book::read("c.xlsx", book.save_to_buffer().unwrap(), || true).unwrap();
    let tab = &book.tabs[0];
    assert_eq!(guess_heading(tab), 1);
    let m = map(
        &[(0, Role::Date), (1, Role::Attendant), (2, Role::Transactions), (3, Role::Dollars), (4, Role::Field(1))],
        1,
    );
    assert!(m.problems(&fields()).is_empty());
    let t = read_table(tab, &m, &fields());
    assert_eq!(t.rows.len(), 3);
    let r = &t.rows[0];
    assert_eq!((r.site.as_str(), r.attendant.as_deref(), r.day), ("Elm", Some("Ann Lee"), Some(d(1))));
    assert_eq!(
        r.values,
        [
            (Given::Transactions(120), "March › C3".to_owned()),
            (Given::Dollars(Cents(90_050)), "March › D3".to_owned()),
            (Given::Field(1, Val::Number(25_000)), "March › E3".to_owned()),
        ]
    );
    assert_eq!(t.rows[1].values[1].0, Given::Dollars(Cents(30)));
    assert_eq!(t.rows[1].values[2].0, Given::Field(1, Val::Number(3000)));
    assert_eq!(t.rows[2].values.len(), 1, "half a transaction and a negative volume are left out");
    let places: Vec<_> = t.problems.iter().map(|(at, _)| at.as_str()).collect();
    assert_eq!(places, ["March › C5", "March › D5", "March › A6"], "the total row has no date");
}

#[test]
fn a_csv_with_repeats_and_gaps() {
    let csv = "When,Where,Who,Count,Shift,Sale\n\
               3/1/2024,Elm,Ann,\"1,200\",Days,yes\n\
               2024-03-02,Elm,Ann,-,Days,no\n\
               3/1/2024,elm,ANN,7,Days,yes\n\
               3/3/24,Elm,Ann,5,Days,no\n\
               3/4/2024,,Bo,5,Nights,maybe\n\
               3/5/2024,Elm,Bo,5,Nights,maybe\n\
               3/6/2024,Elm,,5,,\n";
    let book = Book::read("c.csv", csv.as_bytes().to_vec(), || true).unwrap();
    let roles = [
        (0, Role::Date),
        (1, Role::Site),
        (2, Role::Attendant),
        (3, Role::Transactions),
        (4, Role::Field(2)),
        (5, Role::Field(3)),
    ];
    let m = TableMap { site: None, ..map(&roles, 0) };
    let t = read_table(&book.tabs[0], &m, &fields());
    let all: Vec<_> = t.rows.iter().flat_map(|r| r.values.iter().map(|(g, at)| (g.clone(), at.as_str()))).collect();
    let text = |t: &str| Val::Text(t.into());
    assert_eq!(
        all,
        [
            (Given::Field(2, text("Days")), "c › E2"),
            (Given::Field(3, Val::Yes(true)), "c › F2"),
            (Given::Field(3, Val::Yes(false)), "c › F3"),
            (Given::Transactions(5), "c › D7"),
            (Given::Field(2, text("Nights")), "c › E7"),
        ],
        "two different counts for one day cancel, and facts that repeat are kept once"
    );
    let places: Vec<_> = t.problems.iter().map(|(at, _)| at.as_str()).collect();
    assert_eq!(places, ["c › D4", "c › A5", "c › B6", "c › F7", "c › C8"]);
    assert!(t.problems[0].1.contains("c › D2"), "{}", t.problems[0].1);
}

#[test]
fn missing_columns_are_named() {
    let says = |m: &TableMap| m.problems(&fields()).join(" ");
    assert!(says(&map(&[], 0)).contains("figures to read"));
    assert!(says(&map(&[(0, Role::Transactions)], 0)).contains("Transactions needs a column with the date"));
    assert!(says(&map(&[(0, Role::Field(2))], 0)).contains("Shift needs a column with the attendant"));
    let no_site = TableMap { site: None, ..map(&[(0, Role::Date), (1, Role::Dollars)], 0) };
    assert!(says(&no_site).contains("site"));
    assert_eq!(says(&map(&[(0, Role::Date), (1, Role::Field(3))], 0)), "");
}
