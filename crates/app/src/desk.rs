//! Forms for what the user adds: notes, counts and answers to their own fields.

use crate::filters::{Choices, menu};
use crate::look::{count, scrolled};
use crate::scans::ScanAction;
use crate::views::Go;
use chrono::NaiveDate;
use eframe::egui::{self, Ui};
use osd_engine::{About, Books, Cents, Custom, FieldKind, Filter, Note, Origin, Scope, Val, When, read_date};
use osd_import::whole_number;
use osd_storage::{DocumentRow, PageRow, Typed};

/// A change the user asked for. The dashboard saves it.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    AddNote(About, String),
    ChangeNote(i64, String),
    DeleteNote(i64),
    Info(i64, osd_engine::Info),
    Type { about: About, what: Typed, document: Option<i64>, place: String, region: String },
    AddField(String, FieldKind, Scope),
    RenameField(i64, String),
    DeleteField(i64),
    Link(i64, About),
    Unlink(i64),
    Page(i64, PageRow),
}

/// What the forms need to know about everything else.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub books: &'a Books,
    pub choices: &'a Choices,
    pub docs: &'a [DocumentRow],
    /// Something is using the database, so nothing can be saved yet.
    pub busy: bool,
}

pub fn field(ui: &mut Ui, label: &str, text: &mut String, width: f32) -> egui::Response {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(egui::TextEdit::singleline(text).desired_width(width)).labelled_by(label.id)
    })
    .inner
}

pub fn typed_day(d: NaiveDate) -> String {
    d.format("%-m/%-d/%Y").to_string()
}

fn long_day(d: NaiveDate) -> String {
    d.format("%a %b %-d, %Y").to_string()
}

/// Such as "Ann Lee, Elm, March 2024".
pub fn about_text(about: &About, name: Option<&str>) -> String {
    let when = match about.when {
        When::Always => None,
        When::Month(d) => Some(d.format("%B %Y").to_string()),
        When::Day(d) => Some(long_day(d)),
    };
    let who = about.person.map(|_| name.unwrap_or("An attendant with no records").to_owned());
    let all: Vec<_> = [who, about.site.clone(), when].into_iter().flatten().collect();
    if all.is_empty() { "Everything".to_owned() } else { all.join(", ") }
}

