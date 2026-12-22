//! Made-up workbooks, built here and read back.

use chrono::NaiveDate;
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{Cents, CommentKind};
use osd_import::{
    Book, Choices, Cols, Level, MonthRule, Profile, ReadError, Reading, Rows, SiteName, SiteRule, Value, read,
};
use rust_xlsxwriter::{Color, Format, Formula, Note, Workbook, Worksheet};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn book(name: &str, bytes: Vec<u8>) -> Book {
    Book::read(name, bytes, || true).unwrap()
}

fn site(text: &str, site: &str) -> SiteName {
    SiteName { text: text.into(), site: site.into() }
}

/// Dates in A, one name row, two attendants, days in rows 2-32, totals below.
fn small() -> Profile {
    Profile {
        name: "Small".into(),
        sites: SiteRule::TabPrefix(vec![site("T", "Test Site")]),
        date_column: Cols::parse("A").unwrap(),
        name_rows: Rows::parse("1").unwrap(),
        attendant_columns: Cols::parse("B-C").unwrap(),
        day_rows: Rows::parse("2-32").unwrap(),
        ..Profile::blank()
    }
}

/// One tab per call to `fill`, each with dates for that month.
fn sheet(book: &mut Workbook, tab: &str, y: i32, m: u32) {
    let s = book.add_worksheet().set_name(tab).unwrap();
    let date = Format::new().set_num_format("m/d/yyyy");
    s.write(0, 1, "Aster Testwell").unwrap();
    s.write(0, 2, "Birch Samplefield").unwrap();
    for d in 1..=31 {
        if let Some(day) = NaiveDate::from_ymd_opt(y, m, d) {
            s.write_with_format(d, 0, &day, &date).unwrap();
        }
    }
}

fn one(tab: &str, y: i32, m: u32, fill: impl FnOnce(&mut Worksheet)) -> Vec<u8> {
    let mut b = Workbook::new();
    sheet(&mut b, tab, y, m);
    fill(b.worksheet_from_index(0).unwrap());
    b.save_to_buffer().unwrap()
}

fn go(bytes: Vec<u8>, p: &Profile) -> Reading {
    read(&[book("made up.xlsx", bytes)], p, &Choices::default())
}

fn texts(r: &Reading, level: Level) -> Vec<String> {
    r.issues.iter().filter(|i| i.level == level).map(|i| format!("{} {}", i.cell, i.text)).collect()
}

#[track_caller]
fn expect(r: &Reading, level: Level, wanted: &[&str]) {
    let got = texts(r, level);
    assert_eq!(got.len(), wanted.len(), "{got:#?}");
    for w in wanted {
        assert!(got.iter().any(|g| g.contains(w)), "no {w:?} in {got:#?}");
    }
}

/// The generator writes the answer key. What is read back must equal it, for
/// every figure, receipt, comment, cell and covered day.
#[test]
fn sample_workbooks_read_back_exactly() {
    let want = generate(Plan { years: 2, ..Plan::SMALL }, |_| true).unwrap();
    let books: Vec<Book> = want.files.iter().map(|f| book(&f.name, f.bytes.clone())).collect();
    let mut p = Profile::example();
    p.sites = SiteRule::TabPrefix(vec![site("A", "Alder Demo"), site("B", "Bluff Demo")]);
    let r = read(&books, &p, &Choices::default());
    assert_eq!(r.issues, vec![], "clean files raise nothing");

    let mut got = r.data;
    let mut want = want;
    let key = |e: &osd_engine::Entry| (e.source.file, e.source.tab.clone(), e.source.cell.clone());
    got.entries.sort_by_key(key);
    want.entries.sort_by_key(key);
    assert_eq!(got.entries, want.entries);
    got.site_days.sort_by_key(|d| (d.site.clone(), d.day));
    want.site_days.sort_by_key(|d| (d.site.clone(), d.day));
    assert_eq!(got.site_days, want.site_days);
    let key = |c: &osd_engine::Comment| (c.source.file, c.source.tab.clone(), c.source.cell.clone());
    got.comments.sort_by_key(key);
    want.comments.sort_by_key(key);
    assert!(!want.comments.is_empty());
    assert_eq!(got.comments, want.comments);
    want.covered.sort();
    assert_eq!(got.covered, want.covered);
    assert_eq!(got.files, want.files, "originals are kept byte for byte");
    for t in &r.tabs {
        assert_eq!(t.comments_found, t.comments_read, "{}", t.tab);
    }
}

