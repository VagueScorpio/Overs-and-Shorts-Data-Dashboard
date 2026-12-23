//! Puts attendants, sites or periods side by side.

use crate::charts::{Column, Columns, Ink, Unit};
use crate::filters::{Choices, menu, text_limit};
use crate::lens::{right, told};
use crate::log::{OF_VOLUME, PER_HUNDRED, rate_text};
use crate::look::{amount_color, count, percent, scrolled};
use crate::saved::Named;
use crate::views::{ENOUGH, ERROR_SHARE, ERRORS, GROSS, Go, NET, SHORT_DAY, enough};
use chrono::{Datelike, Days, Months, NaiveDate};
use eframe::egui::{self, RichText, Ui};
use osd_engine::{Books, Cents, Filter, Kind, Period, Summary, Takings, change, read_date};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
enum Of {
    #[default]
    Attendants,
    Sites,
    Periods,
    Saved,
}

type Span = (NaiveDate, NaiveDate);

/// What the user picked. The first is what the others are measured against.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Picks {
    of: Of,
    pub people: Vec<i64>,
    pub sites: Vec<String>,
    spans: Vec<Span>,
    /// Names of saved views.
    saved: Vec<String>,
}

#[derive(Default)]
pub struct Compare {
    pub picks: Picks,
    find: String,
    from: (String, Option<NaiveDate>),
    to: (String, Option<NaiveDate>),
    /// Worked out for this version of the data and filter.
    made_for: Option<u64>,
    items: Vec<Item>,
}

struct Item {
    name: String,
    filters: Vec<Filter>,
    days: usize,
    sum: Summary,
    takings: Takings,
}

#[derive(Clone, Copy)]
enum Value {
    Count(u64),
    Money(Option<Cents>),
    Share(Option<f64>),
    Rate(Option<f64>),
    /// Too few errors for a rate.
    Few,
}

struct Row {
    name: &'static str,
    help: &'static str,
    of: fn(&Item) -> Value,
    behind: fn(&Item) -> Filter,
}

fn exactly(kind: Kind, size: Option<Cents>) -> Filter {
    let size = size.map(Cents::abs);
    Filter { least: size, most: size, ..Filter::kind(kind) }
}

const ROWS: [Row; 14] = {
    const fn row(name: &'static str, help: &'static str, of: fn(&Item) -> Value, behind: fn(&Item) -> Filter) -> Row {
        Row { name, help, of, behind }
    }
    [
        row("Errors", ERRORS, |i| Value::Count(i.sum.errors()), |_| Filter::kind(Kind::Errors)),
        row(
            "Over days",
            "Attendant days that came out over.",
            |i| Value::Count(i.sum.over_days),
            |_| Filter::kind(Kind::Overs),
        ),
        row(
            "Short days",
            "Attendant days that came out short.",
            |i| Value::Count(i.sum.short_days),
            |_| Filter::kind(Kind::Shorts),
        ),
        row(
            "Total overs",
            "All the over amounts added up.",
            |i| Value::Money(Some(i.sum.overs)),
            |_| Filter::kind(Kind::Overs),
        ),
        row(
            "Total shorts",
            "All the short amounts added up.",
            |i| Value::Money(Some(i.sum.shorts)),
            |_| Filter::kind(Kind::Shorts),
        ),
        row("Net", NET, |i| Value::Money(Some(i.sum.net())), |_| Filter::kind(Kind::Errors)),
        row("Gross", GROSS, |i| Value::Money(Some(i.sum.gross())), |_| Filter::kind(Kind::Errors)),
        row(
            "Average over",
            "Total overs divided by over days.",
            |i| Value::Money(i.sum.average_over()),
            |_| Filter::kind(Kind::Overs),
        ),
        row(
            "Average short",
            "Total shorts divided by short days.",
            |i| Value::Money(i.sum.average_short()),
            |_| Filter::kind(Kind::Shorts),
        ),
        row(
            "Largest over",
            "The biggest single over.",
            |i| Value::Money(i.sum.largest_over),
            |i| exactly(Kind::Overs, i.sum.largest_over),
        ),
        row(
            "Largest short",
            "The biggest single short.",
            |i| Value::Money(i.sum.largest_short),
            |i| exactly(Kind::Shorts, i.sum.largest_short),
        ),
        // Shown only for whole sites. Receipts cannot be split by attendant.
        row("% of receipts", ERROR_SHARE, |i| Value::Share(i.takings.error_share()), |_| Filter::kind(Kind::Errors)),
        // Shown only when there are counts.
        row(
            "Per 100 transactions",
            PER_HUNDRED,
            |i| {
                if i.sum.rates.transactions > 0 && i.sum.rates.errors < ENOUGH {
                    Value::Few
                } else {
                    Value::Rate(i.sum.rates.per_hundred())
                }
            },
            |i| i.sum.rates.behind(false),
        ),
        row(
            "% of dollar volume",
            OF_VOLUME,
            |i| {
                if i.sum.rates.dollars.0 > 0 && i.sum.rates.paid_errors < ENOUGH {
                    Value::Few
                } else {
                    Value::Share(i.sum.rates.dollar_share())
                }
            },
            |i| i.sum.rates.behind(true),
        ),
    ]
};

