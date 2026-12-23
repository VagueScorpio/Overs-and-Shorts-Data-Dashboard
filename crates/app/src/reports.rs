//! The Reports page: a whole report on everyone, a site or an attendant, and a
//! shareable one that shows an attendant only their own figures.

use crate::export::{Export, Kind, READABLE};
use crate::filters::{Choices, WEEKDAYS, menu};
use crate::flags;
use crate::grid::{Cell, Col};
use crate::lens::{PATTERN, pattern_rows};
use crate::look::{count, scrolled, written};
use crate::meanings::{Facts, meaning, records_text};
use crate::views::{
    ENOUGH, ERRORS, GROSS, Go, NET, Profile, RECORD_COLS, Subject, Trace, Views, enough, long, people_cols,
    period_cell, period_cols, person_cell, rate_cards, record_cell, remark_cell, remark_cols, site_cell, site_cols,
    summary, totals,
};
use crate::{catch, desk};
use eframe::egui::{self, Ui};
use osd_engine::{Books, Cents, Filter, Kind as Records, Period, Split, Summary, View};
use osd_export::{Bar, Bars, Drawing, Figure, Ink, Meaning, Part, Report, Table, Unit, Value};
use std::collections::{BTreeSet, HashSet};

const ATTENDANTS: usize = 0;
const SITES: usize = 1;
const MONTHS: usize = 2;
const WEEK: usize = 3;
const FLAGS: usize = 4;
const COMMENTS: usize = 5;
const EVERY: usize = 6;
const PARTS: [&str; 7] =
    ["Attendants", "Sites", "Months", "Days of the week", "Flags", "Comments and notes", "Every record"];

/// With fewer other people than this, an average would give their figures away.
const OTHERS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
struct Picks {
    share: bool,
    /// Nobody means everyone.
    about: Option<Subject>,
    parts: [bool; PARTS.len()],
    /// Whose shareable report it is.
    person: Option<i64>,
    comments: bool,
    places: bool,
}

#[derive(Default)]
pub struct ReportsPage {
    picks: Picks,
    find: String,
    /// The report, for this version of the data and these picks.
    made: Option<(u64, Picks, Made)>,
}

struct Made {
    report: Report,
    /// Comments left out because they name someone else.
    left_out: usize,
}

impl Default for Picks {
    fn default() -> Picks {
        let mut parts = [true; PARTS.len()];
        parts[EVERY] = false;
        Picks { share: false, about: None, parts, person: None, comments: false, places: false }
    }
}

impl ReportsPage {
    /// Lets go of whoever is no longer in the data.
    pub fn keep_known(&mut self, choices: &Choices) {
        let p = &mut self.picks;
        p.person = p.person.filter(|p| choices.person(*p).is_some());
        p.about = p.about.take().filter(|s| match s {
            Subject::Person(id) => choices.person(*id).is_some(),
            Subject::Site(name) => choices.sites.contains(name),
        });
        self.made = None;
    }

