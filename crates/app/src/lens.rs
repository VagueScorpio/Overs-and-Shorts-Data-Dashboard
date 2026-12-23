//! Trends, calendar, patterns and distribution, for whoever is in view.
//! The same pages serve everyone together, one attendant, or one site.

use crate::catch;
use crate::charts::{self, BoxRow, Column, Columns, Ink, Shade, Unit, boxes, legend};
use crate::filters::WEEKDAYS;
use crate::grid::{Cell, Col, Grid};
use crate::look::{count, marks, money, percent, scrolled, written};
use crate::views::{ENOUGH, ERRORS, GROSS, Go, NET, SHORT_DAY, enough};
use chrono::{Datelike, NaiveDate};
use eframe::egui::{self, Sense, Ui, vec2};
use osd_engine::{
    Books, Cents, Filter, Kind, Period, Point, Slice, Split, Spread, Summary, View, bins, rolling, share,
};
use osd_export::{Boxes, Calendar, Day, Drawing, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Page {
    #[default]
    Trends,
    Calendar,
    Patterns,
    Distribution,
}

impl Page {
    pub fn name(self) -> &'static str {
        match self {
            Page::Trends => "Trends",
            Page::Calendar => "Calendar",
            Page::Patterns => "Patterns",
            Page::Distribution => "Distribution",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Measure {
    Both,
    Net,
    Gross,
    Errors,
}

impl Measure {
    fn name(self) -> &'static str {
        match self {
            Measure::Both => "Overs and shorts",
            Measure::Net => "Net",
            Measure::Gross => "Gross",
            Measure::Errors => "Errors",
        }
    }
    fn help(self) -> &'static str {
        match self {
            Measure::Both => "Overs go up and shorts go down, so neither hides the other.",
            Measure::Net => NET,
            Measure::Gross => GROSS,
            Measure::Errors => ERRORS,
        }
    }
    /// One number. Overs and shorts together come to the net.
    fn of(self, s: &Summary) -> i64 {
        match self {
            Measure::Both | Measure::Net => s.net().0,
            Measure::Gross => s.gross().0,
            Measure::Errors => s.errors() as i64,
        }
    }
    fn write(self, value: i64) -> String {
        if self == Measure::Errors { count(value.unsigned_abs()) } else { Cents(value).to_string() }
    }
}

const STEPS: [(Period, &str); 4] =
    [(Period::Day, "Day"), (Period::Week, "Week"), (Period::Month, "Month"), (Period::Year, "Year")];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum BoxFor {
    Site,
    Attendant,
    Weekday,
}

/// What the user picked, as saved views keep it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Picks {
    step: Period,
    measure: Measure,
    shade: Measure,
    edge: u32,
    boxes: BoxFor,
}

/// Kept when moving between attendants and pages.
#[derive(Default)]
pub struct Choices {
    pub picks: Picks,
    grid: Grid,
}

impl Default for Picks {
    fn default() -> Picks {
        Picks { step: Period::Month, measure: Measure::Both, shade: Measure::Net, edge: 1, boxes: BoxFor::Site }
    }
}

impl Choices {
    pub fn jump_to_top(&mut self) {
        self.grid.jump_to_top();
    }
}

/// Records in view, and what has been worked out from them so far.
#[derive(Default)]
pub struct Lens {
    view: View,
    sum: Summary,
    /// Whose records a click opens, and their name. Empty for everyone.
    base: Filter,
    who: String,
    trend: Option<(Period, Vec<Point>)>,
    days: Option<Squares>,
}

struct Squares {
    known: BTreeMap<NaiveDate, Summary>,
    years: Vec<i32>,
}

impl Lens {
    pub fn new(books: &Books, view: View, base: Filter, who: String) -> Lens {
        Lens { sum: books.summary(&view), view, base, who, trend: None, days: None }
    }