fn span_name((from, to): Span) -> String {
    if (from, to) == Period::Year.around(from) {
        from.format("%Y").to_string()
    } else if (from, to) == Period::Month.around(from) {
        from.format("%B %Y").to_string()
    } else if from == to {
        from.format(SHORT_DAY).to_string()
    } else {
        format!("{} to {}", from.format(SHORT_DAY), to.format(SHORT_DAY))
    }
}

impl Compare {
    pub fn new_books(&mut self, choices: &Choices, saved: &[Named]) {
        self.picks.people.retain(|p| choices.person(*p).is_some());
        self.picks.sites.retain(|s| choices.sites.contains(s));
        self.new_saved(saved);
        self.made_for = None;
    }

    /// Call when the saved views changed.
    pub fn new_saved(&mut self, saved: &[Named]) {
        self.picks.saved.retain(|n| saved.iter().any(|s| s.name == *n && s.view.is_ok()));
        self.made_for = None;
    }

    fn work_out(&mut self, books: &Books, filter: &Filter, choices: &Choices, saved: &[Named]) {
        let picked: Vec<(String, Vec<Filter>)> = match self.picks.of {
            Of::Attendants => self
                .picks
                .people
                .iter()
                .map(|p| (choices.person(*p).unwrap_or_default().to_owned(), vec![Filter::person(*p)]))
                .collect(),
            Of::Sites => self.picks.sites.iter().map(|s| (s.clone(), vec![Filter::site(s)])).collect(),
            Of::Periods => self.picks.spans.iter().map(|s| (span_name(*s), vec![Filter::days(s.0, s.1)])).collect(),
            Of::Saved => self
                .picks
                .saved
                .iter()
                .filter_map(|n| saved.iter().find(|s| s.name == *n))
                .filter_map(|s| Some((s.name.clone(), s.view.as_ref().ok()?.0.narrowed_by())))
                .collect(),
        };
        self.items = picked
            .into_iter()
            .map(|(name, own)| {
                let all: Vec<_> = std::iter::once(filter).chain(&own).collect();
                let view = books.view(&all);
                Item {
                    name,
                    days: view.days.len(),
                    sum: books.summary(&view),
                    takings: books.takings(&view),
                    filters: own,
                }
            })
            .collect();
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        books: &Books,
        filter: &Filter,
        choices: &Choices,
        saved: &[Named],
        version: u64,
    ) -> Option<Go> {
        ui.label("Pick two or more. The first is the baseline, and the others are measured against it.");
        ui.add_space(4.0);
        if self.choose(ui, choices, saved) {
            self.made_for = None;
        }
        if self.made_for != Some(version) {
            self.made_for = Some(version);
            self.work_out(books, filter, choices, saved);
        }
        if self.picks.of == Of::Periods && (filter.from.is_some() || filter.to.is_some()) {
            ui.weak("The date filter above applies here too, so days outside it are left out.");
        }
        if self.picks.of == Of::Saved && !filter.is_empty() {
            ui.weak("The filters above apply here too, on top of the ones each view was saved with.");
        }
        if self.items.len() < 2 {
            ui.add_space(16.0);
            let more = if self.items.is_empty() { "two or more" } else { "one more" };
            ui.label(format!("Choose {more} to compare."));
            return None;
        }
        ui.add_space(8.0);
        let mut go = None;
        let split = self.items.iter().flat_map(|i| &i.filters).chain([filter]).any(Filter::splits_days);
        let receipts = !split;
        scrolled(ui, "Compare", |ui| {
            self.notes(ui);
            go = self.chart(ui).or(self.table(ui, receipts));
            ui.add_space(12.0);
        });
        go
    }

