//! Stops a real process in the middle of a conversion, at many moments, and
//! checks that nothing is lost. This is the nearest thing to pulling the plug.

use osd_engine::synthetic::{Plan, generate};
use osd_storage::{BACKUPS, back_up, decrypt, encrypt, look, look_inside, restore, settle};
use osd_storage::{BatchKind, Db, FILE_NAME, Import, KEY_COPY, KEY_FILE, KeyFile, Secret, State};
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::tempdir;

const PASSWORD: &str = "four made up words";
const NAME: &[u8] = b"Synthetic 2024";

/// Does the work when the other test starts this file again. On its own it
/// has nothing to do.
#[test]
fn child() {
    let Some(dir) = std::env::var_os("OSD_CONVERT") else { return };
    let dir = Path::new(&dir);
    if let Some(zip) = std::env::var_os("OSD_RESTORE") {
        let key = match look(dir).unwrap() {
            State::Open => None,
            State::Locked(keys) => Some(keys.unlock(Secret::Password(PASSWORD)).unwrap()),
        };
        let backup = look_inside(Path::new(&zip)).unwrap();
        fs::write(dir.join("started"), "").unwrap();
        restore(dir, &Db::new(dir, key), &backup, None, "test", |_| true).unwrap();
        return;
    }
    match look(dir).unwrap() {
        State::Open => {
            let (keys, key, _) = KeyFile::create(PASSWORD).unwrap();
            fs::write(dir.join("started"), "").unwrap();
            encrypt(dir, &keys, &key, |_| true).unwrap();
        }
        State::Locked(keys) => {
            let key = keys.unlock(Secret::Password(PASSWORD)).unwrap();
            fs::write(dir.join("started"), "").unwrap();
            decrypt(dir, &key, |_| true).unwrap();
        }
    }
}

