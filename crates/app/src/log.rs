//! The log of comments and notes, and the page of transaction counts.

use crate::catch;
use crate::desk::{Around, FigureForm, NoteForm, Pick, about_filter, about_text, field, source_text};
use crate::grid::{Cell, Col, Grid};
use crate::look::{count, percent, rate_text, scrolled};
use crate::views::{ENOUGH, ERRORS, GROSS, Go, one_line};
use eframe::egui::{self, Ui};
use osd_engine::{About, Books, Cents, Filter, Note, Rates, Remark, View, When};
use osd_export::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    Both,
    Comments,
    Notes,
}

/// Positions in the lists of the same names in [`Books`].
#[derive(Clone, Copy)]
enum Row {
    Note(usize),
    Remark(usize),
}

#[derive(Default)]
pub struct NotesPage {
    find: String,
    show: Show,
    adding: bool,
    form: NoteForm,
    /// The note being looked at.
    open: Option<i64>,
    grid: Grid,
    made_for: Option<(u64, String, Show)>,
    /// Counts up when the rows change, for the table.
    turn: u64,
    rows: Vec<Row>,
}

impl NotesPage {
    pub fn saved(&mut self) {
        self.form.saved();
        self.adding = false;
    }

    fn find(&mut self, books: &Books, view: &View, version: u64) {
        let key = (version, self.find.trim().to_lowercase(), self.show);
        if self.made_for.as_ref() == Some(&key) {
            return;
        }
        let find = &key.1;
        let hit = |parts: [&str; 4]| find.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(find));
        let note = |n: &Note| {
            hit([&n.text, &n.attendant, n.about.site.as_deref().unwrap_or_default(), &about_text(&n.about, None)])
        };
        let remark = |r: &Remark| hit([&r.text, &r.attendant, &r.site, &r.author]);
        let notes = view.notes.iter().filter(|i| note(&books.extras.notes[**i])).map(|i| Row::Note(*i));
        let remarks = view.remarks.iter().filter(|i| remark(&books.remarks[**i])).map(|i| Row::Remark(*i));
        self.rows =
            notes.filter(|_| self.show != Show::Comments).chain(remarks.filter(|_| self.show != Show::Notes)).collect();
        self.turn += 1;
        self.made_for = Some(key);
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>, view: &View, version: u64) -> Option<Go> {
        let mut go = None;
        ui.add_space(8.0);
        ui.heading("Notes");
        ui.label("Comments come from your spreadsheets. Notes are what you add here. The filters above apply to both.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (show, name) in [(Show::Both, "Both"), (Show::Comments, "Comments only"), (Show::Notes, "Notes only")] {
                ui.selectable_value(&mut self.show, show, name);
            }
            field(ui, "Search", &mut self.find, 200.0);
            if !self.adding && ui.button("Write a note").clicked() {
                self.adding = true;
                self.form.pick = Pick::default();
            }
        });
        if self.adding {
            egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                go = self.form.add(ui, a, true).map(|e| Go::Edit(vec![e])).or(go.take());
                if ui.button("Close this form").clicked() {
                    self.adding = false;
                }
            });
        }
        let open = self.open.and_then(|id| a.books.extras.notes.iter().find(|n| n.id == id));
        if let Some(n) = open {
            go = self.form.list(ui, a, [n], true).map(|e| Go::Edit(vec![e])).or(go);
            ui.horizontal(|ui| {
                if ui.button("Show the records it is about").clicked() {
                    go = Some(Go::Records(about_text(&n.about, Some(&n.attendant)), vec![about_filter(&n.about)]));
                }
                if ui.button("Close this note").clicked() {
                    self.open = None;
                }
            });
        }
        self.find(a.books, view, version);
        ui.add_space(4.0);
        if self.rows.is_empty() {
            ui.label("No comments or notes match.");
            return go;
        }
        ui.weak(format!("{} shown. Click one to open it.", count(self.rows.len() as u64)));
        const COLS: [Col; 6] = [
            Col::text("About", 132.0, "The day it is about, if it is about one."),
            Col::text("Site", 100.0, ""),
            Col::text("Attendant", 140.0, ""),
            Col::text("Text", 300.0, ""),
            Col::text("Type", 80.0, "A comment from a spreadsheet, or a note you added."),
            Col::text("From", 240.0, "The file, tab and cell of a comment, or when you wrote a note."),
        ];
        let (books, rows) = (a.books, &self.rows);
        let clicked = self.grid.show(ui, self.turn, &COLS, rows.len(), Some("Open this"), |r, col| match rows[r] {
            Row::Note(i) => {
                let n = &books.extras.notes[i];
                match col {
                    "About" => match n.about.when {
                        When::Day(d) => Cell::Day(d),
                        When::Month(d) => Cell::Dated(d, d.format("%B %Y").to_string()),
                        When::Always => Cell::Dated(chrono::NaiveDate::MIN, "Any time".to_owned()),
                    },
                    "Site" => Cell::Text(n.about.site.as_deref().unwrap_or_default().into()),
                    "Attendant" => Cell::Text((&n.attendant).into()),
                    "Text" => Cell::Text(one_line(&n.text)),
                    "Type" => Cell::Text("Note".into()),
                    _ => Cell::Text(format!("Written {}", n.made).into()),
                }
            }
            Row::Remark(i) => {
                let r = &books.remarks[i];
                match col {
                    "About" => Cell::Day(r.day),
                    "Site" => Cell::Text((&r.site).into()),
                    "Attendant" => Cell::Text((&r.attendant).into()),
                    "Text" => Cell::Text(one_line(&r.text)),
                    "Type" => Cell::Text("Comment".into()),
                    _ => Cell::Text(format!("{} › {} › {}", r.file, r.tab, r.cell).into()),
                }
            }
        });
        match clicked.map(|r| rows[r]) {
            Some(Row::Note(i)) => self.open = Some(books.extras.notes[i].id),
            Some(Row::Remark(i)) => {
                let r = &books.remarks[i];
                let about = About { person: r.person, site: Some(r.site.clone()), when: When::Day(r.day) };
                let (title, f) = (about_text(&about, Some(&r.attendant)), vec![about_filter(&about)]);
                go = Some(if r.person.is_some() { Go::Records(title, f) } else { Go::Receipts(title, f) });
            }
            None => {}
        }
        go
    }
}

