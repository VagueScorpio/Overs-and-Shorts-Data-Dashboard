//! A full backup is one zip: the database with everything in it, a list of
//! what is inside and, if it is locked, its key file.
//!
//! A backup of encrypted data stays encrypted and opens with the password from
//! when it was made. Restoring uses the same careful swap as encryption.

use crate::vault::{PART, Point, compare, copy, raw, remove, rename, replace, wipe};
use crate::{Counts, DataKey, Db, FILE_NAME, KEY_FILE, KeyFile, MIGRATIONS, Result, Secret, StorageError, Store};
use chrono::{DateTime, Local};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Where backups made by the app itself go, inside the data folder.
pub const BACKUPS: &str = "backups";
const LIST: &str = "backup.json";
const READ_ME: &str = "READ ME.txt";
/// A list or key file is far smaller. A changed zip must not fill the memory.
const MOST_SMALL: u64 = 1 << 20;

/// What the list inside a backup says.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct List {
    format: u32,
    app: String,
    made: String,
    size: u64,
    sha256: String,
    /// Left out of a locked backup, because anyone can read this list.
    counts: Option<Counts>,
}

/// A backup that has been looked at but not restored.
#[derive(Clone, Debug)]
pub struct Backup {
    pub path: PathBuf,
    /// The version of the app that made it.
    pub app: String,
    /// The PC's own date and time then, such as `2024-03-01 14:05`.
    pub made: String,
    pub counts: Option<Counts>,
    keys: Option<Box<KeyFile>>,
    size: u64,
    sha256: String,
}

type Zip = ZipArchive<BufReader<File>>;

fn broken(_: impl std::fmt::Display) -> StorageError {
    StorageError::NotABackup
}

fn zipped(e: zip::result::ZipError) -> StorageError {
    match e {
        zip::result::ZipError::Io(e) => StorageError::File(e),
        e => StorageError::File(io::Error::other(e)),
    }
}

fn part_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

/// Copies and takes the hash on the way.
fn pour(from: &mut impl Read, to: &mut impl Write, size: u64, go: impl Fn(f32) -> bool) -> Result<(u64, String)> {
    let (mut hash, mut done) = (Sha256::new(), 0u64);
    let mut some = vec![0u8; 1 << 20];
    loop {
        if !go((done as f32 / size.max(1) as f32).min(1.0)) {
            return Err(StorageError::Cancelled);
        }
        let n = from.read(&mut some)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        // More than the list says is not a backup of ours.
        if done > size {
            return Err(StorageError::NotABackup);
        }
        hash.update(&some[..n]);
        to.write_all(&some[..n])?;
    }
    Ok((done, hash.finalize().iter().map(|b| format!("{b:02x}")).collect()))
}

/// Part of a longer piece of work.
fn span<P: Fn(f32) -> bool + Clone + Send + 'static>(
    p: &P,
    from: f32,
    to: f32,
) -> impl Fn(f32) -> bool + Clone + Send + 'static + use<P> {
    let p = p.clone();
    move |f| p(from + (to - from) * f)
}