/// The records something is about.
pub fn about_filter(about: &About) -> Filter {
    let mut f = Filter {
        people: about.person.into_iter().collect(),
        sites: about.site.iter().cloned().collect(),
        ..Filter::default()
    };
    match about.when {
        When::Always => {}
        When::Month(d) => {
            let (from, to) = osd_engine::Period::Month.around(d);
            (f.from, f.to) = (Some(from), Some(to));
        }
        When::Day(d) => (f.from, f.to) = (Some(d), Some(d)),
    }
    f
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Time {
    #[default]
    Always,
    Month,
    Day,
}

/// Lets the user say what something is about.
#[derive(Clone, Default)]
pub struct Pick {
    pub person: Option<i64>,
    pub site: Option<String>,
    time: Time,
    date: String,
    find: String,
}

impl Pick {
    pub fn of(about: &About) -> Pick {
        let (time, date) = match about.when {
            When::Always => (Time::Always, String::new()),
            When::Month(d) => (Time::Month, d.format("%-m/%Y").to_string()),
            When::Day(d) => (Time::Day, typed_day(d)),
        };
        Pick { person: about.person, site: about.site.clone(), time, date, find: String::new() }
    }

    fn when(&self) -> Option<When> {
        match self.time {
            Time::Always => Some(When::Always),
            Time::Day => read_date(&self.date).map(When::Day),
            Time::Month => {
                let (month, year) = self.date.trim().split_once('/')?;
                read_date(&format!("{month}/1/{year}")).map(When::Month)
            }
        }
    }

    pub fn one_day(&mut self) {
        self.time = Time::Day;
    }

    /// `None` while the date cannot be read.
    pub fn about(&self) -> Option<About> {
        Some(About { person: self.person, site: self.site.clone(), when: self.when()? })
    }

    /// `nobody` and `nowhere` name the choice of none.
    pub fn show(&mut self, ui: &mut Ui, choices: &Choices, nobody: &str, nowhere: &str) {
        ui.horizontal_wrapped(|ui| {
            let name = self.person.and_then(|p| choices.person(p)).unwrap_or(nobody).to_owned();
            menu(ui, &format!("Who: {name}"), |ui| {
                field(ui, "Find", &mut self.find, 160.0);
                ui.radio_value(&mut self.person, None, nobody);
                let find = self.find.trim().to_lowercase();
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for (id, name) in choices.people.iter().filter(|(_, n)| n.to_lowercase().contains(&find)) {
                        if self.site.as_ref().is_none_or(|s| choices.is_at(*id, s)) {
                            ui.radio_value(&mut self.person, Some(*id), name);
                        }
                    }
                });
            });
            let site = self.site.clone().unwrap_or_else(|| nowhere.to_owned());
            menu(ui, &format!("Where: {site}"), |ui| {
                ui.radio_value(&mut self.site, None, nowhere);
                for s in &choices.sites {
                    if self.person.is_none_or(|p| choices.is_at(p, s)) {
                        ui.radio_value(&mut self.site, Some(s.clone()), s);
                    }
                }
            });
            for (time, name) in [(Time::Always, "Any time"), (Time::Month, "One month"), (Time::Day, "One day")] {
                ui.radio_value(&mut self.time, time, name);
            }
            if self.time != Time::Always {
                let label = if self.time == Time::Day { "Day" } else { "Month" };
                // Not one piece, so it moves to the next line where there is no room.
                let label = ui.label(label);
                ui.add(egui::TextEdit::singleline(&mut self.date).desired_width(100.0)).labelled_by(label.id);
                if self.when().is_none() {
                    ui.label(if self.time == Time::Day {
                        "Type a date such as 3/14/2024."
                    } else {
                        "Type a month such as 3/2024."
                    });
                }
            }
        });
    }
}

/// Writes, changes and deletes notes.
#[derive(Default)]
pub struct NoteForm {
    pub pick: Pick,
    text: String,
    editing: Option<(i64, String)>,
    deleting: Option<i64>,
}

/// More than this and the list is hard to read, and slow to draw.
const MOST_NOTES: usize = 100;

impl NoteForm {
    pub fn about(about: &About) -> NoteForm {
        NoteForm { pick: Pick::of(about), ..NoteForm::default() }
    }

    /// Call once a change is saved.
    pub fn saved(&mut self) {
        self.text.clear();
        (self.editing, self.deleting) = (None, None);
    }

    /// With `picks`, the user can say what the note is about.
    pub fn add(&mut self, ui: &mut Ui, a: Around<'_>, picks: bool) -> Option<Edit> {
        if picks {
            self.pick.show(ui, a.choices, "anyone", "anywhere");
        }
        let label = ui.label("New note");
        let edit = egui::TextEdit::multiline(&mut self.text).desired_rows(2).desired_width(f32::INFINITY);
        ui.add(edit).labelled_by(label.id);
        let about = self.pick.about().filter(|_| !self.text.trim().is_empty() && !a.busy);
        let pressed = ui.add_enabled(about.is_some(), egui::Button::new("Add this note")).clicked();
        about.filter(|_| pressed).map(|about| Edit::AddNote(about, self.text.trim().to_owned()))
    }

