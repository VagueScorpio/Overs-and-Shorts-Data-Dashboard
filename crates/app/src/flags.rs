//! Flags worth a look, and the rules behind them.

use crate::catch;
use crate::filters::{Choices, WEEKDAYS, menu};
use crate::grid::{Cell, Col, Grid};
use crate::look::{count, percent};
use crate::views::Go;
use eframe::egui::{self, Ui};
use osd_engine::{Books, Flag, Reason, Rules, View};
use osd_export::Value;
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Only {
    #[default]
    All,
    Days,
    Months,
    Weekdays,
}

#[derive(Default)]
pub struct Flags {
    pub rules: Rules,
    /// Every flag in the data, newest first.
    pub all: Vec<Flag>,
    /// Those with a record in view, as positions in `all`.
    pub shown: Vec<usize>,
    only: Only,
    grid: Grid,
}

fn is_kind(f: &Flag, only: Only) -> bool {
    match f.reason {
        _ if only == Only::All => true,
        Reason::Day { .. } => only == Only::Days,
        Reason::Month { .. } => only == Only::Months,
        Reason::Weekday { .. } => only == Only::Weekdays,
    }
}

fn when(f: &Flag) -> String {
    match f.reason {
        Reason::Day { .. } => f.from.format("%a %b %-d, %Y").to_string(),
        Reason::Month { .. } => f.from.format("%B %Y").to_string(),
        Reason::Weekday { weekday, .. } => format!("{}s", WEEKDAYS[weekday]),
    }
}

/// What happened, in figures and without a reason why.
fn story(f: &Flag) -> String {
    match &f.reason {
        Reason::Day { amount, average, errors } => {
            format!("{amount}. Average error: {average}, from {} errors.", count(*errors as u64))
        }
        Reason::Month { errors, gross, months } => {
            let (mut now, mut usual) = (Vec::new(), Vec::new());
            if let Some((n, average)) = errors {
                now.push(format!("{} errors", count(*n)));
                usual.push(format!("{average:.1} errors"));
            }
            if let Some((sum, average)) = gross {
                now.push(format!("{}ross {sum}", if now.is_empty() { "G" } else { "g" }));
                usual.push(format!("gross {average}"));
            }
            format!("{}. Average of {months} months: {}.", now.join(", "), usual.join(", "))
        }
        Reason::Weekday { weekday, on_it, errors } => format!(
            "{} of {} errors ({}) fall on {}s.",
            count(*on_it as u64),
            count(*errors as u64),
            percent(Some(*on_it as f64 / *errors as f64)),
            WEEKDAYS[*weekday]
        ),
    }
}

impl Flags {
    pub fn new_books(&mut self, books: &Books) {
        self.all = books.flags(&self.rules);
    }

    pub fn refresh(&mut self, view: &View) {
        self.shown = self.in_view(view);
    }

    pub fn jump_to_top(&mut self) {
        self.grid.jump_to_top();
    }

    pub fn in_view(&self, view: &View) -> Vec<usize> {
        let seen: HashSet<usize> = view.records.iter().copied().collect();
        (0..self.all.len()).filter(|i| self.all[*i].records.iter().any(|r| seen.contains(r))).collect()
    }

    fn open(f: &Flag, choices: &Choices) -> Go {
        let who = choices.person(f.person).unwrap_or_default();
        Go::Records(format!("{who}, {}, errors", when(f)), vec![f.filter.clone()])
    }

