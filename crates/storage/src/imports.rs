//! The list of imports, saved layout profiles and saved views.

use crate::{BatchKind, Result, Store, day_at};
use chrono::{DateTime, Local, NaiveDate};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRow {
    pub id: i64,
    pub kind: BatchKind,
    /// In this PC's time.
    pub when: String,
    pub profile: String,
    pub report: String,
    pub files: Vec<String>,
    pub entries: i64,
    /// Figures still in view. Fewer than `entries` once a newer import covers some.
    pub live: i64,
    pub comments: i64,
    pub first: Option<NaiveDate>,
    pub last: Option<NaiveDate>,
}

pub(crate) fn local(when: &str) -> String {
    match DateTime::parse_from_rfc3339(when) {
        Ok(t) => t.with_timezone(&Local).format("%B %-d, %Y at %-I:%M %p").to_string(),
        Err(_) => when.to_owned(),
    }
}

impl Store {
    /// Every import, newest first.
    pub fn imports(&self) -> Result<Vec<ImportRow>> {
        let mut files = self.db.prepare("SELECT name FROM source_file WHERE batch_id = ?1 ORDER BY id")?;
        let mut q = self.db.prepare(
            "SELECT b.id, b.kind, b.created_at, b.profile, b.report,
                    (SELECT count(*) FROM entry WHERE batch_id = b.id),
                    (SELECT count(*) FROM entry WHERE batch_id = b.id AND live),
                    (SELECT count(*) FROM comment WHERE batch_id = b.id),
                    (SELECT min(day) FROM covered WHERE batch_id = b.id),
                    (SELECT max(day) FROM covered WHERE batch_id = b.id)
             FROM batch b ORDER BY b.id DESC",
        )?;
        let mut rows = q.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let has_days = r.get::<_, Option<String>>(8)?.is_some();
            out.push(ImportRow {
                id,
                kind: if r.get::<_, String>(1)? == "sample" { BatchKind::Sample } else { BatchKind::Import },
                when: local(&r.get::<_, String>(2)?),
                profile: r.get(3)?,
                report: r.get(4)?,
                files: files.query_map([id], |f| f.get(0))?.collect::<rusqlite::Result<_>>()?,
                entries: r.get(5)?,
                live: r.get(6)?,
                comments: r.get(7)?,
                first: has_days.then(|| day_at(r, 8)).transpose()?,
                last: has_days.then(|| day_at(r, 9)).transpose()?,
            });
        }
        Ok(out)
    }

    /// When this exact file was last imported, if ever.
    pub fn imported_before(&self, bytes: &[u8]) -> Result<Option<String>> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        let when: Option<String> = self
            .db
            .query_row(
                "SELECT max(b.created_at) FROM source_file f JOIN batch b ON b.id = f.batch_id WHERE f.sha256 = ?1",
                params![hash],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(when.map(|w| local(&w)))
    }

    /// Saved profiles as (name, JSON), by name.
    pub fn profiles(&self) -> Result<Vec<(String, String)>> {
        let mut q = self.db.prepare("SELECT name, json FROM profile ORDER BY name COLLATE NOCASE")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn save_profile(&self, name: &str, json: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO profile (name, json) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET json = excluded.json",
            [name.trim(), json],
        )?;
        Ok(())
    }

    pub fn delete_profile(&self, name: &str) -> Result<()> {
        self.db.execute("DELETE FROM profile WHERE name = ?1", [name])?;
        Ok(())
    }

    /// Saved views as (name, JSON), by name.
    pub fn saved_views(&self) -> Result<Vec<(String, String)>> {
        let mut q = self.db.prepare("SELECT name, json FROM saved_view ORDER BY name")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Replaces a view of the same name, whatever its capitals.
    pub fn save_view(&self, name: &str, json: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO saved_view (name, json) VALUES (?1, ?2)", [name.trim(), json])?;
        Ok(())
    }

    pub fn delete_view(&self, name: &str) -> Result<()> {
        self.db.execute("DELETE FROM saved_view WHERE name = ?1", [name])?;
        Ok(())
    }
}