    pub fn show(&mut self, ui: &mut Ui, v: &Views, books: &Books) -> Option<Go> {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.picks.share, false, "Full report");
            ui.selectable_value(&mut self.picks.share, true, "Report to share with one attendant");
        });
        ui.add_space(4.0);
        if self.picks.share {
            self.choose_shared(ui, v)
        } else {
            self.choose_full(ui, v)
        }
        ui.add_space(4.0);
        if self.picks.share && self.picks.person.is_none() {
            ui.label("Choose an attendant to see their report.");
            return None;
        }
        if self.made.as_ref().is_none_or(|(version, picks, _)| *version != v.version || *picks != self.picks) {
            let made = match self.picks.person.filter(|_| self.picks.share) {
                Some(p) => shared(v, books, p, self.picks.comments, self.picks.places),
                None => Made { report: full(v, books, &self.picks), left_out: 0 },
            };
            self.made = Some((v.version, self.picks.clone(), made));
        }
        let made = &self.made.as_ref()?.2;
        if self.picks.share && self.picks.comments {
            ui.label(match made.left_out {
                0 => "No comment or note names another attendant the app knows.".to_owned(),
                1 => "1 comment or note is left out because it names someone else.".to_owned(),
                n => format!("{} comments or notes are left out because they name someone else.", count(n as u64)),
            });
            ui.strong(
                "Read the comments below before you share it. The app cannot spot a nickname or a story about someone.",
            );
        }
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for kind in Kind::REPORTS {
                let button = egui::Button::new(format!("Save as {}…", kind.name()));
                if ui.add_enabled(!v.busy, button).clicked() {
                    go = Some(Go::Export(Box::new(Export { kind, report: made.report.clone() })));
                }
            }
        });
        ui.weak(READABLE);
        ui.separator();
        scrolled(ui, "report", |ui| preview(ui, &made.report));
        go
    }

    fn choose_full(&mut self, ui: &mut Ui, v: &Views) {
        let name = match &self.picks.about {
            None => "everyone",
            Some(Subject::Person(id)) => v.choices.person(*id).unwrap_or_default(),
            Some(Subject::Site(name)) => name,
        };
        let title = format!("About: {name}");
        ui.horizontal_wrapped(|ui| {
            menu(ui, &title, |ui| {
                ui.radio_value(&mut self.picks.about, None, "Everyone in view");
                ui.separator();
                for site in &v.choices.sites {
                    ui.radio_value(&mut self.picks.about, Some(Subject::Site(site.clone())), site);
                }
                ui.separator();
                people(ui, &mut self.find, &v.choices, |ui, id, name| {
                    ui.radio_value(&mut self.picks.about, Some(Subject::Person(id)), name);
                });
            });
            for (i, name) in PARTS.into_iter().enumerate() {
                let skip = matches!((i, &self.picks.about), (ATTENDANTS, Some(Subject::Person(_))) | (SITES, Some(_)));
                if !skip {
                    ui.checkbox(&mut self.picks.parts[i], name);
                }
            }
        });
        ui.weak("The filters above apply to it.");
    }

    fn choose_shared(&mut self, ui: &mut Ui, v: &Views) {
        ui.label("Shows one attendant their own figures beside the site average. It has no other names and no flags.");
        let name = self.picks.person.and_then(|p| v.choices.person(p)).unwrap_or("choose one");
        let title = format!("Attendant: {name}");
        ui.horizontal_wrapped(|ui| {
            menu(ui, &title, |ui| {
                people(ui, &mut self.find, &v.choices, |ui, id, name| {
                    // Another person's comments must be asked for again.
                    if ui.radio(self.picks.person == Some(id), name).clicked() && self.picks.person != Some(id) {
                        self.picks.person = Some(id);
                        self.picks.comments = false;
                    }
                });
            });
            ui.checkbox(&mut self.picks.comments, "Add comments and notes");
            ui.checkbox(&mut self.picks.places, "Add the file and cell of each figure")
                .on_hover_text("File and tab names can hold names too, so look at them first.");
        });
        ui.weak(format!("Dates: {}. The other filters above do not apply to it.", v.bar.dates_text()));
    }
}

fn people(ui: &mut Ui, find: &mut String, choices: &Choices, mut each: impl FnMut(&mut Ui, i64, &str)) {
    desk::field(ui, "Find", find, 180.0);
    let find = find.trim().to_lowercase();
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        for (id, name) in choices.people.iter().filter(|(_, n)| n.to_lowercase().contains(&find)) {
            each(ui, *id, name);
        }
    });
}