    /// Opens the errors behind part of a chart.
    fn open(&self, what: &str, f: Filter) -> Go {
        let title =
            if self.who.is_empty() { format!("{what}, errors") } else { format!("{}, {what}, errors", self.who) };
        let kind = if f.kind == Kind::All { Kind::Errors } else { f.kind };
        Go::Records(title, vec![Filter { sites: self.base.sites.clone(), people: self.base.people.clone(), kind, ..f }])
    }

    pub fn show(&mut self, ui: &mut Ui, page: Page, version: u64, choices: &mut Choices, books: &Books) -> Option<Go> {
        let name = (page.name(), self.who.clone());
        match page {
            Page::Trends => {
                // In a small window the page scrolls, so the table keeps some room.
                let room = ui.available_height();
                scrolled(ui, name, |ui| self.show_trends(ui, room, version, choices, books))
            }
            Page::Calendar => scrolled(ui, name, |ui| self.show_calendar(ui, choices, books)),
            Page::Patterns => scrolled(ui, name, |ui| self.show_patterns(ui, choices, books)),
            Page::Distribution => scrolled(ui, name, |ui| self.show_distribution(ui, choices, books)),
        }
    }

    fn show_trends(
        &mut self,
        ui: &mut Ui,
        room: f32,
        version: u64,
        choices: &mut Choices,
        books: &Books,
    ) -> Option<Go> {
        let top = ui.cursor().top();
        ui.horizontal_wrapped(|ui| {
            for (step, name) in STEPS {
                if ui.selectable_label(choices.picks.step == step, name).clicked() {
                    choices.picks.step = step;
                    choices.jump_to_top();
                }
            }
            ui.separator();
            pick_measure(
                ui,
                &mut choices.picks.measure,
                &[Measure::Both, Measure::Net, Measure::Gross, Measure::Errors],
            );
        });
        let (step, measure) = (choices.picks.step, choices.picks.measure);
        if self.trend.as_ref().is_none_or(|(s, _)| *s != step) {
            self.trend = Some((step, books.trend(&self.view, step)));
        }
        let points = &self.trend.as_ref()?.1;
        let average =
            if step == Period::Day && enough(&self.sum) { rolling(points, |s| measure.of(s)) } else { Vec::new() };
        if step == Period::Day {
            let note = if average.is_empty() {
                "The 7-day average needs at least 5 errors. Not enough data."
            } else if average.iter().all(Option::is_none) {
                "The 7-day average needs seven days in a row, and the filter or the files leave gaps."
            } else {
                "The line averages each day with the six before it. Days without errors count as zero."
            };
            catch::said(note);
            ui.weak(note);
        }
        let columns: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let value = measure.of(&p.sum);
                let (up, down) = match measure {
                    Measure::Both => (p.sum.overs.0, p.sum.shorts.0),
                    _ => (value.max(0), value.min(0)),
                };
                let mut tip = format!("{}\n{}", long_name(p, step), told(&p.sum));
                if let Some(v) = average.get(i).copied().flatten() {
                    let v = if measure == Measure::Errors {
                        format!("{v:.1}")
                    } else {
                        Cents(v.round() as i64).to_string()
                    };
                    let of = if measure == Measure::Both { "net" } else { &measure.name().to_lowercase() };
                    tip += &format!("\n7-day average {of}: {v}");
                }
                if p.known == 0 {
                    tip = format!("{}\nNot in the files, or hidden by a filter.", long_name(p, step));
                } else if p.known < p.days() {
                    tip += &format!("\nOnly {} of {} days are in view.", p.known, p.days());
                }
                Column { label: short_name(p, step), up, down, red: false, known: p.known > 0, tip }
            })
            .collect();
        let name = format!("{} by {}", measure.name(), step_name(step).to_lowercase());
        let line_name = if measure == Measure::Both { "7-day average, net" } else { "7-day average" };
        let clicked = Columns {
            name: &name,
            columns: &columns,
            line: average.iter().any(Option::is_some).then_some((line_name, &average[..])),
            ink: if matches!(measure, Measure::Both | Measure::Net) { Ink::OverShort } else { Ink::Plain },
            unit: if measure == Measure::Errors { Unit::Count } else { Unit::Money },
            joined: false,
            scale: None,
            height: (room * 0.45).clamp(200.0, 360.0),
            values: false,
            listed: true,
            what: measure.help(),
        }
        .show(ui);
        ui.add_space(6.0);
        let cols = [
            Col::text(step_name(step), 180.0, ""),
            Col::number("Errors", 62.0, ERRORS),
            Col::number("Overs", 80.0, "All the over amounts added up."),
            Col::number("Shorts", 80.0, "All the short amounts added up."),
            Col::number("Net", 80.0, NET),
            Col::number("Gross", 80.0, GROSS),
            Col::number("Days in view", 100.0, "Days a file covers. Fewer days make a smaller total."),
        ];
        // Newest first, like every other table.
        let line = |r: usize| &points[points.len() - 1 - r];
        let left = (room - (ui.cursor().top() - top) - 8.0).max(230.0);
        let row = ui
            .allocate_ui(vec2(ui.available_width(), left), |ui| {
                choices.grid.show(
                    ui,
                    version * 4 + step as u64,
                    &cols,
                    points.len(),
                    Some("Show these records"),
                    |r, col| {
                        let p = line(r);
                        match col {
                            "Errors" => Cell::Count(p.sum.errors()),
                            "Overs" => Cell::Money(p.sum.overs),
                            "Shorts" => Cell::Money(p.sum.shorts),
                            "Net" => Cell::Money(p.sum.net()),
                            "Gross" => Cell::Money(p.sum.gross()),
                            "Days in view" => Cell::Count(p.known.into()),
                            _ => Cell::Dated(p.from, long_name(p, step)),
                        }
                    },
                )
            })
            .inner;
        let p = clicked.map(|i| &points[i]).or(row.map(line))?;
        Some(self.open(&long_name(p, step), Filter::days(p.from, p.to)))
    }

    fn show_calendar(&mut self, ui: &mut Ui, choices: &mut Choices, books: &Books) -> Option<Go> {
        ui.horizontal_wrapped(|ui| {
            pick_measure(ui, &mut choices.picks.shade, &[Measure::Net, Measure::Gross, Measure::Errors]);
        });
        let squares = self.days.get_or_insert_with(|| {
            let points = books.trend(&self.view, Period::Day);
            let known: BTreeMap<_, _> = points.iter().filter(|p| p.known > 0).map(|p| (p.from, p.sum)).collect();
            let years: BTreeSet<_> = known.keys().map(Datelike::year).collect();
            Squares { known, years: years.into_iter().rev().collect() }
        });
        let measure = choices.picks.shade;
        let cuts = quarters(squares.known.values().map(|s| measure.of(s).abs()));
        ui.add_space(4.0);
        let key = key(measure, &cuts, squares.known.values().map(|s| measure.of(s).abs()).max().unwrap_or(0));
        show_key(ui, measure, &key);
        let mut opened = None;
        let shade = |d: NaiveDate| match squares.known.get(&d).map(|s| measure.of(s)) {
            None => Shade::Unknown,
            Some(0) => Shade::Zero,
            Some(v) => {
                let level = cuts.iter().filter(|c| v.abs() > **c).count();
                match (measure, v < 0) {
                    (Measure::Gross | Measure::Errors, _) => Shade::Size(level),
                    (_, true) => Shade::Short(level),
                    (_, false) => Shade::Over(level),
                }
            }
        };
        catch::chart(&format!("{} by day", measure.name()), false, measure.help(), || {
            let day = |day: NaiveDate| Day {
                day,
                shade: shade(day),
                value: squares.known.get(&day).map_or(0, |s| measure.of(s)),
            };
            let days = |y: &i32| {
                let first = NaiveDate::from_ymd_opt(*y, 1, 1).unwrap_or_default();
                (*y, first.iter_days().take_while(|d| d.year() == *y).map(day).collect())
            };
            let unit = if measure == Measure::Errors { Unit::Count } else { Unit::Money };
            Drawing::Calendar(Calendar { years: squares.years.iter().map(days).collect(), key, unit })
        });
        let tell = |d: NaiveDate| {
            let day = d.format("%A, %B %-d, %Y");
            squares.known.get(&d).map_or_else(
                || format!("{day}\nNot in the files, or hidden by a filter."),
                |s| format!("{day}\n{}", told(s)),
            )
        };
        for year in &squares.years {
            ui.add_space(12.0);
            ui.strong(year.to_string());
            opened = opened.or(charts::year(ui, *year, shade, tell));
        }
        ui.add_space(12.0);
        opened.map(|d| self.open(&d.format(SHORT_DAY).to_string(), Filter::days(d, d)))
    }

    fn show_patterns(&mut self, ui: &mut Ui, choices: &mut Choices, books: &Books) -> Option<Go> {
        if !enough(&self.sum) {
            return not_enough(ui, &self.sum);
        }
        catch::label(
            ui,
            format!(
                "From {} errors over {} days. If errors were spread evenly, each group's share of errors would match its share of days.",
                count(self.sum.errors()),
                count(self.view.days.len() as u64),
            ),
        );
        let mut go = None;
        let weekdays = WEEKDAYS.map(|d| (d.to_owned(), d[..3].to_owned()));
        go = go.or(self.pattern(ui, books, "Day of the week", Split::Weekdays, &weekdays));
        let thirds = ["Days 1 to 10", "Days 11 to 20", "Day 21 to the end"];
        let thirds = thirds.map(|n| (n.to_owned(), n.trim_start_matches("Days ").replace("Day 21", "21")));
        go = go.or(self.pattern(ui, books, "Part of the month", Split::Thirds, &thirds));
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.label("Days to count at each end of the month:");
            for n in [1, 3, 5] {
                ui.selectable_value(&mut choices.picks.edge, n, n.to_string());
            }
        });
        let n = choices.picks.edge;
        let ends = if n == 1 {
            ["First day".to_owned(), "Days between".to_owned(), "Last day".to_owned()]
        } else {
            [format!("First {n} days"), "Days between".to_owned(), format!("Last {n} days")]
        };
        let ends = ends.map(|n| (n.clone(), n));
        go = go.or(self.pattern(ui, books, "First and last days of the month", Split::Edges(n), &ends));
        ui.add_space(12.0);
        go
    }

    /// A chart and table for one way of splitting days. Names are long, then short.
    fn pattern(&self, ui: &mut Ui, books: &Books, title: &str, how: Split, names: &[(String, String)]) -> Option<Go> {
        let slices = books.split(&self.view, how);
        ui.add_space(12.0);
        ui.strong(title);
        let (all, days) = (self.sum.errors(), self.view.days.len() as i64);
        let of_errors = |s: &Slice| percent(part(s.sum.errors(), all));
        let of_days = |s: &Slice| percent(part(s.days as u64, days as u64));
        let columns: Vec<_> = slices
            .iter()
            .zip(names)
            .map(|(s, (long, short))| Column {
                label: short.clone(),
                up: s.sum.errors() as i64,
                down: 0,
                red: false,
                known: s.days > 0,
                tip: format!(
                    "{long}\n{}\n{} of errors, {} of days ({})",
                    told(&s.sum),
                    of_errors(s),
                    of_days(s),
                    count(s.days as u64)
                ),
            })
            .collect();
        ui.weak("Errors in each group");
        let mut opened = Columns {
            name: title,
            columns: &columns,
            line: None,
            ink: Ink::Plain,
            unit: Unit::Count,
            joined: false,
            scale: None,
            height: 170.0,
            values: true,
            listed: true,
            what: "Errors in each group.",
        }
        .show(ui);
        let rows = pattern_rows(&slices, names.iter().map(|(long, _)| long.as_str()), all, days as u64);
        catch::name(title);
        catch::table(|| (PATTERN.map(|(name, help)| catch::col(name, name != "Group", help)).into(), rows.clone()));
        egui::ScrollArea::horizontal().id_salt((title, "table")).show(ui, |ui| {
            egui::Grid::new(title).striped(true).spacing([24.0, 6.0]).show(ui, |ui| {
                for (i, (h, _)) in PATTERN.into_iter().enumerate() {
                    if i == 0 {
                        ui.strong(h)
                    } else {
                        right(ui, |ui| ui.strong(h))
                    };
                }
                ui.end_row();
                for (i, row) in rows.iter().enumerate() {
                    for (n, v) in row.iter().enumerate() {
                        if n == 0 {
                            if ui.link(v.text()).on_hover_text("Show these records").clicked() {
                                opened = Some(i);
                            }
                            continue;
                        }
                        right(ui, |ui| written(ui, v));
                    }
                    ui.end_row();
                }
            });
        });
        let i = opened?;
        Some(self.open(&names[i].0, slices[i].filter.clone()))
    }

    fn show_distribution(&mut self, ui: &mut Ui, choices: &mut Choices, books: &Books) -> Option<Go> {
        if !enough(&self.sum) {
            return not_enough(ui, &self.sum);
        }
        let mut go = None;
        let amounts = || self.view.records.iter().map(|i| books.records[*i].amount);
        catch::label(ui, format!("From {} errors. Figures of 0.00 are left out.", count(self.sum.errors())));
        ui.add_space(12.0);
        ui.strong("How many errors of each size");
        let bars = bins(amounts());
        let signed = |short: bool, c: Cents| if short { -c } else { c };
        let columns: Vec<_> = bars
            .iter()
            .map(|b| {
                let what = if b.short { "Short" } else { "Over" };
                let size = match b.most {
                    Some(most) => format!("{what} by {} to {most}", b.least),
                    None => format!("{what} by {} or more", b.least),
                };
                let errors = if b.count == 1 { "error" } else { "errors" };
                let start = if b.least == Cents(1) { Cents::ZERO } else { b.least };
                Column {
                    label: money(signed(b.short, start)) + if b.most.is_none() { "+" } else { "" },
                    up: b.count as i64,
                    down: 0,
                    red: b.short,
                    known: true,
                    tip: format!(
                        "{size}\n{} {errors}, {} of all",
                        count(b.count),
                        percent(share(Cents(b.count as i64), Cents(self.sum.errors() as i64)))
                    ),
                }
            })
            .collect();
        let clicked = Columns {
            name: "Errors by size",
            columns: &columns,
            line: None,
            ink: Ink::OverShort,
            unit: Unit::Count,
            joined: false,
            scale: None,
            height: 240.0,
            values: false,
            listed: false,
            what: "How many errors were of each size. The bar at each end holds everything bigger too.",
        }
        .show(ui);
        ui.weak("Each label is where its bar starts. The bar at each end holds everything bigger too.");
        if let Some(i) = clicked {
            let what = columns[i].tip.lines().next().unwrap_or_default().to_lowercase();
            go = Some(self.open(&what, bars[i].filter()));
        }

        ui.add_space(20.0);
        ui.strong("Where most errors fall");
        ui.horizontal(|ui| {
            ui.label("One row for each");
            for (by, name) in [(BoxFor::Site, "site"), (BoxFor::Attendant, "attendant"), (BoxFor::Weekday, "weekday")] {
                ui.selectable_value(&mut choices.picks.boxes, by, name);
            }
        });
        ui.label(SPREAD);
        ui.add_space(6.0);
        let (names, filters, rows) = self.box_rows(books, choices.picks.boxes);
        catch::chart("Spread of errors", false, SPREAD, || {
            Drawing::Boxes(Boxes { rows: rows.iter().map(|r| (r.name.clone(), r.count, r.spread.clone())).collect() })
        });
        if let Some(i) = boxes(ui, "Spread of errors", &rows) {
            go = Some(self.open(&names[i], filters[i].clone()));
        }
        ui.add_space(12.0);
        go
    }

    fn box_rows(&self, books: &Books, by: BoxFor) -> (Vec<String>, Vec<Filter>, Vec<BoxRow>) {
        // Sorted by name, with the number to tell two people of one name apart.
        let mut groups: BTreeMap<(String, i64), (Filter, Vec<Cents>)> = BTreeMap::new();
        for i in &self.view.records {
            let r = &books.records[*i];
            let day = r.day.weekday().num_days_from_sunday() as usize;
            let key = match by {
                BoxFor::Site => (r.site.clone(), 0),
                BoxFor::Attendant => (r.attendant.clone(), r.person),
                BoxFor::Weekday => (String::new(), day as i64),
            };
            let (_, amounts) = groups.entry(key).or_insert_with(|| {
                let f = match by {
                    BoxFor::Site => Filter::site(&r.site),
                    BoxFor::Attendant => Filter::person(r.person),
                    BoxFor::Weekday => {
                        let mut weekdays = [false; 7];
                        weekdays[day] = true;
                        Filter { weekdays, ..Filter::default() }
                    }
                };
                (f, Vec::new())
            });
            amounts.push(r.amount);
        }
        let (mut names, mut filters, mut rows) = (Vec::new(), Vec::new(), Vec::new());
        for ((name, n), (filter, amounts)) in groups {
            let name = if by == BoxFor::Weekday { WEEKDAYS[n as usize].to_owned() } else { name };
            let sum = Summary::of(amounts.iter().copied());
            let spread = Spread::of(amounts).filter(|_| enough(&sum));
            let tip = match &spread {
                Some(s) => format!(
                    "{name}\n{}\nMiddle error {}\nHalf fall between {} and {}\n{} far from the rest",
                    told(&sum),
                    s.middle,
                    s.low_quarter,
                    s.high_quarter,
                    count(s.outside.len() as u64)
                ),
                None => format!("{name}\n{}\nNot enough data for a box. It needs {ENOUGH} errors.", told(&sum)),
            };
            rows.push(BoxRow { name: name.clone(), count: sum.errors(), spread, tip });
            names.push(name);
            filters.push(filter);
        }
        (names, filters, rows)
    }
}