/// Starts the conversion and waits until it is really under way.
fn begin(dir: &Path, zip: Option<&Path>) -> Child {
    let mut command = Command::new(std::env::current_exe().unwrap());
    if let Some(zip) = zip {
        command.env("OSD_RESTORE", zip);
    }
    let child = command
        .args(["child", "--exact"])
        .env("OSD_CONVERT", dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !dir.join("started").exists() {
        assert!(start.elapsed() < Duration::from_secs(30), "the conversion never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    child
}

#[test]
fn killing_it_while_encrypting_loses_nothing() {
    cut_often(true);
}

#[test]
fn killing_it_while_decrypting_loses_nothing() {
    cut_often(false);
}

fn cut_often(encrypting: bool) {
    // A fixed 20 MB that does not shrink, as a stand-in for scans.
    let scan: Vec<u8> = (0..20_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let start = tempdir().unwrap();
    let mut store = Db::new(start.path(), None).open().unwrap();
    store.add(Import::new(BatchKind::Sample, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
    store.add_document("scan.bmp", &scan, "", "").unwrap();
    let counts = store.counts().unwrap();
    drop(store);

    let mut ends = [0; 2];
    let from = tempdir().unwrap();
    fs::copy(start.path().join(FILE_NAME), from.path().join(FILE_NAME)).unwrap();
    if !encrypting {
        let (keys, key, _) = KeyFile::create(PASSWORD).unwrap();
        encrypt(from.path(), &keys, &key, |_| true).unwrap();
    }
    let fresh = || {
        let dir = tempdir().unwrap();
        for f in fs::read_dir(from.path()).unwrap() {
            let f = f.unwrap();
            fs::copy(f.path(), dir.path().join(f.file_name())).unwrap();
        }
        dir
    };
    // How long it takes when nothing stops it.
    let dir = fresh();
    let mut whole = begin(dir.path(), None);
    let clock = Instant::now();
    assert!(whole.wait().unwrap().success());
    let time = clock.elapsed();

    const CUTS: u32 = 14;
    for cut in 0..CUTS {
        let dir = fresh();
        let mut child = begin(dir.path(), None);
        // More often near the end, where the files change places.
        let part = f64::from(cut) / f64::from(CUTS - 1);
        std::thread::sleep(time.mul_f64(part.sqrt()));
        let _ = child.kill();
        child.wait().unwrap();
        fs::remove_file(dir.path().join("started")).unwrap();

        let key = match look(dir.path()).unwrap() {
            State::Open => None,
            State::Locked(k) => Some(k.unlock(Secret::Password(PASSWORD)).unwrap()),
        };
        let db = Db::new(dir.path(), key);
        let store = db.open().unwrap();
        settle(dir.path(), &db, &store).unwrap();
        assert!(store.is_healthy().unwrap());
        assert_eq!(store.counts().unwrap(), counts);
        assert!(store.document_bytes(store.documents().unwrap()[0].id).unwrap() == scan);
        drop(store);

        let mut names: Vec<_> =
            fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        let locked = db.is_encrypted();
        let want: &[&str] = if locked { &[KEY_COPY, FILE_NAME, KEY_FILE] } else { &[FILE_NAME] };
        assert_eq!(names, want, "encrypting: {encrypting}, cut {cut}");
        if locked {
            for n in names {
                let bytes = fs::read(dir.path().join(n)).unwrap();
                assert!(!bytes.windows(NAME.len()).any(|w| w == NAME), "readable data was left");
            }
        }
        ends[usize::from(locked)] += 1;
    }
    println!("encrypting: {encrypting}, ended [plain, locked]: {ends:?}");
}

#[test]
fn killing_it_while_restoring_loses_nothing() {
    cut_restore(false);
}

#[test]
fn killing_it_while_restoring_locked_data_loses_nothing() {
    cut_restore(true);
}

/// Restores figures over a folder that only has a document. It must end up as
/// one or the other, never half of each.
fn cut_restore(locked: bool) {
    let scan: Vec<u8> = (0..10_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let full = tempdir().unwrap();
    let db = Db::new(full.path(), None);
    let mut store = db.open().unwrap();
    store.add(Import::new(BatchKind::Sample, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
    store.add_document("new.bmp", &scan, "", "").unwrap();
    let counts = store.counts().unwrap();
    drop(store);
    let zip = full.path().join("b.zip");
    back_up(full.path(), &db, &zip, None, "test", |_| true).unwrap();

    let old = tempdir().unwrap();
    Db::new(old.path(), None).open().unwrap().add_document("old.bmp", &scan, "", "").unwrap();
    if locked {
        let (keys, key, _) = KeyFile::create(PASSWORD).unwrap();
        encrypt(old.path(), &keys, &key, |_| true).unwrap();
    }
    let fresh = || {
        let dir = tempdir().unwrap();
        for f in fs::read_dir(old.path()).unwrap() {
            let f = f.unwrap();
            fs::copy(f.path(), dir.path().join(f.file_name())).unwrap();
        }
        dir
    };
    let dir = fresh();
    let mut whole = begin(dir.path(), Some(&zip));
    let clock = Instant::now();
    assert!(whole.wait().unwrap().success());
    let time = clock.elapsed();

    const CUTS: u32 = 14;
    let mut ends = [0; 2];
    for cut in 0..CUTS {
        let dir = fresh();
        let mut child = begin(dir.path(), Some(&zip));
        let part = f64::from(cut) / f64::from(CUTS - 1);
        std::thread::sleep(time.mul_f64(part.sqrt()));
        let _ = child.kill();
        child.wait().unwrap();
        fs::remove_file(dir.path().join("started")).unwrap();

        let key = match look(dir.path()).unwrap() {
            State::Open => None,
            State::Locked(k) => Some(k.unlock(Secret::Password(PASSWORD)).unwrap()),
        };
        assert_eq!(key.is_some(), locked, "cut {cut}");
        let db = Db::new(dir.path(), key);
        let store = db.open().unwrap();
        settle(dir.path(), &db, &store).unwrap();
        assert!(store.is_healthy().unwrap());
        let document = &store.documents().unwrap()[0];
        let new = document.name == "new.bmp";
        assert_eq!(store.counts().unwrap() == counts, new, "cut {cut}");
        assert!(store.document_bytes(document.id).unwrap() == scan);
        drop(store);

        let mut names: Vec<_> =
            fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.retain(|n| n != BACKUPS);
        names.sort();
        let want: &[&str] = if locked { &[KEY_COPY, FILE_NAME, KEY_FILE] } else { &[FILE_NAME] };
        assert_eq!(names, want, "cut {cut}");
        if locked {
            for n in names {
                let bytes = fs::read(dir.path().join(n)).unwrap();
                assert!(!bytes.windows(NAME.len()).any(|w| w == NAME), "readable data was left");
            }
        }
        ends[usize::from(new)] += 1;
    }
    println!("locked: {locked}, ended [old, new]: {ends:?}");
}
