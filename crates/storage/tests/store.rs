use chrono::{Datelike, NaiveDate};
use osd_engine::model::SourceFile;
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{CellRef, Cents, Comment, CommentKind, Dataset, Entry, Filter, Period, SiteDay, Summary};
use osd_storage::{BatchKind, Change, DataKey, FILE_NAME, Import, NameAnswer, StorageError, Store};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn sample() -> Dataset {
    generate(Plan::SMALL, |_| true).unwrap()
}

/// True if any file in the folder holds these bytes.
fn on_disk(dir: &Path, needle: &[u8]) -> bool {
    fs::read_dir(dir).unwrap().any(|f| fs::read(f.unwrap().path()).unwrap().windows(needle.len()).any(|w| w == needle))
}

#[test]
fn saves_and_reloads_every_record() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let data = sample();
    Store::open(&path, None).unwrap().add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();

    let store = Store::open(&path, None).unwrap();
    let rows = store.entries().unwrap();
    assert_eq!(rows.len(), data.entries.len());
    assert_eq!(Summary::of(rows.iter().map(|r| r.amount)), Summary::of(data.entries.iter().map(|e| e.amount)));
    let mut want: Vec<_> =
        data.entries.iter().map(|e| (e.day, &e.site, &e.attendant, e.amount, &e.source.tab, &e.source.cell)).collect();
    let mut got: Vec<_> = rows.iter().map(|r| (r.day, &r.site, &r.attendant, r.amount, &r.tab, &r.cell)).collect();
    want.sort();
    got.sort();
    assert_eq!(got, want);
    let c = store.counts().unwrap();
    assert_eq!((c.sites, c.attendants, c.files), (2, 6, 1));
    assert_eq!((c.site_days, c.comments), (data.site_days.len() as i64, data.comments.len() as i64));
    assert!(store.is_healthy().unwrap());
}

#[test]
fn roll_back_leaves_nothing_behind() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let batch = store.add(Import::new(BatchKind::Sample, &sample()), |_| true).unwrap();
    assert_eq!(store.batches(BatchKind::Sample).unwrap(), [batch]);
    assert!(store.roll_back(batch).unwrap());
    assert_eq!(store.counts().unwrap(), Default::default());
    assert!(!store.roll_back(batch).unwrap(), "a second try finds nothing");
    store.add(Import::new(BatchKind::Sample, &sample()), |_| true).unwrap();
    assert!(store.is_healthy().unwrap());
}

#[test]
fn failed_imports_change_nothing() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let data = sample();
    assert!(matches!(store.add(Import::new(BatchKind::Import, &data), |p| p < 0.5), Err(StorageError::Cancelled)));
    assert!(matches!(store.add(Import::new(BatchKind::Import, &data), |p| p < 1.0), Err(StorageError::Cancelled)));
    assert_eq!(store.counts().unwrap(), Default::default());

    let try_it = |store: &mut Store, d: &Dataset| store.add(Import::new(BatchKind::Import, d), |_| true);
    let mut twice = data.clone();
    twice.files.push(twice.files[0].clone());
    assert!(matches!(try_it(&mut store, &twice), Err(StorageError::SameFileTwice(_))));
    // One attendant twice on a day, with the name typed differently.
    let mut twice = data.clone();
    let mut again = twice.entries[0].clone();
    again.attendant = format!("  {} ", again.attendant.to_uppercase());
    twice.entries.push(again);
    assert!(matches!(try_it(&mut store, &twice), Err(StorageError::DuplicateDay { .. })));
    let mut twice = data.clone();
    twice.site_days.push(twice.site_days[0].clone());
    assert!(matches!(try_it(&mut store, &twice), Err(StorageError::DuplicateReceipts { .. })));
    let mut lost = data.clone();
    lost.files.clear();
    assert!(matches!(try_it(&mut store, &lost), Err(StorageError::MissingSource)));
    assert_eq!(store.counts().unwrap(), Default::default());
}