/// The start of a report, in the window.
fn preview(ui: &mut Ui, r: &Report) {
    const ROWS: usize = 10;
    ui.heading(&r.title);
    for line in &r.about {
        ui.label(line);
    }
    let lines =
        |ui: &mut Ui, id: usize, title: &str, heads: &[&str], rows: &[Vec<Value>], numbers: &dyn Fn(usize) -> bool| {
            ui.add_space(6.0);
            ui.strong(title);
            egui::ScrollArea::horizontal().id_salt((id, "part")).show(ui, |ui| {
                egui::Grid::new(("part", id)).striped(true).spacing([24.0, 5.0]).show(ui, |ui| {
                    for (i, h) in heads.iter().enumerate() {
                        if numbers(i) {
                            crate::lens::right(ui, |ui| ui.strong(*h))
                        } else {
                            ui.strong(*h)
                        };
                    }
                    ui.end_row();
                    for row in rows.iter().take(ROWS) {
                        for (i, v) in row.iter().enumerate() {
                            if numbers(i) {
                                crate::lens::right(ui, |ui| written(ui, v))
                            } else {
                                written(ui, v)
                            };
                        }
                        ui.end_row();
                    }
                });
            });
            if rows.len() > ROWS {
                ui.weak(format!("The file has {} more rows here.", count((rows.len() - ROWS) as u64)));
            }
        };
    for (n, part) in r.parts.iter().enumerate() {
        match part {
            Part::Heading(h) => {
                ui.add_space(14.0);
                ui.label(egui::RichText::new(h).strong().size(18.0));
            }
            Part::Text(t) => {
                ui.label(t);
            }
            Part::Figures(title, all) => {
                let row = |f: &Figure| vec![f.name.as_str().into(), f.value.clone(), f.note.as_str().into()];
                let rows: Vec<_> = all.iter().map(row).collect();
                lines(ui, n, title, &["Measure", "Figure", "From"], &rows, &|i| i == 1);
            }
            Part::Table(t) => {
                let heads: Vec<_> = t.cols.iter().map(|c| c.name.as_str()).collect();
                lines(ui, n, &t.title, &heads, &t.rows, &|i| t.cols[i].number);
            }
            Part::Chart(c) => {
                ui.weak(format!("The file has a chart here: {}.", c.title));
            }
        }
    }
    ui.add_space(12.0);
}

fn sheet<'a>(title: &str, cols: &[Col], rows: usize, facts: &Facts, cell: impl Fn(usize, &str) -> Cell<'a>) -> Part {
    let line = |r| cols.iter().map(|c| cell(r, c.name).value()).collect();
    Part::Table(Table {
        title: title.to_owned(),
        cols: cols.iter().map(|c| osd_export::Col::new(c.name, c.number, meaning(c.name, c.help, facts))).collect(),
        rows: (0..rows).map(line).collect(),
    })
}

/// A chart and a table with a line for each month.
fn months(books: &Books, view: &View, receipts: bool, facts: &Facts) -> Vec<Part> {
    let bars = books.trend(view, Period::Month);
    let bar = |p: &osd_engine::Point| Bar {
        label: p.from.format("%b %Y").to_string(),
        up: p.sum.overs.0,
        down: p.sum.shorts.0,
        red: false,
        known: p.known > 0,
    };
    let drawing = Drawing::Bars(Bars {
        bars: bars.iter().map(bar).collect(),
        line: None,
        ink: Ink::OverShort,
        unit: Unit::Money,
        values: false,
        joined: false,
        scale: None,
    });
    let what = "Overs go up and shorts go down, so neither hides the other. Stripes mean no file covers the month.";
    let lines = books.periods(view, Period::Month);
    let cols = period_cols("Month", receipts, &lines);
    let line = |r: usize| &lines[lines.len() - 1 - r];
    vec![
        Part::Heading("Months".to_owned()),
        Part::Chart(catch::chart_of("Overs and shorts by month", true, what, drawing, facts)),
        sheet("Each month", &cols, lines.len(), facts, |r, col| period_cell(line(r), col, "%B %Y")),
    ]
}

fn span(books: &Books, view: &View) -> Option<String> {
    let days = || view.records.iter().map(|i| books.records[*i].day);
    Some(format!("Records from {} to {}.", long(days().min()?), long(days().max()?)))
}

