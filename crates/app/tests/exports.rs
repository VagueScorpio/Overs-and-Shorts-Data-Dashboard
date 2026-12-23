//! Saves pages and reports as files, and reads the files back.
//! Set OSD_SHOTS to a folder to save pictures, and OSD_FILES to keep files.

mod common;
mod driver;

use driver::*;
use eframe::egui::{Role, Theme};
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{About, Books};
use osd_export::{Part, Report, Value};
use osd_storage::{BatchKind, FILE_NAME, Import, Source, Store, Typed};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

/// Five people at each site, so there is an average to show. One comment names
/// someone else, and one note does.
const PLAN: Plan = Plan { seed: 7, sites: 2, attendants: 10, first_year: 2024, years: 1 };
const NICE: &str = "A calm day at the front";

struct Data {
    dir: TempDir,
    out: TempDir,
    books: Books,
    person: i64,
    name: String,
    other: String,
}

fn data() -> Data {
    let dir = tempdir().unwrap();
    let mut made = generate(PLAN, |_| true).unwrap();
    let name = made.entries[0].attendant.clone();
    let site = made.entries[0].site.clone();
    let other = made.entries.iter().find(|e| e.site == site && e.attendant != name).unwrap().attendant.clone();
    let first = other.split(' ').next().unwrap().to_owned();
    let day = made.entries.iter().find(|e| e.attendant == name && e.site == site).unwrap().day;
    let mut one = made.comments[0].clone();
    one.site.clone_from(&site);
    one.day = day;
    one.attendant = Some(name.clone());
    made.comments.retain(|c| c.attendant.as_ref() != Some(&name));
    one.author = "Wren Writer".into();
    one.text = format!("covered for {} at noon", first.to_uppercase());
    made.comments.push(one.clone());
    one.source.cell = "ZZ1".into();
    one.text = "asked wren about it".into();
    made.comments.push(one.clone());
    one.source.cell = "ZZ2".into();
    one.text = NICE.into();
    made.comments.push(one);

    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    store.add(Import::new(BatchKind::Sample, &made), |_| true).unwrap();
    let books = store.books().unwrap();
    let r = books.records.iter().find(|r| r.attendant == name && r.site == site).unwrap().clone();
    store.add_note(&About::record(r.person, &r.site, r.day), &format!("Ask {other}, please")).unwrap();
    store.add_note(&About::record(r.person, &r.site, r.day), "Counted by hand").unwrap();
    for r in books.records.iter().filter(|x| x.person == r.person).take(60) {
        let on = About::record(r.person, &r.site, r.day);
        store.type_in(&on, &Typed::Transactions(Some(100)), Source::default()).unwrap();
        store.type_in(&on, &Typed::Dollars(Some(osd_engine::Cents(100_000))), Source::default()).unwrap();
    }
    let books = store.books().unwrap();
    Data { dir, out: tempdir().unwrap(), books, person: r.person, name, other }
}

impl Data {
    fn window(&self) -> Window {
        window(self.dir.path(), [1200.0, 760.0], 1.0, Theme::Light)
    }
}

fn wait(w: &mut Window) {
    let start = Instant::now();
    w.step();
    while w.state().as_ref().unwrap().is_busy() {
        assert!(start.elapsed() < Duration::from_secs(60), "the work never ended");
        std::thread::sleep(Duration::from_millis(5));
        w.step();
    }
    w.run();
}

/// Picks a kind of file in the Export menu, and hands back what would be saved.
fn pick(w: &mut Window, kind: &str) -> Report {
    menu(w, "Export");
    press(w, kind);
    let r = w.state().as_ref().unwrap().waiting().expect("nothing to save").clone();
    close_menu(w);
    r
}

fn save(w: &mut Window, to: &Path) {
    let ctx = w.ctx.clone();
    w.state_mut().as_mut().unwrap().save_export(to, &ctx);
    wait(w);
}

