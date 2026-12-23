//! Reads counts and the user's own fields from a plain table: one heading row,
//! then one row for each day or attendant.

use crate::book::{Cell, Tab, Value};
use crate::reading::show;
use chrono::NaiveDate;
use osd_engine::{Cents, Custom, FieldKind, Given, GivenRow, Scope, Val, cell_name, name_key, read_date};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// What a column holds.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Role {
    Date,
    Site,
    Attendant,
    Transactions,
    Dollars,
    /// One of the user's own fields.
    Field(i64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableMap {
    /// The row with the headings, counted from 0. Figures start below it.
    pub heading: u32,
    pub roles: BTreeMap<u16, Role>,
    /// For a table about one site, with no column for it.
    pub site: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableRead {
    pub rows: Vec<GivenRow>,
    /// The cell, and why its figure was left out.
    pub problems: Vec<(String, String)>,
}

impl TableMap {
    fn column(&self, role: Role) -> Option<u16> {
        self.roles.iter().find(|(_, r)| **r == role).map(|(c, _)| *c)
    }

    /// What is still missing before the table can be read.
    pub fn problems(&self, fields: &[Custom]) -> Vec<String> {
        let mut out = Vec::new();
        let has = |role| self.column(role).is_some();
        if !has(Role::Site) && self.site.is_none() {
            out.push("Say which column has the site, or choose one site for the whole table.".to_owned());
        }
        let mut values = 0;
        for role in self.roles.values() {
            let (name, scope) = match role {
                Role::Transactions => ("Transactions", Scope::Day),
                Role::Dollars => ("Dollar volume", Scope::Day),
                Role::Field(id) => match fields.iter().find(|f| f.id == *id) {
                    Some(f) => (f.name.as_str(), f.scope),
                    None => continue,
                },
                _ => continue,
            };
            values += 1;
            if matches!(scope, Scope::Day | Scope::Record) && !has(Role::Date) {
                out.push(format!("{name} needs a column with the date."));
            }
            if matches!(scope, Scope::Attendant | Scope::Record) && !has(Role::Attendant) {
                out.push(format!("{name} needs a column with the attendant."));
            }
        }
        if values == 0 {
            out.push("Say which column has the figures to read.".to_owned());
        }
        out
    }
}

/// Anything unclear is left out and reported, never guessed.
pub fn read_table(tab: &Tab, map: &TableMap, fields: &[Custom]) -> TableRead {
    let mut out = TableRead::default();
    let mut rows: BTreeMap<u32, BTreeMap<u16, &Cell>> = BTreeMap::new();
    for ((row, col), cell) in tab.cells.range((map.heading + 1, 0)..) {
        if map.roles.contains_key(col) {
            rows.entry(*row).or_default().insert(*col, cell);
        }
    }
    // Where each figure was first seen, to catch rows that say the same thing.
    type Key = (Scope, String, String, Option<NaiveDate>, Role2);
    let mut seen: HashMap<Key, (usize, usize)> = HashMap::new();
    let mut twice: Vec<(usize, usize)> = Vec::new();
    for (row, cells) in rows {
        let at = |col: u16| format!("{} › {}", tab.name, cell_name(row, col));
        let words = |role| -> Option<String> {
            let text = show(map.column(role).and_then(|c| cells.get(&c))?)?;
            Some(text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty())
        };
        let is_figure = |r: &Role| !matches!(r, Role::Date | Role::Site | Role::Attendant);
        if !cells.keys().any(|c| is_figure(&map.roles[c])) {
            continue;
        }
        let mut skip = |col: u16, why: &str| out.problems.push((at(col), why.to_owned()));
        let Some(site) = words(Role::Site).or_else(|| map.site.clone()) else {
            skip(map.column(Role::Site).unwrap_or(0), "There is no site here, so this row was left out.");
            continue;
        };
        let day = match map.column(Role::Date) {
            None => None,
            Some(col) => match cells.get(&col).and_then(|c| date(c)) {
                Some(d) => Some(d),
                None => {
                    skip(col, "This is not a date such as 3/14/2024, so this row was left out.");
                    continue;
                }
            },
        };
        let attendant = words(Role::Attendant);
        if let (Some(col), None) = (map.column(Role::Attendant), &attendant) {
            skip(col, "There is no attendant here, so this row was left out.");
            continue;
        }
        let mut values = Vec::new();
        for (col, cell) in &cells {
            let role = map.roles[col];
            let (scope, read) = match role {
                Role::Date | Role::Site | Role::Attendant => continue,
                Role::Transactions => (Scope::Record, whole(cell).map(|n| n.map(Given::Transactions))),
                Role::Dollars => (Scope::Record, dollars(cell).map(|c| c.map(Given::Dollars))),
                Role::Field(id) => match fields.iter().find(|f| f.id == id) {
                    Some(f) => (f.scope, answer(cell, f.kind).map(|v| v.map(|v| Given::Field(id, v)))),
                    None => continue,
                },
            };
            match read {
                Ok(None) => {}
                Err(why) => skip(*col, why),
                Ok(Some(given)) => {
                    let who = attendant.as_deref().map(name_key).unwrap_or_default();
                    let key = match scope {
                        Scope::Attendant => (scope, name_key(&site), who, None, Role2(role)),
                        Scope::Site => (scope, name_key(&site), String::new(), None, Role2(role)),
                        Scope::Day => (scope, name_key(&site), String::new(), day, Role2(role)),
                        Scope::Record => (scope, name_key(&site), who, day, Role2(role)),
                    };
                    let here = (out.rows.len(), values.len());
                    match seen.get(&key) {
                        None => {
                            seen.insert(key, here);
                            values.push((given, at(*col)));
                        }
                        // Facts about a person or site often repeat down a table.
                        Some((r, v)) => {
                            let first: &(Given, String) =
                                if *r == out.rows.len() { &values[*v] } else { &out.rows[*r].values[*v] };
                            if first.0 != given || matches!(role, Role::Transactions | Role::Dollars) {
                                skip(*col, &format!("{} is about the same thing, so neither was used.", first.1));
                                twice.push((*r, *v));
                            }
                        }
                    }
                }
            }
        }
        out.rows.push(GivenRow { site, attendant, day, values });
    }
    twice.sort_unstable();
    twice.dedup();
    for (r, v) in twice.into_iter().rev() {
        out.rows[r].values.remove(v);
    }
    out.rows.retain(|r| !r.values.is_empty());
    out
}

/// A role that can be looked up.
#[derive(PartialEq, Eq)]
struct Role2(Role);

impl std::hash::Hash for Role2 {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        std::mem::discriminant(&self.0).hash(h);
        if let Role::Field(id) = self.0 {
            id.hash(h);
        }
    }
}

fn date(cell: &Cell) -> Option<NaiveDate> {
    match &cell.value {
        Value::Day(d) => Some(*d),
        Value::Text(t) => read_date(t),
        _ => None,
    }
}

fn is_blank(t: &str) -> bool {
    matches!(t.trim(), "" | "-" | "–" | "—")
}

type Read<T> = Result<Option<T>, &'static str>;

fn whole(cell: &Cell) -> Read<i64> {
    const WHY: &str = "This is not a whole number of zero or more, so it was left out.";
    match &cell.value {
        Value::Number(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 1e12 => Ok(Some(*n as i64)),
        Value::Text(t) if is_blank(t) => Ok(None),
        Value::Text(t) => whole_number(t).map(Some).ok_or(WHY),
        _ => Err(WHY),
    }
}

/// `1,250`. Signs and decimals are refused.
pub fn whole_number(text: &str) -> Option<i64> {
    let digits = text.trim().replace(',', "");
    let fits = (1..=12).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    fits.then(|| digits.parse().ok())?
}

fn dollars(cell: &Cell) -> Read<Cents> {
    const WHY: &str = "This is not an amount of zero or more, so it was left out.";
    let read = match &cell.value {
        Value::Number(n) => Cents::from_dollars(*n),
        Value::Text(t) if is_blank(t) => return Ok(None),
        Value::Text(t) => Cents::parse(t),
        _ => return Err(WHY),
    };
    read.ok().filter(|c| !c.is_short()).map(Some).ok_or(WHY)
}

fn answer(cell: &Cell, kind: FieldKind) -> Read<Val> {
    let why = match kind {
        FieldKind::Text => "This cannot be read, so it was left out.",
        FieldKind::Number => "This is not a number with up to 4 decimals, so it was left out.",
        FieldKind::Date => "This is not a date such as 3/14/2024, so it was left out.",
        FieldKind::YesNo => "This is not yes or no, so it was left out.",
    };
    let val = match (&cell.value, kind) {
        (Value::Error(_) | Value::NoResult, _) => None,
        (_, FieldKind::Date) => date(cell).map(Val::Date),
        // Numbers in a spreadsheet carry tiny errors far past the fourth decimal.
        (Value::Number(n), FieldKind::Number) => {
            let size = n * 10_000.0;
            let near = (size - size.round()).abs() < 1e-6 * size.abs().max(1.0) && size.abs() < 9e15;
            near.then(|| Val::Number(size.round() as i64))
        }
        _ => {
            let text = show(cell).unwrap_or_default();
            if text.trim().is_empty() {
                return Ok(None);
            }
            Val::parse(kind, &text)
        }
    };
    val.map(Some).ok_or(why)
}

/// The row that looks most like headings: the first with the most words in it,
/// among the first 20.
pub fn guess_heading(tab: &Tab) -> u32 {
    let mut words: BTreeMap<u32, usize> = BTreeMap::new();
    for ((row, _), cell) in tab.cells.range(..(20, 0)) {
        *words.entry(*row).or_default() += usize::from(matches!(cell.value, Value::Text(_)));
    }
    words.into_iter().rev().max_by_key(|(_, n)| *n).map_or(0, |(row, _)| row)
}
