//! Optional encryption.
//!
//! The database is locked with a random data key. The key file beside it holds
//! that key twice: once locked with the password, once with the recovery key.
//! It is like a key safe on the wall with two doors. Changing the password
//! only changes one door, so the database itself stays as it is.
//!
//! Argon2id turns what was typed into a key, XChaCha20-Poly1305 locks the data
//! key, and SQLCipher locks the database. None of that is written here.

use crate::{DataKey, FILE_NAME, MIGRATIONS, Result, StorageError, Store};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

pub const KEY_FILE: &str = "over-short.key";
/// Without its key file the database is lost, so there are two.
pub const KEY_COPY: &str = "over-short-copy.key";
/// The converted database, while it is being made.
const NEW: &str = "over-short.new";
/// The database from before the conversion, until the new one has opened.
const OLD: &str = "over-short.old";
/// A database on its way into or out of a backup.
pub(crate) const PART: &str = "over-short.part";

pub const SHORTEST_PASSWORD: usize = 8;

/// Where a database is and how to open it.
#[derive(Clone)]
pub struct Db {
    pub(crate) path: PathBuf,
    pub(crate) key: Option<DataKey>,
}

impl Db {
    pub fn new(dir: &Path, key: Option<DataKey>) -> Db {
        Db { path: dir.join(FILE_NAME), key }
    }

    pub fn open(&self) -> Result<Store> {
        Store::open(&self.path, self.key.as_ref())
    }

    pub fn is_encrypted(&self) -> bool {
        self.key.is_some()
    }
}

/// What was typed to unlock the data.
#[derive(Clone, Copy)]
pub enum Secret<'a> {
    Password(&'a str),
    Recovery(&'a str),
}

impl Secret<'_> {
    /// Ties each locked copy of the key to its own door.
    fn label(self) -> &'static [u8] {
        match self {
            Secret::Password(_) => b"over-short key 1 password",
            Secret::Recovery(_) => b"over-short key 1 recovery",
        }
    }

    fn typed(self) -> Zeroizing<String> {
        Zeroizing::new(match self {
            Secret::Password(p) => p.to_owned(),
            Secret::Recovery(r) => tidy_recovery(r),
        })
    }
}

/// The data key, locked with one secret. The numbers are how much work
/// Argon2id does, kept so that they can be raised later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Slot {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    nonce: String,
    locked_key: String,
}

impl Slot {
    fn lock(key: &DataKey, secret: Secret<'_>) -> Result<Slot> {
        // The second of the two settings recommended in RFC 9106.
        let (memory_kib, passes, lanes) = (64 * 1024, 3, 4);
        let salt: [u8; 16] = random()?;
        let nonce: [u8; 24] = random()?;
        let own = stretch(secret, &salt, memory_kib, passes, lanes).ok_or(StorageError::CannotLock)?;
        let locked = XChaCha20Poly1305::new(&(*own).into())
            .encrypt(&XNonce::from(nonce), Payload { msg: &key.0, aad: secret.label() })
            .map_err(|_| StorageError::CannotLock)?;
        Ok(Slot { memory_kib, passes, lanes, salt: hex(&salt), nonce: hex(&nonce), locked_key: hex(&locked) })
    }

    fn unlock(&self, secret: Secret<'_>) -> Result<DataKey> {
        // A changed file must not make the app use all of the memory.
        if self.memory_kib > 1024 * 1024 || self.passes > 50 || self.lanes > 64 {
            return Err(StorageError::KeyFileDamaged);
        }
        let read = || Some((unhex(&self.salt)?, unhex(&self.nonce)?.try_into().ok()?, unhex(&self.locked_key)?));
        let (salt, nonce, locked): (_, [u8; 24], _) = read().ok_or(StorageError::KeyFileDamaged)?;
        let own =
            stretch(secret, &salt, self.memory_kib, self.passes, self.lanes).ok_or(StorageError::KeyFileDamaged)?;
        let open = XChaCha20Poly1305::new(&(*own).into())
            .decrypt(&XNonce::from(nonce), Payload { msg: &locked, aad: secret.label() })
            .map_err(|_| match secret {
                Secret::Password(_) => StorageError::WrongPassword,
                Secret::Recovery(_) => StorageError::WrongRecovery,
            })?;
        let open = Zeroizing::new(open);
        Ok(DataKey(open.as_slice().try_into().map_err(|_| StorageError::KeyFileDamaged)?))
    }
}

