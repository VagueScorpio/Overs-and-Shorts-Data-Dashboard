//! What an import would change, before anything is changed.

use crate::{NameAnswer, Result, Store, day_at};
use chrono::NaiveDate;
use osd_engine::{Cents, CommentKind, Dataset, name_key};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub site: String,
    pub attendant: String,
    pub day: NaiveDate,
    /// `None` if there was no figure before.
    pub old: Option<Cents>,
    /// `None` if there is no figure now.
    pub new: Option<Cents>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: usize,
    pub same: usize,
    pub changed: Vec<Change>,
    /// Figures in the app, for days the files cover, that the files do not
    /// have. Zeros are left out, since blank and zero mean the same.
    pub missing: Vec<Change>,
    pub receipts_added: usize,
    pub receipts_changed: usize,
    pub receipts_missing: usize,
    pub comments_added: usize,
    pub comments_missing: usize,
}

impl Changes {
    /// True if importing would make no difference.
    pub fn is_empty(&self) -> bool {
        let quiet = Changes { same: self.same, ..Changes::default() };
        *self == quiet
    }
    /// True if importing would alter or hide something already here.
    pub fn touches_old(&self) -> bool {
        !self.changed.is_empty()
            || !self.missing.is_empty()
            || self.receipts_changed + self.receipts_missing + self.comments_missing > 0
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Who {
    Known(i64),
    New(String),
}

type Said = (String, Option<Who>, NaiveDate, bool, String, String);

impl Store {
    pub fn compare(&self, data: &Dataset, answers: &[NameAnswer]) -> Result<Changes> {
        // Spellings already in the database, and who each belongs to.
        let mut known: HashMap<(String, String), i64> = HashMap::new();
        let mut q =
            self.db.prepare("SELECT s.key, a.key, a.person_id FROM attendant a JOIN site s ON s.id = a.site_id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            known.insert((r.get(0)?, r.get(1)?), r.get(2)?);
        }
        let joined: HashMap<(String, String), String> = answers
            .iter()
            .filter(|a| a.same)
            .map(|a| ((name_key(&a.site), name_key(&a.name)), name_key(&a.other)))
            .collect();
        let who = |site: &str, name: &str| {
            let mut key = (name_key(site), name_key(name));
            // Answers can chain, but never more times than there are answers.
            for _ in 0..=joined.len() {
                match joined.get(&key) {
                    Some(other) => key.1.clone_from(other),
                    None => break,
                }
            }
            match known.get(&key) {
                Some(id) => Who::Known(*id),
                None => Who::New(key.1),
            }
        };

        let covered: HashSet<(String, NaiveDate)> = data
            .covered
            .iter()
            .map(|(s, d)| (name_key(s), *d))
            .chain(data.entries.iter().map(|e| (name_key(&e.site), e.day)))
            .chain(data.site_days.iter().map(|d| (name_key(&d.site), d.day)))
            .chain(data.comments.iter().map(|c| (name_key(&c.site), c.day)))
            .collect();
        let mut out = Changes::default();

        let mut old: HashMap<(String, Who, NaiveDate), (Cents, String, String)> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT s.key, a.person_id, e.day, e.cents, s.name, p.name FROM entry e
             JOIN attendant a ON a.id = e.attendant_id JOIN attendant p ON p.id = a.person_id
             JOIN site s ON s.id = a.site_id WHERE e.live",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let at: (String, NaiveDate) = (r.get(0)?, day_at(r, 2)?);
            if covered.contains(&at) {
                let cents = Cents(r.get(3)?);
                let found = old.entry((at.0, Who::Known(r.get(1)?), at.1)).or_insert((cents, r.get(4)?, r.get(5)?));
                // Two joined names can share a day if one of them is zero.
                if found.0 == Cents::ZERO {
                    found.0 = cents;
                }
            }
        }
        for e in &data.entries {
            let key = (name_key(&e.site), who(&e.site, &e.attendant), e.day);
            match old.remove(&key) {
                None => out.added += 1,
                Some((before, ..)) if before == e.amount => out.same += 1,
                Some((before, site, attendant)) => {
                    out.changed.push(Change { site, attendant, day: e.day, old: Some(before), new: Some(e.amount) });
                }
            }
        }
        out.missing = old
            .into_iter()
            .filter(|(_, (cents, ..))| *cents != Cents::ZERO)
            .map(|((_, _, day), (cents, site, attendant))| Change { site, attendant, day, old: Some(cents), new: None })
            .collect();
        for list in [&mut out.changed, &mut out.missing] {
            list.sort_by(|a, b| (a.day, &a.site, &a.attendant).cmp(&(b.day, &b.site, &b.attendant)));
        }

        let mut old: HashMap<(String, NaiveDate), (i64, i64)> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT s.key, d.day, d.cash_cents, d.card_cents FROM site_day d JOIN site s ON s.id = d.site_id WHERE d.live",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            old.insert((r.get(0)?, day_at(r, 1)?), (r.get(2)?, r.get(3)?));
        }
        old.retain(|at, _| covered.contains(at));
        for d in &data.site_days {
            match old.remove(&(name_key(&d.site), d.day)) {
                None => out.receipts_added += 1,
                Some(before) if before == (d.cash.0, d.card.0) => {}
                Some(_) => out.receipts_changed += 1,
            }
        }
        out.receipts_missing = old.values().filter(|v| **v != (0, 0)).count();

        let mut old: HashMap<Said, usize> = HashMap::new();
        let mut q = self.db.prepare(
            "SELECT s.key, a.person_id, c.day, c.kind = 'note', c.author, c.body FROM comment c
             JOIN site s ON s.id = c.site_id LEFT JOIN attendant a ON a.id = c.attendant_id WHERE c.live",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let at: (String, NaiveDate) = (r.get(0)?, day_at(r, 2)?);
            if covered.contains(&at) {
                let person = r.get::<_, Option<i64>>(1)?.map(Who::Known);
                *old.entry((at.0, person, at.1, r.get(3)?, r.get(4)?, r.get(5)?)).or_default() += 1;
            }
        }
        for c in &data.comments {
            let person = c.attendant.as_deref().map(|a| who(&c.site, a));
            let note = c.kind == CommentKind::Note;
            match old.get_mut(&(name_key(&c.site), person, c.day, note, c.author.clone(), c.text.clone())) {
                Some(n) if *n > 0 => *n -= 1,
                _ => out.comments_added += 1,
            }
        }
        out.comments_missing = old.values().sum();
        Ok(out)
    }
}
