//! One database file holds everything: records, originals and settings.
//! That gives encryption, backup and recovery a single file to protect.

use chrono::{NaiveDate, SecondsFormat, Utc};
use osd_engine::{CommentKind, Dataset, name_key};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

mod backup;
mod books;
mod compare;
mod extras;
mod imports;
mod people;
mod vault;

pub use backup::{BACKUPS, Backup, back_up, look_inside, restore, today};
pub use compare::{Change, Changes};
pub use extras::{DocumentRow, LoadPlan, PageRow, PageState, Source, Typed};
pub use imports::ImportRow;
pub use people::PersonRow;
pub use vault::{Db, KEY_COPY, KEY_FILE, KeyFile, SHORTEST_PASSWORD, Secret, State, decrypt, encrypt, look, settle};
pub use zeroize::Zeroizing;

pub const FILE_NAME: &str = "over-short.db";

/// Each step takes the database from version `index` to `index + 1`.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("version2.sql"),
    include_str!("version3.sql"),
    include_str!("version4.sql"),
    include_str!("version5.sql"),
];

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("The file is damaged, or it is locked and its key file (over-short.key) is missing.")]
    WrongKeyOrDamaged,
    #[error(
        "This database was made by a newer version of the app (format {found}, this app knows {known}). Use the newer app to open it."
    )]
    TooNew { found: i64, known: i64 },
    #[error("The file \"{0}\" was chosen twice. Nothing was imported.")]
    SameFileTwice(String),
    #[error("{attendant} has two figures at {site} on {day}, so nothing was changed.")]
    DuplicateDay { site: String, attendant: String, day: NaiveDate },
    #[error("{site} has two sets of receipts for {day}, so nothing was imported.")]
    DuplicateReceipts { site: String, day: NaiveDate },
    #[error("A record points to a file that was not supplied. Nothing was imported.")]
    MissingSource,
    #[error("That attendant is no longer in the database.")]
    NoSuchPerson,
    #[error("That site is no longer in the database.")]
    NoSuchSite,
    #[error("That field is no longer in the database.")]
    NoSuchField,
    #[error("That document is no longer in the database.")]
    NoSuchDocument,
    #[error("There is already a field called \"{0}\".")]
    FieldExists(String),
    #[error("This needs a date.")]
    NeedsDay,
    #[error("Cancelled. Nothing was changed.")]
    Cancelled,
    #[error("That password is not right. Capital letters count.")]
    WrongPassword,
    #[error("That recovery key is not right. It has 32 letters and digits.")]
    WrongRecovery,
    #[error(
        "Both key files (over-short.key and over-short-copy.key) are damaged. Put one back from a copy of this folder."
    )]
    KeyFileDamaged,
    #[error(
        "There is a key file here, but no database (over-short.db). Put the database back from a copy of this folder."
    )]
    DatabaseMissing,
    #[error(
        "This folder already has a key file that belongs to other data. Move over-short.key and over-short-copy.key somewhere else first."
    )]
    KeyFileInTheWay,
    #[error("The converted copy did not match the original, so it was thrown away. Nothing was changed.")]
    CopyDiffers,
    #[error("Windows could not make a safe key. Nothing was changed.")]
    CannotLock,
    #[error("The database did not pass its check, so the one from before the change was kept: {}", .0.display())]
    KeptOld(std::path::PathBuf),
    #[error("The change worked, but this file could not be removed: {}. Close other programs that may use it, then start the app again.", .0.display())]
    NotRemoved(std::path::PathBuf),
    #[error("That file is not a full backup from this app, or it is not complete.")]
    NotABackup,
    #[error("That backup was made by a newer version of the app. Use the newer app to restore it.")]
    NewerBackup,
    #[error("The backup is damaged. Use another one.")]
    BackupDamaged,
    #[error("Your data is encrypted, but this older backup can still be read: {}. Delete it if you do not need it.", .0.display())]
    BackupReadable(std::path::PathBuf),
    #[error("The drive is full. Free some space on it, then try again.")]
    DriveFull,
    #[error("The app cannot reach its data. If it is on a USB stick, plug it back in, then start the app again. ({0})")]
    OutOfReach(rusqlite::Error),
    #[error("A file could not be read or written. ({0})")]
    File(std::io::Error),
    #[error("Database problem: {0}")]
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => StorageError::WrongKeyOrDamaged,
            Some(ErrorCode::DiskFull) => StorageError::DriveFull,
            Some(ErrorCode::SystemIoFailure | ErrorCode::CannotOpen) => StorageError::OutOfReach(e),
            _ => StorageError::Database(e),
        }
    }
}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::StorageFull => StorageError::DriveFull,
            _ => StorageError::File(e),
        }
    }
}

type Result<T> = std::result::Result<T, StorageError>;

