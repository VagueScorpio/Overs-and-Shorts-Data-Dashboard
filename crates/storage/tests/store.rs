use osd_engine::synthetic::{Plan, generate};
use osd_engine::{Cents, Dataset, Summary};
use osd_storage::{BatchKind, DataKey, FILE_NAME, StorageError, Store};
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
    Store::open(&path, None).unwrap().add(BatchKind::Sample, &data, |_| true).unwrap();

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
    let batch = store.add(BatchKind::Sample, &sample(), |_| true).unwrap();
    assert_eq!(store.batches(BatchKind::Sample).unwrap(), [batch]);
    assert!(store.roll_back(batch).unwrap());
    assert_eq!(store.counts().unwrap(), Default::default());
    assert!(!store.roll_back(batch).unwrap(), "a second try finds nothing");
    store.add(BatchKind::Sample, &sample(), |_| true).unwrap();
    assert!(store.is_healthy().unwrap());
}

#[test]
fn failed_imports_change_nothing() {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let data = sample();
    assert!(matches!(store.add(BatchKind::Import, &data, |p| p < 0.5), Err(StorageError::Cancelled)));
    assert!(matches!(store.add(BatchKind::Import, &data, |p| p < 1.0), Err(StorageError::Cancelled)));
    assert_eq!(store.counts().unwrap(), Default::default());

    store.add(BatchKind::Import, &data, |_| true).unwrap();
    let before = store.counts().unwrap();
    assert!(matches!(store.add(BatchKind::Import, &data, |_| true), Err(StorageError::AlreadyImported(_))));
    // The same figures in a file with different bytes, and names typed differently.
    let mut again = data.clone();
    again.files[0].bytes.push(0);
    for e in &mut again.entries {
        e.attendant = format!("  {} ", e.attendant.to_uppercase());
    }
    assert!(matches!(store.add(BatchKind::Import, &again, |_| true), Err(StorageError::DuplicateDay { .. })));
    again.entries.clear();
    assert!(matches!(store.add(BatchKind::Import, &again, |_| true), Err(StorageError::DuplicateReceipts { .. })));
    again.files.clear();
    assert!(matches!(store.add(BatchKind::Import, &again, |_| true), Err(StorageError::MissingSource)));
    assert_eq!(store.counts().unwrap(), before);
}

#[test]
fn encrypted_file_shows_nothing_readable() {
    let data = sample();
    let name = data.entries[0].attendant.clone();
    let key = DataKey(std::array::from_fn(|i| i as u8 ^ 0xA5));

    let plain = tempdir().unwrap();
    Store::open(&plain.path().join(FILE_NAME), None).unwrap().add(BatchKind::Sample, &data, |_| true).unwrap();
    assert!(on_disk(plain.path(), b"SQLite format 3"), "the check can see plain data");
    assert!(on_disk(plain.path(), name.as_bytes()), "the check can see plain data");

    let locked = tempdir().unwrap();
    let path = locked.path().join(FILE_NAME);
    let mut store = Store::open(&path, Some(&key)).unwrap();
    // Look while the import is still being written too, when a journal exists.
    store
        .add(BatchKind::Sample, &data, |_| {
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

    assert!(matches!(Store::open(&dir.path().join("no/such/folder.db"), None), Err(StorageError::Database(_))));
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
        store.add(BatchKind::Sample, &data, |_| true).unwrap();
        let start = Instant::now();
        let rows = store.entries().unwrap();
        let loaded = start.elapsed();
        let start = Instant::now();
        let shorts =
            Summary::of(rows.iter().filter(|r| r.site == rows[0].site && r.amount < Cents(-500)).map(|r| r.amount));
        let filtered = start.elapsed();
        println!("encrypted {}: {} rows loaded in {loaded:?}, filtered in {filtered:?}", key.is_some(), rows.len());
        assert!(shorts.errors() > 0);
        assert!(filtered < Duration::from_secs(1));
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
                    Store::open(&path, key.as_ref()).unwrap().add(BatchKind::Sample, data, |_| true).unwrap();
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
    let batch = job.add(BatchKind::Sample, &data, |_| true).unwrap();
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
        .add(BatchKind::Import, &data, |p| {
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
