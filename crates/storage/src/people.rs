//! Who is who. Names are only ever joined by the user, and can be parted again.

use crate::{NameAnswer, Result, StorageError, Store, refresh};
use osd_engine::name_key;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonRow {
    pub id: i64,
    pub site: String,
    /// As spelled in the files.
    pub name: String,
    pub records: i64,
    pub errors: i64,
    /// The name and site this one was joined to, if any.
    pub joined_to: Option<(String, String)>,
}

impl Store {
    /// Every name in the database, by site.
    pub fn people(&self) -> Result<Vec<PersonRow>> {
        let mut q = self.db.prepare(
            "SELECT a.id, s.name, a.name, count(e.id), coalesce(sum(e.cents <> 0), 0), p.name, ps.name
             FROM attendant a JOIN site s ON s.id = a.site_id
             LEFT JOIN entry e ON e.attendant_id = a.id AND e.live
             LEFT JOIN attendant p ON p.id = a.same_as LEFT JOIN site ps ON ps.id = p.site_id
             GROUP BY a.id ORDER BY s.name COLLATE NOCASE, a.name COLLATE NOCASE",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok(PersonRow {
                    id: r.get(0)?,
                    site: r.get(1)?,
                    name: r.get(2)?,
                    records: r.get(3)?,
                    errors: r.get(4)?,
                    joined_to: r.get::<_, Option<String>>(5)?.zip(r.get(6)?),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Joins `id` to `other`, whose name both then show. Works across sites.
    /// Refused if both have a figure at one site on one day.
    pub fn join(&mut self, id: i64, other: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        join(&tx, id, other)?;
        refresh(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Undoes [`Self::join`].
    pub fn part(&mut self, id: i64) -> Result<()> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE attendant SET same_as = NULL WHERE id = ?1", [id])?;
        refresh(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Pairs the user already said are different people, as (site, name, name).
    pub fn known_different(&self) -> Result<Vec<(String, String, String)>> {
        let mut q = self.db.prepare(
            "SELECT s.name, a.name, b.name FROM not_same n JOIN attendant a ON a.id = n.a
             JOIN attendant b ON b.id = n.b JOIN site s ON s.id = a.site_id",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}

fn root(tx: &Transaction<'_>, id: i64) -> Result<i64> {
    tx.query_row(
        "WITH RECURSIVE up(id, same_as) AS (
             SELECT id, same_as FROM attendant WHERE id = ?1
             UNION SELECT a.id, a.same_as FROM attendant a JOIN up ON a.id = up.same_as
         ) SELECT id FROM up WHERE same_as IS NULL",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(StorageError::NoSuchPerson)
}

/// Links group to group, so parting them later brings back both as they were.
fn join(tx: &Transaction<'_>, id: i64, other: i64) -> Result<()> {
    let (from, to) = (root(tx, id)?, root(tx, other)?);
    if from != to {
        tx.execute("UPDATE attendant SET same_as = ?2 WHERE id = ?1", [from, to])?;
        tx.execute("DELETE FROM not_same WHERE (a, b) IN ((?1, ?2), (?2, ?1))", [id.min(other), id.max(other)])?;
    }
    Ok(())
}

pub(crate) fn apply_answers(tx: &Transaction<'_>, answers: &[NameAnswer]) -> Result<()> {
    let find = |site: &str, name: &str| {
        tx.query_row(
            "SELECT a.id FROM attendant a JOIN site s ON s.id = a.site_id WHERE s.key = ?1 AND a.key = ?2",
            params![name_key(site), name_key(name)],
            |r| r.get::<_, i64>(0),
        )
        .optional()
    };
    for a in answers {
        let (Some(id), Some(other)) = (find(&a.site, &a.name)?, find(&a.site, &a.other)?) else { continue };
        if a.same {
            join(tx, id, other)?;
        } else if id != other {
            tx.execute("INSERT OR IGNORE INTO not_same (a, b) VALUES (?1, ?2)", [id.min(other), id.max(other)])?;
        }
    }
    Ok(())
}