#[test]
fn encrypted_file_shows_nothing_readable() {
    let data = sample();
    let name = data.entries[0].attendant.clone();
    let key = DataKey(std::array::from_fn(|i| i as u8 ^ 0xA5));

    let plain = tempdir().unwrap();
    Store::open(&plain.path().join(FILE_NAME), None)
        .unwrap()
        .add(Import::new(BatchKind::Sample, &data), |_| true)
        .unwrap();
    assert!(on_disk(plain.path(), b"SQLite format 3"), "the check can see plain data");
    assert!(on_disk(plain.path(), name.as_bytes()), "the check can see plain data");

    let locked = tempdir().unwrap();
    let path = locked.path().join(FILE_NAME);
    let mut store = Store::open(&path, Some(&key)).unwrap();
    // Look while the import is still being written too, when a journal exists.
    store
        .add(Import::new(BatchKind::Sample, &data), |_| {
            assert!(!on_disk(locked.path(), name.as_bytes()));
            true
        })
        .unwrap();
    drop(store);
    for needle in [b"SQLite format 3".as_slice(), name.as_bytes(), b"CREATE TABLE", b"[Content_Types]", &key.0] {
        assert!(!on_disk(locked.path(), needle), "found {:?}", String::from_utf8_lossy(needle));
    }

    assert_eq!(Store::open(&path, Some(&key)).unwrap().entries().unwrap().len(), data.entries.len());
    let before = fs::read(&path).unwrap();
    assert!(matches!(Store::open(&path, None), Err(StorageError::WrongKeyOrDamaged)));
    assert!(matches!(Store::open(&path, Some(&DataKey([1; 32]))), Err(StorageError::WrongKeyOrDamaged)));
    assert_eq!(fs::read(&path).unwrap(), before, "a wrong key changes nothing");
}

#[test]
fn unusable_files_give_clear_errors() {
    let dir = tempdir().unwrap();
    let junk = dir.path().join("junk.db");
    fs::write(&junk, "this is not a database, it is a shopping list. ".repeat(100)).unwrap();
    assert!(matches!(Store::open(&junk, None), Err(StorageError::WrongKeyOrDamaged)));

    let newer = dir.path().join("newer.db");
    drop(Store::open(&newer, None).unwrap());
    rusqlite::Connection::open(&newer).unwrap().pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(Store::open(&newer, None), Err(StorageError::TooNew { found: 999, .. })));

    assert!(matches!(Store::open(&dir.path().join("no/such/folder.db"), None), Err(StorageError::OutOfReach(_))));
}

#[test]
fn settings_are_remembered() {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    assert_eq!(store.setting("theme").unwrap(), None);
    store.set_setting("theme", "dark").unwrap();
    store.set_setting("theme", "light").unwrap();
    assert_eq!(store.setting("theme").unwrap().as_deref(), Some("light"));
}

/// The size in the "done means" list: 5 years, 50 attendants. Loading from
/// disk is timed for both plain and encrypted files.
#[test]
fn full_size_data_is_quick() {
    let data = generate(Plan::FULL, |_| true).unwrap();
    for key in [None, Some(DataKey([9; 32]))] {
        let dir = tempdir().unwrap();
        let mut store = Store::open(&dir.path().join(FILE_NAME), key.as_ref()).unwrap();
        store.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
        let start = Instant::now();
        let books = store.books().unwrap();
        let loaded = start.elapsed();
        // Everything a page needs, after a change to the filter.
        let filter = Filter { least: Some(Cents(100)), ..Filter::site(&books.records[0].site) };
        for filter in [Filter::default(), filter] {
            let start = Instant::now();
            let view = books.view(&[&filter]);
            let sum = books.summary(&view);
            let (people, sites) = (books.people(&view, &view), books.sites(&view));
            let days = books.periods(&view, Period::Day);
            books.streaks(&view);
            let filtered = start.elapsed();
            println!(
                "encrypted {}: {} rows loaded in {loaded:?}, filtered in {filtered:?}",
                key.is_some(),
                books.records.len()
            );
            assert!(filtered < Duration::from_secs(1));
            // Attendant, site and day totals all agree with the whole.
            for parts in [
                people.iter().map(|p| p.sum).collect::<Vec<_>>(),
                sites.iter().map(|s| s.sum).collect(),
                days.iter().map(|d| d.sum).collect(),
            ] {
                let whole = parts.into_iter().fold(Summary::default(), |mut a, p| {
                    a.merge(p);
                    a
                });
                assert!(whole == sum && sum.errors() > 0);
            }
        }
    }
}