#[test]
fn signs_are_cross_checked() {
    let red = Format::new().set_font_color(Color::Red);
    let paren = Format::new().set_num_format("(0.00)");
    let hidden = Format::new().set_num_format("0.00;0.00");
    let r = go(
        one("T Jan 2025", 2025, 1, |s| {
            s.write_with_format(1, 1, -1.0, &red).unwrap();
            s.write_with_format(2, 1, -2.0, &red).unwrap();
            s.write_with_format(3, 1, 3.0, &red).unwrap(); // Over, in red.
            s.write_with_format(4, 1, 4.0, &paren).unwrap(); // Over, in parentheses.
            s.write_with_format(5, 1, -5.0, &hidden).unwrap(); // Short, sign hidden.
            s.write(6, 1, -6.0).unwrap(); // Short, not red like the rest.
            s.write_with_format(7, 1, 0.0, &red).unwrap(); // Zero has no sign.
            s.write(8, 1, "(8.00)").unwrap(); // Text is read as typed.
            s.write_with_format(9, 1, "(9.00)", &red).unwrap();
        }),
        &small(),
    );
    expect(
        &r,
        Level::Check,
        &[
            "B4 3.00 is over",
            "B5 4.00 is over",
            "B6 (5.00) is short, but nothing",
            "B7 (6.00) is short, but it is not in red",
            "B9 (8.00)",
        ],
    );
    let sum: Cents = r.data.entries.iter().map(|e| e.amount).sum();
    assert_eq!(sum, Cents(-2400), "every figure keeps the sign the cell holds");
}

#[test]
fn unclear_cells_are_left_out_and_named() {
    let r = go(
        one("T Jan 2025", 2025, 1, |s| {
            s.write(1, 1, "OFF").unwrap();
            s.write(2, 1, 1.005).unwrap();
            s.write(3, 1, "-").unwrap();
            s.write_formula(4, 1, Formula::new("=1/0").set_result("#DIV/0!")).unwrap();
            s.write(5, 1, " $1,234.50 ").unwrap();
            s.write(6, 1, "1.234").unwrap();
            s.write(40, 1, 99.0).unwrap(); // Outside the daily rows.
        }),
        &small(),
    );
    expect(&r, Level::LeftOut, &["B2 \"OFF\"", "B5 This cell shows #DIV/0!", "B7 \"1.234\" has more than two"]);
    expect(&r, Level::Check, &["B3 1.005 has part of a cent"]);
    let got: Vec<_> = r.data.entries.iter().map(|e| (e.day, e.amount, e.source.cell.as_str())).collect();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1], (day(2025, 1, 5), Cents(123_450), "B6"));
}

#[test]
fn totals_are_recalculated() {
    let mut p = small();
    p.net_row = Rows::parse("33").unwrap();
    p.shorts_row = Rows::parse("34").unwrap();
    p.overs_row = Rows::parse("35").unwrap();
    let r = go(
        one("T Jan 2025", 2025, 1, |s| {
            for (row, v) in [(1, 5.0), (2, -7.25), (3, 2.5)] {
                s.write(row, 1, v).unwrap();
            }
            // By hand: net 0.25, shorts (7.25), overs 7.50.
            s.write(32, 1, 0.35).unwrap(); // Wrong by ten cents.
            s.write(33, 1, 7.25).unwrap(); // Right size, wrong sign.
            // The overs total is missing. Birch has no figures and no totals.
        }),
        &p,
    );
    expect(
        &r,
        Level::Check,
        &[
            "B33 The net total for Aster Testwell is 0.35, but the days add up to 0.25. The difference is 0.10",
            "B34 The shorts total for Aster Testwell is 7.25, but the days add up to (7.25). Only the sign",
            "B35 The overs total for Aster Testwell is blank",
        ],
    );
    assert_eq!(r.data.entries.len(), 3, "nothing is fixed or dropped");
}