/// Puts a database file into a zip, then reads the zip back to be sure.
fn pack(
    db: &Path,
    keys: Option<&KeyFile>,
    counts: Counts,
    to: &Path,
    app: &str,
    go: impl Fn(f32) -> bool + Clone + Send + 'static,
) -> Result<()> {
    let part = part_of(to);
    let write = || -> Result<()> {
        let mut out = ZipWriter::new(BufWriter::new(File::create(&part)?));
        let small = SimpleFileOptions::default();
        // Locked data looks random, so it cannot be made smaller.
        let how = if keys.is_some() { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        out.start_file(FILE_NAME, small.compression_method(how).large_file(true)).map_err(zipped)?;
        let mut file = File::open(db)?;
        let (size, sha256) = pour(&mut file, &mut out, fs::metadata(db)?.len(), span(&go, 0.0, 0.7))?;
        let mut put = |name: &str, bytes: &[u8]| -> Result<()> {
            out.start_file(name, small).map_err(zipped)?;
            Ok(out.write_all(bytes)?)
        };
        if let Some(keys) = keys {
            put(KEY_FILE, &serde_json::to_vec_pretty(keys).map_err(|_| StorageError::CannotLock)?)?;
        }
        let made = Local::now().format("%Y-%m-%d %H:%M").to_string();
        let counts = keys.is_none().then_some(counts);
        let list = List { format: 1, app: app.to_owned(), made, size, sha256, counts };
        put(LIST, &serde_json::to_vec_pretty(&list).map_err(io::Error::other)?)?;
        let lock = if keys.is_some() {
            "It is locked. You need the password from when it was made."
        } else {
            "It is NOT locked. Anyone who has this file can read everything in it."
        };
        let words = format!(
            "This is a full backup from the Overs and Shorts Data Dashboard.\r\n\r\n{lock}\r\n\r\nTo use it, open the app, go to Settings and choose \"Restore a backup\".\r\n"
        );
        put(READ_ME, words.as_bytes())?;
        let file = out.finish().map_err(zipped)?.into_inner().map_err(|e| StorageError::File(e.into_error()))?;
        file.sync_all()?;
        drop(file);
        // Reading it back is the only proof that it can be read.
        let made = look_inside(&part)?;
        unpack(&made, &mut io::sink(), span(&go, 0.7, 1.0))?;
        rename(&part, to)
    };
    write().inspect_err(|_| {
        let _ = remove(&part);
    })
}

/// Saves everything to one zip. With a password the zip gets a lock of its
/// own. Without one, a backup of encrypted data keeps the lock it has.
pub fn back_up(
    dir: &Path,
    db: &Db,
    to: &Path,
    password: Option<&str>,
    app: &str,
    go: impl Fn(f32) -> bool + Clone + Send + 'static,
) -> Result<()> {
    let counts = db.open()?.counts()?;
    // Holds writers off while the file is read.
    let hold = raw(&db.path, db.key.as_ref())?;
    hold.execute_batch("BEGIN; SELECT count(*) FROM sqlite_schema;")?;
    let Some(password) = password.filter(|_| !db.is_encrypted()) else {
        let keys = if db.is_encrypted() { Some(KeyFile::read(dir)?) } else { None };
        return pack(&db.path, keys.as_ref(), counts, to, app, go);
    };
    let (keys, key, _) = KeyFile::create(password)?;
    let part = dir.join(PART);
    let made = copy(&db.path, None, &part, Some(&key), span(&go, 0.0, 0.5))
        .and_then(|()| compare(&db.path, None, &part, Some(&key), span(&go, 0.0, 0.5)))
        .and_then(|()| pack(&part, Some(&keys), counts, to, app, span(&go, 0.5, 1.0)));
    let wiped = wipe(&part);
    made.and(wiped)
}

fn small(zip: &mut Zip, name: &str) -> Result<Option<Vec<u8>>> {
    let file = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(broken(e)),
    };
    let mut bytes = Vec::new();
    file.take(MOST_SMALL + 1).read_to_end(&mut bytes).map_err(broken)?;
    if bytes.len() as u64 > MOST_SMALL { Err(StorageError::NotABackup) } else { Ok(Some(bytes)) }
}

/// Reads what a backup says about itself. Changes nothing.
pub fn look_inside(path: &Path) -> Result<Backup> {
    let mut zip = Zip::new(BufReader::new(File::open(path)?)).map_err(broken)?;
    let list = small(&mut zip, LIST)?.ok_or(StorageError::NotABackup)?;
    let list: List = serde_json::from_slice(&list).map_err(broken)?;
    if list.format != 1 {
        return Err(StorageError::NewerBackup);
    }
    let keys = match small(&mut zip, KEY_FILE)? {
        Some(k) => Some(serde_json::from_slice(&k).map_err(|_| StorageError::NotABackup)?),
        None => None,
    };
    let List { app, made, counts, size, sha256, .. } = list;
    Ok(Backup { path: path.to_owned(), app, made, counts, keys, size, sha256 })
}