pub const PER_HUNDRED: &str =
    "Errors for every 100 transactions. Only days with a transaction count are used, so nothing is estimated.";
pub const OF_VOLUME: &str = "Gross error dollars as a share of dollar volume. Only days with a dollar volume are used.";

/// A rate needs enough errors behind it to say anything.
pub fn rate_cell(r: &Rates) -> Cell<'static> {
    match r.per_hundred() {
        None => Cell::Rate(None),
        Some(_) if r.errors < ENOUGH => Cell::Few,
        rate => Cell::Rate(rate),
    }
}

pub fn volume_cell(r: &Rates) -> Cell<'static> {
    match r.dollar_share() {
        None => Cell::Share(None),
        Some(_) if r.paid_errors < ENOUGH => Cell::Few,
        share => Cell::Share(share),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum By {
    #[default]
    Days,
    Attendants,
    Sites,
}

struct Line {
    name: String,
    person: Option<i64>,
    rates: Rates,
}

/// Counts for each day, and the rates they give.
#[derive(Default)]
pub struct CountsPage {
    by: By,
    adding: Option<(Pick, FigureForm)>,
    grid: Grid,
    totals: Grid,
    made_for: Option<(u64, By)>,
    lines: Vec<Line>,
    all: Rates,
}

impl CountsPage {
    pub fn saved(&mut self) {
        if let Some((_, form)) = &mut self.adding {
            form.saved();
        }
    }

    fn work_out(&mut self, books: &Books, view: &View, version: u64) {
        if self.made_for == Some((version, self.by)) {
            return;
        }
        self.made_for = Some((version, self.by));
        self.all = books.summary(view).rates;
        self.lines = match self.by {
            By::Days => Vec::new(),
            By::Sites => books
                .rates(view, view.by_person, |v| v.site.clone(), |r| r.site.clone())
                .into_iter()
                .map(|(name, rates)| Line { name, person: None, rates })
                .collect(),
            By::Attendants => books
                .rates(view, true, |v| (v.attendant.clone(), v.person), |r| (r.attendant.clone(), Some(r.person)))
                .into_iter()
                .map(|((name, person), rates)| Line { name, person, rates })
                .collect(),
        };
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>, view: &View, version: u64) -> Option<Go> {
        let mut go = None;
        ui.add_space(8.0);
        ui.heading("Transactions");
        ui.label("How many transactions were handled, so errors can be set against them. Type them in, or attach a spreadsheet or CSV and read them from it.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (by, name) in [(By::Days, "By day"), (By::Attendants, "By attendant"), (By::Sites, "By site")] {
                ui.selectable_value(&mut self.by, by, name);
            }
            ui.separator();
            if self.adding.is_none() && ui.button("Type in a day").clicked() {
                let mut pick = Pick::of(&About::default());
                pick.one_day();
                self.adding = Some((pick, FigureForm::default()));
            }
            if ui.add_enabled(!a.busy, egui::Button::new("Attach a table…")).clicked() {
                go = Some(Go::Attach(None));
            }
        });
        let mut done = false;
        if let Some((pick, form)) = &mut self.adding {
            egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                pick.show(ui, a.choices, "the whole site", "choose a site");
                match pick.about() {
                    Some(about) if about.site.is_some() && matches!(about.when, When::Day(_)) => {
                        go = form.show(ui, a, &about).or(go.take());
                    }
                    _ => {
                        ui.weak("Choose a site and one day.");
                    }
                }
                done = ui.button("Done").clicked();
            });
        }
        if done {
            self.adding = None;
        }
        self.work_out(a.books, view, version);
        ui.add_space(4.0);
        if view.volumes.is_empty() {
            ui.label(if a.books.extras.volumes.is_empty() {
                "No transactions yet. Without them the app shows no rates, because it never estimates them."
            } else {
                "No transactions match these filters."
            });
            return go;
        }
        let r = &self.all;
        let few = r.errors < ENOUGH;
        let mut said = Vec::new();
        if r.transactions > 0 {
            let rate =
                if few { "not enough data".to_owned() } else { format!("{} per 100", rate_text(r.per_hundred())) };
            let n = count(r.transactions.unsigned_abs());
            said.push(format!("{n} transactions with {} errors on the same days: {rate}.", count(r.errors)));
        }
        if r.dollars.0 > 0 {
            let few = r.paid_errors < ENOUGH;
            let share = if few { "not enough data".to_owned() } else { percent(r.dollar_share()) };
            said.push(format!("{} in volume, and {} in errors on the same days: {share}.", r.dollars, r.gross));
        }
        catch::label(ui, said.join(" "));
        ui.add_space(4.0);
        if self.by == By::Days {
            self.days(ui, a, view, version);
            return go;
        }
        self.sums(ui, version).or(go)
    }

    fn days(&mut self, ui: &mut Ui, a: Around<'_>, view: &View, version: u64) {
        const COLS: [Col; 6] = [
            Col::text("Date", 132.0, ""),
            Col::text("Site", 110.0, ""),
            Col::text("Attendant", 150.0, "“Whole site” when the count is not for one attendant."),
            Col::number("Transactions", 106.0, ""),
            Col::number("Dollar volume", 112.0, ""),
            Col::text("Source", 260.0, "Where the figures came from."),
        ];
        let volume = |r: usize| &a.books.extras.volumes[view.volumes[r]];
        let clicked = self.grid.show(ui, version, &COLS, view.volumes.len(), Some("Change these figures"), |r, col| {
            let v = volume(r);
            let empty = || Cell::Text("".into());
            match col {
                "Date" => Cell::Day(v.day),
                "Site" => Cell::Text((&v.site).into()),
                "Attendant" if v.person.is_none() => Cell::Text("Whole site".into()),
                "Attendant" => Cell::Text((&v.attendant).into()),
                "Transactions" => v.transactions.as_ref().map_or_else(empty, |f| Cell::Count(f.amount.unsigned_abs())),
                "Dollar volume" => v.dollars.as_ref().map_or_else(empty, |f| Cell::Money(Cents(f.amount))),
                _ => {
                    let mut all: Vec<_> =
                        [&v.transactions, &v.dollars].into_iter().flatten().map(|f| source_text(&f.origin)).collect();
                    all.dedup();
                    Cell::Text(all.join(", ").into())
                }
            }
        });
        if let Some(r) = clicked {
            let v = volume(r);
            let about = About { person: v.person, site: Some(v.site.clone()), when: When::Day(v.day) };
            self.adding = Some((Pick::of(&about), FigureForm::default()));
        }
    }

    fn sums(&mut self, ui: &mut Ui, version: u64) -> Option<Go> {
        let who = if self.by == By::Sites { "Site" } else { "Attendant" };
        let cols = [
            Col::text(who, 150.0, ""),
            Col::number("Transactions", 106.0, "On every day with a count."),
            Col::number("Errors", 62.0, ERRORS),
            Col::number("Per 100", 118.0, PER_HUNDRED),
            Col::number("Dollar volume", 118.0, ""),
            Col::number("Gross", 80.0, GROSS),
            Col::number("% of volume", 118.0, OF_VOLUME),
        ];
        if self.lines.is_empty() {
            ui.label("None of these counts are for one attendant.");
            return None;
        }
        let lines = &self.lines;
        // Another version for each choice, so the table sorts again.
        let version = version * 2 + u64::from(self.by == By::Sites);
        let clicked = self.totals.show(ui, version, &cols, lines.len(), Some("Show the errors"), |r, col| {
            let l = &lines[r];
            match col {
                "Transactions" => Cell::Count(l.rates.transactions.unsigned_abs()),
                "Errors" => Cell::Count(l.rates.errors),
                "Per 100" => rate_cell(&l.rates),
                "Dollar volume" => Cell::Money(l.rates.dollars),
                "Gross" => Cell::Money(l.rates.gross),
                "% of volume" => volume_cell(&l.rates),
                _ => Cell::Text((&l.name).into()),
            }
        });
        clicked.map(|r| {
            let l = &lines[r];
            let own = l.person.map_or_else(|| Filter::site(&l.name), Filter::person);
            Go::Records(format!("{}, errors", l.name), vec![own, l.rates.behind(false)])
        })
    }
}

/// Notes about one attendant or site, and a way to add more.
pub fn notes_tab(ui: &mut Ui, form: &mut NoteForm, a: Around<'_>, view: &View) -> Option<Go> {
    if !view.notes.is_empty() {
        catch::table(|| {
            let cols = [("About", ""), ("Text", ""), ("From", "When you wrote the note.")];
            let line = |i: &usize| {
                let n = &a.books.extras.notes[*i];
                let about = about_text(&n.about, Some(&n.attendant));
                [about, n.text.clone(), format!("Written {}", n.made)].map(Value::Text).into()
            };
            (cols.map(|(name, help)| catch::col(name, false, help)).into(), view.notes.iter().map(line).collect())
        });
    }
    scrolled(ui, "Notes tab", |ui| {
        let new = form.add(ui, a, true);
        ui.add_space(8.0);
        if view.notes.is_empty() {
            ui.weak("No notes here for these filters.");
        }
        let notes = view.notes.iter().map(|i| &a.books.extras.notes[*i]);
        form.list(ui, a, notes, true).or(new).map(|e| Go::Edit(vec![e]))
    })
}