/// The window and a background job each hold their own connection, so the
/// C library underneath must cope with several threads at once.
#[test]
fn many_threads_can_open_and_write() {
    let data = sample();
    std::thread::scope(|s| {
        for n in 0..8u8 {
            let data = &data;
            s.spawn(move || {
                for round in 0..6 {
                    let key = (n % 2 == 0).then_some(DataKey([n + 1; 32]));
                    let dir = tempdir().unwrap();
                    let path = dir.path().join(FILE_NAME);
                    let reader = Store::open(&path, key.as_ref()).unwrap();
                    Store::open(&path, key.as_ref())
                        .unwrap()
                        .add(Import::new(BatchKind::Sample, data), |_| true)
                        .unwrap();
                    assert_eq!(reader.entries().unwrap().len(), data.entries.len(), "thread {n} round {round}");
                    assert!(reader.is_healthy().unwrap());
                }
            });
        }
    });
}

/// "Removed" has to mean gone from the file, not just from the screen.
#[test]
fn removed_data_cannot_be_read_from_the_file() {
    let data = sample();
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    // The window keeps its own connection open while a job removes data.
    let window = Store::open(&path, None).unwrap();
    let empty = fs::metadata(&path).unwrap().len();
    let mut job = Store::open(&path, None).unwrap();
    let batch = job.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
    let words =
        [data.entries[0].attendant.as_str(), &data.comments[0].author, &data.comments[0].text, &data.files[0].name];
    for w in words {
        assert!(on_disk(dir.path(), w.as_bytes()), "the check can see {w} before removal");
    }
    job.roll_back(batch).unwrap();
    for w in words {
        assert!(!on_disk(dir.path(), w.as_bytes()), "{w} is still in the file");
    }
    assert!(fs::metadata(&path).unwrap().len() <= empty, "the space was given back");
    assert_eq!(window.counts().unwrap(), Default::default());
}

/// Copies the files at the worst moment, as if the power went out there, then
/// opens the copy.
#[test]
fn power_loss_mid_save_loses_nothing_already_saved() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    store.set_setting("theme", "dark").unwrap();
    let before = fs::metadata(dir.path().join(FILE_NAME)).unwrap().len();
    let crashed = tempdir().unwrap();
    let mut half_written = false;
    let data = generate(Plan::FULL, |_| true).unwrap();
    store
        .add(Import::new(BatchKind::Import, &data), |p| {
            if p > 0.9 && p < 1.0 && !half_written {
                for f in fs::read_dir(dir.path()).unwrap() {
                    let f = f.unwrap();
                    fs::copy(f.path(), crashed.path().join(f.file_name())).unwrap();
                }
                let journal = crashed.path().join(format!("{FILE_NAME}-journal"));
                half_written = journal.exists() && fs::metadata(crashed.path().join(FILE_NAME)).unwrap().len() > before;
            }
            true
        })
        .unwrap();
    assert!(half_written, "the copy must really be caught halfway");

    let recovered = Store::open(&crashed.path().join(FILE_NAME), None).unwrap();
    assert!(recovered.is_healthy().unwrap());
    assert_eq!(recovered.counts().unwrap(), Default::default());
    assert_eq!(recovered.setting("theme").unwrap().as_deref(), Some("dark"));
}

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 1, d).unwrap()
}