fn stretch(secret: Secret<'_>, salt: &[u8], memory: u32, passes: u32, lanes: u32) -> Option<Zeroizing<[u8; 32]>> {
    let work = Params::new(memory, passes, lanes, Some(32)).ok()?;
    let mut own = Zeroizing::new([0; 32]);
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, work);
    argon.hash_password_into(secret.typed().as_bytes(), salt, own.as_mut()).ok()?;
    Some(own)
}

/// Random bytes from Windows.
fn random<const N: usize>() -> Result<[u8; N]> {
    Generate::try_generate().map_err(|_| StorageError::CannotLock)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// No I, L, O or U, which are easy to mix up on paper.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 160 random bits as eight groups of four, such as `7K2M-...`.
fn new_recovery() -> Result<Zeroizing<String>> {
    let bytes = Zeroizing::new(random::<20>()?);
    let mut out = Zeroizing::new(String::with_capacity(39));
    for (i, five) in bytes.chunks(5).enumerate() {
        let bits = five.iter().fold(0u64, |all, b| all << 8 | u64::from(*b));
        for k in 0..8 {
            if k % 4 == 0 && i + k > 0 {
                out.push('-');
            }
            out.push(char::from(LETTERS[(bits >> (35 - 5 * k) & 31) as usize]));
        }
    }
    Ok(out)
}

/// Spaces, dashes and small letters do not matter, nor do mixed-up letters.
fn tidy_recovery(typed: &str) -> String {
    let letters = typed.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase());
    letters
        .map(|c| match c {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

/// The file that holds the locked data key. Nothing in it can be used without
/// the password or the recovery key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyFile {
    about: String,
    format: u32,
    password: Slot,
    recovery: Slot,
}

impl KeyFile {
    /// A new data key, and the recovery key to show the user once.
    pub fn create(password: &str) -> Result<(KeyFile, DataKey, Zeroizing<String>)> {
        let key = DataKey(random()?);
        let recovery = new_recovery()?;
        let file = KeyFile {
            about: "Keep this file with over-short.db. The data cannot be opened without it.".to_owned(),
            format: 1,
            password: Slot::lock(&key, Secret::Password(password))?,
            recovery: Slot::lock(&key, Secret::Recovery(&recovery))?,
        };
        Ok((file, key, recovery))
    }

    pub fn unlock(&self, secret: Secret<'_>) -> Result<DataKey> {
        match secret {
            Secret::Password(_) => self.password.unlock(secret),
            Secret::Recovery(_) => self.recovery.unlock(secret),
        }
    }

    pub fn with_password(&self, key: &DataKey, password: &str) -> Result<KeyFile> {
        Ok(KeyFile { password: Slot::lock(key, Secret::Password(password))?, ..self.clone() })
    }

    /// The old recovery key stops working once this is written.
    pub fn with_new_recovery(&self, key: &DataKey) -> Result<(KeyFile, Zeroizing<String>)> {
        let recovery = new_recovery()?;
        Ok((KeyFile { recovery: Slot::lock(key, Secret::Recovery(&recovery))?, ..self.clone() }, recovery))
    }

    /// Reads the key file, or its copy if the first is gone or damaged.
    pub fn read(dir: &Path) -> Result<KeyFile> {
        let names = [KEY_FILE, KEY_COPY];
        if !names.iter().any(|n| dir.join(n).exists()) {
            return Err(StorageError::WrongKeyOrDamaged);
        }
        let read = |name: &&str| read_key(&dir.join(name)).filter(|k| k.format == 1);
        names.iter().find_map(read).ok_or(StorageError::KeyFileDamaged)
    }

    /// Writes both copies. Each is either the old one or the new one, even if
    /// the power fails.
    pub fn write(&self, dir: &Path) -> Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(|_| StorageError::CannotLock)?;
        for name in [KEY_FILE, KEY_COPY] {
            let part = dir.join(format!("{name}.part"));
            let mut f = File::create(&part)?;
            f.write_all(&json)?;
            f.sync_all()?;
            drop(f);
            rename(&part, &dir.join(name))?;
        }
        Ok(())
    }

    /// Puts back a missing or older copy.
    pub fn repair(&self, dir: &Path) -> Result<()> {
        let same = |name| read_key(&dir.join(name)).is_some_and(|k| k == *self);
        if same(KEY_FILE) && same(KEY_COPY) { Ok(()) } else { self.write(dir) }
    }
}

fn read_key(path: &Path) -> Option<KeyFile> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[derive(Debug)]
pub enum State {
    /// Not encrypted, or nothing here yet.
    Open,
    Locked(Box<KeyFile>),
}

/// Finds out if the data is locked. If a conversion was cut short, this first
/// goes back to the database from before it.
pub fn look(dir: &Path) -> Result<State> {
    let [db, new, old] = [FILE_NAME, NEW, OLD].map(|n| dir.join(n));
    if !db.exists() && old.exists() {
        rename(&old, &db)?;
    }
    for name in [KEY_FILE, KEY_COPY] {
        remove(&dir.join(format!("{name}.part")))?;
    }
    crate::backup::tidy(dir)?;
    let locked = is_locked(&db)?;
    if new.exists() {
        // While the older one is here as well, the keys may still be needed.
        if !old.exists() && locked == Some(false) {
            remove_keys(dir)?;
        }
        wipe(&new)?;
    }
    match locked {
        Some(true) => KeyFile::read(dir).map(|k| State::Locked(Box::new(k))),
        Some(false) => Ok(State::Open),
        None if [KEY_FILE, KEY_COPY].iter().any(|n| dir.join(n).exists()) => Err(StorageError::DatabaseMissing),
        None => Ok(State::Open),
    }
}

/// `None` when there is no database, or only an empty file.
pub(crate) fn is_locked(db: &Path) -> Result<Option<bool>> {
    let mut start = Vec::new();
    match File::open(db) {
        Ok(f) => f.take(16).read_to_end(&mut start)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    Ok((!start.is_empty()).then(|| start != b"SQLite format 3\0"))
}

/// Finishes a conversion that was cut short after the new database was in
/// place: checks that one, then removes the older one.
pub fn settle(dir: &Path, db: &Db, store: &Store) -> Result<()> {
    let old = dir.join(OLD);
    if let Some(key) = &db.key {
        // Tried again each time the data is opened, so it does not stop that.
        let _ = lock_backups(dir, key);
    }
    if !old.exists() {
        return Ok(());
    }
    if !store.is_healthy()? {
        return Err(StorageError::KeptOld(old));
    }
    if !db.is_encrypted() {
        remove_keys(dir)?;
    }
    wipe(&old)
}

/// Backups made before the data was encrypted must not stay readable.
fn lock_backups(dir: &Path, key: &DataKey) -> Result<()> {
    let keys = KeyFile::read(dir)?;
    crate::backup::lock_all(dir, &keys, key)
}

/// Encrypts the database. Nothing else may have it open. `progress` gets a
/// fraction from 0 to 1 and returns false to cancel.
pub fn encrypt(
    dir: &Path,
    keys: &KeyFile,
    key: &DataKey,
    progress: impl Fn(f32) -> bool + Clone + Send + 'static,
) -> Result<()> {
    if [KEY_FILE, KEY_COPY].iter().any(|n| dir.join(n).exists()) {
        return Err(StorageError::KeyFileInTheWay);
    }
    convert(dir, None, Some((keys, key)), progress, Point::End)?;
    lock_backups(dir, key)
}

/// Turns encryption off again, in the same careful way.
pub fn decrypt(dir: &Path, key: &DataKey, progress: impl Fn(f32) -> bool + Clone + Send + 'static) -> Result<()> {
    convert(dir, Some(key), None, progress, Point::End)
}

/// Where a test can cut the power.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Point {
    Copied,
    KeysWritten,
    OldMoved,
    NewMoved,
    KeysRemoved,
    End,
}

/// Makes a converted copy beside the database, compares the two in full, then
/// swaps them. The older one goes last, once the new one has opened.
fn convert(
    dir: &Path,
    from: Option<&DataKey>,
    to: Option<(&KeyFile, &DataKey)>,
    progress: impl Fn(f32) -> bool + Clone + Send + 'static,
    stop: Point,
) -> Result<()> {
    let [db, new, old] = [FILE_NAME, NEW, OLD].map(|n| dir.join(n));
    let to_key = to.map(|(_, key)| key);
    if new.exists() {
        wipe(&new)?;
    }
    let made = copy(&db, from, &new, to_key, progress.clone())
        .and_then(|()| compare(&db, from, &new, to_key, progress.clone()))
        .and_then(|()| if progress(1.0) { Ok(()) } else { Err(StorageError::Cancelled) });
    if let Err(e) = made {
        // The reason matters more than a failed clean-up, which is tried
        // again when the app next starts.
        let _ = wipe(&new);
        return Err(e);
    }
    if stop == Point::Copied {
        return Ok(());
    }
    let undo = |e: StorageError| {
        if from.is_none() {
            let _ = remove_keys(dir);
        }
        let _ = wipe(&new);
        e
    };
    if let Some((keys, _)) = to {
        keys.write(dir).map_err(undo)?;
    }
    if stop == Point::KeysWritten {
        return Ok(());
    }
    swap(dir, to_key, undo, stop)?;
    if stop == Point::OldMoved || stop == Point::NewMoved {
        return Ok(());
    }
    if to.is_none() {
        remove_keys(dir)?;
    }
    if stop == Point::KeysRemoved {
        return Ok(());
    }
    wipe(&old)
}

/// Puts the new database in place of the one in use, or puts everything back.
fn swap(dir: &Path, key: Option<&DataKey>, undo: impl Fn(StorageError) -> StorageError, stop: Point) -> Result<()> {
    let [db, new, old] = [FILE_NAME, NEW, OLD].map(|n| dir.join(n));
    rename(&db, &old).map_err(&undo)?;
    if stop == Point::OldMoved {
        return Ok(());
    }
    let opened = rename(&new, &db).and_then(|()| {
        // Dropped at once, so the file can be moved again.
        if Store::open(&db, key)?.is_healthy()? { Ok(()) } else { Err(StorageError::WrongKeyOrDamaged) }
    });
    if let Err(e) = opened {
        if db.exists() {
            rename(&db, &new)?;
        }
        rename(&old, &db)?;
        return Err(undo(e));
    }
    Ok(())
}

/// Replaces the database with the one at `from`, in the same careful way. It
/// ends up locked with the key in use now, or plain if there is none. `last`
/// runs when the new one is ready and the old one is still in place.
pub(crate) fn replace(
    dir: &Path,
    from: &Path,
    from_key: Option<&DataKey>,
    key: Option<&DataKey>,
    progress: impl Fn(f32) -> bool + Clone + Send + 'static,
    last: impl FnOnce() -> Result<()>,
    stop: Point,
) -> Result<()> {
    // Without a password, a key file here belongs to other data, and an
    // unfinished swap would remove it.
    if key.is_none() && [KEY_FILE, KEY_COPY].iter().any(|n| dir.join(n).exists()) {
        return Err(StorageError::KeyFileInTheWay);
    }
    let new = dir.join(NEW);
    let undo = |e: StorageError| {
        let _ = wipe(&new);
        e
    };
    copy(from, from_key, &new, key, progress.clone())
        .and_then(|()| compare(from, from_key, &new, key, progress))
        .and_then(|()| last())
        .map_err(undo)?;
    if stop == Point::Copied {
        return Ok(());
    }
    swap(dir, key, undo, stop)?;
    if stop == Point::OldMoved || stop == Point::NewMoved {
        return Ok(());
    }
    wipe(&dir.join(OLD))
}

pub(crate) fn raw(path: &Path, key: Option<&DataKey>) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    if let Some(key) = key {
        db.pragma_update(None, "key", key.for_sqlite().as_str())?;
    }
    db.pragma_update(None, "temp_store", "MEMORY")?;
    // The copy is made table by table, so links are checked at the end.
    db.pragma_update(None, "foreign_keys", false)?;
    Ok(db)
}

