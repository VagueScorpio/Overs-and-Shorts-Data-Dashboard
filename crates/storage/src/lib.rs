//! One database file holds everything: records, originals and settings.
//! That gives encryption, backup and recovery a single file to protect.

use chrono::{NaiveDate, SecondsFormat, Utc};
use osd_engine::{Cents, CommentKind, Dataset, name_key};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

pub const FILE_NAME: &str = "over-short.db";

/// Each step takes the database from version `index` to `index + 1`.
const MIGRATIONS: &[&str] = &[include_str!("schema.sql")];

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("The file is damaged, or it is locked with a password.")]
    WrongKeyOrDamaged,
    #[error(
        "This database was made by a newer version of the app (format {found}, this app knows {known}). Use the newer app to open it."
    )]
    TooNew { found: i64, known: i64 },
    #[error("The file \"{0}\" has already been imported.")]
    AlreadyImported(String),
    #[error("There is already a figure for {attendant} at {site} on {day}. Nothing was imported.")]
    DuplicateDay { site: String, attendant: String, day: NaiveDate },
    #[error("There are already receipts for {site} on {day}. Nothing was imported.")]
    DuplicateReceipts { site: String, day: NaiveDate },
    #[error("A record points to a file that was not supplied. Nothing was imported.")]
    MissingSource,
    #[error("Cancelled. Nothing was imported.")]
    Cancelled,
    #[error("Database problem: {0}")]
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => StorageError::WrongKeyOrDamaged,
            _ => StorageError::Database(e),
        }
    }
}

type Result<T> = std::result::Result<T, StorageError>;

/// The random data key. A password will unlock this key in the encryption
/// phase; the password itself never reaches the database.
#[derive(Clone)]
pub struct DataKey(pub [u8; 32]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchKind {
    Sample,
    Import,
}

impl BatchKind {
    fn as_str(self) -> &'static str {
        match self {
            BatchKind::Sample => "sample",
            BatchKind::Import => "import",
        }
    }
}

/// One stored figure, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRow {
    pub id: i64,
    pub day: NaiveDate,
    pub site: String,
    pub attendant: String,
    pub amount: Cents,
    pub file: String,
    pub tab: String,
    pub cell: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
        if let Some(DataKey(bytes)) = key {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            db.pragma_update(None, "key", format!("x'{hex}'"))?;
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
    pub fn add(&mut self, kind: BatchKind, data: &Dataset, mut progress: impl FnMut(f32) -> bool) -> Result<i64> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        tx.execute("INSERT INTO batch (kind, created_at) VALUES (?1, ?2)", params![kind.as_str(), now])?;
        let batch = tx.last_insert_rowid();

        let mut files = Vec::with_capacity(data.files.len());
        for f in &data.files {
            let hash: [u8; 32] = Sha256::digest(&f.bytes).into();
            tx.execute(
                "INSERT INTO source_file (batch_id, name, sha256, content) VALUES (?1, ?2, ?3, ?4)",
                params![batch, f.name, hash, f.bytes],
            )
            .map_err(|e| on_duplicate(e, || StorageError::AlreadyImported(f.name.clone())))?;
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
                "INSERT INTO site_day (batch_id, site_id, day, cash_cents, card_cents, file_id, tab, cell) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?;
            for d in &data.site_days {
                tick()?;
                let site = ids.site(&tx, &d.site)?;
                let s = &d.source;
                receipts
                    .execute(params![batch, site, d.day.to_string(), d.cash.0, d.card.0, file(s.file)?, s.tab, s.cell])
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
        if !progress(1.0) {
            return Err(StorageError::Cancelled);
        }
        tx.commit()?;
        Ok(batch)
    }

    /// Takes back one import, then drops people and sites with nothing left.
    pub fn roll_back(&mut self, batch: i64) -> Result<bool> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = tx.execute("DELETE FROM batch WHERE id = ?1", [batch])? > 0;
        tx.execute(
            "DELETE FROM attendant WHERE NOT EXISTS (SELECT 1 FROM entry WHERE attendant_id = attendant.id)
             AND NOT EXISTS (SELECT 1 FROM comment WHERE attendant_id = attendant.id)",
            [],
        )?;
        tx.execute(
            "DELETE FROM site WHERE NOT EXISTS (SELECT 1 FROM attendant WHERE site_id = site.id)
             AND NOT EXISTS (SELECT 1 FROM site_day WHERE site_id = site.id)
             AND NOT EXISTS (SELECT 1 FROM comment WHERE site_id = site.id)",
            [],
        )?;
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
            "SELECT (SELECT count(*) FROM site), (SELECT count(*) FROM attendant), (SELECT count(*) FROM entry),
                    (SELECT count(*) FROM site_day), (SELECT count(*) FROM comment), (SELECT count(*) FROM source_file)",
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

    /// Every figure, newest first.
    pub fn entries(&self) -> Result<Vec<EntryRow>> {
        let mut q = self.db.prepare(
            "SELECT e.id, e.day, s.name, a.name, e.cents, f.name, e.tab, e.cell
             FROM entry e JOIN attendant a ON a.id = e.attendant_id JOIN site s ON s.id = a.site_id
             JOIN source_file f ON f.id = e.file_id
             ORDER BY e.day DESC, s.name, a.name",
        )?;
        let rows = q
            .query_map([], |r| {
                let day: String = r.get(1)?;
                Ok(EntryRow {
                    id: r.get(0)?,
                    day: day.parse().map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
                    })?,
                    site: r.get(2)?,
                    attendant: r.get(3)?,
                    amount: Cents(r.get(4)?),
                    file: r.get(5)?,
                    tab: r.get(6)?,
                    cell: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// SQLite's own check of the whole file.
    pub fn is_healthy(&self) -> Result<bool> {
        let answer: String = self.db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let orphans = self.db.prepare("PRAGMA foreign_key_check")?.exists([])?;
        Ok(answer == "ok" && !orphans)
    }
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
        self.attendants.insert(key, id);
        Ok(id)
    }
}