/// A small import: (name, day, cents) at one site, covering January 1 to 5.
fn figures(site: &str, rows: &[(&str, u32, i64)]) -> Dataset {
    let source = CellRef { file: 0, tab: "T".into(), cell: "B2".into() };
    let entry = |(name, d, c): &(&str, u32, i64)| Entry {
        site: site.into(),
        attendant: (*name).into(),
        day: day(*d),
        amount: Cents(*c),
        source: source.clone(),
    };
    Dataset {
        files: vec![SourceFile { name: "made up.xlsx".into(), bytes: format!("{site}{rows:?}").into_bytes() }],
        entries: rows.iter().map(entry).collect(),
        site_days: vec![SiteDay {
            site: site.into(),
            day: day(1),
            cash: Cents(100),
            card: Cents(rows.len() as i64),
            source: source.clone(),
            card_cells: "Y5-AD5".into(),
        }],
        comments: vec![Comment {
            site: site.into(),
            attendant: Some(rows[0].0.into()),
            day: day(rows[0].1),
            kind: CommentKind::Note,
            author: "Demo".into(),
            text: "Recounted".into(),
            source,
        }],
        covered: (1..=5).map(|d| (site.to_owned(), day(d))).collect(),
    }
}

fn seen(store: &Store) -> Vec<(String, u32, i64)> {
    let mut v: Vec<_> = store.entries().unwrap().into_iter().map(|e| (e.attendant, e.day.day(), e.amount.0)).collect();
    v.sort();
    v
}

fn put(store: &mut Store, d: &Dataset) -> i64 {
    store.add(Import::new(BatchKind::Import, d), |_| true).unwrap()
}

fn new_store() -> (tempfile::TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    (dir, store)
}

#[test]
fn newer_imports_cover_older_ones_until_taken_back() {
    let (_dir, mut store) = new_store();
    let one = put(&mut store, &figures("S", &[("Ann", 1, 100), ("Ann", 2, -200), ("Bo", 3, 300)]));
    let first = seen(&store);
    // Ann's 2nd is corrected, and Bo's figure is gone from the new file.
    let next = figures("S", &[("Ann", 1, 100), ("Ann", 2, -250)]);
    let changes = store.compare(&next, &[]).unwrap();
    assert_eq!((changes.added, changes.same), (0, 1));
    let change = |who: &str, d, old, new| Change {
        site: "S".into(),
        attendant: who.into(),
        day: day(d),
        old: Some(Cents(old)),
        new,
    };
    assert_eq!(changes.changed, [change("Ann", 2, -200, Some(Cents(-250)))]);
    assert_eq!(changes.missing, [change("Bo", 3, 300, None)]);
    assert_eq!((changes.receipts_changed, changes.comments_added, changes.comments_missing), (1, 0, 0));
    assert!(changes.touches_old());

    let two = put(&mut store, &next);
    assert_eq!(seen(&store), [("Ann".into(), 1, 100), ("Ann".into(), 2, -250)]);
    assert!(store.compare(&next, &[]).unwrap().is_empty(), "nothing left to import");
    assert_eq!(store.counts().unwrap().comments, 1, "the same comment shows once");
    let rows = store.imports().unwrap();
    assert_eq!((rows[0].id, rows[0].live, rows[1].entries, rows[1].live), (two, 2, 3, 0));

    // Taking back the older layer changes nothing in view.
    let three = put(&mut store, &figures("S", &[("Ann", 1, 999)]));
    store.roll_back(two).unwrap();
    assert_eq!(seen(&store), [("Ann".into(), 1, 999)]);
    store.roll_back(three).unwrap();
    assert_eq!(seen(&store), first, "the first import is back exactly as it was");
    store.roll_back(one).unwrap();
    assert_eq!(store.counts().unwrap(), Default::default());
    assert!(store.people().unwrap().is_empty());
    assert!(store.is_healthy().unwrap());
}

#[test]
fn missing_figures_can_be_kept() {
    let (_dir, mut store) = new_store();
    put(&mut store, &figures("S", &[("Ann", 1, 100), ("Bo", 3, 300)]));
    let next = figures("S", &[("Ann", 1, 150)]);
    let keep = Import { keep_missing: true, ..Import::new(BatchKind::Import, &next) };
    store.add(keep, |_| true).unwrap();
    assert_eq!(seen(&store), [("Ann".into(), 1, 150), ("Bo".into(), 3, 300)]);
    // Other sites are never touched.
    put(&mut store, &figures("Other", &[("Ann", 1, 7)]));
    assert_eq!(seen(&store).len(), 3);
}