/// Only the entry with the known name is read, and it goes only where `to`
/// says, so no path in the zip matters.
fn unpack(from: &Backup, to: &mut impl Write, go: impl Fn(f32) -> bool) -> Result<()> {
    let mut zip = Zip::new(BufReader::new(File::open(&from.path)?)).map_err(broken)?;
    let mut file = zip.by_name(FILE_NAME).map_err(broken)?;
    let mut checked = Checked { from: &mut file, broken: false };
    let poured = pour(&mut checked, to, from.size, go);
    let bad = checked.broken;
    match poured {
        Err(StorageError::File(_)) if bad => Err(StorageError::BackupDamaged),
        Err(e) => Err(e),
        Ok(found) if found == (from.size, from.sha256.clone()) => Ok(()),
        Ok(_) => Err(StorageError::BackupDamaged),
    }
}

/// Tells a zip that cannot be read from a disk that cannot be written.
struct Checked<'a, R> {
    from: &'a mut R,
    broken: bool,
}

impl<R: Read> Read for Checked<'_, R> {
    fn read(&mut self, some: &mut [u8]) -> io::Result<usize> {
        self.from.read(some).inspect_err(|_| self.broken = true)
    }
}

impl Backup {
    pub fn is_locked(&self) -> bool {
        self.keys.is_some()
    }

    /// Slow on purpose, like every use of a password.
    pub fn unlock(&self, secret: Secret<'_>) -> Result<Option<DataKey>> {
        self.keys.as_ref().map(|k| k.unlock(secret)).transpose()
    }
}

/// The tables and rules every database of ours has, in this version.
fn shape(db: &Connection) -> Result<Vec<(String, String, Option<String>)>> {
    let mut q = db.prepare(
        "SELECT type, name, sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name",
    )?;
    Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
}

fn has_anything(db: &Db) -> Result<bool> {
    let store = db.open()?;
    let counts = store.counts()?;
    let kept =
        |table: &str| -> Result<bool> { Ok(store.db.prepare(&format!("SELECT 1 FROM {table} LIMIT 1"))?.exists([])?) };
    Ok(counts != Counts::default() || kept("batch")? || kept("document")? || kept("profile")? || kept("saved_view")?)
}

/// Replaces everything with what is in the backup. `key` opens the backup.
/// The data in use is backed up first, and that file is returned. The result
/// is locked exactly if the data in use is, with the same password.
pub fn restore(
    dir: &Path,
    db: &Db,
    from: &Backup,
    key: Option<&DataKey>,
    app: &str,
    go: impl Fn(f32) -> bool + Clone + Send + 'static,
) -> Result<Option<PathBuf>> {
    restore_until(dir, db, from, key, app, go, Point::End)
}

fn restore_until(
    dir: &Path,
    db: &Db,
    from: &Backup,
    key: Option<&DataKey>,
    app: &str,
    go: impl Fn(f32) -> bool + Clone + Send + 'static,
    stop: Point,
) -> Result<Option<PathBuf>> {
    let part = dir.join(PART);
    let work = || -> Result<Option<PathBuf>> {
        let mut file = File::create(&part)?;
        unpack(from, &mut file, span(&go, 0.0, 0.2))?;
        file.sync_all()?;
        drop(file);
        // Opening it also brings a backup from an older app up to date.
        let store = Store::open(&part, key)?;
        let same = shape(&store.db)? == shape(&fresh()?)?;
        if !same || !store.is_healthy()? {
            return Err(StorageError::BackupDamaged);
        }
        drop(store);
        let mut kept = None;
        let last = || -> Result<()> {
            if has_anything(db)? {
                let folder = dir.join(BACKUPS);
                fs::create_dir_all(&folder)?;
                let to = free_name(&folder, &format!("Before restore {}", Local::now().format("%Y-%m-%d %H%M")));
                back_up(dir, db, &to, None, app, span(&go, 0.7, 1.0))?;
                kept = Some(to);
            }
            if go(1.0) { Ok(()) } else { Err(StorageError::Cancelled) }
        };
        replace(dir, &part, key, db.key.as_ref(), span(&go, 0.2, 0.7), last, stop)?;
        Ok(kept)
    };
    let done = work();
    let wiped = tidy(dir);
    let kept = done?;
    wiped?;
    Ok(kept)
}