pub(crate) fn copy(
    from: &Path,
    from_key: Option<&DataKey>,
    to: &Path,
    to_key: Option<&DataKey>,
    progress: impl Fn(f32) -> bool + Send + 'static,
) -> Result<()> {
    let mut db = raw(from, from_key)?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version != MIGRATIONS.len() as i64 {
        return Err(StorageError::TooNew { found: version, known: MIGRATIONS.len() as i64 });
    }
    let (size, growing) = (fs::metadata(from)?.len().max(1), to.to_owned());
    // The connection may not create files, so an empty one has to be there.
    File::create(to)?;
    let key = to_key.map(DataKey::for_sqlite).unwrap_or_default();
    db.execute("ATTACH DATABASE ?1 AS made KEY ?2", params![to.to_string_lossy(), key.as_str()])?;
    // If this is cut short the copy is thrown away, so it needs no journal.
    // A journal could also leave readable pieces behind.
    db.pragma_update_and_check(Some("made"), "journal_mode", "OFF", |_| Ok(()))?;
    db.pragma_update(Some("made"), "synchronous", "OFF")?;
    // SQLCipher reports a stopped copy like any other error, so note it here.
    let stopped = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&stopped);
    db.progress_handler(
        20_000,
        Some(move || {
            let done = fs::metadata(&growing).map_or(0, |m| m.len());
            let go = progress((done as f32 / size as f32).min(1.0) * 0.6);
            if !go {
                noted.store(true, Relaxed);
            }
            !go
        }),
    )?;
    let copied = db.query_row("SELECT sqlcipher_export('made')", [], |_| Ok(()));
    copied.map_err(|e| if stopped.load(Relaxed) { StorageError::Cancelled } else { e.into() })?;
    db.progress_handler(0, None::<fn() -> bool>)?;
    db.pragma_update(Some("made"), "user_version", version)?;
    db.execute_batch("DETACH DATABASE made")?;
    // Make sure it is on the disk and not only in memory.
    OpenOptions::new().write(true).open(to)?.sync_all()?;
    Ok(())
}