const SPREAD: &str = "The blue box holds the middle half of the errors, and the line across it is the middle one. The thin line reaches the usual range. Circles are far from the rest.";

/// The columns of the pattern tables, and what the page says about them.
pub const PATTERN: [(&str, &str); 8] = [
    ("Group", ""),
    ("Errors", ERRORS),
    ("% of errors", ""),
    ("Days", ""),
    ("% of days", ""),
    ("Net", NET),
    ("Gross", GROSS),
    ("Average size", ""),
];

fn part(n: u64, whole: u64) -> Option<f64> {
    share(Cents(n as i64), Cents(whole as i64))
}

/// A row for each group of days. `errors` and `days` are of everything in view.
pub fn pattern_rows<'a>(
    slices: &[Slice],
    names: impl Iterator<Item = &'a str>,
    errors: u64,
    days: u64,
) -> Vec<Vec<Value>> {
    let row = |(s, name): (&Slice, &str)| {
        vec![
            name.into(),
            Value::Count(s.sum.errors()),
            Value::Share(part(s.sum.errors(), errors)),
            Value::Count(s.days as u64),
            Value::Share(part(s.days as u64, days)),
            Value::Money(s.sum.net()),
            Value::Money(s.sum.gross()),
            s.sum.average_size().filter(|_| enough(&s.sum)).map_or(Value::Few, Value::Money),
        ]
    };
    slices.iter().zip(names).map(row).collect()
}