/// An empty database, to compare with.
fn fresh() -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    for step in MIGRATIONS {
        db.execute_batch(step)?;
    }
    Ok(db)
}

fn free_name(folder: &Path, name: &str) -> PathBuf {
    let numbered = (2..).map(|n| folder.join(format!("{name} ({n}).zip")));
    let mut all = std::iter::once(folder.join(format!("{name}.zip"))).chain(numbered);
    all.find(|p| !p.exists()).unwrap_or_else(|| folder.join(name))
}

/// Removes what a backup or restore that was cut short left behind.
pub(crate) fn tidy(dir: &Path) -> Result<()> {
    for name in [PART.to_owned(), format!("{PART}-journal")] {
        let left = dir.join(name);
        if left.exists() {
            wipe(&left)?;
        }
    }
    let Ok(all) = fs::read_dir(dir.join(BACKUPS)) else { return Ok(()) };
    for f in all.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "part")) {
        wipe(&f)?;
    }
    Ok(())
}

/// Locks every readable backup in the data folder with the key in use.
pub(crate) fn lock_all(dir: &Path, keys: &KeyFile, key: &DataKey) -> Result<()> {
    let Ok(all) = fs::read_dir(dir.join(BACKUPS)) else { return Ok(()) };
    let mut left = None;
    for path in all.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "zip")) {
        let Ok(backup) = look_inside(&path) else { continue };
        if !backup.is_locked() && lock_one(dir, &backup, keys, key).is_err() {
            left = Some(path);
        }
    }
    left.map_or(Ok(()), |p| Err(StorageError::BackupReadable(p)))
}

fn lock_one(dir: &Path, backup: &Backup, keys: &KeyFile, key: &DataKey) -> Result<()> {
    let (plain, locked) = (dir.join(PART), backup.path.with_extension("part"));
    let work = || -> Result<()> {
        let mut file = File::create(&plain)?;
        unpack(backup, &mut file, |_| true)?;
        drop(file);
        let store = Store::open(&plain, None)?;
        let counts = store.counts()?;
        drop(store);
        copy(&plain, None, &locked, Some(key), |_| true)?;
        compare(&plain, None, &locked, Some(key), |_| true)?;
        let made = backup.path.with_extension("locked.zip");
        pack(&locked, Some(keys), counts, &made, &backup.app, |_| true)?;
        // Only now is the readable one written over.
        wipe(&backup.path)?;
        rename(&made, &backup.path)
    };
    let done = work();
    if locked.exists() {
        wipe(&locked)?;
    }
    tidy(dir)?;
    done
}

