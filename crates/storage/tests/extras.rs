//! What the user adds must outlive imports, and must come back out as it went in.

use chrono::NaiveDate;
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{About, Cents, FieldKind, Filter, Given, GivenRow, Happening, Info, Record, Scope, Status, Val, When};
use osd_storage::{BatchKind, FILE_NAME, Import, PageRow, PageState, Source, StorageError, Store, Typed};
use tempfile::{TempDir, tempdir};

fn store(kind: BatchKind) -> (TempDir, Store, i64) {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let batch = store.add(Import::new(kind, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
    (dir, store, batch)
}

fn first(s: &Store) -> Record {
    s.books().unwrap().records[0].clone()
}

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, m, day).unwrap()
}

#[test]
fn notes_are_kept_changed_and_removed() {
    let (_dir, s, _) = store(BatchKind::Import);
    let r = first(&s);
    let on_error = About::record(r.person, &r.site, r.day);
    let id = s.add_note(&on_error, "  Drawer was opened late.  ").unwrap();
    for about in [
        About::default(),
        About::person(r.person),
        About::site(&r.site),
        About { when: When::Month(d(3, 1)), ..About::site(&r.site) },
        About { when: When::Day(d(3, 2)), ..About::default() },
    ] {
        let new = s.add_note(&about, "n").unwrap();
        let kept = s.extras().unwrap().notes.into_iter().find(|n| n.id == new).unwrap();
        assert_eq!(kept.about, about);
        assert!(!kept.made.is_empty() && kept.changed.is_none());
    }
    let b = s.books().unwrap();
    assert_eq!(b.records[0].note, "Drawer was opened late.");
    assert_eq!(b.view(&[&Filter { commented: Some(true), ..Filter::default() }]).notes.len(), 1);
    s.change_note(id, "Changed").unwrap();
    let n = s.extras().unwrap().notes.into_iter().find(|n| n.id == id).unwrap();
    assert!(n.text == "Changed" && n.changed.is_some());
    s.delete_note(id).unwrap();
    assert_eq!(s.extras().unwrap().notes.len(), 5);
    assert!(matches!(s.add_note(&About::site("Nowhere"), "x"), Err(StorageError::NoSuchSite)));
    assert!(matches!(s.add_note(&About::person(9999), "x"), Err(StorageError::NoSuchPerson)));
}

fn add_everything(s: &mut Store, r: &Record) -> i64 {
    let on = About::record(r.person, &r.site, r.day);
    s.add_note(&on, "n").unwrap();
    s.set_info(r.person, &Info { status: Some(Status::Active), ..Info::default() }).unwrap();
    s.type_in(&on, &Typed::Transactions(Some(120)), Source::default()).unwrap();
    let f = s.add_field("Shift", FieldKind::Text, Scope::Attendant).unwrap();
    s.type_in(&on, &Typed::Field(f, Some(Val::Text("Nights".into()))), Source::default()).unwrap();
    let (doc, _) = s.add_document("a.txt", b"hello", "hello", "").unwrap();
    s.link_document(doc, &on).unwrap();
    doc
}