#[test]
fn short_months_ignore_blank_leftover_rows() {
    let date = Format::new().set_num_format("m/d/yyyy");
    let build = |late: Option<f64>| {
        one("T Feb 2025", 2025, 2, |s| {
            for d in 1..=3 {
                s.write_with_format(28 + d, 0, &day(2025, 3, d), &date).unwrap();
            }
            s.write(28, 1, 1.0).unwrap();
            s.write(29, 1, 0.0).unwrap();
            if let Some(v) = late {
                s.write(30, 1, v).unwrap();
            }
        })
    };
    let r = go(build(None), &small());
    assert_eq!(r.issues, vec![]);
    assert_eq!(r.data.covered.len(), 28, "March is not covered");
    let r = go(build(Some(2.0)), &small());
    expect(&r, Level::Check, &["A31 Row 31 is dated 2025-03-02"]);
    assert_eq!(r.data.entries.last().unwrap().day, day(2025, 3, 2));
    let r = go(build(Some(2.0)), &Profile { month: MonthRule::Names, ..small() });
    expect(&r, Level::LeftOut, &["A31 Row 31 is dated 2025-03-02"]);
    assert_eq!(r.data.entries.len(), 1);
}

#[test]
fn month_from_names_with_day_numbers() {
    let mut b = Workbook::new();
    let s = b.add_worksheet().set_name("T Feb").unwrap();
    s.write(0, 1, "Aster Testwell").unwrap();
    for d in 1..=31 {
        s.write(d, 0, d).unwrap();
        s.write(d, 1, if d == 30 { 3.0 } else { 0.0 }).unwrap();
    }
    let bytes = b.save_to_buffer().unwrap();
    let by_name = Profile { month: MonthRule::Names, ..small() };

    let r = read(&[book("Overs 2024.xlsx", bytes.clone())], &by_name, &Choices::default());
    assert_eq!(r.data.covered.last().unwrap().1, day(2024, 2, 29), "the year comes from the file name");
    expect(&r, Level::LeftOut, &["A31 February 2024 has no day 30"]);

    let r = read(&[book("Overs.xlsx", bytes.clone())], &by_name, &Choices::default());
    assert!(r.tabs[0].skipped.as_ref().unwrap().contains("No year"));
    let r = read(&[book("Overs.xlsx", bytes.clone())], &by_name, &Choices { year: Some(2023), ..Choices::default() });
    assert_eq!(r.data.covered.len(), 28);

    let r = go(bytes, &small());
    assert!(r.tabs[0].skipped.as_ref().unwrap().contains("day numbers only"));
}

#[test]
fn dates_that_disagree_with_the_tab_are_flagged() {
    // A copied template: the tab says 2025, the dates still say 2024.
    let bytes = one("T Jan 2025", 2024, 1, |s| {
        s.write(5, 1, 1.0).unwrap();
    });
    let r = go(bytes.clone(), &small());
    expect(&r, Level::Check, &["dates on this tab say January 2024"]);
    assert_eq!(r.data.entries[0].day, day(2024, 1, 5));
    let r = go(bytes, &Profile { month: MonthRule::Names, ..small() });
    expect(&r, Level::Check, &["say January 2024, but the name says January 2025"]);
    assert_eq!(r.data.entries[0].day, day(2025, 1, 5));
}