    pub fn list<'n>(
        &mut self,
        ui: &mut Ui,
        a: Around<'_>,
        notes: impl IntoIterator<Item = &'n Note>,
        says_about: bool,
    ) -> Option<Edit> {
        let mut out = None;
        for (i, n) in notes.into_iter().enumerate() {
            if i == MOST_NOTES {
                ui.weak(format!("These are the newest {MOST_NOTES}. Use the Notes page to search the others."));
                break;
            }
            egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if says_about {
                    ui.strong(about_text(&n.about, Some(&n.attendant)));
                }
                ui.push_id(n.id, |ui| out = self.one(ui, a, n).or(out.take()));
            });
        }
        out
    }

    fn one(&mut self, ui: &mut Ui, a: Around<'_>, n: &Note) -> Option<Edit> {
        let mut out = None;
        if let Some((_, text)) = self.editing.as_mut().filter(|(id, _)| *id == n.id) {
            let label = ui.label("Change this note");
            let edit = egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY);
            ui.add(edit).labelled_by(label.id);
            let new = text.trim().to_owned();
            ui.horizontal(|ui| {
                let ok = !new.is_empty() && !a.busy;
                if ui.add_enabled(ok, egui::Button::new("Save the change")).clicked() {
                    out = Some(Edit::ChangeNote(n.id, new));
                }
                if ui.button("Cancel").clicked() {
                    self.editing = None;
                }
            });
            return out;
        }
        ui.label(&n.text);
        let changed = n.changed.as_ref().map(|t| format!(", changed {t}")).unwrap_or_default();
        ui.weak(format!("Written {}{changed}", n.made));
        ui.horizontal(|ui| {
            if self.deleting == Some(n.id) {
                ui.label("Delete this note?");
                if ui.add_enabled(!a.busy, egui::Button::new("Yes, delete it")).clicked() {
                    out = Some(Edit::DeleteNote(n.id));
                }
                if ui.button("Keep it").clicked() {
                    self.deleting = None;
                }
                return;
            }
            if ui.button("Edit").clicked() {
                self.editing = Some((n.id, n.text.clone()));
            }
            if ui.button("Delete").clicked() {
                self.deleting = Some(n.id);
            }
        });
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    Transactions,
    Dollars,
    Field(Custom),
}

struct Line {
    what: What,
    text: String,
    was: String,
    origin: Option<Origin>,
}

impl Line {
    /// The value to save. `None` if the text does not suit.
    fn read(&self) -> Option<Typed> {
        let t = self.text.trim();
        let blank = t.is_empty();
        match &self.what {
            What::Transactions if blank => Some(Typed::Transactions(None)),
            What::Transactions => whole_number(t).map(|n| Typed::Transactions(Some(n))),
            What::Dollars if blank => Some(Typed::Dollars(None)),
            What::Dollars => Cents::parse(t).ok().filter(|c| !c.is_short()).map(|c| Typed::Dollars(Some(c))),
            What::Field(f) if blank => Some(Typed::Field(f.id, None)),
            What::Field(f) => Val::parse(f.kind, t).map(|v| Typed::Field(f.id, Some(v))),
        }
    }

    fn wanted(&self) -> &'static str {
        match &self.what {
            What::Transactions => "Type a whole number, such as 120.",
            What::Dollars => "Type an amount, such as 950.00.",
            What::Field(f) => match f.kind {
                FieldKind::Number => "Type a number with up to 4 decimals.",
                FieldKind::Date => "Type a date such as 3/14/2024.",
                FieldKind::Text | FieldKind::YesNo => "",
            },
        }
    }
}

pub fn source_text(o: &Origin) -> String {
    let place = if o.place.is_empty() { String::new() } else { format!(" › {}", o.place) };
    match &o.document {
        Some((_, name)) => format!("{name}{place}"),
        None => format!("Typed in{place}"),
    }
}

/// Where a figure came from. One read from a scan opens that part of the page.
fn source(ui: &mut Ui, o: &Origin) -> Option<Go> {
    let text = source_text(o);
    let Some((id, _)) = o.document.as_ref().filter(|_| !o.region.is_empty()) else {
        ui.weak(text);
        return None;
    };
    let open = ui.link(text).on_hover_text("Show it on the page it was read from").clicked();
    open.then(|| Go::Scan(ScanAction::Show(*id, o.region.clone())))
}

/// Counts and field answers for one attendant, site or day.
#[derive(Default)]
pub struct FigureForm {
    made_for: Option<About>,
    lines: Vec<Line>,
    document: Option<i64>,
    place: String,
    /// The part of a scanned page, and what was read there.
    scan: Option<(String, String)>,
}

impl FigureForm {
    /// For figures read from one part of a scanned page.
    pub fn from_scan(document: i64, place: String, region: String, read: String) -> FigureForm {
        FigureForm { document: Some(document), place, scan: Some((region, read)), ..FigureForm::default() }
    }