/// Reads every value of both databases. They must be the same.
pub(crate) fn compare(
    a: &Path,
    a_key: Option<&DataKey>,
    b: &Path,
    b_key: Option<&DataKey>,
    progress: impl Fn(f32) -> bool,
) -> Result<()> {
    let (a, b) = (raw(a, a_key)?, raw(b, b_key)?);
    let list = |db: &Connection| -> Result<Vec<(String, String, Option<String>)>> {
        let mut q = db.prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY type, name")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
    };
    let parts = list(&a)?;
    if parts != list(&b)? {
        return Err(StorageError::CopyDiffers);
    }
    let tables: Vec<&String> = parts.iter().filter(|p| p.0 == "table").map(|p| &p.1).collect();
    for (i, table) in tables.iter().enumerate() {
        let go = || progress(0.6 + 0.4 * i as f32 / tables.len() as f32);
        if fingerprint(&a, table, go)? != fingerprint(&b, table, go)? {
            return Err(StorageError::CopyDiffers);
        }
    }
    Ok(())
}

fn fingerprint(db: &Connection, table: &str, go: impl Fn() -> bool) -> Result<(u64, [u8; 32])> {
    let mut q = db.prepare(&format!("SELECT * FROM \"{}\"", table.replace('"', "\"\"")))?;
    let columns = q.column_count();
    let (mut hash, mut count) = (Sha256::new(), 0u64);
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        if count.is_multiple_of(256) && !go() {
            return Err(StorageError::Cancelled);
        }
        count += 1;
        for c in 0..columns {
            let number;
            let (kind, bytes): (u8, &[u8]) = match row.get_ref(c)? {
                ValueRef::Null => (0, &[]),
                ValueRef::Integer(i) => {
                    number = i.to_le_bytes();
                    (1, &number)
                }
                ValueRef::Real(f) => {
                    number = f.to_bits().to_le_bytes();
                    (2, &number)
                }
                ValueRef::Text(t) => (3, t),
                ValueRef::Blob(b) => (4, b),
            };
            hash.update([kind]);
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
    }
    Ok((count, hash.finalize().into()))
}