/// Puts a value at the right of its place in a table.
pub fn right<T>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> T) -> T {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), content).inner
}

fn pick_measure(ui: &mut Ui, now: &mut Measure, list: &[Measure]) {
    for m in list {
        ui.selectable_value(now, *m, m.name()).on_hover_text(m.help());
    }
}

fn not_enough(ui: &mut Ui, s: &Summary) -> Option<Go> {
    ui.add_space(16.0);
    let n = s.errors();
    let are = if n == 1 { "is" } else { "are" };
    ui.label(format!("Not enough data. This needs at least {ENOUGH} errors, and there {are} {n} in view."));
    None
}

/// Net and gross always go together, because overs and shorts cancel.
pub fn told(s: &Summary) -> String {
    let n = s.errors();
    format!("{} {}, net {}, gross {}", count(n), if n == 1 { "error" } else { "errors" }, s.net(), s.gross())
}

fn step_name(step: Period) -> &'static str {
    STEPS.iter().find(|(s, _)| *s == step).map_or("", |(_, name)| name)
}

fn short_name(p: &Point, step: Period) -> String {
    let format = match step {
        Period::Day | Period::Week => "%b %-d, %y",
        Period::Month => "%b %Y",
        Period::Year => "%Y",
    };
    p.from.format(format).to_string()
}