    /// Returns true if the picks changed.
    fn choose(&mut self, ui: &mut Ui, choices: &Choices, saved: &[Named]) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (of, name) in [
                (Of::Attendants, "By attendant"),
                (Of::Sites, "By site"),
                (Of::Periods, "By period"),
                (Of::Saved, "By saved view"),
            ] {
                changed |= ui.selectable_value(&mut self.picks.of, of, name).changed();
            }
            ui.separator();
            match self.picks.of {
                Of::Attendants => menu(ui, "Choose attendants", |ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label("Find");
                        let edit = egui::TextEdit::singleline(&mut self.find).desired_width(180.0);
                        ui.add(edit).labelled_by(label.id);
                    });
                    let find = self.find.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for (id, name) in choices.people.iter().filter(|(_, n)| n.to_lowercase().contains(&find)) {
                            changed |= tick(ui, &mut self.picks.people, id, name);
                        }
                    });
                }),
                Of::Sites => menu(ui, "Choose sites", |ui| {
                    for site in &choices.sites {
                        changed |= tick(ui, &mut self.picks.sites, site, site);
                    }
                }),
                Of::Periods => changed |= self.choose_periods(ui, choices),
                Of::Saved => menu(ui, "Choose saved views", |ui| {
                    if saved.is_empty() {
                        ui.label("Save a view first, with the menu at the top left.");
                    }
                    for s in saved.iter().filter(|s| s.view.is_ok()) {
                        changed |= tick(ui, &mut self.picks.saved, &s.name, &s.name);
                    }
                }),
            }
            if self.items.len() > 1 {
                menu(ui, "Baseline", |ui| {
                    for i in 0..self.items.len() {
                        if ui.radio(i == 0, &self.items[i].name).clicked() && i > 0 {
                            match self.picks.of {
                                Of::Attendants => self.picks.people[..=i].rotate_right(1),
                                Of::Sites => self.picks.sites[..=i].rotate_right(1),
                                Of::Periods => self.picks.spans[..=i].rotate_right(1),
                                Of::Saved => self.picks.saved[..=i].rotate_right(1),
                            }
                            changed = true;
                            break;
                        }
                    }
                });
            }
            if !self.items.is_empty() && ui.button("Clear picks").clicked() {
                match self.picks.of {
                    Of::Attendants => self.picks.people.clear(),
                    Of::Sites => self.picks.sites.clear(),
                    Of::Periods => self.picks.spans.clear(),
                    Of::Saved => self.picks.saved.clear(),
                }
                changed = true;
            }
        });
        changed
    }

    fn choose_periods(&mut self, ui: &mut Ui, choices: &Choices) -> bool {
        let mut changed = false;
        let around = |p: Period, d: Option<NaiveDate>| d.map(|d| p.around(d));
        menu(ui, "Quick picks", |ui| {
            let Some(last) = choices.last else { return };
            let month_before = last.checked_sub_months(Months::new(1));
            let year_before = last.checked_sub_months(Months::new(12));
            let now = Some(last);
            for (name, first, second) in [
                ("Newest month and the month before", around(Period::Month, month_before), around(Period::Month, now)),
                (
                    "Newest month and the same month a year before",
                    around(Period::Month, year_before),
                    around(Period::Month, now),
                ),
                ("Newest year and the year before", around(Period::Year, year_before), around(Period::Year, now)),
            ] {
                if ui.button(name).clicked() {
                    self.picks.spans = [first, second].into_iter().flatten().collect();
                    changed = true;
                    ui.close();
                }
            }
        });
        menu(ui, "Years", |ui| {
            for year in choices.years.iter().rev() {
                if let Some(span) = around(Period::Year, NaiveDate::from_ymd_opt(*year, 1, 1)) {
                    changed |= tick(ui, &mut self.picks.spans, &span, &span_name(span));
                }
            }
        });
        menu(ui, "Months", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                let mut month = around(Period::Month, choices.last);
                while let Some(span) =
                    month.filter(|(from, _)| choices.years.first().is_some_and(|y| from.year() >= *y))
                {
                    changed |= tick(ui, &mut self.picks.spans, &span, &span_name(span));
                    month = around(Period::Month, span.0.checked_sub_days(Days::new(1)));
                }
            });
        });
        menu(ui, "Other dates", |ui| {
            let wanted = "a date such as 3/14/2024";
            text_limit(ui, "From", &mut self.from.0, &mut self.from.1, read_date, wanted);
            text_limit(ui, "To", &mut self.to.0, &mut self.to.1, read_date, wanted);
            let span = self.from.1.zip(self.to.1);
            if span.is_some_and(|(a, b)| a > b) {
                ui.label("The first date is after the last one.");
            }
            let span = span.filter(|(a, b)| a <= b);
            if ui.add_enabled(span.is_some(), egui::Button::new("Add these dates")).clicked()
                && let Some(span) = span.filter(|s| !self.picks.spans.contains(s))
            {
                self.picks.spans.push(span);
                changed = true;
            }
        });
        changed
    }

    fn notes(&self, ui: &mut Ui) {
        let mut seen = false;
        for i in self.items.iter().filter(|i| i.days == 0) {
            ui.label(format!("No comparison data available for {}.", i.name));
            seen = true;
        }
        let days: Vec<_> = self.items.iter().map(|i| i.days).filter(|d| *d > 0).collect();
        if days.iter().any(|d| *d != days[0]) {
            ui.label("These do not cover the same number of days, so read the totals with that in mind.");
            seen = true;
        }
        if seen {
            ui.add_space(6.0);
        }
    }

    fn chart(&self, ui: &mut Ui) -> Option<Go> {
        let columns: Vec<_> = self
            .items
            .iter()
            .map(|i| Column {
                label: i.name.clone(),
                up: i.sum.overs.0,
                down: i.sum.shorts.0,
                red: false,
                known: i.days > 0,
                tip: if i.days == 0 {
                    format!("{}\nNo comparison data available.", i.name)
                } else {
                    format!("{}\n{}\n{} days in view", i.name, told(&i.sum), count(i.days as u64))
                },
            })
            .collect();
        ui.strong("Total overs and shorts");
        let i = Columns {
            name: "Overs and shorts compared",
            columns: &columns,
            line: None,
            ink: Ink::OverShort,
            unit: Unit::Money,
            joined: false,
            scale: None,
            height: 230.0,
            values: true,
        }
        .show(ui)?;
        self.open(&self.items[i], "errors", Filter::kind(Kind::Errors))
    }

    fn open(&self, item: &Item, what: &str, f: Filter) -> Option<Go> {
        let filters = item.filters.iter().cloned().chain([f]).collect();
        Some(Go::Records(format!("{}, {what}", item.name), filters))
    }

    fn table(&self, ui: &mut Ui, receipts: bool) -> Option<Go> {
        let mut go = None;
        ui.add_space(8.0);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            egui::Grid::new("compare").striped(true).spacing([24.0, 7.0]).show(ui, |ui| {
                ui.strong("Measure");
                for (n, i) in self.items.iter().enumerate() {
                    right(ui, |ui| ui.strong(&i.name));
                    if n > 0 {
                        right(ui, |ui| ui.strong("Change"));
                        right(ui, |ui| ui.strong("% change")).on_hover_text(PERCENT);
                    }
                }
                ui.end_row();
                ui.label("Days in view")
                    .on_hover_text("Days a file covers. For an attendant, from their first record to their last.");
                for (n, i) in self.items.iter().enumerate() {
                    right(ui, |ui| ui.label(count(i.days as u64)));
                    if n > 0 {
                        ui.label("");
                        ui.label("");
                    }
                }
                ui.end_row();
                for row in ROWS.iter().filter(|r| match r.name {
                    "% of receipts" => receipts,
                    "Per 100 transactions" | "% of dollar volume" => {
                        self.items.iter().any(|i| i.sum.rates != Default::default())
                    }
                    _ => true,
                }) {
                    ui.label(row.name).on_hover_text(row.help);
                    let base = &self.items[0];
                    for (n, i) in self.items.iter().enumerate() {
                        if value(ui, row, i) {
                            go = self.open(i, &row.name.to_lowercase(), (row.behind)(i));
                        }
                        if n > 0 {
                            changes(ui, row, base, i);
                        }
                    }
                    ui.end_row();
                }
            });
        });
        go
    }
}