fn remove_keys(dir: &Path) -> Result<()> {
    for name in [KEY_FILE, KEY_COPY] {
        remove(&dir.join(name))?;
    }
    Ok(())
}

/// Writes zeros over a file, then deletes it. On a flash drive the maker's own
/// electronics can still keep older pieces, which no app can reach.
pub(crate) fn wipe(path: &Path) -> Result<()> {
    let zeros = vec![0u8; 1 << 20];
    let over = |f: &mut File| -> io::Result<()> {
        let mut left = f.metadata()?.len();
        while left > 0 {
            let n = left.min(zeros.len() as u64);
            f.write_all(&zeros[..n as usize])?;
            left -= n;
        }
        f.sync_all()
    };
    // Deleting it matters even if writing over it did not work.
    let written = patiently(|| OpenOptions::new().write(true).open(path)).and_then(|mut f| over(&mut f));
    remove(path)?;
    written.map_err(StorageError::File)
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    match patiently(|| fs::remove_file(path)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(StorageError::NotRemoved(path.to_owned())),
        _ => Ok(()),
    }
}

pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    Ok(patiently(|| fs::rename(from, to))?)
}

/// Virus scanners hold a new file for a moment, so try for two seconds.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match work() {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
    work()
}

impl DataKey {
    /// The form SQLCipher takes a ready-made key in.
    pub(crate) fn for_sqlite(&self) -> Zeroizing<String> {
        let mut digits = hex(&self.0);
        let key = Zeroizing::new(format!("x'{digits}'"));
        digits.zeroize();
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BatchKind, Counts, Import};
    use osd_engine::synthetic::{Plan, generate};
    use std::sync::OnceLock;
    use tempfile::{TempDir, tempdir};