#[test]
fn people_can_be_joined_and_parted() {
    let (_dir, mut store) = new_store();
    put(&mut store, &figures("S", &[("Jon Demo", 1, 100), ("John Demo", 2, 200), ("Cy", 1, -5), ("Zed", 1, 0)]));
    put(&mut store, &figures("Other", &[("John Demo", 1, 7)]));
    assert_eq!(store.counts().unwrap().attendants, 5, "one name at two sites is two people");
    let id = |store: &Store, site: &str, name: &str| {
        store.people().unwrap().into_iter().find(|p| p.site == site && p.name == name).unwrap().id
    };
    let (jon, john) = (id(&store, "S", "Jon Demo"), id(&store, "S", "John Demo"));
    let away = id(&store, "Other", "John Demo");
    store.join(jon, john).unwrap();
    store.join(john, away).unwrap(); // The pair moves together.
    assert_eq!(store.counts().unwrap().attendants, 3);
    assert_eq!(seen(&store).iter().filter(|(n, ..)| n == "John Demo").count(), 3);
    store.join(away, jon).unwrap(); // Already one person. No loops.
    let row = store.people().unwrap().into_iter().find(|p| p.id == jon).unwrap();
    assert_eq!(row.joined_to, Some(("John Demo".into(), "S".into())));

    let before = seen(&store);
    let cy = id(&store, "S", "Cy");
    assert!(matches!(store.join(cy, jon), Err(StorageError::DuplicateDay { .. })), "both have a figure on the 1st");
    assert_eq!(seen(&store), before);
    store.join(id(&store, "S", "Zed"), jon).unwrap(); // A zero is no error, so it cannot clash.

    store.part(john).unwrap();
    store.part(jon).unwrap();
    assert_eq!(store.counts().unwrap().attendants, 4);
    assert!(matches!(store.join(999, jon), Err(StorageError::NoSuchPerson)));
}

#[test]
fn answers_about_names_are_used_and_remembered() {
    let (_dir, mut store) = new_store();
    put(&mut store, &figures("S", &[("John Demo", 1, 100)]));
    let next = figures("S", &[("Jon Demo", 1, 100), ("Johnny Demo", 2, 50)]);
    let answer = |name: &str, same| NameAnswer { site: "s".into(), name: name.into(), other: "JOHN demo".into(), same };
    let answers = [answer("Jon Demo", true), answer("Johnny Demo", false)];
    let changes = store.compare(&next, &answers).unwrap();
    assert_eq!((changes.same, changes.added), (1, 1), "Jon is recognised as John: {changes:?}");
    store.add(Import { answers: &answers, ..Import::new(BatchKind::Import, &next) }, |_| true).unwrap();
    assert_eq!(seen(&store), [("John Demo".into(), 1, 100), ("Johnny Demo".into(), 2, 50)]);
    assert_eq!(store.known_different().unwrap().len(), 1);
}

#[test]
fn profiles_are_kept() {
    let (_dir, store) = new_store();
    store.save_profile(" Mine ", "{1}").unwrap();
    store.save_profile("Mine", "{2}").unwrap();
    store.save_profile("another", "{}").unwrap();
    let names = |s: &Store| s.profiles().unwrap().into_iter().map(|p| p.0 + &p.1).collect::<Vec<_>>();
    assert_eq!(names(&store), ["another{}", "Mine{2}"]);
    store.delete_profile("Mine").unwrap();
    assert_eq!(names(&store), ["another{}"]);
}

