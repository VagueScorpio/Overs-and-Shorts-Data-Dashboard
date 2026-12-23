//! What the user adds: notes, attendant info, counts, fields and documents.

use crate::imports::local;
use crate::{Ids, Result, StorageError, Store, day_at, now, on_duplicate};
use chrono::NaiveDate;
use osd_engine::{
    About, Answer, Cents, Custom, Extras, FieldKind, Figure, Given, GivenRow, Happening, Info, Note, Origin, Scope,
    Status, Val, Volume, When, name_key,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How far the text of a scanned page has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageState {
    Waiting,
    /// Read by the PC, and not looked at by the user yet.
    Read,
    Checked,
}

const PAGE_STATES: [(PageState, &str); 3] =
    [(PageState::Waiting, "waiting"), (PageState::Read, "read"), (PageState::Checked, "checked")];

/// One page of a scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRow {
    /// Counted from 1.
    pub number: u32,
    pub state: PageState,
    /// How the picture was tidied.
    pub recipe: String,
    pub text: String,
}

/// Where a figure came from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Source<'a> {
    pub document: Option<i64>,
    pub place: &'a str,
    /// The part of a scanned page.
    pub region: &'a str,
}

/// An attached file, without its contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentRow {
    pub id: i64,
    pub name: String,
    pub size: i64,
    /// In this PC's time.
    pub added: String,
    pub text: String,
    /// Pages with no text of their own, in order.
    pub pages: Vec<PageRow>,
    /// Why there is no text, or empty.
    pub problem: String,
    /// Each link with its own number.
    pub links: Vec<(i64, About)>,
    /// Tables read from it: number, when, and how many figures.
    pub loads: Vec<(i64, String, i64)>,
    /// Figures the user typed in and tied to it.
    pub typed: i64,
}

/// What reading a table would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadPlan {
    pub new: usize,
    pub same: usize,
    /// Each figure that would change: what it is, the old value and the new.
    pub changed: Vec<(String, String, String)>,
    /// Sites and attendants that are not in the database.
    pub unknown: BTreeSet<(String, Option<String>)>,
    /// Figures that belong to them.
    pub skipped: usize,
}

/// A figure the user types in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Transactions(Option<i64>),
    Dollars(Option<Cents>),
    Field(i64, Option<Val>),
}

fn span_text(when: When) -> String {
    match when {
        When::Always => String::new(),
        When::Month(d) => d.format("%Y-%m").to_string(),
        When::Day(d) => d.to_string(),
    }
}

fn read_span(text: &str) -> When {
    if let Ok(day) = text.parse() {
        When::Day(day)
    } else if let Ok(first) = format!("{text}-01").parse() {
        When::Month(first)
    } else {
        When::Always
    }
}

const KINDS: [(FieldKind, &str); 4] =
    [(FieldKind::Text, "text"), (FieldKind::Number, "number"), (FieldKind::Date, "date"), (FieldKind::YesNo, "yesno")];
const SCOPES: [(Scope, &str); 4] =
    [(Scope::Attendant, "attendant"), (Scope::Site, "site"), (Scope::Day, "day"), (Scope::Record, "record")];
const STATUSES: [(Status, &str); 3] = [(Status::Active, "active"), (Status::OnLeave, "leave"), (Status::Left, "left")];