/// For a file name, such as `2024-03-01`.
pub fn today() -> String {
    let now: DateTime<Local> = Local::now();
    now.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BatchKind, Import, State, encrypt, look, settle};
    use osd_engine::synthetic::{Plan, generate};
    use std::sync::OnceLock;
    use tempfile::{TempDir, tempdir};

    const WORDS: &str = "four made up words";
    const FILE: &[u8] = b"a made-up attached file with some text in it";
    const APP: &str = "test";

    fn keys() -> &'static (KeyFile, DataKey) {
        static KEYS: OnceLock<(KeyFile, DataKey)> = OnceLock::new();
        KEYS.get_or_init(|| {
            let (file, key, _) = KeyFile::create(WORDS).unwrap();
            (file, key)
        })
    }

    /// A folder with figures in it, or with only a setting.
    fn folder(full: bool, locked: bool) -> (TempDir, Db) {
        let dir = tempdir().unwrap();
        let mut s = Db::new(dir.path(), None).open().unwrap();
        if full {
            s.add(Import::new(BatchKind::Sample, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
        }
        s.add_document("letter.txt", if full { FILE } else { b"another" }, "text", "").unwrap();
        drop(s);
        if locked {
            encrypt(dir.path(), &keys().0, &keys().1, |_| true).unwrap();
        }
        let db = Db::new(dir.path(), locked.then(|| keys().1.clone()));
        (dir, db)
    }

    fn document(db: &Db) -> Vec<u8> {
        let s = db.open().unwrap();
        assert!(s.is_healthy().unwrap());
        s.document_bytes(s.documents().unwrap()[0].id).unwrap()
    }

    fn holds(path: &Path, what: &[u8]) -> bool {
        fs::read(path).unwrap().windows(what.len()).any(|w| w == what)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<_> =
            fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn everything_comes_back_locked_or_not() {
        let out = tempdir().unwrap();
        for (from_locked, own_password, to_locked) in [
            (false, false, false),
            (false, false, true),
            (false, true, false),
            (true, false, false),
            (true, false, true),
        ] {
            let case = format!("{from_locked} {own_password} {to_locked}");
            let (dir, db) = folder(true, from_locked);
            let counts = db.open().unwrap().counts().unwrap();
            let zip = out.path().join("b.zip");
            let own = own_password.then_some("the backup's own one");
            back_up(dir.path(), &db, &zip, own, APP, |_| true).unwrap();
            assert_eq!(names(out.path()), ["b.zip"]);

            let b = look_inside(&zip).unwrap();
            assert_eq!(b.is_locked(), from_locked || own_password, "{case}");
            assert_eq!(b.counts, (!b.is_locked()).then_some(counts), "{case}");
            let readable = [b"SQLite format 3".as_slice(), b"Synthetic", FILE].iter().any(|w| holds(&zip, w));
            assert!(!(b.is_locked() && readable), "{case}");
            let key = b.unlock(Secret::Password(own.unwrap_or(WORDS))).unwrap();
            if b.is_locked() {
                assert!(matches!(b.unlock(Secret::Password("wrong")), Err(StorageError::WrongPassword)));
            }

            let (to, now) = folder(false, to_locked);
            let kept = restore(to.path(), &now, &b, key.as_ref(), APP, |_| true).unwrap().unwrap();
            assert_eq!(now.open().unwrap().counts().unwrap(), counts, "{case}");
            assert_eq!(document(&now), FILE, "{case}");
            assert_eq!(matches!(look(to.path()).unwrap(), State::Locked(_)), to_locked, "{case}");
            let want = if to_locked { 4 } else { 2 };
            assert_eq!(names(to.path()).len(), want, "{case}: {:?}", names(to.path()));

            // The backup made on the way brings the first data back.
            let first = look_inside(&kept).unwrap();
            assert_eq!(first.is_locked(), to_locked);
            let key = first.unlock(Secret::Password(WORDS)).unwrap();
            restore(to.path(), &now, &first, key.as_ref(), APP, |_| true).unwrap();
            assert_eq!(document(&now), b"another", "{case}");
        }
    }

    #[test]
    fn a_cut_during_restore_loses_nothing() {
        let (dir, db) = folder(true, false);
        let zip = dir.path().join("b.zip");
        back_up(dir.path(), &db, &zip, None, APP, |_| true).unwrap();
        let b = look_inside(&zip).unwrap();
        for locked in [false, true] {
            for (stop, new) in [(Point::Copied, false), (Point::OldMoved, false), (Point::NewMoved, true)] {
                let (to, now) = folder(false, locked);
                restore_until(to.path(), &now, &b, None, APP, |_| true, stop).unwrap();
                fs::write(to.path().join(PART), "left over").unwrap();
                fs::write(to.path().join(BACKUPS).join("x.zip.part"), "left over").unwrap();
                look(to.path()).unwrap();
                let store = now.open().unwrap();
                settle(to.path(), &now, &store).unwrap();
                drop(store);
                assert_eq!(document(&now) == FILE, new, "{locked} {stop:?}");
                assert_eq!(names(to.path()).len(), if locked { 4 } else { 2 }, "{locked} {stop:?}");
                assert_eq!(names(&to.path().join(BACKUPS)).len(), 1);
            }
        }
    }

    #[test]
    fn stopping_or_a_bad_file_changes_nothing() {
        let (dir, db) = folder(true, false);
        let zip = dir.path().join("b.zip");
        for after in [0.0, 0.3, 0.8] {
            let stopped = back_up(dir.path(), &db, &zip, Some(WORDS), APP, move |f| f < after);
            assert!(matches!(stopped, Err(StorageError::Cancelled)), "{after}");
            assert_eq!(names(dir.path()), [FILE_NAME], "{after}");
        }
        back_up(dir.path(), &db, &zip, None, APP, |_| true).unwrap();
        let b = look_inside(&zip).unwrap();
        let (to, now) = folder(false, false);
        let before = fs::read(to.path().join(FILE_NAME)).unwrap();
        let same = |what: &str| {
            assert_eq!(fs::read(to.path().join(FILE_NAME)).unwrap(), before, "{what}");
            assert!(names(to.path()).iter().all(|n| n == FILE_NAME || n == BACKUPS), "{what}");
        };
        for after in [0.0, 0.1, 0.4, 0.9, 1.0] {
            let stopped = restore(to.path(), &now, &b, None, APP, move |f| f < after);
            assert!(matches!(stopped, Err(StorageError::Cancelled)), "{after}: {stopped:?}");
            same("stopped");
        }
        // One changed byte in the middle of the database.
        let mut bytes = fs::read(&zip).unwrap();
        let middle = bytes.len() / 3;
        bytes[middle] ^= 0x55;
        let bad = dir.path().join("bad.zip");
        fs::write(&bad, &bytes).unwrap();
        let bad = look_inside(&bad).unwrap();
        assert!(matches!(restore(to.path(), &now, &bad, None, APP, |_| true), Err(StorageError::BackupDamaged)));
        same("damaged");
        fs::write(dir.path().join("half.zip"), &bytes[..bytes.len() / 2]).unwrap();
        fs::write(dir.path().join("text.zip"), "not a zip").unwrap();
        for name in ["half.zip", "text.zip"] {
            assert!(matches!(look_inside(&dir.path().join(name)), Err(StorageError::NotABackup)), "{name}");
        }
    }

    /// A zip can be made by anyone, so a good hash is not enough.
    #[test]
    fn a_database_that_is_not_ours_is_refused() {
        let (dir, db) = folder(true, false);
        raw(&db.path, None)
            .unwrap()
            .execute_batch("CREATE TRIGGER sly AFTER INSERT ON note BEGIN DELETE FROM entry; END;")
            .unwrap();
        let zip = dir.path().join("b.zip");
        back_up(dir.path(), &db, &zip, None, APP, |_| true).unwrap();
        let (to, now) = folder(false, false);
        let done = restore(to.path(), &now, &look_inside(&zip).unwrap(), None, APP, |_| true);
        assert!(matches!(done, Err(StorageError::BackupDamaged)), "{done:?}");
        assert_eq!(document(&now), b"another");
    }

    #[test]
    fn turning_encryption_on_locks_older_backups() {
        let (dir, db) = folder(true, false);
        let zip = dir.path().join(BACKUPS).join("old.zip");
        fs::create_dir(dir.path().join(BACKUPS)).unwrap();
        back_up(dir.path(), &db, &zip, None, APP, |_| true).unwrap();
        fs::write(dir.path().join(BACKUPS).join("mine.zip"), "someone's own file").unwrap();
        encrypt(dir.path(), &keys().0, &keys().1, |_| true).unwrap();
        let b = look_inside(&zip).unwrap();
        assert!(b.is_locked() && b.counts.is_none());
        assert_eq!(names(&dir.path().join(BACKUPS)), ["mine.zip", "old.zip"]);
        let (to, now) = folder(false, false);
        restore(to.path(), &now, &b, Some(&keys().1), APP, |_| true).unwrap();
        assert_eq!(document(&now), FILE);
    }
}
