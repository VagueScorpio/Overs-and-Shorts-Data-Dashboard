//! Made-up data for tests and demos. Every name and site here is invented.
//!
//! The workbooks follow the generic example layout: dates in column A, names in
//! rows 3 and 4, daily rows 5 to 35, net / shorts / overs in rows 36 to 38,
//! cash in column X and card totals in Y to AD.

use crate::model::{CellRef, Comment, CommentKind, Dataset, Entry, SiteDay, SourceFile, cell_name};
use crate::{Cents, Summary};
use chrono::{Datelike, NaiveDate};
use rust_xlsxwriter::{Color, Format, Formula, Note, Workbook, XlsxError};

const FIRST: [&str; 20] = [
    "Aster", "Birch", "Cedar", "Dune", "Ember", "Fern", "Garnet", "Hazel", "Indigo", "Juniper", "Kestrel", "Linden",
    "Maple", "Nova", "Onyx", "Pebble", "Quill", "Rowan", "Sage", "Tansy",
];
const LAST: [&str; 17] = [
    "Testwell",
    "Samplefield",
    "Mockridge",
    "Fakenham",
    "Demoson",
    "Placeholt",
    "Stubbs-Test",
    "Exampleby",
    "Dummond",
    "Trialton",
    "Fixturely",
    "Protoman",
    "Draftley",
    "Specimen",
    "Patternby",
    "Modelgate",
    "Synthwick",
];
const SITES: [&str; 6] = ["Alder Demo", "Bluff Demo", "Cove Demo", "Delta Demo", "Elm Demo", "Fjord Demo"];
const NOTES: [&str; 6] = [
    "Recounted twice, same result",
    "Till opened late",
    "Wrong change given on one sale",
    "Refund entered on the next day",
    "Drawer swapped at noon",
    "Coin roll was miscounted",
];

const DAY_ROW: u32 = 4;
const CASH_COL: u16 = 23;
const CARD_COLS: u16 = 6;
/// Columns B to W.
pub const MAX_PER_SITE: usize = 22;

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub seed: u64,
    pub sites: usize,
    pub attendants: usize,
    pub first_year: i32,
    pub years: usize,
}

impl Plan {
    /// The size the speed target is measured against.
    pub const FULL: Plan = Plan { seed: 7, sites: 4, attendants: 50, first_year: 2021, years: 5 };
    pub const SMALL: Plan = Plan { seed: 7, sites: 2, attendants: 6, first_year: 2024, years: 1 };
}