    pub fn from_document(id: i64) -> FigureForm {
        FigureForm { document: Some(id), ..FigureForm::default() }
    }

    /// Call once a change is saved, or when the data changed.
    pub fn saved(&mut self) {
        self.made_for = None;
    }

    fn fill(&mut self, about: &About, books: &Books) {
        let extras = &books.extras;
        let day = match about.when {
            When::Day(d) => Some(d),
            _ => None,
        };
        let line = |what, text: Option<String>, origin: Option<&Origin>| {
            let text = text.unwrap_or_default();
            Line { what, was: text.clone(), text, origin: origin.cloned() }
        };
        self.lines.clear();
        if let (Some(site), Some(day)) = (&about.site, day) {
            let v = extras.volumes.iter().find(|v| (&v.site, v.person, v.day) == (site, about.person, day));
            let n = v.and_then(|v| v.transactions.as_ref());
            let c = v.and_then(|v| v.dollars.as_ref());
            self.lines.push(line(What::Transactions, n.map(|n| n.amount.to_string()), n.map(|n| &n.origin)));
            self.lines.push(line(What::Dollars, c.map(|c| Cents(c.amount).to_string()), c.map(|c| &c.origin)));
        }
        for f in &extras.customs {
            // A field about sites does not belong with one attendant and no site.
            let has_place = about.site.is_some() || f.scope == Scope::Attendant;
            let spot = f.scope.spot(about.person, about.site.as_deref().unwrap_or_default(), day);
            if let Some(spot) = spot.filter(|_| has_place) {
                let a = extras.answer(f.id, &spot);
                self.lines.push(line(What::Field(f.clone()), a.map(|a| a.val.to_string()), a.map(|a| &a.origin)));
            }
        }
        self.made_for = Some(about.clone());
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>, about: &About) -> Option<Go> {
        if self.made_for.as_ref() != Some(about) {
            self.fill(about, a.books);
        }
        if self.lines.is_empty() {
            ui.weak(if self.document.is_some() {
                "Choose one day to type in transactions. Fields of your own show here too, once you make some."
            } else {
                "There is nothing to fill in here yet. Make a field of your own on the Own fields page."
            });
            return None;
        }
        let mut go = None;
        let mut ready = true;
        for (i, l) in self.lines.iter_mut().enumerate() {
            let (name, help) = match &l.what {
                What::Transactions if about.person.is_some() => {
                    ("Transactions".to_owned(), "Handled by this attendant.")
                }
                What::Transactions => ("Transactions".to_owned(), "Handled by the whole site."),
                What::Dollars => ("Dollar volume".to_owned(), "The dollars that went through on this day."),
                What::Field(f) => (f.name.clone(), scope_help(f.scope)),
            };
            ui.push_id(i, |ui| {
                if matches!(&l.what, What::Field(f) if f.kind == FieldKind::YesNo) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&name).on_hover_text(help);
                        for (value, shown) in [("Yes", "Yes"), ("No", "No"), ("", "Not set")] {
                            let on = l.text == value;
                            let r = ui.radio(on, shown);
                            let label = format!("{name}: {shown}");
                            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &label));
                            if r.clicked() {
                                l.text = value.to_owned();
                            }
                        }
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        field(ui, &name, &mut l.text, 130.0).on_hover_text(help);
                        if let Some((_, read)) = &self.scan
                            && !read.is_empty()
                            && ui.small_button("Use what was read").clicked()
                        {
                            l.text.clone_from(read);
                        }
                    });
                }
            });
            if l.read().is_none() {
                ui.label(l.wanted());
                ready = false;
            } else if l.text.trim().is_empty() && l.origin.as_ref().is_some_and(|o| o.loaded) {
                ui.label("This was read from a table. Take that table back on the Documents page to remove it.");
                ready = false;
            }
            if let Some(o) = &l.origin {
                go = source(ui, o).or(go);
            }
        }
        if self.scan.is_none() && !a.docs.is_empty() {
            let name = self.document.and_then(|d| a.docs.iter().find(|r| r.id == d)).map_or("none", |d| &d.name);
            menu(ui, &format!("Source document: {name}"), |ui| {
                ui.radio_value(&mut self.document, None, "None, I typed it in");
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for d in a.docs {
                        ui.radio_value(&mut self.document, Some(d.id), &d.name);
                    }
                });
            });
            if self.document.is_some() {
                field(ui, "Page or place", &mut self.place, 130.0);
            }
        }
        let changed: Vec<&Line> = self.lines.iter().filter(|l| l.text.trim() != l.was).collect();
        let can = ready && !changed.is_empty() && !a.busy;
        if !ui.add_enabled(can, egui::Button::new("Save these figures")).clicked() {
            return go;
        }
        let place = if self.document.is_some() { self.place.trim() } else { "" };
        let region = self.scan.as_ref().map(|(r, _)| r.clone()).unwrap_or_default();
        let edit = |what| Edit::Type {
            about: about.clone(),
            what,
            document: self.document,
            place: place.to_owned(),
            region: region.clone(),
        };
        Some(Go::Edit(changed.iter().filter_map(|l| l.read()).map(edit).collect()))
    }
}