fn full(v: &Views, books: &Books, picks: &Picks) -> Report {
    let profile: Option<Profile> = picks.about.clone().map(|s| v.work_out(books, s));
    let filter = &v.bar.filter;
    let (view, sum, name) = match &profile {
        Some(p) => (&p.view, &p.sum, p.title.as_str()),
        None => (&v.view, &v.sum, "everyone in view"),
    };
    let facts = Facts::of(books, view);
    let mut about: Vec<_> = span(books, view).into_iter().collect();
    about.extend(v.bar.told(&v.choices));
    let mut parts = Vec::new();
    let whole_site = !filter.splits_days() && !matches!(&profile, Some(p) if matches!(p.subject, Subject::Person(_)));
    if view.records.is_empty() {
        parts.push(Part::Text("No records match these filters.".to_owned()));
    } else {
        let one_sided = matches!(filter.kind, Records::Overs | Records::Shorts);
        let base = profile.as_ref().map(|p| p.subject.filter()).unwrap_or_default();
        let sections = match &profile {
            Some(p) => summary(p, one_sided),
            None => vec![("Totals", totals(sum)), ("Against transactions", rate_cards(sum))],
        };
        let trace = Trace { books, filter };
        parts.push(Part::Heading("Summary".to_owned()));
        for (title, list) in sections.into_iter().filter(|(_, l)| !l.is_empty()) {
            let figures = list.iter().map(|c| c.figure(&base, trace, &facts)).collect();
            parts.push(Part::Figures(title.to_owned(), figures));
        }
    }
    let on = |i: usize| picks.parts[i] && !view.records.is_empty();
    let is_person = matches!(picks.about, Some(Subject::Person(_)));
    if on(ATTENDANTS) && !is_person {
        let people = match &profile {
            Some(p) => books.people(view, &books.view(&[&filter.for_everyone(), &p.subject.filter()])),
            None => v.people.clone(),
        };
        parts.push(Part::Heading(PARTS[ATTENDANTS].to_owned()));
        parts.push(sheet("Each attendant", &people_cols(&people), people.len(), &facts, |r, col| {
            person_cell(&people[r], col)
        }));
    }
    if on(SITES) && profile.is_none() {
        parts.push(Part::Heading(PARTS[SITES].to_owned()));
        parts.push(sheet("Each site", &site_cols(&v.sites), v.sites.len(), &facts, |r, col| {
            site_cell(&v.sites[r], col)
        }));
    }
    if on(MONTHS) {
        parts.extend(months(books, view, whole_site, &facts));
    }
    if on(WEEK) {
        parts.push(Part::Heading(PARTS[WEEK].to_owned()));
        parts.push(if enough(sum) {
            let slices = books.split(view, Split::Weekdays);
            let col =
                |(name, help): (&str, &str)| osd_export::Col::new(name, name != "Group", meaning(name, help, &facts));
            Part::Table(Table {
                title: "Each day of the week".to_owned(),
                cols: PATTERN.map(col).into(),
                rows: pattern_rows(&slices, WEEKDAYS.into_iter(), sum.errors(), view.days.len() as u64),
            })
        } else {
            Part::Text(format!("Not enough data. This needs at least {ENOUGH} errors."))
        });
    }
    if on(FLAGS) {
        let shown = profile.as_ref().map_or(&v.flags.shown, |p| &p.flags);
        parts.push(Part::Heading(PARTS[FLAGS].to_owned()));
        parts.push(Part::Text(
            "A flag means worth a look. It is not a conclusion, and it does not say why something happened.".to_owned(),
        ));
        parts.push(if shown.is_empty() {
            Part::Text("No flags here.".to_owned())
        } else {
            sheet("Worth a look", &flags::cols(!is_person), shown.len(), &facts, |r, col| {
                flags::cell(&v.flags.all[shown[r]], books, &v.choices, col)
            })
        });
    }
    if on(COMMENTS) {
        parts.push(Part::Heading(PARTS[COMMENTS].to_owned()));
        if view.remarks.is_empty() && view.notes.is_empty() {
            parts.push(Part::Text("No comments or notes here.".to_owned()));
        }
        if !view.remarks.is_empty() {
            parts.push(sheet(
                "Comments from the files",
                &remark_cols(!is_person),
                view.remarks.len(),
                &facts,
                |r, col| remark_cell(&books.remarks[view.remarks[r]], col),
            ));
        }
        if !view.notes.is_empty() {
            const COLS: [Col; 3] = [
                Col::text("About", 0.0, ""),
                Col::text("Text", 0.0, ""),
                Col::text("From", 0.0, "When you wrote the note."),
            ];
            parts.push(sheet("Notes you added", &COLS, view.notes.len(), &facts, |r, col| {
                let n = &books.extras.notes[view.notes[r]];
                Cell::Text(match col {
                    "About" => desk::about_text(&n.about, Some(&n.attendant)).into(),
                    "Text" => (&n.text).into(),
                    _ => format!("Written {}", n.made).into(),
                })
            }));
        }
    }
    if on(EVERY) {
        parts.push(Part::Heading(PARTS[EVERY].to_owned()));
        parts.push(sheet("Newest first", &RECORD_COLS, view.records.len(), &facts, |r, col| {
            record_cell(&books.records[view.records[r]], col)
        }));
    }
    let sources = facts.files;
    Report { title: format!("Cash over and short report, {name}"), about, parts, sources, ..Report::default() }
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 1).map(str::to_lowercase)
}

