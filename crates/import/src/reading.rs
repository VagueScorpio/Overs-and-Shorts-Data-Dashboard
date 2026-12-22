//! Applies a profile to books. Every figure is taken as it stands or left out
//! with a reason. Nothing is guessed and nothing is fixed quietly.

use crate::Rows;
use crate::book::{Book, Cell, Look, Tab, Value};
use crate::period;
use crate::profile::{MonthRule, Profile, SiteRule, col_name, match_site};
use chrono::{Datelike, NaiveDate};
use osd_engine::model::cell_name;
use osd_engine::{CellRef, Cents, Comment, CommentKind, Dataset, Entry, MoneyError, SiteDay, Summary, name_key};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The import cannot go ahead until this is settled.
    Blocker,
    /// Something was left out.
    LeftOut,
    /// Imported as it stands, but worth a look.
    Check,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub level: Level,
    pub file: String,
    pub tab: String,
    pub cell: String,
    pub text: String,
}

/// What the user decides for one import, on top of the profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// Used when the profile says the site is chosen at import.
    pub site: String,
    /// Used when neither the tab nor the file name gives a year.
    pub year: Option<i32>,
    /// Tabs to leave out, as (position of the file, tab name).
    pub skip: HashSet<(usize, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabReport {
    pub file: usize,
    pub tab: String,
    pub site: String,
    pub month: Option<(i32, u32)>,
    pub records: usize,
    pub errors: usize,
    pub comments_found: usize,
    pub comments_read: usize,
    /// Why nothing was read from this tab.
    pub skipped: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub data: Dataset,
    pub issues: Vec<Issue>,
    pub tabs: Vec<TabReport>,
}

impl Reading {
    pub fn count(&self, level: Level) -> usize {
        self.issues.iter().filter(|i| i.level == level).count()
    }
}

/// A money cell, read as far as it can be.
enum Money {
    Blank,
    Amount(Cents, Look),
    /// Not a dollar amount, and why.
    Bad(String),
}

pub fn read(books: &[Book], profile: &Profile, choices: &Choices) -> Reading {
    let mut r = Reader { profile, choices, out: Reading::default(), entries: HashMap::new(), receipts: HashMap::new() };
    for (file, book) in books.iter().enumerate() {
        r.out.data.files.push(osd_engine::model::SourceFile { name: book.name.clone(), bytes: book.bytes.clone() });
        if !book.has_marks {
            let text = "Colors and comments cannot be read from this kind of file. If it has comments, save it as xlsx in Excel and import that instead.";
            r.out.issues.push(Issue {
                level: Level::Check,
                file: book.name.clone(),
                tab: String::new(),
                cell: String::new(),
                text: text.to_owned(),
            });
        }
        for tab in &book.tabs {
            let mut report =
                TabReport { file, tab: tab.name.clone(), comments_found: tab.comments.len(), ..TabReport::default() };
            if choices.skip.contains(&(file, tab.name.clone())) {
                report.skipped = Some("You left this tab out.".to_owned());
            } else if let Err(why) = r.read_tab(file, book, tab, &mut report) {
                report.skipped = Some(why);
            }
            if let Some(why) = &report.skipped {
                let mut text = why.clone();
                if report.comments_found > 0 {
                    text += &format!(" Its {} comments were not read either.", report.comments_found);
                }
                r.issue(Level::Info, book, tab, "", text);
            }
            r.out.tabs.push(report);
        }
    }
    r.out.data.covered.sort();
    r.out.data.covered.dedup();
    r.out.issues.sort_by_key(|i| i.level);
    r.out
}

struct Reader<'a> {
    profile: &'a Profile,
    choices: &'a Choices,
    out: Reading,
    /// Where each attendant day was first seen, to catch doubles.
    entries: HashMap<(String, String, NaiveDate), usize>,
    receipts: HashMap<(String, NaiveDate), usize>,
}