fn long_name(p: &Point, step: Period) -> String {
    match step {
        Period::Day => p.from.format("%a %b %-d, %Y").to_string(),
        Period::Week => format!("{} to {}", p.from.format("%b %-d"), p.to.format(SHORT_DAY)),
        Period::Month => p.from.format("%B %Y").to_string(),
        Period::Year => p.from.format("%Y").to_string(),
    }
}

/// Splits the sizes above zero into four even groups. Fewer if sizes repeat.
pub fn quarters(sizes: impl Iterator<Item = i64>) -> Vec<i64> {
    let mut sizes: Vec<_> = sizes.filter(|s| *s > 0).collect();
    sizes.sort_unstable();
    let Some(last) = sizes.last().copied() else { return Vec::new() };
    let mut cuts: Vec<_> = (1..4).map(|q| sizes[(sizes.len() * q / 4).min(sizes.len() - 1)]).collect();
    cuts.dedup();
    cuts.retain(|c| *c < last);
    cuts
}

type Key = Vec<(Vec<Shade>, String)>;

/// What each shade on the calendar means.
fn key(measure: Measure, cuts: &[i64], most: i64) -> Key {
    let mut out = vec![
        (vec![Shade::Unknown], "Not in view".to_owned()),
        (vec![Shade::Zero], if measure == Measure::Net { "Net of 0.00" } else { "No errors" }.to_owned()),
    ];
    let mut from = 1;
    for (level, to) in cuts.iter().copied().chain([most]).enumerate().filter(|(_, to)| *to > 0) {
        let shades = if measure == Measure::Net {
            vec![Shade::Over(level), Shade::Short(level)]
        } else {
            vec![Shade::Size(level)]
        };
        let text =
            if from == to { measure.write(to) } else { format!("{} to {}", measure.write(from), measure.write(to)) };
        out.push((shades, text));
        from = to + 1;
    }
    out
}

