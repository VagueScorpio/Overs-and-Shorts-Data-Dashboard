//! Drives notes, attendant info, transactions, own fields and documents.

mod common;
mod driver;

use driver::*;
use eframe::egui::{Role, Theme};
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::Plan;
use osd_engine::{About, Books, Extras, Field, FieldKind, Filter, Given, GivenRow, Rule, Scope, Status, Val, When};
use osd_storage::{FILE_NAME, Source, Store, Typed};
use std::path::Path;
use std::time::{Duration, Instant};

fn books(dir: &Path) -> Books {
    Store::open(&dir.join(FILE_NAME), None).unwrap().books().unwrap()
}

fn extras(dir: &Path) -> Extras {
    books(dir).extras
}

fn wait(w: &mut Window) {
    let start = Instant::now();
    while w.state().as_ref().unwrap().is_busy() {
        assert!(start.elapsed() < Duration::from_secs(30), "the work never ended");
        std::thread::sleep(Duration::from_millis(5));
        w.step();
    }
    w.run();
}

/// Presses a button that starts work, which shows a spinner until it ends.
fn start(w: &mut Window, label: &str) {
    w.get_by_label(label).scroll_to_me();
    w.run();
    w.get_by_label(label).click();
    w.step();
    w.step();
}

/// Presses a button that may be scrolled out of sight.
fn reach(w: &mut Window, label: &str) {
    w.get_by_label(label).scroll_to_me();
    w.run();
    press(w, label);
}

/// Opens the newest record's details from the data table.
fn open_first_record(w: &mut Window, b: &Books) {
    open_page(w, "Data table");
    let day = b.records[0].day.format("%a %b %-d, %Y").to_string();
    w.get_all_by_role_and_label(Role::Link, &day).next().unwrap().click();
    w.run();
}

#[test]
fn a_note_on_one_error() {
    let (dir, mut w, b) = open();
    let r = &b.records[0];
    open_first_record(&mut w, &b);
    assert!(sees(&w, "Details") && sees(&w, &format!("{}, {}", r.attendant, r.site)));
    type_into(&mut w, "New note", "Register two was slow");
    reach(&mut w, "Add this note");
    let n = extras(dir.path()).notes;
    assert_eq!(n[0].about, About::record(r.person, &r.site, r.day));
    assert!(sees(&w, "Notes (1)"));
    shot(&mut w, "70-details.png");

    reach(&mut w, "Edit");
    type_into(&mut w, "Change this note", " today");
    reach(&mut w, "Save the change");
    let n = extras(dir.path()).notes;
    assert!(n[0].text.contains("today") && n[0].changed.is_some());

    // It is on the log, found by search, and counts as a comment.
    open_page(&mut w, "Notes");
    type_into(&mut w, "Search", "register TWO");
    assert!(sees(&w, "1 shown."));
    shot(&mut w, "71-notes.png");
    type_into(&mut w, "Search", " zzz");
    assert!(sees(&w, "No comments or notes match."));

    open_page(&mut w, "Data table");
    menu(&mut w, "Comments: any");
    press(&mut w, "With a comment");
    close_menu(&mut w);
    let now = books(dir.path());
    let with = now.view(&[&Filter { commented: Some(true), ..Filter::default() }]).records.len();
    let before = b.view(&[&Filter { commented: Some(true), ..Filter::default() }]).records.len();
    assert_eq!(with, before + usize::from(r.comment.is_empty()));
    assert!(sees(&w, &format!("{with} record")));

    press(&mut w, "Clear filters");
    open_first_record(&mut w, &b);
    reach(&mut w, "Delete");
    reach(&mut w, "Yes, delete it");
    assert!(extras(dir.path()).notes.is_empty());
}

#[test]
fn notes_about_anything() {
    let (dir, mut w, b) = open();
    open_page(&mut w, "Notes");
    press(&mut w, "Write a note");
    type_into(&mut w, "New note", "New safe installed");
    menu(&mut w, "Where: anywhere");
    let site = b.records[0].site.clone();
    w.get_by_role_and_label(Role::RadioButton, &site).click();
    w.run();
    close_menu(&mut w);
    press(&mut w, "One month");
    assert!(sees(&w, "Type a month such as 3/2024."));
    type_into(&mut w, "Month", "3/2024");
    press(&mut w, "Add this note");
    let n = extras(dir.path()).notes;
    let march = chrono::NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
    assert_eq!(n[0].about, About { when: When::Month(march), ..About::site(&site) });
    assert!(!sees(&w, "New note"), "the form closes");
    press(&mut w, "Notes only");
    w.get_by_role_and_label(Role::Link, "March 2024").click();
    w.run();
    press(&mut w, "Show the records it is about");
    let f = Filter { from: Some(march), to: chrono::NaiveDate::from_ymd_opt(2024, 3, 31), ..Filter::site(&site) };
    let n = b.view(&[&f]).records.len();
    assert!(sees(&w, &format!("{n} records.")), "the records behind it");
}