impl Reader<'_> {
    fn issue(&mut self, level: Level, book: &Book, tab: &Tab, cell: &str, text: String) {
        self.out.issues.push(Issue {
            level,
            file: book.name.clone(),
            tab: tab.name.clone(),
            cell: cell.to_owned(),
            text,
        });
    }

    fn site(&self, book: &Book, tab: &Tab) -> Result<String, String> {
        let (names, text, what, at_start) = match &self.profile.sites {
            SiteRule::Chosen if self.choices.site.trim().is_empty() => return Err("No site was chosen.".to_owned()),
            SiteRule::Chosen => return Ok(self.choices.site.trim().to_owned()),
            SiteRule::TabPrefix(names) => (names, tab.name.as_str(), "tab", true),
            SiteRule::FileName(names) => (names, book.stem(), "file", false),
        };
        match match_site(names, text, at_start) {
            Some(n) => Ok(n.site.trim().to_owned()),
            None => Err(format!("The {what} name does not match any site in the profile.")),
        }
    }

    fn read_tab(&mut self, file: usize, book: &Book, tab: &Tab, report: &mut TabReport) -> Result<(), String> {
        report.site = self.site(book, tab)?;
        let p = self.profile;
        let site = report.site.clone();
        let source = |row, col| CellRef { file, tab: tab.name.clone(), cell: cell_name(row, col) };

        let people = self.people(book, tab);
        let cash = p.cash_column.first();
        let money_cols: Vec<u16> =
            p.attendant_columns.0.iter().copied().chain(cash).chain(p.card_columns.0.iter().copied()).collect();
        let has_figures = |row: u32| {
            money_cols.iter().any(|c| !matches!(money(tab.cell(row, *c)), Money::Blank | Money::Amount(Cents::ZERO, _)))
        };
        let days = self.days(book, tab, report, &has_figures)?;
        self.outside_layout(book, tab, &money_cols, &days, &has_figures);

        for day in days.values() {
            self.out.data.covered.push((site.clone(), *day));
        }
        let mut signs = Signs::default();
        for (col, name) in &people {
            let mut amounts = Vec::new();
            for (&row, &day) in &days {
                let cell = cell_name(row, *col);
                let amount = match self.amount(book, tab, row, *col, &mut signs) {
                    Money::Amount(amount, _) => amount,
                    Money::Blank => {
                        if !p.blank_means_no_error {
                            self.issue(Level::Check, book, tab, &cell, format!("{name} has a blank cell on {day}."));
                        }
                        continue;
                    }
                    Money::Bad(why) => {
                        self.issue(Level::LeftOut, book, tab, &cell, format!("{why} It was not imported."));
                        continue;
                    }
                };
                if amount == Cents::ZERO && !p.zero_means_no_error {
                    self.issue(Level::Check, book, tab, &cell, format!("{name} has 0.00 on {day}."));
                }
                let entry =
                    Entry { site: site.clone(), attendant: name.clone(), day, amount, source: source(row, *col) };
                if self.is_double(book, tab, &entry) {
                    continue;
                }
                amounts.push(amount);
                self.out.data.entries.push(entry);
                report.records += 1;
                report.errors += usize::from(amount != Cents::ZERO);
            }
            self.check_totals(book, tab, *col, name, Summary::of(amounts));
        }

        for (&row, &day) in &days {
            self.receipts(book, tab, row, day, cash, &site, source(row, cash.unwrap_or_default()));
        }
        self.report_signs(book, tab, signs);
        report.comments_read = self.comments(book, tab, &days, &people, cash, &site, &source);
        for (cols, what) in [(&p.cash_column, "cash"), (&p.card_columns, "card")] {
            for col in &cols.0 {
                if !days.keys().any(|row| tab.cell(*row, *col).is_some()) {
                    let text = format!("The {what} column {} is empty on this tab.", col_name(*col));
                    self.issue(Level::Check, book, tab, "", text);
                }
            }
        }
        if report.records == 0 && !days.is_empty() {
            self.issue(Level::Check, book, tab, "", "No attendant figures were found on this tab.".to_owned());
        }
        Ok(())
    }

    /// Joins the name rows into one name for each attendant column.
    fn people(&mut self, book: &Book, tab: &Tab) -> BTreeMap<u16, String> {
        let p = self.profile;
        let mut people = BTreeMap::new();
        let mut seen: HashMap<String, u16> = HashMap::new();
        for &col in &p.attendant_columns.0 {
            let parts: Vec<String> = p.name_rows.0.iter().filter_map(|r| show(tab.cell(*r, col)?)).collect();
            let name = parts.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() {
                let has = |row: &&u32| matches!(money(tab.cell(**row, col)), Money::Amount(a, _) if a != Cents::ZERO);
                let lost = p.day_rows.0.iter().filter(has).count();
                if lost > 0 {
                    let text = format!(
                        "Column {} has {lost} figures but no attendant name. They were not imported.",
                        col_name(col)
                    );
                    self.issue(Level::LeftOut, book, tab, "", text);
                }
                continue;
            }
            if let Some(first) = seen.insert(name_key(&name), col) {
                let text = format!(
                    "Columns {} and {} are both named {name}. They count as one person.",
                    col_name(first),
                    col_name(col)
                );
                self.issue(Level::Check, book, tab, "", text);
            }
            people.insert(col, name);
        }
        people
    }

    /// Works out the date of each daily row.
    fn days(
        &mut self,
        book: &Book,
        tab: &Tab,
        report: &mut TabReport,
        has_figures: &dyn Fn(u32) -> bool,
    ) -> Result<BTreeMap<u32, NaiveDate>, String> {
        let p = self.profile;
        let date_col = p.date_column.first().ok_or("The profile has no date column.")?;
        // The site's own letters could look like part of a month, so take
        // them off the tab name first.
        let mut label = tab.name.as_str();
        if let SiteRule::TabPrefix(names) = &p.sites
            && let Some(n) = match_site(names, label, true)
        {
            label = label.trim().get(n.text.trim().len()..).unwrap_or(label);
        }
        let named = period::find(label);

        let mut dated: BTreeMap<u32, NaiveDate> = BTreeMap::new();
        let mut numbers: BTreeMap<u32, u32> = BTreeMap::new();
        for &row in &p.day_rows.0 {
            let cell = cell_name(row, date_col);
            let why = match tab.cell(row, date_col).map(|c| &c.value) {
                Some(Value::Day(d)) if (2000..2100).contains(&d.year()) => {
                    dated.insert(row, *d);
                    continue;
                }
                Some(Value::Day(d)) => format!("The date {d} is not believable."),
                Some(Value::Number(n)) if n.fract() == 0.0 && (1.0..=31.0).contains(n) => {
                    numbers.insert(row, *n as u32);
                    continue;
                }
                Some(Value::Text(t)) => match period::parse_day(t) {
                    Some(d) => {
                        dated.insert(row, d);
                        continue;
                    }
                    None => match t.trim().parse::<u32>().ok().filter(|n| (1..=31).contains(n)) {
                        Some(n) => {
                            numbers.insert(row, n);
                            continue;
                        }
                        None => format!("\"{t}\" is not a date."),
                    },
                },
                Some(Value::Number(n)) => format!("{n} is not a date."),
                Some(Value::NoResult) => {
                    "This date is a formula with no saved answer. Open the file in Excel, save it, and import it again."
                        .to_owned()
                }
                Some(Value::Error(e)) => format!("The date shows {e}."),
                None => "This row has no date.".to_owned(),
            };
            if has_figures(row) {
                self.issue(
                    Level::LeftOut,
                    book,
                    tab,
                    &cell,
                    format!("{why} The figures on row {} were not imported.", row + 1),
                );
            }
        }
        let main = busiest_month(dated.values());

        let month = match p.month {
            MonthRule::Dates => {
                if dated.is_empty() {
                    let hint = if numbers.is_empty() {
                        ""
                    } else {
                        " It holds day numbers only, so set the profile to read the month from the tab or file name."
                    };
                    return Err(format!("No dates were found in column {}.{hint}", col_name(date_col)));
                }
                for (row, n) in &numbers {
                    if has_figures(*row) {
                        let text = format!("{n} is not a full date. The figures on row {} were not imported.", row + 1);
                        self.issue(Level::LeftOut, book, tab, &cell_name(*row, date_col), text);
                    }
                }
                main.unwrap_or_default()
            }
            MonthRule::Names => {
                let file = period::find(book.stem());
                let month = named.month.or(file.month).ok_or("No month was found in the tab name or the file name.")?;
                let year = named.year.or(file.year).or(self.choices.year);
                (year.ok_or("No year was found in the tab name or the file name.")?, month)
            }
        };
        report.month = Some(month);

        // Which month the date cells should agree with.
        let expected = if p.month == MonthRule::Dates { Some(month) } else { main };
        let mut days = BTreeMap::new();
        for (&row, &day) in &dated {
            if Some((day.year(), day.month())) == expected {
                let day = NaiveDate::from_ymd_opt(month.0, month.1, day.day());
                days.extend(day.map(|d| (row, d)));
                if day.is_some() || !has_figures(row) {
                    continue;
                }
            }
            // In a short month, leftover rows run on into the next one. They
            // are normally blank, and then there is nothing to say.
            if !has_figures(row) {
                continue;
            }
            let cell = cell_name(row, date_col);
            if p.month == MonthRule::Dates {
                let text = format!(
                    "Row {} is dated {day}, but most of this tab is {}. It was imported under the date shown.",
                    row + 1,
                    month_text(month)
                );
                self.issue(Level::Check, book, tab, &cell, text);
                days.insert(row, day);
            } else {
                let text = format!(
                    "Row {} is dated {day}, which does not fit {}. Its figures were not imported.",
                    row + 1,
                    month_text(month)
                );
                self.issue(Level::LeftOut, book, tab, &cell, text);
            }
        }
        if p.month == MonthRule::Names {
            for (&row, &n) in &numbers {
                match NaiveDate::from_ymd_opt(month.0, month.1, n) {
                    Some(d) => drop(days.insert(row, d)),
                    None if has_figures(row) => {
                        let text = format!(
                            "{} has no day {n}. The figures on row {} were not imported.",
                            month_text(month),
                            row + 1
                        );
                        self.issue(Level::LeftOut, book, tab, &cell_name(row, date_col), text);
                    }
                    None => {}
                }
            }
            if let Some(main) = main.filter(|m| *m != month) {
                let text = format!(
                    "The dates in column {} say {}, but the name says {}. The name was used.",
                    col_name(date_col),
                    month_text(main),
                    month_text(month)
                );
                self.issue(Level::Check, book, tab, "", text);
            }
        } else if named.month.is_some_and(|m| m != month.1) || named.year.is_some_and(|y| y != month.0) {
            let text = format!(
                "The dates on this tab say {}, but the tab name does not. The dates were used.",
                month_text(month)
            );
            self.issue(Level::Check, book, tab, "", text);
        }
        if days.is_empty() {
            return Err("No usable dates were found on this tab.".to_owned());
        }
        Ok(days)
    }

    /// Figures the layout walks past would go missing without a word, so say so.
    fn outside_layout(
        &mut self,
        book: &Book,
        tab: &Tab,
        money_cols: &[u16],
        days: &BTreeMap<u32, NaiveDate>,
        has_figures: &dyn Fn(u32) -> bool,
    ) {
        let p = self.profile;
        let date_col = p.date_column.first().unwrap_or_default();
        let is_day = |row: u32| match tab.cell(row, date_col).map(|c| &c.value) {
            Some(Value::Day(_)) => true,
            Some(Value::Text(t)) => period::parse_day(t).is_some(),
            Some(Value::Number(n)) => p.month == MonthRule::Names && n.fract() == 0.0 && (1.0..=31.0).contains(n),
            _ => false,
        };
        let named = |rows: &Rows, row| rows.0.contains(&row);
        let missed: BTreeSet<u32> = (0..tab.rows)
            .filter(|r| !named(&p.day_rows, *r) && !named(&p.name_rows, *r) && is_day(*r) && has_figures(*r))
            .collect();
        if !missed.is_empty() {
            let text = format!(
                "These rows have dates and figures, but are not in the daily rows, so they were not imported: {}.",
                Rows(missed)
            );
            self.issue(Level::LeftOut, book, tab, "", text);
        }
        for col in (0..tab.cols).filter(|c| *c != date_col && !money_cols.contains(c)) {
            let name: Vec<&str> = p
                .name_rows
                .0
                .iter()
                .filter_map(|r| match &tab.cell(*r, col)?.value {
                    Value::Text(t) => Some(t.trim()),
                    _ => None,
                })
                .filter(|t| !t.is_empty())
                .collect();
            let figures =
                days.keys().any(|r| matches!(money(tab.cell(*r, col)), Money::Amount(a, _) if a != Cents::ZERO));
            if !name.is_empty() && figures {
                let text = format!(
                    "Column {}, \"{}\", has figures but is not part of the layout. If it is an attendant, add it.",
                    col_name(col),
                    name.join(" ")
                );
                self.issue(Level::Check, book, tab, "", text);
            }
        }
    }

    /// Reads a money cell, and notes anything odd about how it looks.
    fn amount(&mut self, book: &Book, tab: &Tab, row: u32, col: u16, signs: &mut Signs) -> Money {
        let found = money(tab.cell(row, col));
        let Money::Amount(amount, look) = &found else { return found };
        let cell = cell_name(row, col);
        if let Some(Cell { value: Value::Number(n), .. }) = tab.cell(row, col)
            && (n * 100.0 - (n * 100.0).round()).abs() > 1e-4
        {
            self.issue(Level::Check, book, tab, &cell, format!("{n} has part of a cent. It was rounded to {amount}."));
        }
        let (red, parentheses) = (look.red == Some(true), look.parentheses == Some(true));
        if amount.is_over() && (red || parentheses) {
            let how = match (red, parentheses) {
                (true, true) => "in red with parentheses",
                (true, false) => "in red",
                _ => "in parentheses",
            };
            let text = format!("{amount} is over, but it is shown {how} like a short. Check the sign.");
            self.issue(Level::Check, book, tab, &cell, text);
        } else if amount.is_short() {
            if look.red == Some(false) && look.parentheses == Some(false) && look.minus == Some(false) {
                let text = format!("{amount} is short, but nothing on the sheet shows that. Check the sign.");
                self.issue(Level::Check, book, tab, &cell, text);
            } else {
                match look.red {
                    Some(true) => signs.red += 1,
                    Some(false) => signs.not_red.push((cell, *amount)),
                    None => {}
                }
            }
        }
        found
    }

    /// If a tab shows its shorts in red, a short that is not red stands out.
    fn report_signs(&mut self, book: &Book, tab: &Tab, signs: Signs) {
        if signs.red > signs.not_red.len() {
            for (cell, amount) in signs.not_red {
                let text =
                    format!("{amount} is short, but it is not in red like the other shorts here. Check the sign.");
                self.issue(Level::Check, book, tab, &cell, text);
            }
        }
    }

    /// True if this attendant day was already read. Both cells are named.
    fn is_double(&mut self, book: &Book, tab: &Tab, new: &Entry) -> bool {
        let key = (name_key(&new.site), name_key(&new.attendant), new.day);
        let Some(&at) = self.entries.get(&key) else {
            self.entries.insert(key, self.out.data.entries.len());
            return false;
        };
        let old = &self.out.data.entries[at];
        if old.amount != Cents::ZERO || new.amount != Cents::ZERO {
            let text = format!(
                "{} has two figures for {} on {}: {} here, and {} in {} › {} › {}. Leave out one of the tabs, or fix the file.",
                new.attendant,
                new.site,
                new.day,
                new.amount,
                old.amount,
                self.out.data.files[old.source.file].name,
                old.source.tab,
                old.source.cell
            );
            self.issue(Level::Blocker, book, tab, &new.source.cell, text);
        }
        true
    }

    fn check_totals(&mut self, book: &Book, tab: &Tab, col: u16, name: &str, sum: Summary) {
        let p = self.profile;
        for (rows, what, want) in
            [(&p.net_row, "net", sum.net()), (&p.shorts_row, "shorts", sum.shorts), (&p.overs_row, "overs", sum.overs)]
        {
            let Some(row) = rows.first() else { continue };
            let text = match money(tab.cell(row, col)) {
                Money::Amount(got, _) if got == want => continue,
                Money::Blank if want == Cents::ZERO => continue,
                Money::Blank => format!("The {what} total for {name} is blank, but the days add up to {want}."),
                Money::Amount(got, _) if got == -want => {
                    format!(
                        "The {what} total for {name} is {got}, but the days add up to {want}. Only the sign differs."
                    )
                }
                Money::Amount(got, _) => {
                    format!(
                        "The {what} total for {name} is {got}, but the days add up to {want}. The difference is {}.",
                        got - want
                    )
                }
                Money::Bad(why) => format!("The {what} total for {name} could not be checked. {why}"),
            };
            self.issue(Level::Check, book, tab, &cell_name(row, col), text);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one private caller; a struct would only rename these")]
    fn receipts(
        &mut self,
        book: &Book,
        tab: &Tab,
        row: u32,
        day: NaiveDate,
        cash_col: Option<u16>,
        site: &str,
        mut source: CellRef,
    ) {
        let (mut cash, mut card, mut found) = (Cents::ZERO, Cents::ZERO, false);
        let cards = &self.profile.card_columns.0;
        for (col, is_cash) in cash_col.iter().map(|c| (*c, true)).chain(cards.iter().map(|c| (*c, false))) {
            match money(tab.cell(row, col)) {
                Money::Blank => {}
                Money::Amount(a, _) => {
                    found = true;
                    if is_cash { cash += a } else { card += a }
                }
                Money::Bad(why) => {
                    let text = format!("{why} It was left out of the receipts for {day}.");
                    self.issue(Level::LeftOut, book, tab, &cell_name(row, col), text);
                }
            }
        }
        if !found {
            return;
        }
        let card_cells = match (cards.first(), cards.last()) {
            (Some(a), Some(b)) if a != b => format!("{}-{}", cell_name(row, *a), cell_name(row, *b)),
            (Some(a), _) => cell_name(row, *a),
            _ => String::new(),
        };
        if cash_col.is_none() {
            source.cell.clone_from(&card_cells);
        }
        let new = SiteDay { site: site.to_owned(), day, cash, card, source, card_cells };
        let key = (name_key(site), day);
        if let Some(&at) = self.receipts.get(&key) {
            let old = self.out.data.site_days[at].clone();
            if (old.cash, old.card) != (Cents::ZERO, Cents::ZERO) && (cash, card) != (Cents::ZERO, Cents::ZERO) {
                let text = format!(
                    "{site} has two sets of receipts for {day}. The other is in {} › {} › {}. Leave out one of the tabs, or fix the file.",
                    self.out.data.files[old.source.file].name, old.source.tab, old.source.cell
                );
                self.issue(Level::Blocker, book, tab, &new.source.cell, text);
            } else if (old.cash, old.card) == (Cents::ZERO, Cents::ZERO) {
                self.out.data.site_days[at] = new;
            }
            return;
        }
        self.receipts.insert(key, self.out.data.site_days.len());
        self.out.data.site_days.push(new);
    }

    /// Returns how many comments were read. The rest are each reported, so
    /// the counts in and out always add up.
    #[expect(clippy::too_many_arguments, reason = "one private caller; a struct would only rename these")]
    fn comments(
        &mut self,
        book: &Book,
        tab: &Tab,
        days: &BTreeMap<u32, NaiveDate>,
        people: &BTreeMap<u16, String>,
        cash: Option<u16>,
        site: &str,
        source: &dyn Fn(u32, u16) -> CellRef,
    ) -> usize {
        let before = self.out.data.comments.len();
        for c in &tab.comments {
            let is_receipt = cash == Some(c.col) || self.profile.card_columns.0.contains(&c.col);
            let attendant = people.get(&c.col).cloned();
            let Some(day) = days.get(&c.row).filter(|_| is_receipt || attendant.is_some()) else {
                let kind = if c.kind == CommentKind::Note { "note" } else { "comment" };
                let by = if c.author.is_empty() { String::new() } else { format!(" by {}", c.author) };
                let text =
                    format!("This {kind}{by} is not on an attendant, cash or card figure, so it was not imported.");
                self.issue(Level::LeftOut, book, tab, &cell_name(c.row, c.col), text);
                continue;
            };
            self.out.data.comments.push(Comment {
                site: site.to_owned(),
                attendant,
                day: *day,
                kind: c.kind,
                author: c.author.clone(),
                text: c.text.clone(),
                source: source(c.row, c.col),
            });
        }
        if tab.lost_comments > 0 {
            let text = format!("{} comments have no readable position, so they were not imported.", tab.lost_comments);
            self.issue(Level::LeftOut, book, tab, "", text);
        }
        self.out.data.comments.len() - before
    }
}

#[derive(Default)]
struct Signs {
    red: usize,
    not_red: Vec<(String, Cents)>,
}

fn busiest_month<'a>(days: impl Iterator<Item = &'a NaiveDate>) -> Option<(i32, u32)> {
    let mut counts: BTreeMap<(i32, u32), usize> = BTreeMap::new();
    for d in days {
        *counts.entry((d.year(), d.month())).or_default() += 1;
    }
    // On a tie, the earlier month wins.
    counts.into_iter().rev().max_by_key(|(_, n)| *n).map(|(m, _)| m)
}

