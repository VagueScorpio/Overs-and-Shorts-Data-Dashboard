//! Loads everything in view, for the engine to work with.

use crate::{Result, Store, day_at};
use osd_engine::{Books, Cents, CommentKind, Receipt, Record, Remark};
use std::collections::{BTreeMap, BTreeSet, HashMap};

impl Store {
    pub fn books(&self) -> Result<Books> {
        let remarks = self.remarks()?;
        let mut texts: HashMap<_, Vec<&str>> = HashMap::new();
        for r in &remarks {
            if let Some(person) = r.person {
                texts.entry((person, r.site.as_str(), r.day)).or_default().push(&r.text);
            }
        }
        let mut records = self.entries()?;
        for r in &mut records {
            if let Some(t) = texts.get(&(r.person, r.site.as_str(), r.day)) {
                r.comment = t.join(" | ");
            }
        }
        let mut books =
            Books { records, receipts: self.receipts()?, remarks, covered: self.covered()?, ..Books::default() };
        books.set_extras(self.extras()?);
        Ok(books)
    }

    /// Newest first. Comments are filled in by [`Self::books`].
    pub fn entries(&self) -> Result<Vec<Record>> {
        let mut q = self.db.prepare(
            "SELECT e.id, a.person_id, e.day, s.name, p.name, e.cents, f.name, e.tab, e.cell
             FROM entry e JOIN attendant a ON a.id = e.attendant_id JOIN site s ON s.id = a.site_id
             JOIN attendant p ON p.id = a.person_id JOIN source_file f ON f.id = e.file_id
             WHERE e.live ORDER BY e.day DESC, s.name, p.name",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok(Record {
                    id: r.get(0)?,
                    person: r.get(1)?,
                    day: day_at(r, 2)?,
                    site: r.get(3)?,
                    attendant: r.get(4)?,
                    amount: Cents(r.get(5)?),
                    comment: String::new(),
                    note: String::new(),
                    file: r.get(6)?,
                    tab: r.get(7)?,
                    cell: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    fn receipts(&self) -> Result<Vec<Receipt>> {
        let mut q = self.db.prepare(
            "SELECT d.day, s.name, d.cash_cents, d.card_cents, f.name, d.tab, d.cell, d.card_cells
             FROM site_day d JOIN site s ON s.id = d.site_id JOIN source_file f ON f.id = d.file_id
             WHERE d.live ORDER BY d.day DESC, s.name",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok(Receipt {
                    day: day_at(r, 0)?,
                    site: r.get(1)?,
                    cash: Cents(r.get(2)?),
                    card: Cents(r.get(3)?),
                    file: r.get(4)?,
                    tab: r.get(5)?,
                    cash_cell: r.get(6)?,
                    card_cells: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    fn remarks(&self) -> Result<Vec<Remark>> {
        let mut q = self.db.prepare(
            "SELECT c.day, s.name, a.person_id, coalesce(p.name, ''), c.kind, c.author, c.body, f.name, c.tab, c.cell
             FROM comment c JOIN site s ON s.id = c.site_id JOIN source_file f ON f.id = c.file_id
             LEFT JOIN attendant a ON a.id = c.attendant_id LEFT JOIN attendant p ON p.id = a.person_id
             WHERE c.live ORDER BY c.day DESC, s.name, p.name, c.id",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok(Remark {
                    day: day_at(r, 0)?,
                    site: r.get(1)?,
                    person: r.get(2)?,
                    attendant: r.get(3)?,
                    kind: if r.get::<_, String>(4)? == "note" { CommentKind::Note } else { CommentKind::Threaded },
                    author: r.get(5)?,
                    text: r.get(6)?,
                    file: r.get(7)?,
                    tab: r.get(8)?,
                    cell: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    fn covered(&self) -> Result<BTreeMap<String, BTreeSet<chrono::NaiveDate>>> {
        let mut out: BTreeMap<String, BTreeSet<_>> = BTreeMap::new();
        let mut q = self
            .db
            .prepare("SELECT DISTINCT s.name, c.day FROM covered c JOIN site s ON s.id = c.site_id ORDER BY 1, 2")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let site: String = r.get(0)?;
            out.entry(site).or_default().insert(day_at(r, 1)?);
        }
        Ok(out)
    }
}