    /// The newest few, for Home.
    pub fn show_newest(&self, ui: &mut Ui, choices: &Choices) -> Option<Go> {
        let mut go = None;
        ui.strong("Worth a look");
        if self.shown.is_empty() {
            ui.label("No flags for what is in view.");
            return None;
        }
        // Weekday flags speak for years, so they are never news.
        let news = self.shown.iter().map(|i| &self.all[*i]);
        let news: Vec<_> = news.filter(|f| !is_kind(f, Only::Weekdays)).take(5).collect();
        catch::name("Worth a look");
        catch::table(|| {
            let cols = ["Attendant", "When", "What stands out"].map(|n| catch::col(n, false, "")).into();
            let who = |f: &Flag| choices.person(f.person).unwrap_or_default().to_owned();
            (cols, news.iter().map(|f| [who(f), when(f), story(f)].map(Value::Text).into()).collect())
        });
        for f in news {
            ui.horizontal_wrapped(|ui| {
                let who = choices.person(f.person).unwrap_or_default();
                if ui.link(format!("{who}, {}", when(f))).on_hover_text("Show these records").clicked() {
                    go = Some(Flags::open(f, choices));
                }
                ui.label(story(f));
            });
        }
        let n = self.shown.len();
        let text = if n == 1 { "See the flag".to_owned() } else { format!("See all {} flags", count(n as u64)) };
        if ui.button(text).clicked() {
            go = Some(Go::Flags);
        }
        go
    }

    /// Returns where to go, and true if the user changed the rules.
    pub fn show(&mut self, ui: &mut Ui, books: &Books, choices: &Choices, version: u64) -> (Option<Go>, bool) {
        let before = self.rules;
        catch::label(
            ui,
            "A flag means worth a look. It is not a conclusion, and it does not say why something happened.",
        );
        ui.horizontal_wrapped(|ui| {
            for (only, name) in [
                (Only::All, "All flags"),
                (Only::Days, "Unusual days"),
                (Only::Months, "Unusual months"),
                (Only::Weekdays, "Weekdays"),
            ] {
                let n = self.shown.iter().filter(|i| is_kind(&self.all[**i], only)).count();
                if ui.selectable_label(self.only == only, format!("{name} ({})", count(n as u64))).clicked() {
                    self.only = only;
                    self.grid.jump_to_top();
                }
            }
            ui.separator();
            show_rules(ui, &mut self.rules);
        });
        catch::said(OWN_HISTORY);
        ui.weak(OWN_HISTORY);
        if self.only == Only::Weekdays {
            ui.weak("The app does not know who worked which days, so compare these with the schedule.");
        }
        ui.add_space(6.0);
        let rows: Vec<_> = self.shown.iter().copied().filter(|i| is_kind(&self.all[*i], self.only)).collect();
        let version = version * 4 + self.only as u64;
        let go = table(ui, &mut self.grid, &self.all, &rows, books, choices, version, true);
        (go, self.rules != before)
    }

    /// The flags of one attendant or site.
    #[allow(clippy::too_many_arguments)]
    pub fn show_some(
        &self,
        ui: &mut Ui,
        grid: &mut Grid,
        rows: &[usize],
        books: &Books,
        choices: &Choices,
        version: u64,
        names: bool,
    ) -> Option<Go> {
        catch::label(ui, "A flag means worth a look. It is not a conclusion.");
        table(ui, grid, &self.all, rows, books, choices, version, names)
    }
}

#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut Ui,
    grid: &mut Grid,
    all: &[Flag],
    rows: &[usize],
    books: &Books,
    choices: &Choices,
    version: u64,
    names: bool,
) -> Option<Go> {
    if rows.is_empty() {
        ui.add_space(8.0);
        ui.label("No flags here.");
        return None;
    }
    let clicked = grid.show(ui, version, &cols(names), rows.len(), Some("Show these records"), |r, col| {
        cell(&all[rows[r]], books, choices, col)
    });
    clicked.map(|r| Flags::open(&all[rows[r]], choices))
}

pub fn cols(names: bool) -> Vec<Col> {
    let mut cols = vec![Col::text("When", 140.0, "")];
    if names {
        cols.push(Col::text("Attendant", 150.0, ""));
    }
    cols.extend([
        Col::text("Site", 100.0, ""),
        Col::text("Flag", 120.0, ""),
        Col::text("What stands out", 420.0, "In figures, without a reason why."),
    ]);
    cols
}