fn month_text((year, month): (i32, u32)) -> String {
    NaiveDate::from_ymd_opt(year, month, 1).map_or(String::new(), |d| d.format("%B %Y").to_string())
}

/// A cell as plain text, for names and the preview.
pub fn show(cell: &Cell) -> Option<String> {
    let text = match &cell.value {
        Value::Text(t) => t.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Day(d) => d.format("%-m/%-d/%Y").to_string(),
        Value::Error(e) => e.clone(),
        Value::NoResult => "(no saved answer)".to_owned(),
    };
    (!text.is_empty()).then_some(text)
}

fn money(cell: Option<&Cell>) -> Money {
    let Some(cell) = cell else { return Money::Blank };
    let read = match &cell.value {
        Value::Number(n) => Cents::from_dollars(*n),
        // A lone dash is how accounting formats write zero.
        Value::Text(t) if matches!(t.trim(), "" | "-" | "–" | "—") => return Money::Blank,
        Value::Text(t) => {
            return match Cents::parse(t) {
                Ok(c) => {
                    let look = Look { red: cell.look.red, parentheses: Some(c.is_short()), minus: Some(c.is_short()) };
                    Money::Amount(c, look)
                }
                Err(e) => Money::Bad(sentence(&e)),
            };
        }
        Value::Day(d) => return Money::Bad(format!("This cell holds a date ({d}), not an amount.")),
        Value::Error(e) => return Money::Bad(format!("This cell shows {e}.")),
        Value::NoResult => {
            return Money::Bad(
                "This cell is a formula with no saved answer. Open the file in Excel, save it, and import it again."
                    .to_owned(),
            );
        }
    };
    match read {
        Ok(c) => Money::Amount(c, cell.look),
        Err(e) => Money::Bad(sentence(&e)),
    }
}

fn sentence(e: &MoneyError) -> String {
    let text = e.to_string();
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect::<String>() + ".")
}

pub fn issues_to_json(issues: &[Issue]) -> String {
    serde_json::to_string(issues).unwrap_or_default()
}

/// Empty if nothing was saved, as with imports made by version 1.0.
pub fn issues_from_json(text: &str) -> Vec<Issue> {
    serde_json::from_str(text).unwrap_or_default()
}