/// Every word in someone else's name, however it is spelled in the files.
fn other_names(v: &Views, books: &Books, name: &str) -> HashSet<String> {
    let own: HashSet<String> =
        v.spellings.iter().filter(|(_, is)| is == name).flat_map(|(n, _)| words(n)).chain(words(name)).collect();
    let spelled = v.spellings.iter().filter(|(_, is)| is != name).map(|(n, _)| n.as_str());
    let known = books.records.iter().map(|r| r.attendant.as_str());
    let writers = books.remarks.iter().map(|r| r.author.as_str());
    let all: BTreeSet<&str> = spelled.chain(known).chain(writers).filter(|n| *n != name).collect();
    all.into_iter().flat_map(words).filter(|w| !own.contains(w)).collect()
}

fn average(total: Cents, people: usize) -> Cents {
    Cents((total.0 as f64 / people as f64).round() as i64)
}

/// One attendant's own figures. Nothing in it comes from a named other person.
fn shared(v: &Views, books: &Books, person: i64, comments: bool, places: bool) -> Made {
    let dates = Filter { from: v.bar.filter.from, to: v.bar.filter.to, ..Filter::default() };
    let view = books.view(&[&dates, &Filter::person(person)]);
    let own = books.records.iter().find(|r| r.person == person);
    let name = own.map_or("Attendant", |r| r.attendant.as_str());
    let title = format!("Cash over and short summary, {name}");
    let facts = Facts {
        records: if places {
            records_text(books, &view.records)
        } else {
            format!("The daily figures kept for {name}.")
        },
        comments: "Comments and notes kept with these figures.".to_owned(),
        files: if places { Facts::of(books, &view).files } else { Vec::new() },
        ..Facts::default()
    };
    let mut about: Vec<_> = span(books, &view).into_iter().collect();
    about.push(ERRORS.to_owned());
    let mut left_out = 0;
    if view.records.is_empty() {
        let parts = vec![Part::Text("There are no figures for these dates.".to_owned())];
        return Made { report: Report { title, about, parts, ..Report::default() }, left_out };
    }
    let sites: BTreeSet<&str> = view.records.iter().map(|i| books.records[*i].site.as_str()).collect();
    let mut parts = vec![
        Part::Heading("Figures and site average".to_owned()),
        Part::Text("The average is for everyone with a figure at the site in the same dates. People may have worked a different number of days.".to_owned()),
    ];
    for site in &sites {
        parts.push(beside_average(books, &dates, person, name, site, &facts));
    }
    parts.extend(months(books, &view, false, &facts).into_iter().map(own_only));

    parts.push(Part::Heading("Each over and short".to_owned()));
    let errors: Vec<_> = view.records.iter().map(|i| &books.records[*i]).filter(|r| r.amount != Cents::ZERO).collect();
    if errors.is_empty() {
        parts.push(Part::Text("There were none in these dates.".to_owned()));
    } else {
        let wanted = |c: &Col| matches!(c.name, "Date" | "Site" | "Amount") || places && c.name == "Source";
        let cols: Vec<_> = RECORD_COLS.into_iter().filter(wanted).collect();
        parts.push(sheet("Newest first", &cols, errors.len(), &facts, |r, col| record_cell(errors[r], col)));
    }
    if comments {
        let others = other_names(v, books, name);
        let mut rows = Vec::new();
        let remarks = view.remarks.iter().map(|i| &books.remarks[*i]).filter(|r| r.person == Some(person));
        let remarks = remarks.map(|r| (Value::Day(r.day), &r.site, &r.text));
        let nowhere = String::new();
        let notes = view.notes.iter().map(|i| &books.extras.notes[*i]).filter(|n| n.about.person == Some(person));
        let notes = notes.map(|n| {
            let when = desk::about_text(&osd_engine::About { person: None, site: None, when: n.about.when }, None);
            let when = if when == "Everything" { "Any time".to_owned() } else { when };
            (Value::Text(when), n.about.site.as_ref().unwrap_or(&nowhere), &n.text)
        });
        for (day, site, text) in remarks.chain(notes) {
            if words(text).any(|w| others.contains(&w)) {
                left_out += 1;
            } else {
                rows.push(vec![day, site.as_str().into(), text.as_str().into()]);
            }
        }
        parts.push(Part::Heading("Comments and notes".to_owned()));
        parts.push(if rows.is_empty() {
            Part::Text("There are none to show.".to_owned())
        } else {
            let col = |(name, help): (&str, &str)| osd_export::Col::new(name, false, meaning(name, help, &facts));
            let cols = [("About", ""), ("Site", ""), ("Text", "")].map(col).into();
            Part::Table(Table { title: "About these figures".to_owned(), cols, rows })
        });
    }
    let sources = facts.files;
    Made { report: Report { title, about, parts, sources, ..Report::default() }, left_out }
}