fn files(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> =
        std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    if let Some(keep) = std::env::var_os("OSD_FILES") {
        for f in &all {
            std::fs::copy(dir.join(f), Path::new(&keep).join(f)).unwrap();
        }
    }
    all
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// Every figure says what it is, how it was worked out and from what.
fn explained(r: &Report, page: &str) {
    let check = |name: &str, m: &osd_export::Meaning| {
        assert!(!m.what.is_empty(), "{page}: {name} does not say what it is");
        assert!(!m.how.is_empty(), "{page}: {name} does not say how it is worked out");
        assert!(!m.source.is_empty(), "{page}: {name} does not say where it is from");
    };
    for p in &r.parts {
        match p {
            Part::Table(t) => {
                assert!(!t.title.is_empty(), "{page}: a table without a name");
                t.cols.iter().for_each(|c| check(&c.name, &c.meaning));
                assert!(t.rows.iter().all(|row| row.len() == t.cols.len()), "{page}: {} is crooked", t.title);
            }
            Part::Figures(_, all) => all.iter().for_each(|f| check(&f.name, &f.meaning)),
            Part::Chart(c) => check(&c.title, &c.meaning),
            Part::Heading(_) | Part::Text(_) => {}
        }
    }
}

#[test]
fn every_page_can_be_saved_and_is_explained() {
    let d = data();
    let mut w = d.window();
    let pages = [
        "Home",
        "Attendants",
        "Sites",
        "Trends",
        "Calendar",
        "Patterns",
        "Distribution",
        "Pivot builder",
        "Flags",
        "Data table",
        "Notes",
        "Transactions",
        "Imports",
        "Names",
    ];
    for page in pages {
        open_page(&mut w, page);
        let r = pick(&mut w, "PDF…");
        assert_eq!(r.title, page);
        assert!(r.tables().count() + r.charts().count() > 0 || page == "Home", "{page} is empty");
        explained(&r, page);
    }
    for (list, who, tabs) in [
        ("Attendants", d.name.as_str(), &["Summary", "Trends", "Calendar", "Patterns", "Distribution", "Flags"][..]),
        ("Attendants", d.name.as_str(), &["Days", "Months", "Years", "Comments", "Notes"]),
        ("Sites", "Alder Demo", &["Summary", "Trends", "Days", "Months", "Years", "Comments"]),
    ] {
        open_page(&mut w, list);
        w.get_all_by_role_and_label(Role::Link, who).next().unwrap().click();
        w.run();
        for tab in tabs {
            // The sidebar has some of the same names, and comes first.
            let counted = format!("{tab} (");
            match w.query_all_by_label_contains(&counted).last() {
                Some(t) => t.click(),
                None => w.get_all_by_label(tab).last().unwrap().click(),
            }
            w.run();
            let r = pick(&mut w, "PDF…");
            assert!(r.title.to_lowercase().ends_with(&format!(", {}", tab.to_lowercase())), "{} / {tab}", r.title);
            assert!(r.title.contains(who.split(' ').next().unwrap()), "{}", r.title);
            explained(&r, &r.title);
        }
        open_page(&mut w, list);
    }
}

#[test]
fn a_table_file_has_every_row_and_follows_the_filter() {
    let d = data();
    let mut w = d.window();
    open_page(&mut w, "Data table");
    let r = pick(&mut w, "CSV…");
    let rows = &r.tables().next().unwrap().rows;
    assert_eq!(rows.len(), d.books.records.len(), "rows below the window are there too");
    let to = d.out.path().join("table.csv");
    save(&mut w, &to);
    assert!(sees(&w, "Saved table.csv in"));
    assert!(sees(&w, "Anyone who has it can read it."));
    assert_eq!(files(d.out.path()), ["table.csv"]);
    let net: f64 = read(&to)
        .lines()
        .skip(1)
        .map(|l| {
            let t = l.split(',').nth(3).unwrap();
            let n: f64 = t.trim_matches(['(', ')']).parse().unwrap();
            if t.starts_with('(') { -n } else { n }
        })
        .sum();
    let want = d.books.records.iter().map(|r| r.amount).sum::<osd_engine::Cents>().0;
    assert_eq!((net * 100.0).round() as i64, want);

    menu(&mut w, "All sites");
    w.get_by_role_and_label(Role::CheckBox, "Bluff Demo").click();
    w.run();
    close_menu(&mut w);
    let r = pick(&mut w, "Excel…");
    let here = d.books.records.iter().filter(|r| r.site == "Bluff Demo").count();
    assert_eq!(r.tables().next().unwrap().rows.len(), here);
    assert!(r.about.iter().any(|t| t == "Sites: Bluff Demo."), "{:?}", r.about);
    save(&mut w, &d.out.path().join("bluff"));
    assert_eq!(files(d.out.path()), ["bluff.xlsx", "table.csv"], "it gets its ending");
}

#[test]
fn reports_bring_a_legend_and_charts_get_files() {
    let d = data();
    let mut w = d.window();
    open_page(&mut w, "Trends");
    for (kind, name) in [("PDF…", "t.pdf"), ("Word…", "t.docx"), ("Markdown…", "t.md")] {
        pick(&mut w, kind);
        save(&mut w, &d.out.path().join(name));
        assert!(sees(&w, &format!("Saved {name} and t Legend.")), "{name}");
    }
    pick(&mut w, "PNG picture…");
    save(&mut w, &d.out.path().join("t.png"));
    pick(&mut w, "SVG drawing…");
    save(&mut w, &d.out.path().join("t.svg"));
    let all = files(d.out.path());
    assert_eq!(all, ["t Legend.docx", "t Legend.md", "t Legend.pdf", "t.docx", "t.md", "t.pdf", "t.png", "t.svg"]);
    let (report, legend) = (read(&d.out.path().join("t.md")), read(&d.out.path().join("t Legend.md")));
    let marks: BTreeSet<&str> =
        report.split('[').skip(1).filter_map(|t| t.split_once(']')).map(|(m, _)| m.trim_end_matches('\\')).collect();
    let marks: Vec<_> =
        marks.into_iter().filter(|m| m.len() < 6 && m.starts_with(|c: char| c.is_ascii_uppercase())).collect();
    assert!(marks.len() > 2, "{marks:?}");
    assert!(marks.iter().all(|m| legend.contains(*m)), "{marks:?}");
    assert!(report.contains("t Legend.md"));
    assert!(std::fs::read(d.out.path().join("t.png")).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn nothing_is_replaced_or_left_behind() {
    let d = data();
    let mut w = d.window();
    open_page(&mut w, "Data table");
    // The app's own folder is off limits, by any route.
    pick(&mut w, "CSV…");
    let before = files(d.dir.path());
    save(&mut w, &d.dir.path().join("mine.csv"));
    assert!(sees(&w, "Save it somewhere else."));
    pick(&mut w, "CSV…");
    let round = d.out.path().join("..").join(d.dir.path().file_name().unwrap()).join("mine.csv");
    save(&mut w, &round);
    assert_eq!(files(d.dir.path()), before);

    // Another file with the Legend's name stays as it is.
    std::fs::write(d.out.path().join("r Legend.md"), "mine").unwrap();
    pick(&mut w, "Markdown…");
    save(&mut w, &d.out.path().join("r.md"));
    assert_eq!(files(d.out.path()), ["r Legend 2.md", "r Legend.md", "r.md"]);
    assert_eq!(read(&d.out.path().join("r Legend.md")), "mine");
    assert!(read(&d.out.path().join("r.md")).contains("r Legend 2.md"));

    // Cancelled: the old file is whole and no half file stays.
    pick(&mut w, "PDF…");
    let ctx = w.ctx.clone();
    w.state_mut().as_mut().unwrap().save_export(&d.out.path().join("big.pdf"), &ctx);
    w.step();
    w.step();
    if let Some(b) = w.query_by_label("Cancel") {
        b.click();
    }
    wait(&mut w);
    let all = files(d.out.path());
    if sees(&w, "Cancelled") {
        assert_eq!(all.len(), 3, "{all:?}");
    }
    assert!(!all.iter().any(|f| f.ends_with(".part")), "{all:?}");
}

fn all_text(r: &Report) -> String {
    let mut r = r.clone();
    osd_export::mark(&mut r);
    osd_export::markdown(&r) + &osd_export::markdown(&osd_export::legend(&r))
}

/// Opens the shareable report for the chosen person.
fn share(w: &mut Window, name: &str) {
    open_page(w, "Reports");
    press(w, "Report to share with one attendant");
    assert!(sees(w, "Choose an attendant to see their report."));
    menu(w, "Attendant: choose one");
    type_into(w, "Find", name.split(' ').next().unwrap());
    w.get_all_by_role_and_label(Role::RadioButton, name).next().unwrap().click();
    w.run();
    close_menu(w);
}

fn wanted(w: &mut Window) -> Report {
    press(w, "Save as Markdown…");
    w.state().as_ref().unwrap().waiting().unwrap().clone()
}

#[test]
fn a_shared_report_names_nobody_else() {
    let d = data();
    let mut w = d.window();
    // Filters other than dates would change the average, so they do nothing.
    menu(&mut w, "All records");
    press(&mut w, "Shorts only");
    close_menu(&mut w);
    share(&mut w, &d.name);
    shot(&mut w, "95-share.png");
    let r = wanted(&mut w);
    explained(&r, "shared");
    let text = all_text(&r);
    let clean = |text: &str| {
        let lower = text.to_lowercase();
        let words: BTreeSet<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
        let known = d.books.records.iter().map(|r| r.attendant.as_str()).chain(["Wren Writer"]);
        let own: Vec<_> = d.name.split([' ', '-']).collect();
        for word in known.flat_map(|n| n.split([' ', '-'])).filter(|w| !own.contains(w)).collect::<BTreeSet<_>>() {
            assert!(!words.contains(&word.to_lowercase()[..]), "{word} is in it");
        }
        for word in ["flag", "unusual", "stands out", "worth a look", "suspic"] {
            assert!(!lower.contains(word), "{word} is in it");
        }
    };
    clean(&text);
    assert!(text.contains(&d.name));
    assert!(!text.contains(".xlsx") && !text.contains(NICE) && !text.contains("Counted by hand"));

    // The figures are right, and so is the average.
    let site = &d.books.records.iter().find(|r| r.person == d.person).unwrap().site;
    let here: Vec<_> = d.books.records.iter().filter(|r| r.site == *site).collect();
    let people = here.iter().map(|r| r.person).collect::<BTreeSet<_>>().len() as f64;
    let t = r.tables().find(|t| t.title.starts_with(&format!("At {site}"))).unwrap();
    let gross = t.rows.iter().find(|r| r[0].text() == "Gross").unwrap();
    let sum = |own: bool| here.iter().filter(|r| !own || r.person == d.person).map(|r| r.amount.0.abs()).sum::<i64>();
    assert_eq!(gross[1], Value::Money(osd_engine::Cents(sum(true))));
    assert_eq!(gross[2], Value::Money(osd_engine::Cents((sum(false) as f64 / people).round() as i64)));
    let errors = here.iter().filter(|r| r.person == d.person && r.amount.0 != 0).count();
    assert_eq!(r.tables().find(|t| t.title == "Newest first").unwrap().rows.len(), errors);

    // Comments only when ticked, and never one about someone else.
    press(&mut w, "Add comments and notes");
    assert!(sees(&w, "3 comments or notes are left out because they name someone else."));
    shot(&mut w, "96-share-comments.png");
    let text = all_text(&wanted(&mut w));
    clean(&text);
    assert!(text.contains(NICE) && text.contains("Counted by hand"));

    press(&mut w, "Add the file and cell of each figure");
    let text = all_text(&wanted(&mut w));
    assert!(text.contains(".xlsx"));
    clean(&text);

    // Saved for real, it still names nobody.
    save(&mut w, &d.out.path().join("share.md"));
    for f in files(d.out.path()) {
        clean(&read(&d.out.path().join(f)));
    }
}

#[test]
fn someone_elses_report_starts_without_comments() {
    let d = data();
    let mut w = d.window();
    share(&mut w, &d.name);
    press(&mut w, "Add comments and notes");
    menu(&mut w, &format!("Attendant: {}", d.name));
    w.get_all_by_label("Find").find(|n| n.accesskit_node().is_text_input()).unwrap().focus();
    w.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    w.run();
    type_into(&mut w, "Find", d.other.split(' ').next().unwrap());
    w.get_all_by_role_and_label(Role::RadioButton, &d.other).next().unwrap().click();
    w.run();
    close_menu(&mut w);
    let r = wanted(&mut w);
    assert!(r.title.contains(&d.other) && !all_text(&r).contains(&d.name));
    assert!(!r.parts.iter().any(|p| matches!(p, Part::Heading(h) if h == "Comments and notes")));
}

#[test]
fn a_small_site_has_no_average() {
    // Three people: with two others, an average gives them away.
    let (_dir, mut w, b) = open();
    let r = &b.records[0];
    let people = b.records.iter().filter(|x| x.site == r.site).map(|x| x.person).collect::<BTreeSet<_>>();
    assert_eq!(people.len(), 3);
    let name = r.attendant.clone();
    share(&mut w, &name);
    let r = wanted(&mut w);
    let t = r.tables().next().unwrap();
    assert!(t.rows.iter().all(|r| r[2].text() == "Not shown"), "{:?}", t.rows);
    assert!(!all_text(&r).contains("average of 3"));
}

#[test]
fn full_reports_have_the_ticked_parts() {
    let d = data();
    let mut w = d.window();
    open_page(&mut w, "Reports");
    shot(&mut w, "97-report.png");
    let heads = |r: &Report| -> Vec<String> {
        r.parts.iter().filter_map(|p| if let Part::Heading(h) = p { Some(h.clone()) } else { None }).collect()
    };
    let r = wanted(&mut w);
    explained(&r, "full");
    assert_eq!(
        heads(&r),
        ["Summary", "Attendants", "Sites", "Months", "Days of the week", "Flags", "Comments and notes"]
    );
    assert!(!r.sources.is_empty());
    press(&mut w, "Every record");
    let r = wanted(&mut w);
    assert_eq!(r.tables().last().unwrap().rows.len(), d.books.records.len());

    menu(&mut w, "About: everyone");
    type_into(&mut w, "Find", d.name.split(' ').next().unwrap());
    w.get_all_by_role_and_label(Role::RadioButton, &d.name).next().unwrap().click();
    w.run();
    close_menu(&mut w);
    let r = wanted(&mut w);
    explained(&r, "one attendant");
    assert_eq!(heads(&r), ["Summary", "Months", "Days of the week", "Flags", "Comments and notes", "Every record"]);
    assert!(r.title.contains(&d.name));
    for (kind, name) in [("Save as PDF…", "full.pdf"), ("Save as Word…", "full.docx")] {
        press(&mut w, kind);
        save(&mut w, &d.out.path().join(name));
        assert!(d.out.path().join(name).exists());
    }
    assert_eq!(files(d.out.path()).len(), 4);
}

#[test]
fn comparisons_and_drilled_lists_can_be_saved() {
    let d = data();
    let mut w = d.window();
    open_page(&mut w, "Compare");
    menu(&mut w, "Choose attendants");
    press(&mut w, &d.name);
    press(&mut w, &d.other);
    close_menu(&mut w);
    let r = pick(&mut w, "PDF…");
    explained(&r, "Compare");
    let t = r.tables().next().unwrap();
    let heads: Vec<_> = t.cols.iter().map(|c| c.name.as_str()).collect();
    let second = heads[2].to_owned();
    assert_eq!(heads[3..], [format!("{second}: change"), format!("{second}: % change")]);
    let gross = t.rows.iter().find(|r| r[0].text() == "Gross").unwrap();
    let (Value::Money(a), Value::Money(b), Value::Money(by)) = (&gross[1], &gross[2], &gross[3]) else {
        panic!("{gross:?}")
    };
    assert_eq!(b.0 - a.0, by.0);
    assert_eq!(r.charts().count(), 1);
    open_page(&mut w, "Home");
    w.get_all_by_label("Short days").next().unwrap().click();
    w.run();
    let r = pick(&mut w, "Excel…");
    let shorts = d.books.records.iter().filter(|r| r.amount.0 < 0).count();
    assert_eq!(r.tables().next().unwrap().rows.len(), shorts, "{}", r.title);
    assert_ne!(r.title, "Data table", "it is named after what was opened");
}

#[test]
fn reports_page_fits_a_small_window() {
    let d = data();
    for (name, size, scale, theme) in [
        ("small", [1000.0, 640.0], 1.0, Theme::Light),
        ("125", [1366.0, 768.0], 1.25, Theme::Dark),
        ("150", [1920.0, 1080.0], 1.5, Theme::Light),
    ] {
        let mut w = window(d.dir.path(), size, scale, theme);
        share(&mut w, &d.name);
        press(&mut w, "Add comments and notes");
        shot(&mut w, &format!("98-{name}-share.png"));
        menu(&mut w, "Export");
        shot(&mut w, &format!("98-{name}-menu.png"));
        assert!(sees(&w, "Use the save buttons on this page."));
        close_menu(&mut w);
        open_page(&mut w, "Home");
        menu(&mut w, "Export");
        shot(&mut w, &format!("99-{name}-home.png"));
        assert!(sees(&w, "Anyone who has a file you save here can read it."));
    }
}