#[test]
fn attendant_info() {
    let (dir, mut w, b) = open();
    let who = b.records[0].clone();
    open_page(&mut w, "Attendants");
    w.get_by_role_and_label(Role::Link, &who.attendant).click();
    w.run();
    press(&mut w, "Info");
    type_into(&mut w, "Hire date", "2/30/2024");
    assert!(sees(&w, "Each row needs"), "a date that does not exist is refused");
    w.get_all_by_label("Hire date").last().unwrap().focus();
    w.run();
    w.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    w.run();
    type_into(&mut w, "Hire date", "1/5/2024");
    press(&mut w, "On leave");
    press(&mut w, "Add training");
    type_into(&mut w, "Training", "Cash handling");
    type_into(&mut w, "Date", "2/1/2024");
    press(&mut w, "Save this info");
    let info = extras(dir.path()).info[&who.person].clone();
    assert_eq!(info.hired.unwrap().to_string(), "2024-01-05");
    assert_eq!((info.status, info.training[0].what.as_str()), (Some(Status::OnLeave), "Cash handling"));
    assert!(sees(&w, "The records show"));
    shot(&mut w, "72-info.png");
    press(&mut w, "Notes (0)");
    type_into(&mut w, "New note", "Prefers mornings");
    press(&mut w, "Add this note");
    assert_eq!(extras(dir.path()).notes[0].about, About::person(who.person));
    assert!(sees(&w, "Notes (1)"));
}

/// Types counts for every record of one attendant, so rates have enough errors.
fn with_counts(dir: &Path, b: &Books) -> i64 {
    let mut s = Store::open(&dir.join(FILE_NAME), None).unwrap();
    let who = b.records[0].clone();
    for r in b.records.iter().filter(|r| r.person == who.person).take(60) {
        let on = About::record(r.person, &r.site, r.day);
        s.type_in(&on, &Typed::Transactions(Some(100)), Source::default()).unwrap();
        s.type_in(&on, &Typed::Dollars(Some(osd_engine::Cents(100_000))), Source::default()).unwrap();
    }
    who.person
}

#[test]
fn rates_show_everywhere_and_open_their_records() {
    let (dir, w, b) = open();
    drop(w);
    let person = with_counts(dir.path(), &b);
    let b = books(dir.path());
    let sum = b.summary(&b.view(&[&Filter::default()]));
    assert!(sum.rates.errors >= 5, "enough to show a rate");
    let rate = format!("{:.2}", sum.rates.per_hundred().unwrap());
    let mut w = window(dir.path(), [1400.0, 900.0], 1.0, Theme::Light);
    assert!(sees(&w, "Errors per 100") && sees(&w, &rate));
    shot(&mut w, "73-home-rates.png");
    press(&mut w, "Show records: Errors per 100");
    assert!(sees(&w, &format!("{} records.", sum.rates.errors)), "exactly the errors that were counted");
    press(&mut w, "◄ Back to Home");

    open_page(&mut w, "Attendants");
    assert!(sees(&w, "Per 100"));
    shot(&mut w, "74-attendants-rates.png");
    open_page(&mut w, "Transactions");
    assert!(sees(&w, "6,000 transactions"));
    shot(&mut w, "75-transactions.png");
    press(&mut w, "By attendant");
    let name = b.records.iter().find(|r| r.person == person).unwrap().attendant.clone();
    w.get_by_role_and_label(Role::Link, &name).click();
    w.run();
    let own = b.view(&[&Filter::person(person), &sum.rates.behind(false)]).records.len();
    assert!(sees(&w, &format!("{own} records.")));

    open_page(&mut w, "Pivot builder");
    menu(&mut w, "Measure: Errors");
    press(&mut w, "Errors per 100 transactions");
    close_menu(&mut w);
    assert!(sees(&w, &format!("{name}: Errors per 100 transactions {rate}")));
    shot(&mut w, "76-pivot-rates.png");
    press(&mut w, "Bars");
    shot(&mut w, "77-pivot-rate-bars.png");
}