/// The random key that locks the database. It is cleared from memory when it
/// is no longer used. A password never reaches the database itself.
#[derive(Clone, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct DataKey(pub [u8; 32]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchKind {
    Sample,
    Import,
}

/// One import, with everything the user decided about it.
#[derive(Clone, Copy)]
pub struct Import<'a> {
    pub kind: BatchKind,
    pub data: &'a Dataset,
    pub profile: &'a str,
    pub profile_json: &'a str,
    /// What the checks found, as JSON.
    pub report: &'a str,
    /// True keeps older figures that this import does not have.
    pub keep_missing: bool,
    pub answers: &'a [NameAnswer],
}

impl<'a> Import<'a> {
    pub fn new(kind: BatchKind, data: &'a Dataset) -> Import<'a> {
        Import { kind, data, profile: "", profile_json: "", report: "", keep_missing: false, answers: &[] }
    }
}

/// The user's answer to "are these two names the same person?"
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameAnswer {
    pub site: String,
    pub name: String,
    pub other: String,
    pub same: bool,
}

impl BatchKind {
    fn as_str(self) -> &'static str {
        match self {
            BatchKind::Sample => "sample",
            BatchKind::Import => "import",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counts {
    pub sites: i64,
    pub attendants: i64,
    pub entries: i64,
    pub site_days: i64,
    pub comments: i64,
    pub files: i64,
}

pub struct Store {
    db: Connection,
}

impl Store {
    /// Opens the database, creating it if needed. Without a key the file is
    /// ordinary SQLite; with one, every page of it is encrypted.
    pub fn open(path: &Path, key: Option<&DataKey>) -> Result<Store> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut db = Connection::open_with_flags(path, flags)?;
        if let Some(key) = key {
            db.pragma_update(None, "key", key.for_sqlite().as_str())?;
        }
        db.busy_timeout(Duration::from_secs(5))?;
        // Scratch tables stay in memory, so nothing readable reaches the disk.
        db.pragma_update(None, "temp_store", "MEMORY")?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Overwrite removed data. Without this, SQLite only marks the space as
        // free and the old names stay readable in the file.
        db.pragma_update_and_check(None, "secure_delete", true, |_| Ok(()))?;
        // A plain rollback journal with full syncing: one tidy file between
        // changes, and safe if a USB stick is pulled out.
        db.pragma_update(None, "synchronous", "FULL")?;
        migrate(&mut db)?;
        Ok(Store { db })
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Saves one import. It all goes in or none of it does.
    /// `progress` gets a fraction from 0 to 1 and returns false to cancel.
    pub fn add(&mut self, import: Import<'_>, mut progress: impl FnMut(f32) -> bool) -> Result<i64> {
        let data = import.data;
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO batch (kind, created_at, profile, profile_json, report, keeps_missing) VALUES (?1,?2,?3,?4,?5,?6)",
            params![import.kind.as_str(), now(), import.profile, import.profile_json, import.report, import.keep_missing],
        )?;
        let batch = tx.last_insert_rowid();

        let mut files = Vec::with_capacity(data.files.len());
        for f in &data.files {
            let hash: [u8; 32] = Sha256::digest(&f.bytes).into();
            tx.execute(
                "INSERT INTO source_file (batch_id, name, sha256, content) VALUES (?1, ?2, ?3, ?4)",
                params![batch, f.name, hash, f.bytes],
            )
            .map_err(|e| on_duplicate(e, || StorageError::SameFileTwice(f.name.clone())))?;
            files.push(tx.last_insert_rowid());
        }
        let file = |i: usize| files.get(i).copied().ok_or(StorageError::MissingSource);

        let total = (data.entries.len() + data.site_days.len() + data.comments.len()).max(1) as f32;
        let mut done = 0usize;
        let mut tick = || {
            done += 1;
            if done % 512 == 1 && !progress(done as f32 / total) { Err(StorageError::Cancelled) } else { Ok(()) }
        };
        let mut ids = Ids::default();
        {
            let mut entry = tx.prepare(
                "INSERT INTO entry (batch_id, attendant_id, day, cents, file_id, tab, cell) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )?;
            for e in &data.entries {
                tick()?;
                let who = ids.attendant(&tx, &e.site, &e.attendant)?;
                let s = &e.source;
                entry
                    .execute(params![batch, who, e.day.to_string(), e.amount.0, file(s.file)?, s.tab, s.cell])
                    .map_err(|err| {
                        on_duplicate(err, || StorageError::DuplicateDay {
                            site: e.site.clone(),
                            attendant: e.attendant.clone(),
                            day: e.day,
                        })
                    })?;
            }
            let mut receipts = tx.prepare(
                "INSERT INTO site_day (batch_id, site_id, day, cash_cents, card_cents, file_id, tab, cell, card_cells) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            )?;
            for d in &data.site_days {
                tick()?;
                let site = ids.site(&tx, &d.site)?;
                let s = &d.source;
                receipts
                    .execute(params![
                        batch,
                        site,
                        d.day.to_string(),
                        d.cash.0,
                        d.card.0,
                        file(s.file)?,
                        s.tab,
                        s.cell,
                        d.card_cells
                    ])
                    .map_err(|err| {
                        on_duplicate(err, || StorageError::DuplicateReceipts { site: d.site.clone(), day: d.day })
                    })?;
            }
            let mut comment = tx.prepare(
                "INSERT INTO comment (batch_id, site_id, attendant_id, day, kind, author, body, file_id, tab, cell) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            )?;
            for c in &data.comments {
                tick()?;
                let site = ids.site(&tx, &c.site)?;
                let who = c.attendant.as_deref().map(|a| ids.attendant(&tx, &c.site, a)).transpose()?;
                let kind = match c.kind {
                    CommentKind::Note => "note",
                    CommentKind::Threaded => "threaded",
                };
                let s = &c.source;
                comment.execute(params![
                    batch,
                    site,
                    who,
                    c.day.to_string(),
                    kind,
                    c.author,
                    c.text,
                    file(s.file)?,
                    s.tab,
                    s.cell
                ])?;
            }
        }
        {
            let mut covered =
                tx.prepare("INSERT OR IGNORE INTO covered (site_id, day, batch_id) VALUES (?1, ?2, ?3)")?;
            let days: HashSet<(&str, NaiveDate)> = data
                .covered
                .iter()
                .map(|(s, d)| (s.as_str(), *d))
                .chain(data.entries.iter().map(|e| (e.site.as_str(), e.day)))
                .chain(data.site_days.iter().map(|d| (d.site.as_str(), d.day)))
                .chain(data.comments.iter().map(|c| (c.site.as_str(), c.day)))
                .collect();
            for (site, day) in days {
                covered.execute(params![ids.site(&tx, site)?, day.to_string(), batch])?;
            }
        }
        people::apply_answers(&tx, import.answers)?;
        refresh(&tx)?;
        if !progress(1.0) {
            return Err(StorageError::Cancelled);
        }
        tx.commit()?;
        Ok(batch)
    }

    /// Takes back one import, then drops people and sites with nothing
    /// left. What the user added stays, except about made-up sample names.
    pub fn roll_back(&mut self, batch: i64) -> Result<bool> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ids = |sql: &str| -> Result<Vec<i64>> {
            Ok(tx.prepare(sql)?.query_map([batch], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        };
        let people = ids("SELECT DISTINCT e.attendant_id FROM entry e JOIN batch b ON b.id = e.batch_id
             WHERE b.id = ?1 AND b.kind = 'sample'")?;
        let sites = ids("SELECT DISTINCT c.site_id FROM covered c JOIN batch b ON b.id = c.batch_id
             WHERE b.id = ?1 AND b.kind = 'sample'")?;
        let found = tx.execute("DELETE FROM batch WHERE id = ?1", [batch])? > 0;
        extras::forget_sample(&tx, &people, &sites)?;
        extras::drop_unused(&tx)?;
        refresh(&tx)?;
        tx.commit()?;
        // Rebuild the file so it gives the freed space back.
        self.db.execute_batch("VACUUM")?;
        Ok(found)
    }

    pub fn batches(&self, kind: BatchKind) -> Result<Vec<i64>> {
        let mut q = self.db.prepare("SELECT id FROM batch WHERE kind = ?1 ORDER BY id")?;
        let rows = q.query_map([kind.as_str()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn counts(&self) -> Result<Counts> {
        Ok(self.db.query_row(
            "SELECT (SELECT count(DISTINCT a.site_id) FROM entry e JOIN attendant a ON a.id = e.attendant_id WHERE e.live),
                    (SELECT count(DISTINCT a.person_id) FROM entry e JOIN attendant a ON a.id = e.attendant_id WHERE e.live),
                    (SELECT count(*) FROM entry WHERE live), (SELECT count(*) FROM site_day WHERE live),
                    (SELECT count(*) FROM comment WHERE live), (SELECT count(*) FROM source_file)",
            [],
            |r| {
                Ok(Counts {
                    sites: r.get(0)?,
                    attendants: r.get(1)?,
                    entries: r.get(2)?,
                    site_days: r.get(3)?,
                    comments: r.get(4)?,
                    files: r.get(5)?,
                })
            },
        )?)
    }

    /// SQLite's own check of the whole file.
    pub fn is_healthy(&self) -> Result<bool> {
        let answer: String = self.db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let orphans = self.db.prepare("PRAGMA foreign_key_check")?.exists([])?;
        Ok(answer == "ok" && !orphans)
    }
}

/// Works out the view again after any change, and refuses a change that would
/// give one person two figures on one day at one site.
fn refresh(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("refresh.sql"))?;
    let clash = tx
        .query_row(
            "SELECT s.name, p.name, e.day FROM entry e JOIN attendant a ON a.id = e.attendant_id
             JOIN attendant p ON p.id = a.person_id JOIN site s ON s.id = a.site_id
             WHERE e.live AND e.cents <> 0 GROUP BY a.person_id, a.site_id, e.day HAVING count(*) > 1
             ORDER BY e.day LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, day_at(r, 2)?)),
        )
        .optional()?;
    match clash {
        Some((site, attendant, day)) => Err(StorageError::DuplicateDay { site, attendant, day }),
        None => Ok(()),
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn day_at(r: &rusqlite::Row<'_>, i: usize) -> rusqlite::Result<NaiveDate> {
    let day: String = r.get(i)?;
    day.parse().map_err(|e| rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e)))
}

fn on_duplicate(e: rusqlite::Error, friendly: impl FnOnce() -> StorageError) -> StorageError {
    if e.sqlite_error().is_some_and(|c| c.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE) {
        friendly()
    } else {
        e.into()
    }
}

fn migrate(db: &mut Connection) -> Result<()> {
    let known = MIGRATIONS.len() as i64;
    let read = |db: &Connection| db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0));
    if read(db)? == known {
        return Ok(());
    }
    // Look again inside the lock, in case another window got here first.
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = read(&tx)?;
    if found > known || found < 0 {
        return Err(StorageError::TooNew { found, known });
    }
    for step in &MIGRATIONS[found as usize..] {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", known)?;
    tx.commit()?;
    Ok(())
}

/// Remembers ids during one import, so each name is looked up once.
#[derive(Default)]
struct Ids {
    sites: HashMap<String, i64>,
    attendants: HashMap<(i64, String), i64>,
}

impl Ids {
    fn site(&mut self, tx: &Transaction<'_>, name: &str) -> Result<i64> {
        let key = name_key(name);
        if let Some(id) = self.sites.get(&key) {
            return Ok(*id);
        }
        tx.execute("INSERT INTO site (name, key) VALUES (?1, ?2) ON CONFLICT (key) DO NOTHING", [name.trim(), &key])?;
        let id = tx.query_row("SELECT id FROM site WHERE key = ?1", [&key], |r| r.get(0))?;
        self.sites.insert(key, id);
        Ok(id)
    }

    fn attendant(&mut self, tx: &Transaction<'_>, site: &str, name: &str) -> Result<i64> {
        let site = self.site(tx, site)?;
        let key = (site, name_key(name));
        if let Some(id) = self.attendants.get(&key) {
            return Ok(*id);
        }
        tx.execute(
            "INSERT INTO attendant (site_id, name, key) VALUES (?1, ?2, ?3) ON CONFLICT (site_id, key) DO NOTHING",
            params![site, name.trim(), key.1],
        )?;
        let id =
            tx.query_row("SELECT id FROM attendant WHERE site_id = ?1 AND key = ?2", params![site, key.1], |r| {
                r.get(0)
            })?;
        tx.execute("UPDATE attendant SET person_id = id WHERE id = ?1 AND person_id IS NULL", [id])?;
        self.attendants.insert(key, id);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osd_engine::synthetic::{Plan, generate};

    #[test]
    fn a_full_drive_changes_nothing_and_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
        let small = generate(Plan::SMALL, |_| true).unwrap();
        s.add(Import::new(BatchKind::Sample, &small), |_| true).unwrap();
        let before = s.counts().unwrap();

        // SQLite gives the same answer when the file may not grow as when the
        // drive is full.
        let pages: i64 = s.db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        s.db.pragma_update_and_check(None, "max_page_count", pages + 20, |_| Ok(())).unwrap();
        let more = generate(Plan { seed: 8, years: 2, ..Plan::SMALL }, |_| true).unwrap();
        let e = s.add(Import::new(BatchKind::Sample, &more), |_| true).unwrap_err();
        assert!(matches!(e, StorageError::DriveFull), "{e}");
        assert!(s.is_healthy().unwrap());
        assert_eq!(s.counts().unwrap(), before);

        s.db.pragma_update_and_check(None, "max_page_count", 1_000_000_000, |_| Ok(())).unwrap();
        s.add(Import::new(BatchKind::Sample, &more), |_| true).unwrap();
        let e = StorageError::from(std::io::Error::from(std::io::ErrorKind::StorageFull));
        assert_eq!(e.to_string(), "The drive is full. Free some space on it, then try again.");
    }
}