fn word<T: Copy + PartialEq>(list: &[(T, &'static str)], item: T) -> &'static str {
    list.iter().find(|(i, _)| *i == item).map_or("", |(_, w)| w)
}

fn meaning<T: Copy>(list: &[(T, &'static str)], word: &str) -> Option<T> {
    list.iter().find(|(_, w)| *w == word).map(|(i, _)| *i)
}

fn maybe_day(r: &Row<'_>, i: usize) -> rusqlite::Result<Option<NaiveDate>> {
    Ok(if r.get_ref(i)? == rusqlite::types::ValueRef::Null { None } else { Some(day_at(r, i)?) })
}

/// Dates are kept year first, so the file does not depend on how they are typed.
fn val_text(v: &Val) -> String {
    match v {
        Val::Date(d) => d.to_string(),
        v => v.to_string(),
    }
}

fn site_id(db: &Connection, name: &str) -> Result<i64> {
    db.query_row("SELECT id FROM site WHERE key = ?1", [name_key(name)], |r| r.get(0))
        .optional()?
        .ok_or(StorageError::NoSuchSite)
}

/// The spelling of this attendant used at the site, or their main one.
fn attendant_id(db: &Connection, person: i64, site: Option<&str>) -> Result<i64> {
    db.query_row(
        "SELECT a.id FROM attendant a JOIN site s ON s.id = a.site_id
         WHERE a.person_id = ?1 AND (?2 IS NULL OR s.key = ?2) ORDER BY a.id <> ?1, a.id LIMIT 1",
        params![person, site.map(name_key)],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(StorageError::NoSuchPerson)
}

/// The site and attendant numbers to store for this.
fn place(db: &Connection, about: &About) -> Result<(Option<i64>, Option<i64>)> {
    let site = about.site.as_deref();
    Ok((site.map(|s| site_id(db, s)).transpose()?, about.person.map(|p| attendant_id(db, p, site)).transpose()?))
}

impl Store {
    pub fn extras(&self) -> Result<Extras> {
        let answers = self.answers()?;
        Ok(Extras {
            notes: self.notes()?,
            info: self.info()?,
            volumes: self.volumes()?,
            customs: self.fields()?,
            answers,
            ..Extras::default()
        })
    }

    fn notes(&self) -> Result<Vec<Note>> {
        let mut homes: HashMap<i64, BTreeSet<String>> = HashMap::new();
        let mut q = self.db.prepare("SELECT a.person_id, s.name FROM attendant a JOIN site s ON s.id = a.site_id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            homes.entry(r.get(0)?).or_default().insert(r.get(1)?);
        }
        let mut q = self.db.prepare(
            "SELECT n.id, a.person_id, coalesce(p.name, ''), s.name, n.span, n.body, n.made_at, n.changed_at
             FROM note n LEFT JOIN attendant a ON a.id = n.attendant_id LEFT JOIN attendant p ON p.id = a.person_id
             LEFT JOIN site s ON s.id = n.site_id ORDER BY n.id DESC",
        )?;
        let rows = q
            .query_map([], |r| {
                let person: Option<i64> = r.get(1)?;
                let site: Option<String> = r.get(3)?;
                let places = match (&site, person) {
                    (Some(s), _) => [s.clone()].into(),
                    (None, Some(p)) => homes.get(&p).cloned().unwrap_or_default(),
                    (None, None) => BTreeSet::new(),
                };
                Ok(Note {
                    id: r.get(0)?,
                    about: About { person, site, when: read_span(&r.get::<_, String>(4)?) },
                    attendant: r.get(2)?,
                    places,
                    text: r.get(5)?,
                    made: local(&r.get::<_, String>(6)?),
                    changed: r.get::<_, Option<String>>(7)?.map(|t| local(&t)),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn add_note(&self, about: &About, text: &str) -> Result<i64> {
        let (site, who) = place(&self.db, about)?;
        self.db.execute(
            "INSERT INTO note (site_id, attendant_id, span, body, made_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![site, who, span_text(about.when), text.trim(), now()],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn change_note(&self, id: i64, text: &str) -> Result<()> {
        self.db.execute(
            "UPDATE note SET body = ?2, changed_at = ?3 WHERE id = ?1 AND body <> ?2",
            params![id, text.trim(), now()],
        )?;
        Ok(())
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM note WHERE id = ?1", [id])?;
        Ok(())
    }

    fn info(&self) -> Result<BTreeMap<i64, Info>> {
        let mut out: BTreeMap<i64, Info> = BTreeMap::new();
        // The main spelling comes first, and the others fill what it lacks.
        let mut q = self.db.prepare(
            "SELECT a.person_id, i.hired, i.status FROM info i JOIN attendant a ON a.id = i.attendant_id
             ORDER BY a.id <> a.person_id, a.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let info = out.entry(r.get(0)?).or_default();
            info.hired = info.hired.or(maybe_day(r, 1)?);
            info.status = info.status.or(r.get::<_, Option<String>>(2)?.and_then(|s| meaning(&STATUSES, &s)));
        }
        let mut q = self.db.prepare(
            "SELECT a.person_id, h.kind, h.what, h.from_day, h.to_day FROM happening h
             JOIN attendant a ON a.id = h.attendant_id ORDER BY h.from_day, h.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let info = out.entry(r.get(0)?).or_default();
            let h = Happening { what: r.get(2)?, from: day_at(r, 3)?, to: maybe_day(r, 4)? };
            if r.get::<_, String>(1)? == "site" { info.sites.push(h) } else { info.training.push(h) }
        }
        Ok(out)
    }

    /// Replaces everything known about one attendant, under every spelling.
    pub fn set_info(&mut self, person: i64, info: &Info) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = attendant_id(&tx, person, None)?;
        for table in ["info", "happening"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE attendant_id IN (SELECT id FROM attendant WHERE person_id = ?1)"),
                [person],
            )?;
        }
        if info.hired.is_some() || info.status.is_some() {
            tx.execute(
                "INSERT INTO info (attendant_id, hired, status) VALUES (?1, ?2, ?3)",
                params![id, info.hired.map(|d| d.to_string()), info.status.map(|s| word(&STATUSES, s))],
            )?;
        }
        for (kind, list) in [("training", &info.training), ("site", &info.sites)] {
            for h in list {
                tx.execute(
                    "INSERT INTO happening (attendant_id, kind, what, from_day, to_day) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, kind, h.what.trim(), h.from.to_string(), h.to.map(|d| d.to_string())],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn volumes(&self) -> Result<Vec<Volume>> {
        // Newest first, so the first figure seen for a day is the one that counts.
        let mut q = self.db.prepare(
            "SELECT s.name, a.person_id, coalesce(p.name, ''), v.day, v.kind, v.amount, d.id, d.name, v.place,
                    v.region, v.loading_id IS NOT NULL
             FROM volume v JOIN site s ON s.id = v.site_id LEFT JOIN attendant a ON a.id = v.attendant_id
             LEFT JOIN attendant p ON p.id = a.person_id LEFT JOIN document d ON d.id = v.document_id
             ORDER BY v.id DESC",
        )?;
        let mut rows = q.query([])?;
        let mut out: BTreeMap<_, Volume> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let (site, person, attendant): (String, Option<i64>, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let day = day_at(r, 3)?;
            let figure = Figure { amount: r.get(5)?, origin: origin(r, 6)? };
            let key = (std::cmp::Reverse(day), site.clone(), attendant.clone(), person);
            let v =
                out.entry(key).or_insert(Volume { site, person, attendant, day, transactions: None, dollars: None });
            let slot = if r.get::<_, String>(4)? == "dollars" { &mut v.dollars } else { &mut v.transactions };
            slot.get_or_insert(figure);
        }
        Ok(out.into_values().collect())
    }

    pub fn fields(&self) -> Result<Vec<Custom>> {
        let mut q = self.db.prepare("SELECT id, name, kind, scope FROM field ORDER BY name")?;
        let rows = q
            .query_map([], |r| {
                Ok(Custom {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    kind: meaning(&KINDS, &r.get::<_, String>(2)?).unwrap_or(FieldKind::Text),
                    scope: meaning(&SCOPES, &r.get::<_, String>(3)?).unwrap_or(Scope::Record),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn add_field(&self, name: &str, kind: FieldKind, scope: Scope) -> Result<i64> {
        self.db
            .execute(
                "INSERT INTO field (name, kind, scope) VALUES (?1, ?2, ?3)",
                [name.trim(), word(&KINDS, kind), word(&SCOPES, scope)],
            )
            .map_err(|e| on_duplicate(e, || StorageError::FieldExists(name.trim().to_owned())))?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn rename_field(&self, id: i64, name: &str) -> Result<()> {
        self.db
            .execute("UPDATE field SET name = ?2 WHERE id = ?1", params![id, name.trim()])
            .map_err(|e| on_duplicate(e, || StorageError::FieldExists(name.trim().to_owned())))?;
        Ok(())
    }

    /// Takes its answers with it.
    pub fn delete_field(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM field WHERE id = ?1", [id])?;
        Ok(())
    }

    fn answers(&self) -> Result<HashMap<i64, HashMap<osd_engine::Spot, Answer>>> {
        let fields: HashMap<i64, Custom> = self.fields()?.into_iter().map(|f| (f.id, f)).collect();
        let mut out: HashMap<i64, HashMap<_, Answer>> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT v.field_id, a.person_id, coalesce(s.name, ''), v.day, v.value, d.id, d.name, v.place,
                    v.region, v.loading_id IS NOT NULL
             FROM field_value v LEFT JOIN attendant a ON a.id = v.attendant_id LEFT JOIN site s ON s.id = v.site_id
             LEFT JOIN document d ON d.id = v.document_id ORDER BY v.id DESC",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let Some(f) = fields.get(&id) else { continue };
            let spot = f.scope.spot(r.get(1)?, &r.get::<_, String>(2)?, maybe_day(r, 3)?);
            if let (Some(spot), Some(val)) = (spot, Val::parse(f.kind, &r.get::<_, String>(4)?)) {
                let origin = origin(r, 5)?;
                out.entry(id).or_default().entry(spot).or_insert(Answer { val, origin });
            }
        }
        Ok(out)
    }

    /// Sets or clears one typed figure. Clearing it, a figure read from a
    /// document shows again if there is one.
    pub fn type_in(&mut self, about: &About, what: &Typed, from: Source<'_>) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let day = match about.when {
            When::Day(d) => Some(d),
            _ => None,
        };
        match what {
            Typed::Transactions(_) | Typed::Dollars(_) => {
                let (kind, amount) = match what {
                    Typed::Transactions(n) => ("transactions", *n),
                    Typed::Dollars(c) => ("dollars", c.map(|c| c.0)),
                    Typed::Field(..) => return Ok(()),
                };
                let (site, who) = place(&tx, about)?;
                let site = site.ok_or(StorageError::NoSuchSite)?;
                let day = day.ok_or(StorageError::NeedsDay)?.to_string();
                tx.execute(
                    "DELETE FROM volume WHERE loading_id IS NULL AND site_id = ?1 AND day = ?2 AND kind = ?3
                     AND (attendant_id IN (SELECT id FROM attendant WHERE person_id = ?4)
                          OR ?4 IS NULL AND attendant_id IS NULL)",
                    params![site, day, kind, about.person],
                )?;
                if let Some(n) = amount {
                    tx.execute(
                        "INSERT INTO volume (site_id, attendant_id, day, kind, amount, document_id, place, region)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![site, who, day, kind, n, from.document, from.place.trim(), from.region],
                    )?;
                }
            }
            Typed::Field(field, val) => {
                let scope: String = tx
                    .query_row("SELECT scope FROM field WHERE id = ?1", [field], |r| r.get(0))
                    .optional()?
                    .ok_or(StorageError::NoSuchField)?;
                let scope = meaning(&SCOPES, &scope).unwrap_or(Scope::Record);
                let (site, who, day) = spot_ids(&tx, scope, about, day)?;
                tx.execute(
                    "DELETE FROM field_value WHERE loading_id IS NULL AND field_id = ?1 AND site_id IS ?2 AND day IS ?3
                     AND (attendant_id IN (SELECT id FROM attendant WHERE person_id = ?4)
                          OR ?4 IS NULL AND attendant_id IS NULL)",
                    params![field, site, day, about.person.filter(|_| who.is_some())],
                )?;
                if let Some(v) = val {
                    tx.execute(
                        "INSERT INTO field_value (field_id, site_id, attendant_id, day, value, document_id, place, region)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![field, site, who, day, val_text(v), from.document, from.place.trim(), from.region],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Newest first.
    pub fn documents(&self) -> Result<Vec<DocumentRow>> {
        let mut links: HashMap<i64, Vec<(i64, About)>> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT l.document_id, l.id, a.person_id, s.name, l.span FROM document_link l
             LEFT JOIN attendant a ON a.id = l.attendant_id LEFT JOIN site s ON s.id = l.site_id ORDER BY l.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let about = About { person: r.get(2)?, site: r.get(3)?, when: read_span(&r.get::<_, String>(4)?) };
            links.entry(r.get(0)?).or_default().push((r.get(1)?, about));
        }
        let mut loads: HashMap<i64, Vec<(i64, String, i64)>> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT l.document_id, l.id, l.made_at, (SELECT count(*) FROM volume WHERE loading_id = l.id)
                    + (SELECT count(*) FROM field_value WHERE loading_id = l.id)
             FROM loading l ORDER BY l.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            loads.entry(r.get(0)?).or_default().push((r.get(1)?, local(&r.get::<_, String>(2)?), r.get(3)?));
        }
        let mut pages: HashMap<i64, Vec<PageRow>> = HashMap::new();
        let mut q = self.db.prepare("SELECT document_id, number, state, recipe, body FROM page ORDER BY 1, 2")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let state = meaning(&PAGE_STATES, &r.get::<_, String>(2)?).unwrap_or(PageState::Waiting);
            let page = PageRow { number: r.get(1)?, state, recipe: r.get(3)?, text: r.get(4)? };
            pages.entry(r.get(0)?).or_default().push(page);
        }
        let mut q = self.db.prepare(
            "SELECT d.id, d.name, length(d.content), d.added_at, d.body, d.problem,
                    (SELECT count(*) FROM volume WHERE document_id = d.id AND loading_id IS NULL)
                    + (SELECT count(*) FROM field_value WHERE document_id = d.id AND loading_id IS NULL)
             FROM document d ORDER BY d.id DESC",
        )?;
        let rows = q
            .query_map([], |r| {
                let id = r.get(0)?;
                Ok(DocumentRow {
                    id,
                    name: r.get(1)?,
                    size: r.get(2)?,
                    added: local(&r.get::<_, String>(3)?),
                    text: r.get(4)?,
                    pages: pages.remove(&id).unwrap_or_default(),
                    problem: r.get(5)?,
                    links: links.remove(&id).unwrap_or_default(),
                    loads: loads.remove(&id).unwrap_or_default(),
                    typed: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Stores a file. The same file twice is kept once, and the answer is then
    /// the first one's number and false.
    pub fn add_document(&mut self, name: &str, bytes: &[u8], text: &str, problem: &str) -> Result<(i64, bool)> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = tx.query_row("SELECT id FROM document WHERE sha256 = ?1", [hash], |r| r.get(0)).optional()?;
        if let Some(id) = old {
            return Ok((id, false));
        }
        tx.execute(
            "INSERT INTO document (name, sha256, content, body, problem, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![name, hash, bytes, text, problem, now()],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok((id, true))
    }

    pub fn document_bytes(&self, id: i64) -> Result<Vec<u8>> {
        self.db
            .query_row("SELECT content FROM document WHERE id = ?1", [id], |r| r.get(0))
            .optional()?
            .ok_or(StorageError::NoSuchDocument)
    }

    /// Lists pages that have no text. Ones already listed stay as they are.
    pub fn add_pages(&mut self, document: i64, numbers: &[u32]) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for n in numbers {
            tx.execute(
                "INSERT OR IGNORE INTO page (document_id, number, state) VALUES (?1, ?2, 'waiting')",
                params![document, n],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_page(&self, document: i64, page: &PageRow) -> Result<()> {
        self.db.execute(
            "INSERT INTO page (document_id, number, state, recipe, body) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (document_id, number) DO UPDATE
             SET state = excluded.state, recipe = excluded.recipe, body = excluded.body",
            params![document, page.number, word(&PAGE_STATES, page.state), page.recipe, page.text],
        )?;
        Ok(())
    }

    /// Takes back every table read from it. Typed figures stay, without a source.
    pub fn delete_document(&mut self, id: i64) -> Result<()> {
        self.take_back("DELETE FROM document WHERE id = ?1", id)?;
        self.db.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn link_document(&self, id: i64, about: &About) -> Result<()> {
        let (site, who) = place(&self.db, about)?;
        self.db.execute(
            "INSERT INTO document_link (document_id, site_id, attendant_id, span)
             SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM document_link
                 WHERE document_id = ?1 AND site_id IS ?2 AND attendant_id IS ?3 AND span = ?4)",
            params![id, site, who, span_text(about.when)],
        )?;
        Ok(())
    }

    pub fn unlink_document(&self, link: i64) -> Result<()> {
        self.db.execute("DELETE FROM document_link WHERE id = ?1", [link])?;
        Ok(())
    }

    fn pairs(&self, sql: &str) -> Result<Vec<(String, String)>> {
        let mut q = self.db.prepare(sql)?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Compares a table with what is here, and changes nothing.
    pub fn plan_load(&self, rows: &[GivenRow]) -> Result<LoadPlan> {
        let extras = self.extras()?;
        let volumes: HashMap<_, _> = extras.volumes.iter().map(|v| ((v.site.as_str(), v.person, v.day), v)).collect();
        let mut sites: HashMap<String, String> = HashMap::new();
        let mut people: HashMap<(String, String), i64> = HashMap::new();
        for (key, name) in self.pairs("SELECT key, name FROM site")? {
            sites.insert(key, name);
        }
        let mut q =
            self.db.prepare("SELECT s.key, a.key, a.person_id FROM attendant a JOIN site s ON s.id = a.site_id")?;
        let mut found = q.query([])?;
        while let Some(r) = found.next()? {
            people.insert((r.get(0)?, r.get(1)?), r.get(2)?);
        }
        let mut plan = LoadPlan::default();
        for row in rows {
            let key = name_key(&row.site);
            let site = sites.get(&key).cloned();
            let person = row.attendant.as_ref().and_then(|name| people.get(&(key, name_key(name))).copied());
            let (Some(site), true) = (site, person.is_some() == row.attendant.is_some()) else {
                plan.unknown.insert((row.site.clone(), row.attendant.clone()));
                plan.skipped += row.values.len();
                continue;
            };
            for (given, _) in &row.values {
                let volume = || volumes.get(&(site.as_str(), person, row.day?)).copied();
                let count = |f: Option<&Figure>| f.map(|f| f.amount.to_string());
                let (what, old, new) = match given {
                    Given::Transactions(n) => (
                        "transactions".to_owned(),
                        count(volume().and_then(|v| v.transactions.as_ref())),
                        n.to_string(),
                    ),
                    Given::Dollars(c) => (
                        "dollar volume".to_owned(),
                        volume().and_then(|v| v.dollars.as_ref()).map(|f| Cents(f.amount).to_string()),
                        c.to_string(),
                    ),
                    Given::Field(id, val) => {
                        let Some(f) = extras.custom(*id) else { continue };
                        let spot = f.scope.spot(person, &site, row.day);
                        let old = spot.and_then(|s| extras.answer(*id, &s)).map(|a| a.val.to_string());
                        (f.name.clone(), old, val.to_string())
                    }
                };
                match old {
                    None => plan.new += 1,
                    Some(old) if old == new => plan.same += 1,
                    Some(old) => {
                        let who = row.attendant.iter().cloned().chain([site.clone()]);
                        let day = row.day.map(|d| d.format("%b %-d, %Y").to_string());
                        let about: Vec<_> = who.chain(day).chain([what]).collect();
                        plan.changed.push((about.join(", "), old, new));
                    }
                }
            }
        }
        Ok(plan)
    }

    /// Saves a table read from a document. All of it goes in, or none.
    /// `add_unknown` makes new sites and attendants, and otherwise their rows
    /// are left out. `regions` says which part of a scanned page each place is.
    pub fn load(
        &mut self,
        document: i64,
        rows: &[GivenRow],
        add_unknown: bool,
        regions: &HashMap<String, String>,
        mut progress: impl FnMut(f32) -> bool,
    ) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO loading (document_id, made_at) VALUES (?1, ?2)", params![document, now()])?;
        let loading = tx.last_insert_rowid();
        let scopes: HashMap<i64, Scope> = {
            let mut q = tx.prepare("SELECT id, scope FROM field")?;
            q.query_map([], |r| Ok((r.get(0)?, meaning(&SCOPES, &r.get::<_, String>(1)?).unwrap_or(Scope::Record))))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut ids = Ids::default();
        for (i, row) in rows.iter().enumerate() {
            if i % 256 == 0 && !progress(i as f32 / rows.len() as f32) {
                return Err(StorageError::Cancelled);
            }
            if !add_unknown {
                let known = tx
                    .prepare_cached(
                        "SELECT 1 FROM site s WHERE s.key = ?1 AND (?2 IS NULL OR EXISTS (
                             SELECT 1 FROM attendant a WHERE a.site_id = s.id AND a.key = ?2))",
                    )?
                    .exists(params![name_key(&row.site), row.attendant.as_deref().map(name_key)])?;
                if !known {
                    continue;
                }
            }
            let site = ids.site(&tx, &row.site)?;
            let who = row.attendant.as_deref().map(|a| ids.attendant(&tx, &row.site, a)).transpose()?;
            let day = row.day.map(|d| d.to_string());
            for (given, at) in &row.values {
                let region = regions.get(at).map_or("", String::as_str);
                let (kind, amount) = match given {
                    Given::Transactions(n) => ("transactions", *n),
                    Given::Dollars(c) => ("dollars", c.0),
                    Given::Field(id, val) => {
                        let scope = scopes.get(id).copied().ok_or(StorageError::NoSuchField)?;
                        let (site, who, day) = match scope {
                            Scope::Attendant => (None, who, None),
                            Scope::Site => (Some(site), None, None),
                            Scope::Day => (Some(site), None, day.clone()),
                            Scope::Record => (Some(site), who, day.clone()),
                        };
                        tx.prepare_cached(
                            "INSERT INTO field_value
                                 (field_id, site_id, attendant_id, day, value, loading_id, document_id, place, region)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        )?
                        .execute(params![
                            id,
                            site,
                            who,
                            day,
                            val_text(val),
                            loading,
                            document,
                            at,
                            region
                        ])?;
                        continue;
                    }
                };
                tx.prepare_cached(
                    "INSERT INTO volume (site_id, attendant_id, day, kind, amount, loading_id, document_id, place, region)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )?
                .execute(params![site, who, day, kind, amount, loading, document, at, region])?;
            }
        }
        if !progress(1.0) {
            return Err(StorageError::Cancelled);
        }
        tx.commit()?;
        Ok(())
    }

    /// Undoes [`Self::load`]. Figures it covered come back.
    pub fn undo_load(&mut self, loading: i64) -> Result<()> {
        self.take_back("DELETE FROM loading WHERE id = ?1", loading)
    }

    fn take_back(&mut self, sql: &str, id: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(sql, [id])?;
        drop_unused(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

type SpotIds = (Option<i64>, Option<i64>, Option<String>);

/// The site, attendant and day to store for a field's answer.
fn spot_ids(tx: &Transaction<'_>, scope: Scope, about: &About, day: Option<NaiveDate>) -> Result<SpotIds> {
    let (site, who) = place(tx, about)?;
    let day = || Ok::<_, StorageError>(Some(day.ok_or(StorageError::NeedsDay)?.to_string()));
    let site = site.ok_or(StorageError::NoSuchSite);
    let who = who.ok_or(StorageError::NoSuchPerson);
    Ok(match scope {
        Scope::Attendant => (None, Some(who?), None),
        Scope::Site => (Some(site?), None, None),
        Scope::Day => (Some(site?), None, day()?),
        Scope::Record => (Some(site?), Some(who?), day()?),
    })
}

fn origin(r: &Row<'_>, at: usize) -> rusqlite::Result<Origin> {
    Ok(Origin {
        document: r.get::<_, Option<i64>>(at)?.zip(r.get(at + 1)?),
        place: r.get(at + 2)?,
        region: r.get(at + 3)?,
        loaded: r.get(at + 4)?,
    })
}

/// Tables that hold what the user added about an attendant, then about a site.
const ABOUT_PEOPLE: [&str; 6] = ["note", "document_link", "info", "happening", "volume", "field_value"];
const ABOUT_SITES: [&str; 4] = ["note", "document_link", "volume", "field_value"];

/// Drops names that nothing refers to any more. Anything the user added keeps
/// its attendant and site.
pub(crate) fn drop_unused(tx: &Transaction<'_>) -> Result<()> {
    let nothing = |tables: &[&str], column: &str, owner: &str| {
        tables
            .iter()
            .map(|t| format!("NOT EXISTS (SELECT 1 FROM {t} WHERE {column} = {owner}.id)"))
            .collect::<Vec<_>>()
            .join(" AND ")
    };
    let people: Vec<_> = ["entry", "comment"].into_iter().chain(ABOUT_PEOPLE).collect();
    // An attendant others are joined to is still in use.
    tx.execute(
        &format!(
            "DELETE FROM attendant WHERE {} AND NOT EXISTS (
                 SELECT 1 FROM attendant o WHERE o.person_id = attendant.id AND o.id <> attendant.id AND NOT ({}))",
            nothing(&people, "attendant_id", "attendant"),
            nothing(&people, "attendant_id", "o"),
        ),
        [],
    )?;
    let sites: Vec<_> = ["attendant", "site_day", "comment", "covered"].into_iter().chain(ABOUT_SITES).collect();
    tx.execute(&format!("DELETE FROM site WHERE {}", nothing(&sites, "site_id", "site")), [])?;
    Ok(())
}

/// Removes what the user added about made-up names that only the sample had.
pub(crate) fn forget_sample(tx: &Transaction<'_>, people: &[i64], sites: &[i64]) -> Result<()> {
    for (ids, tables, column, used) in [
        (people, &ABOUT_PEOPLE[..], "attendant_id", &["entry", "comment"][..]),
        (sites, &ABOUT_SITES[..], "site_id", &["entry JOIN attendant a ON a.id = attendant_id", "site_day", "comment"]),
    ] {
        for id in ids {
            let mut in_use = false;
            for t in used {
                in_use |= tx.prepare_cached(&format!("SELECT 1 FROM {t} WHERE {column} = ?1"))?.exists([id])?;
            }
            if !in_use {
                for t in tables {
                    tx.execute(&format!("DELETE FROM {t} WHERE {column} = ?1"), [id])?;
                }
            }
        }
    }
    Ok(())
}