#[test]
fn a_typed_count() {
    let (dir, mut w, b) = open();
    open_page(&mut w, "Transactions");
    assert!(sees(&w, "never estimates"));
    open_page(&mut w, "Pivot builder");
    menu(&mut w, "Measure: Errors");
    press(&mut w, "Errors per 100 transactions");
    close_menu(&mut w);
    assert!(sees(&w, "No comparison data available."));

    open_page(&mut w, "Data table");
    press(&mut w, "Site receipts");
    let r = b.receipts[0].clone();
    let day = r.day.format("%a %b %-d, %Y").to_string();
    w.get_all_by_role_and_label(Role::Link, &day).next().unwrap().click();
    w.run();
    type_into(&mut w, "Transactions", "12.5");
    assert!(sees(&w, "Type a whole number"));
    w.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    w.run();
    type_into(&mut w, "Transactions", "1,250");
    reach(&mut w, "Save these figures");
    let v = extras(dir.path()).volumes;
    assert_eq!((v.len(), v[0].person, v[0].day), (1, None, r.day));
    assert_eq!(v[0].transactions.as_ref().unwrap().amount, 1250);
    open_page(&mut w, "Transactions");
    assert!(sees(&w, "1,250 transactions with") && !sees(&w, " in volume"), "nothing is said about volume");
}

#[test]
fn own_fields_filter_group_and_go() {
    let (dir, mut w, b) = open();
    open_page(&mut w, "Own fields");
    type_into(&mut w, "Field name", "Usual shift");
    press(&mut w, "Make this field");
    let f = extras(dir.path()).customs[0].clone();
    assert_eq!((f.kind, f.scope), (FieldKind::Text, Scope::Attendant));
    type_into(&mut w, "Field name", "USUAL SHIFT");
    press(&mut w, "Make this field");
    assert!(sees(&w, "already a field"), "one field for each name");
    shot(&mut w, "78-fields.png");
    press(&mut w, "Dismiss");

    let who = b.records[0].clone();
    open_page(&mut w, "Attendants");
    w.get_by_role_and_label(Role::Link, &who.attendant).click();
    w.run();
    press(&mut w, "Info");
    type_into(&mut w, "Usual shift", "Nights");
    reach(&mut w, "Save these figures");

    let nights = Rule { among: [Val::Text("Nights".into())].into(), ..Rule::new(Scope::Attendant) };
    let filter = Filter { fields: [(f.id, nights)].into(), ..Filter::default() };
    let now = books(dir.path());
    let n = now.view(&[&filter]).records.len();
    assert!(n > 1 && n < now.records.len());
    menu(&mut w, "Own fields: any");
    press(&mut w, "Nights");
    shot(&mut w, "79-field-filter.png");
    close_menu(&mut w);
    assert!(sees(&w, "Usual shift: Nights ▼"));
    open_page(&mut w, "Home");
    assert!(sees(&w, "for 1 attendant at 1 site.") && !sees(&w, "site day"));
    open_page(&mut w, "Data table");
    assert!(sees(&w, &format!("{n} records.")));

    // A saved view keeps it.
    menu(&mut w, "Saved views");
    type_into(&mut w, "Name", "Night people");
    press(&mut w, "Save what is on screen");
    press(&mut w, "Clear filters");
    menu(&mut w, "Saved views");
    press(&mut w, "Night people");
    assert!(sees(&w, &format!("{n} records.")));
    press(&mut w, "Clear filters");

    open_page(&mut w, "Pivot builder");
    menu(&mut w, "Rows: Attendant");
    press(&mut w, "Usual shift");
    close_menu(&mut w);
    let p = now.pivot(&now.view(&[&Filter::default()]), Field::Custom(f.id), None);
    assert!(sees(&w, &format!("Nights: Errors {}", p.rows[0].sum.errors())));
    assert!(sees(&w, "Not filled in: Errors"));
    shot(&mut w, "80-pivot-field.png");

    // Deleting it leaves nothing pointing at it.
    open_page(&mut w, "Own fields");
    press(&mut w, "Delete");
    press(&mut w, "Yes, delete it");
    assert!(extras(dir.path()).customs.is_empty());
    open_page(&mut w, "Pivot builder");
    assert!(sees(&w, "Rows: Attendant ▼"));
    assert!(!sees(&w, "Own fields: any"));
    menu(&mut w, "Saved views");
    assert!(w.get_by_role_and_label(Role::Button, "Night people").accesskit_node().is_disabled());
}