fn show_key(ui: &mut Ui, measure: Measure, key: &Key) {
    let ink = marks(ui);
    let swatches = |ui: &mut Ui, shades: &[Shade], text: &str| {
        // Placed as one piece, so it moves to the next line whole.
        let color = ui.visuals().text_color();
        let words = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.0), color);
        let side = shades.len() as f32 * 16.0 + 2.0;
        let (rect, _) = ui.allocate_exact_size(vec2(side + words.size().x + 8.0, 16.0), Sense::hover());
        for (i, shade) in shades.iter().enumerate() {
            let at = rect.min + vec2(i as f32 * 16.0, 1.5);
            charts::square(ui.painter(), egui::Rect::from_min_size(at, vec2(13.0, 13.0)), *shade, &ink);
        }
        let at = egui::pos2(rect.min.x + side, rect.center().y - words.size().y / 2.0);
        ui.painter().galley(at, words, color);
    };
    ui.horizontal_wrapped(|ui| {
        for (shades, text) in key {
            swatches(ui, shades, text);
        }
    });
    if measure == Measure::Net {
        legend(ui, &[(ink.over, false, "Over"), (ink.short, false, "Short")]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_groups() {
        assert_eq!(quarters([0, 1, 2, 3, 4, 5, 6, 7, 8].into_iter()), [3, 5, 7]);
        assert_eq!(quarters([1, 1, 1, 1, 2].into_iter()), [1]);
        assert_eq!(quarters([5, 5].into_iter()), [0; 0]);
        assert_eq!(quarters([0].into_iter()), [0; 0]);
    }
}