#[test]
fn undoing_an_import_keeps_what_the_user_added() {
    let (_dir, mut s, batch) = store(BatchKind::Import);
    let r = first(&s);
    add_everything(&mut s, &r);
    s.roll_back(batch).unwrap();
    assert!(s.is_healthy().unwrap());
    let b = s.books().unwrap();
    assert!(b.records.is_empty());
    assert_eq!((b.extras.notes.len(), b.extras.volumes.len(), b.extras.info.len()), (1, 1, 1));
    assert_eq!(b.extras.notes[0].attendant, r.attendant);
    assert_eq!(s.people().unwrap().len(), 1, "names with nothing left are gone");

    // Importing again finds them where they were.
    s.add(Import::new(BatchKind::Import, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
    let b = s.books().unwrap();
    let again = b.records.iter().find(|x| (&x.attendant, &x.site, x.day) == (&r.attendant, &r.site, r.day)).unwrap();
    assert_eq!(again.note, "n");
    assert!(s.is_healthy().unwrap());
}

#[test]
fn removing_the_sample_leaves_no_made_up_names() {
    let (_dir, mut s, batch) = store(BatchKind::Sample);
    let r = first(&s);
    add_everything(&mut s, &r);
    let general = s.add_note(&About::default(), "mine").unwrap();
    s.roll_back(batch).unwrap();
    assert!(s.is_healthy().unwrap());
    let e = s.extras().unwrap();
    assert_eq!(e.notes.iter().map(|n| n.id).collect::<Vec<_>>(), [general]);
    assert!(e.volumes.is_empty() && e.info.is_empty() && s.people().unwrap().is_empty());
    assert_eq!(s.counts().unwrap(), Default::default());
    let docs = s.documents().unwrap();
    assert!(docs.len() == 1 && docs[0].links.is_empty(), "the file itself stays");
}

#[test]
fn info_belongs_to_the_person_under_every_spelling() {
    let (_dir, mut s, _) = store(BatchKind::Import);
    let people = s.people().unwrap();
    let (a, b) = (people.first().unwrap().id, people.last().unwrap().id);
    let training = vec![Happening { what: "Cash handling".into(), from: d(2, 1), to: None }];
    let info = Info { hired: Some(d(1, 5)), status: Some(Status::OnLeave), training, sites: vec![] };
    s.set_info(b, &info).unwrap();
    assert_eq!(s.extras().unwrap().info[&b], info);
    s.join(b, a).unwrap();
    assert_eq!(s.extras().unwrap().info[&a], info, "joined names share it");
    let left = Info { status: Some(Status::Left), ..Info::default() };
    s.set_info(a, &left).unwrap();
    assert_eq!(s.extras().unwrap().info, [(a, left)].into());
    s.set_info(a, &Info::default()).unwrap();
    assert!(s.extras().unwrap().info.is_empty());
}

fn row(r: &Record, day: NaiveDate, values: Vec<(Given, String)>) -> GivenRow {
    GivenRow { site: r.site.to_uppercase(), attendant: Some(format!(" {} ", r.attendant)), day: Some(day), values }
}

#[test]
fn tables_are_compared_loaded_and_undone() {
    let (_dir, mut s, _) = store(BatchKind::Import);
    let r = first(&s);
    let on = About::record(r.person, &r.site, r.day);
    s.type_in(&on, &Typed::Transactions(Some(100)), Source::default()).unwrap();
    s.type_in(&on, &Typed::Dollars(Some(Cents(5000))), Source::default()).unwrap();
    let field = s.add_field("Lanes", FieldKind::Number, Scope::Record).unwrap();
    let (doc, new) = s.add_document("counts.csv", b"a,b", "a b", "").unwrap();
    assert!(new);
    assert_eq!(s.add_document("copy.csv", b"a,b", "a b", "").unwrap(), (doc, false), "kept once");

    let stranger = GivenRow {
        attendant: Some("Zed Stranger".into()),
        ..row(&r, r.day, vec![(Given::Transactions(7), "counts › B3".into())])
    };
    let rows = [
        row(
            &r,
            r.day,
            vec![
                (Given::Transactions(130), "counts › B2".into()),
                (Given::Dollars(Cents(5000)), "counts › C2".into()),
                (Given::Field(field, Val::Number(20_000)), "counts › D2".into()),
            ],
        ),
        stranger,
    ];
    let plan = s.plan_load(&rows).unwrap();
    assert_eq!((plan.new, plan.same, plan.skipped), (1, 1, 1));
    let (what, old, new) = &plan.changed[0];
    assert!(what.contains(&r.attendant) && what.ends_with("transactions"), "{what}");
    assert_eq!((plan.changed.len(), old.as_str(), new.as_str()), (1, "100", "130"));
    assert_eq!(plan.unknown.iter().next().unwrap().1.as_deref(), Some("Zed Stranger"));

    assert!(matches!(s.load(doc, &rows, false, &Default::default(), |_| false), Err(StorageError::Cancelled)));
    assert!(s.documents().unwrap()[0].loads.is_empty(), "all or nothing");
    s.load(doc, &rows, false, &Default::default(), |_| true).unwrap();
    let e = s.extras().unwrap();
    assert_eq!(e.volumes.len(), 1);
    let n = e.volumes[0].transactions.as_ref().unwrap();
    assert_eq!((n.amount, n.origin.place.as_str(), n.origin.loaded), (130, "counts › B2", true));
    assert_eq!(n.origin.document, Some((doc, "counts.csv".to_owned())));
    let spot = Scope::Record.spot(Some(r.person), &r.site, Some(r.day)).unwrap();
    assert_eq!(e.answer(field, &spot).unwrap().val, Val::Number(20_000));

    let load = s.documents().unwrap()[0].loads[0].clone();
    assert_eq!(load.2, 3);
    s.undo_load(load.0).unwrap();
    let e = s.extras().unwrap();
    assert_eq!(e.volumes[0].transactions.as_ref().unwrap().amount, 100, "the typed figure is back");
    assert!(e.answer(field, &spot).is_none());

    // Now with the new name, which goes again with the document.
    let before = s.people().unwrap().len();
    s.load(doc, &rows, true, &Default::default(), |_| true).unwrap();
    assert_eq!(s.people().unwrap().len(), before + 1);
    s.delete_document(doc).unwrap();
    assert_eq!(s.people().unwrap().len(), before);
    assert!(s.documents().unwrap().is_empty() && s.is_healthy().unwrap());
}

#[test]
fn typed_figures_replace_and_clear() {
    let (_dir, mut s, _) = store(BatchKind::Import);
    let r = first(&s);
    let (doc, _) = s.add_document("memo.pdf", b"%PDF", "", "").unwrap();
    let whole = About { person: None, ..About::record(0, &r.site, r.day) };
    for n in [50, 60] {
        s.type_in(&whole, &Typed::Transactions(Some(n)), Source { document: Some(doc), place: "page 2", region: "" })
            .unwrap();
    }
    let v = s.extras().unwrap().volumes;
    let n = v[0].transactions.as_ref().unwrap();
    assert!(v.len() == 1 && v[0].person.is_none() && n.amount == 60 && n.origin.place == "page 2");
    assert_eq!(s.documents().unwrap()[0].typed, 1);
    s.delete_document(doc).unwrap();
    assert_eq!(s.extras().unwrap().volumes[0].transactions.as_ref().unwrap().origin.document, None);
    s.type_in(&whole, &Typed::Transactions(None), Source::default()).unwrap();
    assert!(s.extras().unwrap().volumes.is_empty());
    let undated = s.type_in(&About::site(&r.site), &Typed::Transactions(Some(1)), Source::default());
    assert!(matches!(undated, Err(StorageError::NeedsDay)));
}

#[test]
fn fields_are_named_once_and_take_their_answers_along() {
    let (_dir, mut s, _) = store(BatchKind::Import);
    let r = first(&s);
    let f = s.add_field(" Opened ", FieldKind::Date, Scope::Site).unwrap();
    assert!(matches!(s.add_field("OPENED", FieldKind::Text, Scope::Day), Err(StorageError::FieldExists(_))));
    s.type_in(&About::site(&r.site), &Typed::Field(f, Some(Val::Date(d(1, 9)))), Source::default()).unwrap();
    s.rename_field(f, "Opening day").unwrap();
    let e = s.extras().unwrap();
    assert_eq!(e.customs[0].name, "Opening day");
    assert_eq!(e.answer(f, &(None, r.site.clone(), None)).unwrap().val, Val::Date(d(1, 9)));
    s.delete_field(f).unwrap();
    let e = s.extras().unwrap();
    assert!(e.customs.is_empty() && e.answers.is_empty());
    let g = s.add_field("Next", FieldKind::YesNo, Scope::Day).unwrap();
    assert_ne!(f, g, "numbers are never used twice, so an old saved view cannot point at the wrong field");
}

#[test]
fn version_3_files_are_upgraded() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let old = rusqlite::Connection::open(&path).unwrap();
    for step in
        [include_str!("../src/schema.sql"), include_str!("../src/version2.sql"), include_str!("../src/version3.sql")]
    {
        old.execute_batch(step).unwrap();
    }
    old.execute_batch("INSERT INTO saved_view VALUES ('Mine', '{}'); PRAGMA user_version = 3;").unwrap();
    drop(old);
    let s = Store::open(&path, None).unwrap();
    assert!(s.is_healthy().unwrap() && s.extras().unwrap().notes.is_empty());
    assert_eq!(s.saved_views().unwrap().len(), 1);
}

#[test]
fn version_4_files_are_upgraded() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let old = rusqlite::Connection::open(&path).unwrap();
    for step in [
        include_str!("../src/schema.sql"),
        include_str!("../src/version2.sql"),
        include_str!("../src/version3.sql"),
        include_str!("../src/version4.sql"),
    ] {
        old.execute_batch(step).unwrap();
    }
    old.execute_batch(
        "INSERT INTO document (name, sha256, content, body, problem, added_at) VALUES
             ('a.png', zeroblob(32), x'00', '', 'This is a picture, so its text cannot be searched.', '2026-01-01T00:00:00Z'),
             ('b.doc', randomblob(32), x'00', '', 'This is the older Word format.', '2026-01-01T00:00:00Z');
         PRAGMA user_version = 4;",
    )
    .unwrap();
    drop(old);
    let s = Store::open(&path, None).unwrap();
    let docs = s.documents().unwrap();
    assert!(s.is_healthy().unwrap());
    assert_eq!(docs.iter().map(|d| d.problem.as_str()).collect::<Vec<_>>(), ["This is the older Word format.", ""]);
}