#[test]
fn doubles_block_the_import() {
    let mut b = Workbook::new();
    for tab in ["T Jan 2025", "T Jan 2025 copy"] {
        sheet(&mut b, tab, 2025, 1);
        b.worksheet_from_name(tab).unwrap().write(4, 1, 1.5).unwrap().write(5, 1, 0.0).unwrap();
    }
    let bytes = b.save_to_buffer().unwrap();
    let r = go(bytes.clone(), &small());
    expect(&r, Level::Blocker, &["B5 Aster Testwell has two figures for Test Site on 2025-01-04"]);
    let skip = Choices { skip: [(0, "T Jan 2025 copy".to_owned())].into(), ..Choices::default() };
    let r = read(&[book("x.xlsx", bytes)], &small(), &skip);
    assert_eq!((r.count(Level::Blocker), r.data.entries.len()), (0, 2));
}

#[test]
fn names_and_missing_columns() {
    let mut p = small();
    p.attendant_columns = Cols::parse("B-E").unwrap();
    p.cash_column = Cols::parse("X").unwrap();
    p.name_rows = Rows::parse("1, 40").unwrap();
    let r = go(
        one("T Jan 2025", 2025, 1, |s| {
            s.write(39, 1, " Junior ").unwrap(); // Two rows join into one name.
            s.write(0, 3, "BIRCH  samplefield ").unwrap(); // The same as column C.
            s.write(1, 1, 1.0).unwrap();
            s.write(1, 2, 2.0).unwrap();
            s.write(2, 3, 3.0).unwrap();
            s.write(3, 4, 4.0).unwrap(); // No name above it.
        }),
        &p,
    );
    assert_eq!(r.data.entries[0].attendant, "Aster Testwell Junior");
    expect(&r, Level::Check, &["Columns C and D are both named", "The cash column X is empty"]);
    expect(&r, Level::LeftOut, &["Column E has 1 figures but no attendant name"]);
}

#[test]
fn tabs_for_other_sites_are_listed_not_lost() {
    let mut b = Workbook::new();
    sheet(&mut b, "T Jan 2025", 2025, 1);
    sheet(&mut b, "Summary", 2025, 1);
    let r = go(b.save_to_buffer().unwrap(), &small());
    expect(&r, Level::Info, &["does not match any site"]);
    assert_eq!(r.tabs.iter().filter(|t| t.skipped.is_none()).count(), 1);
}