pub fn scope_name(s: Scope) -> &'static str {
    match s {
        Scope::Attendant => "Each attendant",
        Scope::Site => "Each site",
        Scope::Day => "Each day at a site",
        Scope::Record => "Each attendant on each day",
    }
}

pub fn scope_help(s: Scope) -> &'static str {
    match s {
        Scope::Attendant => "One answer for each attendant, such as a usual shift.",
        Scope::Site => "One answer for each site, such as a region.",
        Scope::Day => "One answer for each day at a site, such as a holiday sale.",
        Scope::Record => "One answer for each attendant on each day, such as the number of lanes.",
    }
}

/// The panel beside the data table, about one figure or one day.
#[derive(Default)]
pub struct Desk {
    about: Option<About>,
    notes: NoteForm,
    figures: FigureForm,
}

impl Desk {
    pub fn open(&mut self, about: About) {
        self.notes = NoteForm::about(&about);
        self.figures = FigureForm::default();
        self.about = Some(about);
    }

    pub fn close(&mut self) {
        self.about = None;
    }

    pub fn saved(&mut self) {
        self.notes.saved();
        self.figures.saved();
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        let about = self.about.clone()?;
        let panel = egui::Panel::right("details").resizable(false).exact_size(330.0);
        panel.show(ui, |ui| scrolled(ui, "Details", |ui| self.details(ui, a, &about))).inner
    }

    fn details(&mut self, ui: &mut Ui, a: Around<'_>, about: &About) -> Option<Go> {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading("Details");
            if ui.button("Close").clicked() {
                self.close();
            }
        });
        let name = about.person.and_then(|p| a.choices.person(p));
        ui.strong(about_text(about, name));
        let day = match about.when {
            When::Day(d) => Some(d),
            _ => None,
        };
        let is_it = |r: &&osd_engine::Record| {
            (Some(r.person), Some(&r.site), Some(r.day)) == (about.person, about.site.as_ref(), day)
        };
        if let Some(r) = a.books.records.iter().find(is_it) {
            ui.colored_label(
                crate::look::amount_color(ui, r.amount),
                egui::RichText::new(r.amount.to_string()).size(20.0),
            );
            ui.weak(format!("{} › {} › {}", r.file, r.tab, r.cell));
            if !r.comment.is_empty() {
                ui.label(format!("Comment in the spreadsheet: {}", r.comment));
            }
        } else if about.person.is_none() {
            ui.label("The whole site on this day.");
        }
        ui.separator();
        let mut go = None;
        let notes: Vec<_> = a.books.extras.notes.iter().filter(|n| n.about == *about).collect();
        ui.strong(format!("Notes ({})", count(notes.len() as u64)));
        go = self.notes.list(ui, a, notes, false).map(|e| Go::Edit(vec![e])).or(go);
        go = self.notes.add(ui, a, false).map(|e| Go::Edit(vec![e])).or(go);
        ui.separator();
        ui.strong("Counts and own fields");
        go = self.figures.show(ui, a, about).or(go);
        ui.separator();
        ui.strong("Documents");
        go = crate::documents::linked(ui, a, about).or(go);
        ui.add_space(12.0);
        go
    }
}