const PERCENT: &str = "How much bigger or smaller, by size. Going from (10.00) to (15.00) is +50%, because the shorts grew by half. A change from over to short has no percent.";

/// Shows one number, and returns true if the user opened it.
fn value(ui: &mut Ui, row: &Row, i: &Item) -> bool {
    let (text, color) = match (row.of)(i) {
        _ if i.days == 0 => ("—".to_owned(), None),
        Value::Count(n) => (count(n), None),
        Value::Money(Some(c)) => (c.to_string(), Some(c)),
        Value::Money(None) => ("None".to_owned(), None),
        Value::Share(s) => (percent(s), None),
        Value::Rate(r) => (rate_text(r), None),
        Value::Few => ("Not enough data".to_owned(), None),
    };
    let nothing = matches!(&text[..], "—" | "None" | "Not enough data");
    let text = RichText::new(text).color(amount_color(ui, color.unwrap_or_default()));
    right(ui, |ui| {
        if nothing {
            ui.label(text);
            return false;
        }
        let r = ui.add(egui::Button::new(text).frame(false).sense(egui::Sense::click()));
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Show these records");
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Show records: {}, {}", i.name, row.name))
        });
        r.clicked()
    })
}

fn changes(ui: &mut Ui, row: &Row, base: &Item, i: &Item) {
    let known = base.days > 0 && i.days > 0;
    let plus = |up: bool, text: String| if up { format!("+{text}") } else { text };
    let (by, part, cents) = match ((row.of)(base), (row.of)(i)) {
        _ if !known => (None, None, Cents::ZERO),
        (Value::Count(a), Value::Count(b)) => {
            let (by, part) = change(a as i64, b as i64);
            let text = if by < 0 { format!("-{}", count(by.unsigned_abs())) } else { plus(by > 0, count(by as u64)) };
            (Some(text), part, Cents::ZERO)
        }
        (Value::Money(Some(a)), Value::Money(Some(b))) => {
            let (by, part) = change(a.0, b.0);
            (Some(Cents(by).to_string()), part, Cents(by))
        }
        (Value::Share(Some(a)), Value::Share(Some(b))) => {
            (Some(plus(b > a, format!("{:.3} points", (b - a) * 100.0))), None, Cents::ZERO)
        }
        (Value::Rate(Some(a)), Value::Rate(Some(b))) => {
            let part = (a > 0.0).then(|| (b - a) / a);
            (Some(plus(b > a, format!("{:.2}", b - a))), part, Cents::ZERO)
        }
        _ => (None, None, Cents::ZERO),
    };
    right(ui, |ui| ui.colored_label(amount_color(ui, cents), by.unwrap_or_else(|| "—".to_owned())));
    right(ui, |ui| match part {
        _ if known && !(enough(&base.sum) && enough(&i.sum)) => ui.weak("Not enough data"),
        Some(p) => ui.label(plus(p > 0.0, format!("{:.1}%", p * 100.0))),
        None => ui.label("—"),
    });
}

/// Keeps the order things were picked in.
fn tick<T: PartialEq + Clone>(ui: &mut Ui, list: &mut Vec<T>, item: &T, name: &str) -> bool {
    let mut on = list.contains(item);
    let changed = ui.checkbox(&mut on, name).changed();
    if changed && on {
        list.push(item.clone());
    } else if changed {
        list.retain(|i| i != item);
    }
    changed
}