/// rust_xlsxwriter cannot write threads, so add them to a finished file the
/// way Excel stores them, stand-in note included.
fn add_threads(bytes: &[u8]) -> Vec<u8> {
    let mut old = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut new = ZipWriter::new(Cursor::new(Vec::new()));
    let plain = SimpleFileOptions::default();
    let link = |id: &str, kind: &str, to: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.microsoft.com/office/2017/10/relationships/{kind}" Target="{to}"/></Relationships>"#
        )
    };
    for i in 0..old.len() {
        let mut f = old.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let mut text = Vec::new();
        f.read_to_end(&mut text).unwrap();
        if name.ends_with(".rels") {
            let mut t = String::from_utf8(text).unwrap();
            if name.contains("sheet1.xml") {
                t = t.replace(
                    "</Relationships>",
                    &link("rT", "threadedComment", "../threadedComments/threadedComment1.xml"),
                );
            } else if name.contains("workbook.xml") {
                t = t.replace("</Relationships>", &link("rP", "person", "persons/person.xml"));
            }
            text = t.into_bytes();
        }
        new.start_file(name, plain).unwrap();
        new.write_all(&text).unwrap();
    }
    new.start_file("xl/persons/person.xml", plain).unwrap();
    new.write_all(br#"<?xml version="1.0"?><personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments"><person displayName="Demo Reviewer" id="{P1}" userId="x" providerId="None"/></personList>"#).unwrap();
    new.start_file("xl/threadedComments/threadedComment1.xml", plain).unwrap();
    new.write_all(r#"<?xml version="1.0"?><ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments"><threadedComment ref="B2" dT="2025-01-03T10:00:00.00" personId="{P1}" id="{T1}"><text>Till &amp; drawer &#8212; recounted</text></threadedComment><threadedComment ref="B2" dT="2025-01-03T11:00:00.00" personId="{P1}" id="{T2}" parentId="{T1}"><text>Agreed</text></threadedComment></ThreadedComments>"#.as_bytes()).unwrap();
    new.finish().unwrap().into_inner()
}

#[test]
fn notes_and_threads_are_all_accounted_for() {
    let mut p = small();
    p.cash_column = Cols::parse("D").unwrap();
    p.card_columns = Cols::parse("E").unwrap();
    let bytes = one("T Jan 2025", 2025, 1, |s| {
        s.write(1, 1, 1.0).unwrap().write(1, 3, 100.0).unwrap().write(1, 4, 50.0).unwrap();
        let mut note = |row, col, author: &str, text: &str| {
            let n = Note::new(text).set_author(author).add_author_prefix(!author.starts_with("tc="));
            s.insert_note(row, col, &n).unwrap();
        };
        note(1, 1, "tc={T1}", "[Threaded comment] stand-in");
        note(2, 1, "tc={GONE}", "A thread whose real copy is missing");
        note(1, 3, "Demo Counter", "Cash was light");
        note(1, 4, "Demo Counter", "Card batch closed late");
        note(3, 2, "Demo Counter", "On a blank cell");
        note(0, 1, "Demo Counter", "On a name, not a figure");
    });
    let r = go(add_threads(&bytes), &p);
    let got: Vec<_> =
        r.data.comments.iter().map(|c| (c.source.cell.as_str(), c.kind, c.author.as_str(), c.text.as_str())).collect();
    use CommentKind::{Note as N, Threaded as T};
    assert_eq!(got.len(), 6, "{got:#?}");
    for want in [
        ("B2", T, "Demo Reviewer", "Till & drawer — recounted"),
        ("B2", T, "Demo Reviewer", "Agreed"),
        ("B3", N, "tc={GONE}", "A thread whose real copy is missing"),
        ("D2", N, "Demo Counter", "Cash was light"),
        ("E2", N, "Demo Counter", "Card batch closed late"),
        ("C4", N, "Demo Counter", "On a blank cell"),
    ] {
        assert!(got.contains(&want), "{want:?} in {got:#?}");
    }
    expect(&r, Level::LeftOut, &["B1 This note by Demo Counter is not on an attendant"]);
    let t = &r.tabs[0];
    assert_eq!(t.comments_found, t.comments_read + r.count(Level::LeftOut), "none go missing");
    assert_eq!(r.data.comments.iter().filter(|c| c.attendant.is_none()).count(), 2);
}

#[test]
fn formulas_with_no_answer_are_not_taken_as_blank() {
    let bytes = one("T Jan 2025", 2025, 1, |s| {
        s.write_formula(1, 1, "=2+3").unwrap();
    });
    // Drop the saved answers, as some programs that write xlsx do.
    let mut old = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut new = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..old.len() {
        let mut f = old.by_index(i).unwrap();
        let mut text = String::new();
        let name = f.name().unwrap().into_owned();
        f.read_to_string(&mut text).unwrap();
        new.start_file(name, SimpleFileOptions::default()).unwrap();
        new.write_all(text.replace("</f><v>0</v>", "</f>").as_bytes()).unwrap();
    }
    let r = go(new.finish().unwrap().into_inner(), &small());
    expect(&r, Level::LeftOut, &["B2 This cell is a formula with no saved answer"]);
}

#[test]
fn csv_files_work_too() {
    let text =
        "Date,Aster Testwell,\"Samplefield, Birch\"\r\n1/1/2025,1.50,\"(2.00)\"\r\n\r\n1/2/2025,,\"1,000.25\"\r\n";
    let b = book("T Jan 2025.csv", text.as_bytes().to_vec());
    assert!(!b.has_marks);
    let r = read(&[b], &small(), &Choices::default());
    let got: Vec<_> = r.data.entries.iter().map(|e| (e.amount.0, e.source.cell.as_str())).collect();
    assert_eq!(got, [(150, "B2"), (-200, "C2"), (100_025, "C4")], "the blank line still counts as a row");
    expect(&r, Level::Check, &["Colors and comments cannot be read"]);
    let b = book("b.csv", b"a,\"say \"\"hi\"\"\nthere\",c\n\nlast".to_vec());
    assert_eq!(b.tabs[0].cell(0, 1).unwrap().value, Value::Text("say \"hi\"\nthere".into()));
    assert_eq!(b.tabs[0].cell(2, 0).unwrap().value, Value::Text("last".into()));
    // Excel's older "CSV" format is not UTF-8.
    let b = book("a.csv", b"Ren\xe9e;5\r\n".to_vec());
    assert_eq!(b.tabs[0].cell(0, 0).unwrap().value, Value::Text("Renée".into()));
    assert_eq!(b.tabs[0].cell(0, 1).unwrap().value, Value::Number(5.0));
}

#[test]
fn bad_files_give_clear_errors() {
    let good = one("T Jan 2025", 2025, 1, |s| {
        s.write(1, 1, 1.0).unwrap();
    });
    let fail = |name: &str, bytes: Vec<u8>| Book::read(name, bytes, || true).unwrap_err();
    assert!(matches!(fail("a.xlsx", good[..good.len() / 2].to_vec()), ReadError::Damaged(_)));
    assert!(matches!(fail("a.xlsx", b"hello".to_vec()), ReadError::NotASpreadsheet));
    assert!(matches!(fail("a.xlsx", Vec::new()), ReadError::NotASpreadsheet));
    assert!(matches!(fail("a.csv", vec![0; 50]), ReadError::NotASpreadsheet));
    let mut locked = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    locked.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    assert!(matches!(fail("a.xlsx", locked), ReadError::Password));
    assert!(matches!(Book::read("a.xlsx", good.clone(), || false), Err(ReadError::Cancelled)));
    // Flip bytes all through a good file. Any answer will do except a crash.
    for i in (0..good.len()).step_by(37) {
        let mut bytes = good.clone();
        bytes[i] ^= 0xFF;
        let _ = Book::read("a.xlsx", bytes, || true);
    }
}

/// One stray cell at the far corner would need 17 billion cells as a grid.
#[test]
fn a_far_away_cell_does_not_use_up_memory() {
    let b = book(
        "a.xlsx",
        one("T Jan 2025", 2025, 1, |s| {
            s.write(1_048_575, 16_383, "x").unwrap();
        }),
    );
    assert!(b.tabs[0].cells.len() < 100);
}

#[test]
fn figures_outside_the_layout_are_reported() {
    let bytes = one("T", 2025, 1, |s| {
        s.write(1, 1, 1.5).unwrap();
        s.write(20, 1, -2.0).unwrap();
        s.write(21, 2, 3.0).unwrap();
        s.write(0, 3, "Cedar Mockridge").unwrap();
        s.write(5, 3, 4.0).unwrap();
        // No name above it, so it is not taken for a person.
        s.write(5, 4, 4.0).unwrap();
    });
    let short = Profile { day_rows: Rows::parse("2-15").unwrap(), ..small() };
    let r = go(bytes.clone(), &short);
    assert_eq!(r.data.entries.len(), 1);
    expect(&r, Level::LeftOut, &["not in the daily rows, so they were not imported: 21-22."]);
    expect(&r, Level::Check, &["Column D, \"Cedar Mockridge\", has figures"]);
    // With the layout put right, there is nothing to report.
    let whole = Profile { attendant_columns: Cols::parse("B-D").unwrap(), ..small() };
    let r = go(bytes, &whole);
    assert_eq!((r.data.entries.len(), r.issues), (4, vec![]));
}