/// Rates use the whole site's counts when an attendant has none, so they stay
/// out of a report to share.
fn own_only(part: Part) -> Part {
    let Part::Table(mut t) = part else { return part };
    let keep: Vec<_> = t.cols.iter().map(|c| !matches!(&c.name[..], "Per 100" | "% of volume")).collect();
    let mut i = 0..;
    t.cols.retain(|_| i.next().is_some_and(|i| keep[i]));
    for row in &mut t.rows {
        let mut i = 0..;
        row.retain(|_| i.next().is_some_and(|i| keep[i]));
    }
    Part::Table(t)
}

fn beside_average(books: &Books, dates: &Filter, person: i64, name: &str, site: &str, facts: &Facts) -> Part {
    let everyone = books.view(&[dates, &Filter::site(site)]);
    let rows = || everyone.records.iter().map(|i| &books.records[*i]);
    let people = rows().map(|r| r.person).collect::<HashSet<_>>().len();
    let own = Summary::of(rows().filter(|r| r.person == person).map(|r| r.amount));
    let all = Summary::of(rows().map(|r| r.amount));
    let hidden = people <= OTHERS;
    let mean = |v: Value| if hidden { Value::from("Not shown") } else { v };
    let size = |s: &Summary| s.average_size().filter(|_| enough(s)).map_or(Value::Few, Value::Money);
    let money = |f: fn(&Summary) -> Cents| (Value::Money(f(&own)), mean(Value::Money(average(f(&all), people))));
    let lines = [
        ("Errors", (Value::Count(own.errors()), mean(Value::Rate(Some(all.errors() as f64 / people as f64))))),
        ("Total overs", money(|s| s.overs)),
        ("Total shorts", money(|s| s.shorts)),
        ("Net", money(Summary::net)),
        ("Gross", money(Summary::gross)),
        ("Average size", (size(&own), mean(size(&all)))),
    ];
    let what = if hidden {
        "Not shown, because too few other people have a figure here for an average to stay private.".to_owned()
    } else {
        format!("The average of {} attendants, {name} included.", count(people as u64))
    };
    let measures = format!("Errors: {ERRORS} Net: {NET} Gross: {GROSS} Average size: Gross divided by errors.");
    let average = Meaning {
        source: if hidden {
            "No figures are used.".to_owned()
        } else {
            "The daily figures kept for the site, added up.".to_owned()
        },
        ..meaning("Site average", &what, facts)
    };
    let own_figures = Meaning {
        what: format!("Figures for {name}."),
        how: "Worked out from the days in this report.".to_owned(),
        source: facts.records.clone(),
    };
    Part::Table(Table {
        title: if hidden {
            format!("At {site}")
        } else {
            format!("At {site}, average of {} attendants", count(people as u64))
        },
        cols: vec![
            osd_export::Col::new("Measure", false, meaning("Measure", &measures, facts)),
            osd_export::Col::new(name, true, own_figures),
            osd_export::Col::new("Site average", true, average),
        ],
        rows: lines.into_iter().map(|(n, (own, all))| vec![n.into(), own, all]).collect(),
    })
}