#[test]
fn pages_of_a_scan_and_links_to_them() {
    let (_dir, mut s, _) = store(BatchKind::Sample);
    let r = first(&s);
    let (doc, _) = s.add_document("scan.pdf", b"%PDF", "", "").unwrap();
    s.add_pages(doc, &[1, 3]).unwrap();
    let page = PageRow { number: 3, state: PageState::Checked, recipe: "{}".into(), text: "Late".into() };
    s.save_page(doc, &page).unwrap();
    s.add_pages(doc, &[1, 3]).unwrap();
    let pages = s.documents().unwrap()[0].pages.clone();
    assert_eq!((pages[0].number, pages[0].state), (1, PageState::Waiting));
    assert_eq!(pages[1], page, "listing the pages again changes nothing");

    let on = About::record(r.person, &r.site, r.day);
    let from = Source { document: Some(doc), place: "Page 3", region: "box" };
    s.type_in(&on, &Typed::Transactions(Some(9)), from).unwrap();
    let other = r.day + chrono::Days::new(400);
    let given = vec![(Given::Transactions(5), "Page 1 › A2".to_owned()), (Given::Dollars(Cents(7)), "x".to_owned())];
    let regions = [("Page 1 › A2".to_owned(), "cell".to_owned())].into();
    s.load(doc, &[row(&r, other, given)], false, &regions, |_| true).unwrap();
    let all = s.extras().unwrap().volumes;
    let origin = |day| all.iter().find(|v| v.day == day).unwrap();
    let typed = &origin(r.day).transactions.as_ref().unwrap().origin;
    assert_eq!((typed.region.as_str(), typed.place.as_str(), typed.loaded), ("box", "Page 3", false));
    let read = origin(other);
    assert_eq!(read.transactions.as_ref().unwrap().origin.region, "cell");
    assert_eq!(read.dollars.as_ref().unwrap().origin.region, "");

    s.delete_document(doc).unwrap();
    assert!(s.documents().unwrap().is_empty() && s.is_healthy().unwrap());
}