/// A database made by version 1.0 opens, keeps every row, and can be undone.
#[test]
fn version_1_files_are_upgraded() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/schema.sql")).unwrap();
    old.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO setting VALUES ('theme', 'dark');
         INSERT INTO batch VALUES (4, 'sample', '2026-12-22T12:00:00Z');
         INSERT INTO source_file VALUES (6, 4, 'old.xlsx', zeroblob(32), x'01');
         INSERT INTO site VALUES (2, 'Alder Demo', 'alder demo');
         INSERT INTO attendant VALUES (3, 2, 'Aster Testwell', 'aster testwell');
         INSERT INTO entry VALUES (9, 4, 3, '2025-01-01', -150, 6, 'A', 'B5');
         INSERT INTO site_day VALUES (1, 4, 2, '2025-01-01', 100, 200, 6, 'A', 'X5');
         INSERT INTO comment VALUES (1, 4, 2, 3, '2025-01-01', 'note', 'Demo', 'Hi', 6, 'A', 'B5');
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(old);
    let mut store = Store::open(&path, None).unwrap();
    assert!(store.is_healthy().unwrap());
    let c = store.counts().unwrap();
    assert_eq!((c.sites, c.attendants, c.entries, c.site_days, c.comments, c.files), (1, 1, 1, 1, 1, 1));
    let e = &store.entries().unwrap()[0];
    assert_eq!((e.amount, e.file.as_str(), e.cell.as_str()), (Cents(-150), "old.xlsx", "B5"));
    assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
    // A newer import covers it, and undo brings it back.
    let new = put(&mut store, &figures("Alder Demo", &[("Aster Testwell", 1, 5)]));
    assert_eq!(seen(&store), [("Aster Testwell".into(), 1, 5)]);
    store.roll_back(new).unwrap();
    assert_eq!(seen(&store), [("Aster Testwell".into(), 1, -150)]);
    store.roll_back(4).unwrap();
    assert_eq!(store.counts().unwrap(), Default::default());
}

#[test]
fn books_hold_receipts_comments_and_covered_days() {
    let (_dir, mut store) = new_store();
    put(&mut store, &figures("S", &[("Jon Demo", 1, 100), ("John Demo", 2, 200)]));
    let people = store.people().unwrap();
    let id = |name: &str| people.iter().find(|p| p.name == name).unwrap().id;
    let john = id("John Demo");
    store.join(id("Jon Demo"), john).unwrap();

    let b = store.books().unwrap();
    assert_eq!(b.records.iter().map(|r| (r.person, r.day)).collect::<Vec<_>>(), [(john, day(2)), (john, day(1))]);
    assert_eq!(b.records.iter().map(|r| r.comment.as_str()).collect::<Vec<_>>(), ["", "Recounted"]);
    let r = &b.receipts[0];
    assert_eq!((r.cash, r.card, r.cash_cell.as_str(), r.card_cells.as_str()), (Cents(100), Cents(2), "B2", "Y5-AD5"));
    let c = &b.remarks[0];
    assert_eq!((c.person, c.attendant.as_str(), c.text.as_str()), (Some(john), "John Demo", "Recounted"));
    assert_eq!(b.covered["S"].len(), 5);

    // A newer import with other figures takes over, comments included.
    let mut newer = figures("S", &[("John Demo", 3, -50)]);
    newer.comments.clear();
    let batch = put(&mut store, &newer);
    let b = store.books().unwrap();
    assert_eq!((b.records.len(), b.receipts.len(), b.remarks.len()), (1, 1, 0));
    assert!(b.records[0].comment.is_empty());
    store.roll_back(batch).unwrap();
    assert_eq!(store.books().unwrap().remarks.len(), 1);
}

#[test]
fn saved_views_are_kept() {
    let (_dir, store) = new_store();
    store.save_view(" Mine ", "{1}").unwrap();
    store.save_view("mine", "{2}").unwrap();
    store.save_view("Another", "{}").unwrap();
    let names = |s: &Store| s.saved_views().unwrap().into_iter().map(|p| p.0 + &p.1).collect::<Vec<_>>();
    assert_eq!(names(&store), ["Another{}", "mine{2}"]);
    store.delete_view("MINE").unwrap();
    assert_eq!(names(&store), ["Another{}"]);
}

#[test]
fn version_2_files_are_upgraded() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/schema.sql")).unwrap();
    old.execute_batch(include_str!("../src/version2.sql")).unwrap();
    old.execute_batch("INSERT INTO setting VALUES ('theme', 'dark'); PRAGMA user_version = 2;").unwrap();
    drop(old);
    let store = Store::open(&path, None).unwrap();
    assert!(store.is_healthy().unwrap() && store.saved_views().unwrap().is_empty());
    assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
}