    const NAME: &[u8] = b"Synthetic 2024";
    const FILE: &[u8] = b"a made-up attached file with some text in it";

    /// One set of keys for all tests, because making them is slow on purpose.
    fn keys() -> &'static (KeyFile, DataKey, Zeroizing<String>) {
        static KEYS: OnceLock<(KeyFile, DataKey, Zeroizing<String>)> = OnceLock::new();
        KEYS.get_or_init(|| KeyFile::create("four made up words").unwrap())
    }

    fn filled() -> (TempDir, Counts) {
        let dir = tempdir().unwrap();
        let mut s = Db::new(dir.path(), None).open().unwrap();
        s.add(Import::new(BatchKind::Sample, &generate(Plan::SMALL, |_| true).unwrap()), |_| true).unwrap();
        s.add_document("letter.txt", FILE, "a made-up attached file", "").unwrap();
        s.set_setting("theme", "dark").unwrap();
        let counts = s.counts().unwrap();
        (dir, counts)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<_> =
            fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    fn readable(dir: &Path) -> bool {
        names(dir).iter().any(|n| {
            let bytes = fs::read(dir.join(n)).unwrap();
            [NAME, FILE, b"SQLite format 3", b"CREATE TABLE"].iter().any(|x| bytes.windows(x.len()).any(|w| w == *x))
        })
    }

    /// Opens the folder the way the app does, and checks nothing is lost.
    fn open_like_the_app(dir: &Path, counts: Counts) -> bool {
        let key = match look(dir).unwrap() {
            State::Open => None,
            State::Locked(k) => Some(k.unlock(Secret::Password("four made up words")).unwrap()),
        };
        let db = Db::new(dir, key);
        let store = db.open().unwrap();
        settle(dir, &db, &store).unwrap();
        assert_eq!(store.counts().unwrap(), counts);
        assert_eq!(store.document_bytes(store.documents().unwrap()[0].id).unwrap(), FILE);
        assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
        assert!(store.is_healthy().unwrap());
        db.is_encrypted()
    }

    #[test]
    fn on_and_off_again_keeps_everything() {
        let (dir, counts) = filled();
        let (file, key, _) = keys();
        assert!(readable(dir.path()), "the check can see plain data");
        encrypt(dir.path(), file, key, |_| true).unwrap();
        assert_eq!(names(dir.path()), [KEY_COPY, FILE_NAME, KEY_FILE]);
        assert!(!readable(dir.path()));
        assert!(open_like_the_app(dir.path(), counts));
        decrypt(dir.path(), key, |_| true).unwrap();
        assert_eq!(names(dir.path()), [FILE_NAME]);
        assert!(!open_like_the_app(dir.path(), counts));
    }

    #[test]
    fn a_cut_at_any_point_loses_nothing() {
        use Point::*;
        let (file, key, _) = keys();
        for (stop, on) in [(Copied, false), (KeysWritten, false), (OldMoved, false), (NewMoved, true)] {
            let (dir, counts) = filled();
            convert(dir.path(), None, Some((file, key)), |_| true, stop).unwrap();
            assert_eq!(open_like_the_app(dir.path(), counts), on, "encrypting, cut at {stop:?}");
            let left: &[&str] = if on { &[KEY_COPY, FILE_NAME, KEY_FILE] } else { &[FILE_NAME] };
            assert_eq!(names(dir.path()), left, "encrypting, cut at {stop:?}");
            assert_eq!(readable(dir.path()), !on);
        }
        for (stop, on) in [(Copied, true), (OldMoved, true), (NewMoved, false), (KeysRemoved, false)] {
            let (dir, counts) = filled();
            encrypt(dir.path(), file, key, |_| true).unwrap();
            convert(dir.path(), Some(key), None, |_| true, stop).unwrap();
            assert_eq!(open_like_the_app(dir.path(), counts), on, "decrypting, cut at {stop:?}");
            let left: &[&str] = if on { &[KEY_COPY, FILE_NAME, KEY_FILE] } else { &[FILE_NAME] };
            assert_eq!(names(dir.path()), left, "decrypting, cut at {stop:?}");
            assert_eq!(readable(dir.path()), !on);
        }
    }

    #[test]
    fn a_half_written_copy_is_thrown_away() {
        let (dir, counts) = filled();
        let half = fs::read(dir.path().join(FILE_NAME)).unwrap();
        fs::write(dir.path().join(NEW), &half[..half.len() / 2]).unwrap();
        assert!(!open_like_the_app(dir.path(), counts));
        assert_eq!(names(dir.path()), [FILE_NAME]);
    }

    #[test]
    fn cancelling_changes_nothing() {
        let (file, key, _) = keys();
        for after in [0.0, 0.7, 1.0] {
            let (dir, counts) = filled();
            let before = fs::read(dir.path().join(FILE_NAME)).unwrap();
            let done = encrypt(dir.path(), file, key, move |f| f < after);
            assert!(matches!(done, Err(StorageError::Cancelled)), "at {after}");
            assert_eq!(names(dir.path()), [FILE_NAME]);
            assert_eq!(fs::read(dir.path().join(FILE_NAME)).unwrap(), before);
            assert!(!open_like_the_app(dir.path(), counts));
        }
    }

    /// Big enough to be stopped while the copy is still being written.
    #[test]
    fn cancelling_a_large_copy_says_so() {
        let dir = tempdir().unwrap();
        let mut s = Db::new(dir.path(), None).open().unwrap();
        s.add(Import::new(BatchKind::Sample, &generate(Plan::FULL, |_| true).unwrap()), |_| true).unwrap();
        drop(s);
        let (file, key, _) = keys();
        for after in [0.0, 0.3] {
            let seen = Arc::new(AtomicBool::new(false));
            let first = Arc::clone(&seen);
            let done = encrypt(dir.path(), file, key, move |f| {
                first.fetch_or(f < 0.6, Relaxed);
                f < after
            });
            assert!(matches!(done, Err(StorageError::Cancelled)), "at {after}: {done:?}");
            assert!(seen.load(Relaxed), "it was not stopped during the copy");
            assert_eq!(names(dir.path()), [FILE_NAME]);
        }
    }

    /// Another program holding the file must stop the change, not break it.
    #[test]
    fn a_file_in_use_stops_it_safely() {
        let (dir, counts) = filled();
        let (file, key, _) = keys();
        let holding = Db::new(dir.path(), None).open().unwrap();
        holding.counts().unwrap();
        if encrypt(dir.path(), file, key, |_| true).is_err() {
            assert_eq!(names(dir.path()), [FILE_NAME]);
            drop(holding);
            assert!(!open_like_the_app(dir.path(), counts));
        }
    }

    #[test]
    fn a_copy_with_one_changed_figure_is_noticed() {
        let (dir, _) = filled();
        let [a, b] = [FILE_NAME, "other.db"].map(|n| dir.path().join(n));
        fs::copy(&a, &b).unwrap();
        compare(&a, None, &b, None, |_| true).unwrap();
        raw(&b, None).unwrap().execute("UPDATE entry SET cents = cents + 1 WHERE id = 5", []).unwrap();
        assert!(matches!(compare(&a, None, &b, None, |_| true), Err(StorageError::CopyDiffers)));
    }

    #[test]
    fn password_and_recovery_key() {
        let (file, key, recovery) = keys();
        assert_eq!(recovery.len(), 39);
        assert_eq!(file.unlock(Secret::Password("four made up words")).unwrap().0, key.0);
        for wrong in ["Four made up words", "four made up words ", "", recovery] {
            assert!(matches!(file.unlock(Secret::Password(wrong)), Err(StorageError::WrongPassword)));
        }
        let messy = format!("  {} ", recovery.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l"));
        assert_eq!(file.unlock(Secret::Recovery(&messy)).unwrap().0, key.0);
        assert!(matches!(file.unlock(Secret::Recovery("four made up words")), Err(StorageError::WrongRecovery)));

        let changed = file.with_password(key, "another made up one").unwrap();
        assert!(changed.unlock(Secret::Password("four made up words")).is_err());
        assert_eq!(changed.unlock(Secret::Password("another made up one")).unwrap().0, key.0);
        assert_eq!(changed.unlock(Secret::Recovery(recovery)).unwrap().0, key.0);
        let (renewed, second) = changed.with_new_recovery(key).unwrap();
        assert!(renewed.unlock(Secret::Recovery(recovery)).is_err());
        assert_eq!(renewed.unlock(Secret::Recovery(&second)).unwrap().0, key.0);

        let json = serde_json::to_string(file).unwrap();
        for hidden in [hex(&key.0), recovery.to_string(), tidy_recovery(recovery), "made up".to_owned()] {
            assert!(!json.contains(&hidden));
        }
    }

    #[test]
    fn key_files_are_repaired_or_explained() {
        let (dir, counts) = filled();
        let (file, key, _) = keys();
        encrypt(dir.path(), file, key, |_| true).unwrap();
        let [first, second] = [KEY_FILE, KEY_COPY].map(|n| dir.path().join(n));
        fs::write(&first, "damaged").unwrap();
        assert!(open_like_the_app(dir.path(), counts));
        file.repair(dir.path()).unwrap();
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());

        fs::write(&first, "damaged").unwrap();
        fs::write(&second, "damaged").unwrap();
        assert!(matches!(look(dir.path()), Err(StorageError::KeyFileDamaged)));
        fs::remove_file(&first).unwrap();
        fs::remove_file(&second).unwrap();
        assert!(matches!(look(dir.path()), Err(StorageError::WrongKeyOrDamaged)));
        file.write(dir.path()).unwrap();
        fs::remove_file(dir.path().join(FILE_NAME)).unwrap();
        assert!(matches!(look(dir.path()), Err(StorageError::DatabaseMissing)));
        assert!(!dir.path().join(FILE_NAME).exists(), "no new empty database in its place");
    }

    /// A stray key file may belong to other data, so it is never replaced.
    #[test]
    fn keys_of_other_data_are_left_alone() {
        let (dir, counts) = filled();
        let (file, key, _) = keys();
        fs::write(dir.path().join(KEY_FILE), "for something else").unwrap();
        assert!(!open_like_the_app(dir.path(), counts));
        assert!(matches!(encrypt(dir.path(), file, key, |_| true), Err(StorageError::KeyFileInTheWay)));
        assert_eq!(fs::read(dir.path().join(KEY_FILE)).unwrap(), b"for something else");
    }

    #[test]
    fn a_changed_key_file_cannot_use_up_the_memory() {
        let mut file = keys().0.clone();
        file.password.memory_kib = u32::MAX;
        assert!(matches!(file.unlock(Secret::Password("x")), Err(StorageError::KeyFileDamaged)));
        let mut file = keys().0.clone();
        file.password.nonce = "é".to_owned();
        assert!(matches!(file.unlock(Secret::Password("x")), Err(StorageError::KeyFileDamaged)));
    }
}