#[test]
fn documents_are_attached_searched_and_linked() {
    let (dir, mut w, _) = open();
    let from = tempfile::tempdir().unwrap();
    let path = |n: &str| from.path().join(n);
    std::fs::write(path("memo.txt"), "The safe was serviced on Tuesday.\nAll drawers balanced.").unwrap();
    std::fs::write(path("photo.png"), b"\x89PNG").unwrap();
    std::fs::write(path("tool.exe"), b"MZ").unwrap();
    let ctx = w.ctx.clone();
    let all = ["memo.txt", "photo.png", "tool.exe"].map(path).to_vec();
    w.state_mut().as_mut().unwrap().attach_files(all, None, &ctx);
    wait(&mut w);
    assert!(sees(&w, "Attached 2 files.") && sees(&w, "tool.exe: Only PDF"));
    press(&mut w, "Dismiss");
    open_page(&mut w, "Documents");
    assert!(sees(&w, "Windows could not open this picture. It may be damaged."));
    type_into(&mut w, "Search names and text", "SERVICED");
    assert!(sees(&w, "memo.txt") && !sees(&w, "photo.png"));
    press(&mut w, "Show the text");
    assert!(sees(&w, "All drawers balanced."));
    press(&mut w, "Type in figures from it…");
    assert!(sees(&w, "Choose who or where"));
    menu(&mut w, "Where: no site");
    w.get_by_role_and_label(Role::RadioButton, "Bluff Demo").click();
    w.run();
    close_menu(&mut w);
    assert!(sees(&w, "Choose one day to type in transactions."));
    press(&mut w, "Done");
    press(&mut w, "Link it to…");
    menu(&mut w, "Where: anywhere");
    let site = "Bluff Demo";
    w.get_by_role_and_label(Role::RadioButton, site).click();
    w.run();
    close_menu(&mut w);
    press(&mut w, "Add this link");
    assert!(sees(&w, "About: Bluff Demo"));
    shot(&mut w, "81-documents.png");

    open_page(&mut w, "Sites");
    w.get_by_role_and_label(Role::Link, site).click();
    w.run();
    press(&mut w, "Documents (1)");
    w.get_by_role_and_label(Role::Link, "memo.txt").click();
    w.run();
    assert!(sees(&w, "Search names and text"), "it opens the page");

    // The copy is the original, byte for byte, and the original is untouched.
    let copy = path("copy.txt");
    let id = Store::open(&dir.path().join(FILE_NAME), None).unwrap().documents().unwrap().last().unwrap().id;
    w.state_mut().as_mut().unwrap().write_copy(id, &copy);
    assert_eq!(std::fs::read(copy).unwrap(), std::fs::read(path("memo.txt")).unwrap());
    w.run();
    reach(&mut w, "Delete");
    w.get_by_label("Yes, delete it").click();
    w.step();
    w.step();
    wait(&mut w);
    assert_eq!(Store::open(&dir.path().join(FILE_NAME), None).unwrap().documents().unwrap().len(), 1);
}

#[test]
fn a_table_of_counts_is_read_and_taken_back() {
    let (dir, mut w, b) = open();
    let from = tempfile::tempdir().unwrap();
    let file = from.path().join("counts.csv");
    let r = b.records[0].clone();
    let day = |d: chrono::NaiveDate| d.format("%-m/%-d/%Y").to_string();
    let before = r.day.pred_opt().unwrap();
    let csv = format!(
        "Day,Name,Handled\n{},{},140\n{},{},150\n{},Zed Stranger,9\nTotal,,299\n",
        day(r.day),
        r.attendant,
        day(before),
        r.attendant,
        day(r.day),
    );
    std::fs::write(&file, csv).unwrap();
    let ctx = w.ctx.clone();
    open_page(&mut w, "Transactions");
    w.state_mut().as_mut().unwrap().attach_files(vec![file], None, &ctx);
    wait(&mut w);
    start(&mut w, "Read figures from it…");
    wait(&mut w);
    assert!(sees(&w, "Say which column has the figures"));
    let choose = |w: &mut Window, col: &str, role: &str| {
        menu(w, &format!("{col}: not used"));
        w.get_by_role_and_label(Role::RadioButton, role).click();
        w.run();
        close_menu(w);
    };
    choose(&mut w, "A", "Date");
    choose(&mut w, "B", "Attendant");
    choose(&mut w, "C", "Transactions");
    menu(&mut w, "The whole table is for: choose one");
    w.get_by_role_and_label(Role::RadioButton, &r.site).click();
    w.run();
    close_menu(&mut w);
    start(&mut w, "Check the table");
    wait(&mut w);
    assert!(sees(&w, "2 new, 0 changed, 0 the same"));
    assert!(sees(&w, "Zed Stranger") && sees(&w, "counts › A5: This is not a date"));
    shot(&mut w, "82-table.png");
    start(&mut w, "Save 2 figures");
    wait(&mut w);
    let v = extras(dir.path()).volumes;
    assert_eq!(v.iter().map(|v| v.transactions.as_ref().unwrap().amount).collect::<Vec<_>>(), [140, 150]);
    assert_eq!(v[0].transactions.as_ref().unwrap().origin.place, "counts › C2");
    open_page(&mut w, "Transactions");
    assert!(sees(&w, "counts.csv › counts › C2"));

    // The headings are remembered.
    open_page(&mut w, "Documents");
    start(&mut w, "Read figures from it…");
    wait(&mut w);
    assert!(sees(&w, "C: Transactions ▼"));
    press(&mut w, "◄ Back to documents");
    start(&mut w, "Take them back");
    wait(&mut w);
    assert!(extras(dir.path()).volumes.is_empty());
}