pub fn cell<'a>(f: &Flag, books: &Books, choices: &'a Choices, col: &str) -> Cell<'a> {
    match col {
        "When" => Cell::Dated(f.to, when(f)),
        "Attendant" => Cell::Text(choices.person(f.person).unwrap_or_default().into()),
        "Site" => {
            let sites: BTreeSet<_> = f.records.iter().map(|i| books.records[*i].site.as_str()).collect();
            Cell::Text(sites.into_iter().collect::<Vec<_>>().join(", ").into())
        }
        "Flag" => Cell::Text(
            match f.reason {
                Reason::Day { .. } => "Unusual day",
                Reason::Month { .. } => "Unusual month",
                Reason::Weekday { .. } => "Weekday",
            }
            .into(),
        ),
        _ => Cell::Text(story(f).into()),
    }
}

fn show_rules(ui: &mut Ui, rules: &mut Rules) {
    menu(ui, "Rules", |ui| {
        let number = |ui: &mut Ui, name: &str, value: &mut u32, from: u32, to: u32| {
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let drag = ui.add(egui::DragValue::new(value).range(from..=to).speed(0.1));
                let label = ui.label(name);
                drag.labelled_by(label.id);
            });
        };
        // Kept in tenths, so 2.0 is exactly 2.0 every time.
        let deviations = |ui: &mut Ui, name: &str, tenths: &mut u32| {
            let mut value = f64::from(*tenths) / 10.0;
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let drag = egui::DragValue::new(&mut value).range(0.5..=9.9).speed(0.02).fixed_decimals(1);
                let drag = ui.add(drag);
                let label = ui.label(name).on_hover_text(DEVIATION);
                if drag.labelled_by(label.id).changed() {
                    *tenths = (value * 10.0).round() as u32;
                }
            });
        };
        ui.checkbox(&mut rules.days, "Unusual days");
        deviations(ui, "standard deviations from their average error", &mut rules.day_tenths);
        number(ui, "errors needed, or more", &mut rules.day_errors, 2, 999);
        ui.checkbox(&mut rules.months, "Unusual months, by errors or gross");
        deviations(ui, "standard deviations above their average month", &mut rules.month_tenths);
        number(ui, "months needed, or more", &mut rules.month_count, 2, 99);
        ui.checkbox(&mut rules.weekdays, "Many errors on one weekday");
        number(ui, "percent of their errors, or more", &mut rules.weekday_percent, 15, 100);
        number(ui, "weekday errors needed in all, or more", &mut rules.weekday_errors, 2, 999);
        ui.add_space(4.0);
        ui.weak("Drag a number, or click it and type.");
        if ui.add_enabled(*rules != Rules::default(), egui::Button::new("Use the standard rules")).clicked() {
            *rules = Rules::default();
        }
    });
}

const OWN_HISTORY: &str = "Attendants are measured against their own whole history. The filters above choose which flags show, and do not change what they are measured against.";
const DEVIATION: &str = "How far amounts usually are from the average. A higher number here means fewer flags.";

#[cfg(test)]
mod tests {
    use super::*;
    use osd_engine::{Cents, Filter};

    #[test]
    fn stories() {
        let day = chrono::NaiveDate::from_ymd_opt(2024, 5, 1).unwrap();
        let tell =
            |reason| story(&Flag { person: 1, reason, from: day, to: day, records: vec![], filter: Filter::default() });
        assert_eq!(
            tell(Reason::Day { amount: Cents(-5210), average: Cents(-87), errors: 25 }),
            "(52.10). Average error: (0.87), from 25 errors."
        );
        assert_eq!(
            tell(Reason::Month { errors: None, gross: Some((Cents(900), Cents(300))), months: 6 }),
            "Gross 9.00. Average of 6 months: gross 3.00."
        );
        assert_eq!(
            tell(Reason::Month { errors: Some((9, 4.25)), gross: Some((Cents(900), Cents(300))), months: 6 }),
            "9 errors, gross 9.00. Average of 6 months: 4.2 errors, gross 3.00."
        );
        assert_eq!(tell(Reason::Weekday { weekday: 1, on_it: 2, errors: 5 }), "2 of 5 errors (40.0%) fall on Mondays.");
    }
}