#[derive(Debug, thiserror::Error)]
pub enum SyntheticError {
    #[error("the sample data plan is not possible: {0}")]
    BadPlan(&'static str),
    #[error("could not build a sample workbook: {0}")]
    Workbook(#[from] XlsxError),
    #[error("cancelled")]
    Cancelled,
}

/// SplitMix64: tiny and repeatable. For sample data only, never for security.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

struct Person {
    first: &'static str,
    last: &'static str,
    /// How often this person has an error, in percent of days worked.
    error_rate: u64,
}

/// The same plan always gives the same data. `progress` gets a fraction from
/// 0 to 1 and returns false to cancel.
pub fn generate(plan: Plan, mut progress: impl FnMut(f32) -> bool) -> Result<Dataset, SyntheticError> {
    if plan.sites == 0 || plan.sites > SITES.len() {
        return Err(SyntheticError::BadPlan("choose 1 to 6 sites"));
    }
    if plan.attendants.div_ceil(plan.sites) > MAX_PER_SITE {
        return Err(SyntheticError::BadPlan("at most 22 attendants fit on one site"));
    }
    let mut dice = Dice(plan.seed);
    let mut crews: Vec<Vec<Person>> = (0..plan.sites).map(|_| Vec::new()).collect();
    for i in 0..plan.attendants {
        crews[i % plan.sites].push(Person {
            first: FIRST[i % FIRST.len()],
            last: LAST[i % LAST.len()],
            error_rate: 15 + dice.below(35),
        });
    }

    let style = Styles::new();
    let mut out = Dataset::default();
    let total = (plan.years * 12 * plan.sites).max(1) as f32;
    let mut done = 0.0;
    for (file, year) in (plan.first_year..).take(plan.years).enumerate() {
        let mut book = Workbook::new();
        for (site, crew) in SITES.iter().zip(&crews) {
            for month in 1..=12 {
                if !progress(done / total) {
                    return Err(SyntheticError::Cancelled);
                }
                write_month(&mut book, &style, &mut dice, &mut out, file, site, crew, year, month)?;
                done += 1.0;
            }
        }
        out.files.push(SourceFile { name: format!("Synthetic {year}.xlsx"), bytes: book.save_to_buffer()? });
    }
    progress(1.0);
    Ok(out)
}

struct Styles {
    date: Format,
    over: Format,
    short: Format,
    bold: Format,
}

impl Styles {
    fn new() -> Styles {
        let money = "#,##0.00_);(#,##0.00)";
        Styles {
            date: Format::new().set_num_format("m/d/yyyy"),
            over: Format::new().set_num_format(money),
            short: Format::new().set_num_format(money).set_font_color(Color::Red),
            bold: Format::new().set_bold(),
        }
    }
    fn money(&self, c: Cents) -> &Format {
        if c.is_short() { &self.short } else { &self.over }
    }
}

#[expect(clippy::too_many_arguments, reason = "one private caller; a struct would only rename these")]
fn write_month(
    book: &mut Workbook,
    style: &Styles,
    dice: &mut Dice,
    out: &mut Dataset,
    file: usize,
    site: &str,
    crew: &[Person],
    year: i32,
    month: u32,
) -> Result<(), SyntheticError> {
    // The tab prefix is the site's first letter, e.g. "A 2024-02".
    let tab = format!("{} {year}-{month:02}", &site[..1]);
    let sheet = book.add_worksheet().set_name(&tab)?;
    sheet.write_with_format(0, 0, format!("{site} (made-up data)"), &style.bold)?;
    sheet.write(2, 0, "Date")?;
    sheet.write(2, CASH_COL, "Cash")?;
    for c in 0..CARD_COLS {
        sheet.write(2, CASH_COL + 1 + c, format!("Card {}", c + 1))?;
    }
    let source = |row, col| CellRef { file, tab: tab.clone(), cell: cell_name(row, col) };

    let days: Vec<NaiveDate> = (1..=31).filter_map(|d| NaiveDate::from_ymd_opt(year, month, d)).collect();
    for (row, day) in (DAY_ROW..).zip(&days) {
        sheet.write_with_format(row, 0, day, &style.date)?;
        let cash = Cents(200_000 + dice.below(400_000) as i64);
        sheet.write_with_format(row, CASH_COL, cash.dollars(), &style.over)?;
        let mut card = Cents::ZERO;
        for c in 0..CARD_COLS {
            let part = Cents(20_000 + dice.below(150_000) as i64);
            sheet.write_with_format(row, CASH_COL + 1 + c, part.dollars(), &style.over)?;
            card += part;
        }
        let card_cells = format!("{}-{}", cell_name(row, CASH_COL + 1), cell_name(row, CASH_COL + CARD_COLS));
        out.covered.push((site.to_owned(), *day));
        out.site_days.push(SiteDay {
            site: site.to_owned(),
            day: *day,
            cash,
            card,
            source: source(row, CASH_COL),
            card_cells,
        });
    }

    for (col, person) in (1u16..).zip(crew) {
        sheet.write(2, col, person.first)?;
        sheet.write(3, col, person.last)?;
        let name = format!("{} {}", person.first, person.last);
        let mut amounts = Vec::new();
        for (row, day) in (DAY_ROW..).zip(&days) {
            if !dice.chance(70) {
                continue; // A day off is a blank cell.
            }
            let amount = if dice.chance(person.error_rate) {
                let size = 1 + if dice.chance(5) { dice.below(6_000) } else { dice.below(900) } as i64;
                Cents(if dice.chance(55) { -size } else { size })
            } else if dice.chance(50) {
                Cents::ZERO
            } else {
                continue; // Blank also means no error.
            };
            sheet.write_with_format(row, col, amount.dollars(), style.money(amount))?;
            if amount != Cents::ZERO && dice.chance(8) {
                let text = NOTES[dice.below(NOTES.len() as u64) as usize];
                let author = "Sample Reviewer";
                sheet.insert_note(row, col, &Note::new(text).set_author(author).add_author_prefix(false))?;
                out.comments.push(Comment {
                    site: site.to_owned(),
                    attendant: Some(name.clone()),
                    day: *day,
                    kind: CommentKind::Note,
                    author: author.to_owned(),
                    text: text.to_owned(),
                    source: source(row, col),
                });
            }
            amounts.push(amount);
            out.entries.push(Entry {
                site: site.to_owned(),
                attendant: name.clone(),
                day: *day,
                amount,
                source: source(row, col),
            });
        }
        let s = Summary::of(amounts);
        let range = format!("{}:{}", cell_name(DAY_ROW, col), cell_name(DAY_ROW + 30, col));
        for (row, formula, value) in [
            (35, format!("=SUM({range})"), s.net()),
            (36, format!("=SUMIF({range},\"<0\")"), s.shorts),
            (37, format!("=SUMIF({range},\">0\")"), s.overs),
        ] {
            let f = Formula::new(formula).set_result(value.dollars().to_string());
            sheet.write_formula_with_format(row, col, f, style.money(value))?;
        }
    }
    for (row, label) in [(35, "Net"), (36, "Shorts"), (37, "Overs")] {
        sheet.write_with_format(row, 0, label, &style.bold)?;
    }
    debug_assert_eq!(days[0].month(), month);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use std::collections::{HashMap, HashSet};
    use std::io::Cursor;

    fn small() -> Dataset {
        generate(Plan::SMALL, |_| true).unwrap()
    }

    #[test]
    fn same_seed_same_records() {
        let (a, b) = (small(), small());
        assert_eq!(a.entries, b.entries);
        assert_eq!(a.site_days, b.site_days);
        let c = generate(Plan { seed: 8, ..Plan::SMALL }, |_| true).unwrap();
        assert_ne!(a.entries, c.entries);
    }

    #[test]
    fn shape_is_right() {
        let d = small();
        assert_eq!(d.site_days.len(), 2 * 366, "2024 is a leap year");
        let people: HashSet<_> = d.entries.iter().map(|e| (&e.site, &e.attendant)).collect();
        assert_eq!(people.len(), 6);
        let keys: HashSet<_> = d.entries.iter().map(|e| (&e.site, &e.attendant, e.day)).collect();
        assert_eq!(keys.len(), d.entries.len(), "one record per attendant per day");
        assert!(d.entries.iter().any(|e| e.amount.is_over()));
        assert!(d.entries.iter().any(|e| e.amount.is_short()));
        assert!(d.entries.iter().any(|e| e.amount == Cents::ZERO));
        assert!(!d.comments.is_empty());
    }

    #[test]
    fn full_plan_has_fifty_distinct_names() {
        let names: HashSet<_> = (0..Plan::FULL.attendants).map(|i| (i % FIRST.len(), i % LAST.len())).collect();
        assert_eq!(names.len(), 50);
    }

    /// Reads the workbook back with a separate library, and checks that every
    /// record is in the cell it claims and that the totals rows agree.
    #[test]
    fn workbook_matches_records() {
        let d = small();
        let mut book: Xlsx<_> = Xlsx::new(Cursor::new(d.files[0].bytes.clone())).unwrap();
        assert_eq!(book.sheet_names().len(), 24);
        let mut by_cell: HashMap<(String, String), Cents> =
            d.entries.iter().map(|e| ((e.source.tab.clone(), e.source.cell.clone()), e.amount)).collect();
        for tab in book.sheet_names() {
            let range = book.worksheet_range(&tab).unwrap();
            for col in 1..=3u16 {
                let mut amounts = Vec::new();
                for row in DAY_ROW..DAY_ROW + 31 {
                    let recorded = by_cell.remove(&(tab.clone(), cell_name(row, col)));
                    let found = match range.get_value((row, u32::from(col))) {
                        Some(Data::Float(f)) => Some(Cents::from_dollars(*f).unwrap()),
                        Some(Data::Int(i)) => Some(Cents(i * 100)),
                        None | Some(Data::Empty) => None,
                        other => panic!("unexpected {other:?}"),
                    };
                    assert_eq!(found, recorded, "{tab} {}", cell_name(row, col));
                    amounts.extend(found);
                }
                let s = Summary::of(amounts);
                for (row, want) in [(35, s.net()), (36, s.shorts), (37, s.overs)] {
                    let got = match range.get_value((row, u32::from(col))) {
                        Some(Data::Float(f)) => *f,
                        Some(Data::Int(i)) => *i as f64,
                        other => panic!("{tab} total row {row} {other:?}"),
                    };
                    assert_eq!(Cents::from_dollars(got).unwrap(), want);
                }
            }
        }
        assert!(by_cell.is_empty(), "every record was found in the workbook");
    }

    #[test]
    fn bad_plans_and_cancel() {
        assert!(matches!(generate(Plan { sites: 0, ..Plan::SMALL }, |_| true), Err(SyntheticError::BadPlan(_))));
        assert!(matches!(generate(Plan { attendants: 99, ..Plan::SMALL }, |_| true), Err(SyntheticError::BadPlan(_))));
        assert!(matches!(generate(Plan::SMALL, |p| p < 0.5), Err(SyntheticError::Cancelled)));
    }
}