/// Five years for 50 attendants, each day with a count and an answer.
#[test]
fn a_full_size_database_stays_quick() {
    let (dir, w, b) = open_plan(Plan::FULL, [1200.0, 760.0], 1.0, Theme::Light);
    drop(w);
    let mut s = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let lanes = s.add_field("Lanes", FieldKind::Number, Scope::Record).unwrap();
    let (doc, _) = s.add_document("counts.csv", b"x", "x", "").unwrap();
    let rows: Vec<_> = b
        .records
        .iter()
        .map(|r| GivenRow {
            site: r.site.clone(),
            attendant: Some(r.attendant.clone()),
            day: Some(r.day),
            values: vec![
                (Given::Transactions(100 + r.id % 50), "c › A1".into()),
                (Given::Field(lanes, Val::Number(r.id % 4 * 10_000)), "c › B1".into()),
            ],
        })
        .collect();
    let start = Instant::now();
    let plan = s.plan_load(&rows).unwrap();
    assert_eq!(plan.new, rows.len() * 2);
    s.load(doc, &rows, false, &Default::default(), |_| true).unwrap();
    println!("checked and loaded {} figures in {:?}", rows.len() * 2, start.elapsed());
    s.add_note(&About::default(), "n").unwrap();
    drop(s);

    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    // Unoptimized test builds are several times slower than the real app.
    let limit = Duration::from_secs(if cfg!(debug_assertions) { 6 } else { 1 });
    let timed = |w: &mut Window, what: &str, act: &mut dyn FnMut(&mut Window)| {
        let start = Instant::now();
        act(w);
        println!("{what}: {:?}", start.elapsed());
        assert!(start.elapsed() < limit, "{what} took {:?}", start.elapsed());
    };
    menu(&mut w, "Own fields: any");
    timed(&mut w, "filter by a field", &mut |w| type_into(w, "From", "2"));
    close_menu(&mut w);
    timed(&mut w, "clear it", &mut |w| press(w, "Clear filters"));
    for page in ["Attendants", "Transactions", "Notes", "Pivot builder"] {
        timed(&mut w, page, &mut |w| open_page(w, page));
    }
    menu(&mut w, "Measure: Errors");
    timed(&mut w, "rates in a pivot", &mut |w| press(w, "Errors per 100 transactions"));
    close_menu(&mut w);
    menu(&mut w, "Rows: Attendant");
    timed(&mut w, "group by a field", &mut |w| press(w, "Lanes"));
    close_menu(&mut w);
    open_page(&mut w, "Notes");
    press(&mut w, "Write a note");
    type_into(&mut w, "New note", "Quick");
    timed(&mut w, "save a note", &mut |w| press(w, "Add this note"));
}

#[test]
fn new_pages_fit_small_and_scaled_windows() {
    for (size, scale, theme, name) in
        [([1200.0, 760.0], 1.5, Theme::Dark, "dark-150"), ([800.0, 600.0], 1.0, Theme::Light, "small")]
    {
        let (dir, w, b) = open_plan(Plan::SMALL, size, scale, theme);
        drop(w);
        with_counts(dir.path(), &b);
        let mut s = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
        s.add_field("Usual shift", FieldKind::Text, Scope::Attendant).unwrap();
        s.add_note(&About::site(&b.records[0].site), "A long note about the new safe. ".repeat(8).trim()).unwrap();
        s.add_document("a long file name for the monthly report.csv", b"a,b", "a b", "").unwrap();
        drop(s);
        let mut w = window(dir.path(), size, scale, theme);
        for page in ["Notes", "Transactions", "Documents", "Own fields"] {
            open_page(&mut w, page);
            shot(&mut w, &format!("92-{name}-{page}.png"));
        }
        open_first_record(&mut w, &b);
        shot(&mut w, &format!("92-{name}-details.png"));
        w.get_by_label("Attach files here…").scroll_to_me();
        w.run();
        shot(&mut w, &format!("92-{name}-details-end.png"));
    }
}
