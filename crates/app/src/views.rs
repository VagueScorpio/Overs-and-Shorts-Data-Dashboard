//! Home, the attendant and site views, and the data table.
//! The engine works out every number here. A click on one opens its records.

use crate::catch;
use crate::compare::Compare;
use crate::dashboard::Page;
use crate::desk::{Around, Desk, Edit, FigureForm, NoteForm};
use crate::documents::{DocumentsPage, LoaderAction, linked};
use crate::export::Export;
use crate::fields::{FieldsPage, InfoForm};
use crate::filters::{Choices, FilterBar};
use crate::flags::Flags;
use crate::grid::{Cell, Col, Grid};
use crate::lens::{self, Lens};
use crate::log::{CountsPage, NotesPage, OF_VOLUME, PER_HUNDRED, notes_tab, rate_cell, volume_cell};
use crate::look::{amount_color, count, percent, scrolled};
use crate::meanings::{Facts, meaning, records_text};
use crate::pivot::PivotPage;
use crate::reports::ReportsPage;
use crate::saved::{self, Drill, Saved, Shelf};
use crate::scans::ScanAction;
use chrono::NaiveDate;
use eframe::egui::{self, RichText, Sense, Ui};
use osd_engine::{
    About, Books, Cents, CommentKind, Filter, Kind, Period, PeriodLine, PersonLine, Record, Remark, SiteLine, Streak,
    Streaks, Summary, Takings, View, When,
};
use osd_export::{Figure, Value};
use osd_storage::DocumentRow;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Where a click leads.
pub enum Go {
    /// Records that get through every filter.
    Records(String, Vec<Filter>),
    Receipts(String, Vec<Filter>),
    Person(i64),
    Site(String),
    /// The page with every flag.
    Flags,
    /// Back from the records to the page they were opened from.
    Back,
    /// Changes to save.
    Edit(Vec<Edit>),
    /// Choose files to attach, and what to link them to.
    Attach(Option<About>),
    /// Show this document.
    Document(i64),
    DeleteDocument(i64),
    SaveCopy(i64),
    /// Read figures from the table in this document.
    OpenTable(i64),
    UndoLoad(i64),
    Loader(LoaderAction),
    /// Read every page of these documents that has no text yet.
    ReadPages(Vec<i64>),
    Scan(ScanAction),
    /// Save this as files.
    Export(Box<Export>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Person(i64),
    Site(String),
}

impl Subject {
    pub fn filter(&self) -> Filter {
        match self {
            Subject::Person(id) => Filter::person(*id),
            Subject::Site(name) => Filter::site(name),
        }
    }
    fn about(&self) -> About {
        match self {
            Subject::Person(id) => About::person(*id),
            Subject::Site(name) => About::site(name),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Summary,
    Lens(lens::Page),
    Flags,
    Days,
    Months,
    Years,
    Comments,
    Notes,
    Info,
    Documents,
}

const TABS: [(Tab, &str); 13] = [
    (Tab::Summary, "Summary"),
    (Tab::Lens(lens::Page::Trends), "Trends"),
    (Tab::Lens(lens::Page::Calendar), "Calendar"),
    (Tab::Lens(lens::Page::Patterns), "Patterns"),
    (Tab::Lens(lens::Page::Distribution), "Distribution"),
    (Tab::Flags, "Flags"),
    (Tab::Days, "Days"),
    (Tab::Months, "Months"),
    (Tab::Years, "Years"),
    (Tab::Comments, "Comments"),
    (Tab::Notes, "Notes"),
    (Tab::Info, "Info"),
    (Tab::Documents, "Documents"),
];

/// One attendant or one site, worked out for the filter in use.
pub struct Profile {
    pub subject: Subject,
    pub title: String,
    pub view: View,
    pub sum: Summary,
    streaks: Option<Streaks>,
    takings: Takings,
    person: Option<PersonLine>,
    days: Vec<PeriodLine>,
    pub months: Vec<PeriodLine>,
    lens: Lens,
    years: Vec<PeriodLine>,
    /// Positions in the list of flags.
    pub flags: Vec<usize>,
}

#[derive(Default)]
pub struct Views {
    pub bar: FilterBar,
    pub choices: Choices,
    /// Changes whenever the rows on show do, so tables know to sort again.
    pub version: u64,
    pub view: View,
    pub sum: Summary,
    pub people: Vec<PersonLine>,
    pub sites: Vec<SiteLine>,
    person: Option<i64>,
    site: Option<String>,
    profile: Option<Profile>,
    tab: Tab,
    /// Charts of everything in view.
    lens: Lens,
    pub compare: Compare,
    pivot: PivotPage,
    pub flags: Flags,
    pub shelf: Shelf,
    chosen: lens::Choices,
    drill: Option<Drill>,
    receipts: bool,
    /// The data table's rows: the view, narrowed by `drill`.
    listed: View,
    listed_sum: Summary,
    hidden: BTreeSet<&'static str>,
    records_grid: Grid,
    receipts_grid: Grid,
    people_grid: Grid,
    sites_grid: Grid,
    periods_grid: Grid,
    remarks_grid: Grid,
    flags_grid: Grid,
    /// Attached files. The dashboard fills these in.
    pub docs: Arc<Vec<DocumentRow>>,
    /// Each spelling of a name, and the name it counts as. Filled in likewise.
    pub spellings: Vec<(String, String)>,
    /// Something is using the database.
    pub busy: bool,
    desk: Desk,
    notes: NotesPage,
    counts: CountsPage,
    own_fields: FieldsPage,
    pub reports: ReportsPage,
    pub documents: DocumentsPage,
    tab_notes: NoteForm,
    tab_figures: FigureForm,
    info: InfoForm,
}

impl Views {
    /// Call when the data changed.
    pub fn new_books(&mut self, books: &Books, saved: &[(String, String)]) {
        self.flags.new_books(books);
        self.keep_known(books, saved);
        self.forms_saved();
        self.desk.close();
        self.drill = None;
        self.refresh(books);
    }

    /// Call when only what the user added changed. Tables stay where they are.
    pub fn edited(&mut self, books: &Books, saved: &[(String, String)], docs: Arc<Vec<DocumentRow>>, done: bool) {
        self.docs = docs;
        self.documents.scans.keep_known(&self.docs);
        self.keep_known(books, saved);
        let gone = |f: &Filter| f.fields.keys().any(|id| self.choices.field(*id).is_none());
        if self.drill.as_ref().is_some_and(|d| d.filters.iter().any(gone)) {
            self.drill = None;
        }
        if done {
            self.forms_saved();
        }
        self.work_out_all(books);
    }

    fn forms_saved(&mut self) {
        self.desk.saved();
        self.notes.saved();
        self.counts.saved();
        self.own_fields.saved();
        self.documents.saved();
        self.tab_notes.saved();
        self.tab_figures.saved();
        self.info.saved();
    }

    /// Finds what there is to choose from, and lets go of what is gone.
    fn keep_known(&mut self, books: &Books, saved: &[(String, String)]) {
        self.choices = Choices::of(books);
        self.shelf.list = saved::read(saved, books);
        self.pivot.picks.keep_known(books);
        self.bar.keep_known(&self.choices);
        self.person = self.person.filter(|p| self.choices.person(*p).is_some());
        self.site = self.site.take().filter(|s| self.choices.sites.contains(s));
        self.compare.new_books(&self.choices, &self.shelf.list);
        self.reports.keep_known(&self.choices);
    }

    /// Works everything out again for the filter in use.
    fn refresh(&mut self, books: &Books) {
        self.work_out_all(books);
        self.chosen.jump_to_top();
        self.flags.jump_to_top();
        self.records_grid.jump_to_top();
        self.receipts_grid.jump_to_top();
    }

    fn work_out_all(&mut self, books: &Books) {
        self.version += 1;
        let filter = &self.bar.filter;
        self.view = books.view(&[filter]);
        self.sum = books.summary(&self.view);
        let everyone = books.view(&[&filter.for_everyone()]);
        self.people = books.people(&self.view, &everyone);
        self.sites = books.sites(&self.view);
        self.flags.refresh(&self.view);
        self.lens = Lens::new(books, self.view.clone(), Filter::default(), String::new());
        self.profile = None;
        self.work_out_list(books);
    }

    fn list(&mut self, books: &Books) {
        self.work_out_list(books);
        self.records_grid.jump_to_top();
        self.receipts_grid.jump_to_top();
    }

    fn work_out_list(&mut self, books: &Books) {
        self.version += 1;
        self.listed = match &self.drill {
            Some(d) => books.view(&std::iter::once(&self.bar.filter).chain(&d.filters).collect::<Vec<_>>()),
            None => self.view.clone(),
        };
        self.listed_sum = books.summary(&self.listed);
    }

    /// Call when the user picks a page from the sidebar.
    pub fn leave(&mut self, books: &Books) {
        (self.person, self.site, self.profile) = (None, None, None);
        self.receipts = false;
        self.desk.close();
        if self.drill.take().is_some() {
            self.list(books);
        }
    }

    pub fn go(&mut self, go: Go, books: &Books) {
        self.desk.close();
        match go {
            Go::Records(title, filters) => {
                self.receipts = false;
                self.drill = Some(Drill { title, filters });
                self.list(books);
            }
            Go::Receipts(title, filters) => {
                self.receipts = true;
                self.drill = Some(Drill { title, filters });
                self.list(books);
            }
            Go::Person(id) => self.open(Some(id), None),
            Go::Site(name) => self.open(None, Some(name)),
            Go::Back => {
                self.receipts = false;
                self.drill = None;
                self.list(books);
            }
            _ => {}
        }
    }

    fn open(&mut self, person: Option<i64>, site: Option<String>) {
        (self.person, self.site, self.profile) = (person, site, None);
        self.tab = Tab::Summary;
        let about = person.map(About::person).or(self.site.as_deref().map(About::site)).unwrap_or_default();
        self.tab_notes = NoteForm::about(&about);
        self.tab_figures.saved();
        self.info.saved();
        self.periods_grid.jump_to_top();
        self.remarks_grid.jump_to_top();
        self.flags_grid.jump_to_top();
    }

    pub fn show_bar(&mut self, ui: &mut Ui, books: &Books) {
        if self.bar.show(ui, &self.choices, self.view.records.len(), books.records.len()) {
            self.refresh(books);
        }
    }

    /// The tables whose order a saved view keeps.
    fn grids(&mut self) -> [(&'static str, &mut Grid); 6] {
        [
            ("attendants", &mut self.people_grid),
            ("sites", &mut self.sites_grid),
            ("records", &mut self.records_grid),
            ("receipts", &mut self.receipts_grid),
            ("periods", &mut self.periods_grid),
            ("flags", &mut self.flags_grid),
        ]
    }

    /// What is on screen, ready to save.
    pub fn snapshot(&mut self, books: &Books, page: Page, came_from: Option<Page>) -> Saved {
        let mut out = Saved {
            page,
            came_from,
            filter: self.bar.filter.clone(),
            person: self.person.filter(|_| page == Page::Attendants),
            site: self.site.clone().filter(|_| page == Page::Sites),
            tab: self.tab,
            drill: self.drill.clone().filter(|_| page == Page::Table),
            receipts: self.receipts,
            lens: self.chosen.picks,
            compare: self.compare.picks.clone(),
            pivot: self.pivot.picks,
            sorts: self.grids().into_iter().map(|(name, g)| (name.to_owned(), g.sort())).collect(),
            names: Default::default(),
        };
        out.note_names(books);
        out
    }

    pub fn restore(&mut self, s: Saved, books: &Books) {
        self.bar.set(s.filter);
        (self.person, self.site, self.tab) = (s.person, s.site, s.tab);
        (self.drill, self.receipts) = (s.drill, s.receipts);
        self.chosen.picks = s.lens;
        self.compare.picks = s.compare;
        self.compare.new_books(&self.choices, &self.shelf.list);
        self.pivot.picks = s.pivot;
        for (name, grid) in self.grids() {
            grid.sort_by(s.sorts.get(name).cloned().flatten());
        }
        self.refresh(books);
    }

    /// Call when the saved views changed.
    pub fn new_saved(&mut self, books: &Books, saved: &[(String, String)]) {
        self.shelf.list = saved::read(saved, books);
        self.compare.new_saved(&self.shelf.list);
    }

    fn on_screen(&self, page: Page) -> Option<&Profile> {
        self.profile.as_ref().filter(|p| match p.subject {
            Subject::Person(_) => page == Page::Attendants,
            Subject::Site(_) => page == Page::Sites,
        })
    }

    /// What a file of this page is called.
    pub fn title(&self, page: Page) -> String {
        match (self.on_screen(page), &self.drill) {
            (Some(p), _) => {
                let tab = TABS.iter().find(|(t, _)| *t == self.tab).map_or("", |(_, name)| name);
                format!("{}, {}", p.title, lower(tab))
            }
            (None, Some(d)) if page == Page::Table => d.title.clone(),
            _ => page.name().to_owned(),
        }
    }

    /// Where the figures on this page come from.
    pub fn facts(&self, page: Page, books: &Books) -> Facts {
        let view = match self.on_screen(page) {
            Some(p) => &p.view,
            None if page == Page::Table => &self.listed,
            None => &self.view,
        };
        Facts::of(books, view)
    }

    /// Lines for the top of a file: what narrows the page.
    pub fn about(&self) -> Vec<String> {
        self.bar.told(&self.choices)
    }

    /// Says so when the filter leaves nothing, and returns true.
    fn nothing(&mut self, ui: &mut Ui, books: &Books) -> bool {
        if !self.view.records.is_empty() || !self.view.receipts.is_empty() && !self.bar.filter.splits_days() {
            return false;
        }
        ui.add_space(24.0);
        ui.label("No records match these filters.");
        if ui.button("Clear all filters").clicked() {
            self.bar.clear();
            self.refresh(books);
        }
        true
    }

    /// The number cards on Home.
    pub fn show_home(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading("Home");
        let days = || self.view.records.iter().map(|i| books.records[*i].day);
        if let (Some(first), Some(last)) = (days().min(), days().max()) {
            catch::label(ui, format!("{} to {}", long(first), long(last)));
        }
        if self.nothing(ui, books) {
            return None;
        }
        ui.add_space(12.0);
        let mut go = None;
        let mut list = totals(&self.sum);
        list.extend(rate_cards(&self.sum));
        let trace = Trace { books, filter: &self.bar.filter };
        cards(ui, "Totals", list, "", &Filter::default(), trace, &mut go);
        ui.add_space(20.0);
        let some = |n: usize, what: &str| format!("{} {what}{}", count(n as u64), if n == 1 { "" } else { "s" });
        let v = &self.view;
        // Site days belong to the whole site, so they say nothing about one attendant.
        let days = if v.by_person { String::new() } else { format!(" {},", some(v.receipts.len(), "site day")) };
        let from = format!(
            "From {},{days} and {}, for {} at {}.",
            some(v.records.len(), "attendant record"),
            some(v.remarks.len(), "comment"),
            some(self.people.len(), "attendant"),
            some(self.sites.len(), "site"),
        );
        catch::label(ui, from);
        if !self.view.notes.is_empty() {
            catch::label(ui, format!("Notes you added about them: {}.", count(self.view.notes.len() as u64)));
        }
        ui.add_space(16.0);
        let go = go.or(self.flags.show_newest(ui, &self.choices));
        ui.add_space(12.0);
        go
    }

    /// One of the chart pages, for everyone in view.
    pub fn show_lens(&mut self, ui: &mut Ui, books: &Books, page: lens::Page, title: &str) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading(title);
        if self.nothing(ui, books) {
            return None;
        }
        self.lens.show(ui, page, self.version, &mut self.chosen, books)
    }

    pub fn show_compare(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading("Compare");
        self.compare.show(ui, books, &self.bar.filter, &self.choices, &self.shelf.list, self.version)
    }

    pub fn show_pivot(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading("Pivot builder");
        if self.nothing(ui, books) {
            return None;
        }
        self.pivot.show(ui, books, &self.view, &self.choices, self.version)
    }

    pub fn show_notes(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        self.notes.show(ui, a, &self.view, self.version)
    }

    pub fn show_counts(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        self.counts.show(ui, a, &self.view, self.version)
    }

    pub fn show_reports(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading("Reports");
        // Set aside while it reads everything else here.
        let mut page = std::mem::take(&mut self.reports);
        let go = page.show(ui, self, books);
        self.reports = page;
        go
    }

    pub fn show_documents(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        self.documents.show(ui, a)
    }

    pub fn show_fields(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        self.own_fields.show(ui, a)
    }

    /// Returns where to go, and true if the user changed the rules.
    pub fn show_flags(&mut self, ui: &mut Ui, books: &Books) -> (Option<Go>, bool) {
        ui.add_space(8.0);
        ui.heading("Flags");
        if self.nothing(ui, books) {
            return (None, false);
        }
        let (go, changed) = self.flags.show(ui, books, &self.choices, self.version);
        if changed {
            self.flags.new_books(books);
            self.flags.refresh(&self.view);
            self.version += 1;
            self.profile = None;
        }
        (go, changed)
    }

    pub fn show_people(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        if let Some(id) = self.person {
            return self.show_profile(ui, books, Subject::Person(id));
        }
        ui.add_space(8.0);
        ui.heading("Attendants");
        ui.label("Click an attendant to see more. Click a heading to sort.");
        ui.add_space(8.0);
        if self.nothing(ui, books) {
            return None;
        }
        let rows = &self.people;
        let cols = people_cols(rows);
        let open = Some("Open this attendant");
        let clicked =
            self.people_grid.show(ui, self.version, &cols, rows.len(), open, |r, col| person_cell(&rows[r], col));
        clicked.map(|r| Go::Person(rows[r].person))
    }

    pub fn show_sites(&mut self, ui: &mut Ui, books: &Books) -> Option<Go> {
        if let Some(name) = self.site.clone() {
            return self.show_profile(ui, books, Subject::Site(name));
        }
        ui.add_space(8.0);
        ui.heading("Sites");
        ui.label("Click a site to see more. Click a heading to sort.");
        self.whole_site_note(ui);
        ui.add_space(8.0);
        if self.nothing(ui, books) {
            return None;
        }
        let rows = &self.sites;
        let cols = site_cols(rows);
        let open = Some("Open this site");
        let clicked =
            self.sites_grid.show(ui, self.version, &cols, rows.len(), open, |r, col| site_cell(&rows[r], col));
        clicked.map(|r| Go::Site(rows[r].site.clone()))
    }

    fn whole_site_note(&self, ui: &mut Ui) {
        if self.bar.filter.splits_days() {
            ui.weak("Receipts are for the whole site. They cannot be split by attendant, amount or comment.");
        }
    }

    pub fn work_out(&self, books: &Books, subject: Subject) -> Profile {
        let view = books.view(&[&self.bar.filter, &subject.filter()]);
        let title = match &subject {
            Subject::Person(id) => self.choices.person(*id).unwrap_or_default().to_owned(),
            Subject::Site(name) => name.clone(),
        };
        Profile {
            sum: books.summary(&view),
            streaks: books.streaks(&view),
            takings: books.takings(&view),
            person: match &subject {
                Subject::Person(id) => self.people.iter().find(|p| p.person == *id).cloned(),
                Subject::Site(_) => None,
            },
            days: books.periods(&view, Period::Day),
            months: books.periods(&view, Period::Month),
            years: books.periods(&view, Period::Year),
            flags: self.flags.in_view(&view),
            lens: Lens::new(books, view.clone(), subject.filter(), title.clone()),
            title,
            subject,
            view,
        }
    }

    fn show_profile(&mut self, ui: &mut Ui, books: &Books, subject: Subject) -> Option<Go> {
        let mut profile = match self.profile.take() {
            Some(p) if p.subject == subject => p,
            _ => {
                self.version += 1;
                self.work_out(books, subject)
            }
        };
        let go = self.show_worked_out(ui, books, &mut profile);
        // Cleared above if the user went back to the list.
        if self.person.is_some() || self.site.is_some() {
            self.profile = Some(profile);
        }
        go
    }

    fn show_worked_out(&mut self, ui: &mut Ui, books: &Books, p: &mut Profile) -> Option<Go> {
        let is_site = matches!(p.subject, Subject::Site(_));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(if is_site { "◄ All sites" } else { "◄ All attendants" }).clicked() {
                (self.person, self.site) = (None, None);
            }
            ui.heading(&p.title);
        });
        if let Some(person) = &p.person {
            ui.label(person.sites.iter().map(String::as_str).collect::<Vec<_>>().join(", "));
        }
        if is_site {
            self.whole_site_note(ui);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in TABS {
                let name = match tab {
                    Tab::Comments => format!("{name} ({})", count(p.view.remarks.len() as u64)),
                    Tab::Notes => format!("{name} ({})", count(p.view.notes.len() as u64)),
                    Tab::Documents => format!("{name} ({})", count(self.links_to(&p.subject.about()) as u64)),
                    Tab::Flags => format!("{name} ({})", count(p.flags.len() as u64)),
                    _ => name.to_owned(),
                };
                if ui.selectable_label(self.tab == tab, name).clicked() {
                    self.tab = tab;
                    self.version += 1;
                    self.periods_grid.jump_to_top();
                    self.chosen.jump_to_top();
                }
            }
        });
        ui.separator();
        let own = matches!(self.tab, Tab::Notes | Tab::Info | Tab::Documents);
        let whole_days = is_site && !self.bar.filter.splits_days();
        if !own
            && p.view.records.is_empty()
            && p.view.remarks.is_empty()
            && !(whole_days && !p.view.receipts.is_empty())
        {
            ui.add_space(16.0);
            ui.label("No records match these filters.");
            return None;
        }
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        match self.tab {
            Tab::Summary => {
                let one_sided = matches!(self.bar.filter.kind, Kind::Overs | Kind::Shorts);
                let mut go = None;
                scrolled(ui, ("Summary", &p.title), |ui| {
                    let trace = Trace { books, filter: &self.bar.filter };
                    show_summary(ui, p, one_sided, trace, &mut go);
                });
                go
            }
            Tab::Lens(page) => p.lens.show(ui, page, self.version, &mut self.chosen, books),
            Tab::Flags => {
                let grid = &mut self.flags_grid;
                self.flags.show_some(ui, grid, &p.flags, books, &self.choices, self.version, is_site)
            }
            Tab::Days => self.show_periods(ui, p, &p.days, "%a %b %-d, %Y", "Day"),
            Tab::Months => self.show_periods(ui, p, &p.months, "%B %Y", "Month"),
            Tab::Years => self.show_periods(ui, p, &p.years, "%Y", "Year"),
            Tab::Comments => {
                if p.view.remarks.is_empty() {
                    ui.label("No comments here.");
                } else {
                    show_remarks(ui, &mut self.remarks_grid, self.version, books, &p.view, is_site);
                }
                None
            }
            Tab::Notes => notes_tab(ui, &mut self.tab_notes, a, &p.view),
            Tab::Documents => scrolled(ui, "Documents tab", |ui| linked(ui, a, &p.subject.about())),
            Tab::Info => scrolled(ui, "Info tab", |ui| {
                let mut go = None;
                if let Subject::Person(id) = &p.subject {
                    go = self.info.show(ui, a, *id).map(|e| Go::Edit(vec![e]));
                    ui.separator();
                }
                ui.strong("Own fields");
                self.tab_figures.show(ui, a, &p.subject.about()).or(go)
            }),
        }
    }

    fn links_to(&self, about: &About) -> usize {
        self.docs.iter().filter(|d| d.links.iter().any(|(_, l)| l == about)).count()
    }

    fn show_periods(
        &mut self,
        ui: &mut Ui,
        p: &Profile,
        rows: &[PeriodLine],
        format: &str,
        name: &'static str,
    ) -> Option<Go> {
        let is_site = matches!(p.subject, Subject::Site(_));
        let cols = period_cols(name, is_site, rows);
        let label = |l: &PeriodLine| l.from.format(format).to_string();
        // Newest first, like the data table.
        let line = |r: usize| &rows[rows.len() - 1 - r];
        let clicked =
            self.periods_grid.show(ui, self.version, &cols, rows.len(), Some("Show these records"), |r, col| {
                period_cell(line(r), col, format)
            });
        clicked.map(|r| {
            let l = line(r);
            let filter = Filter { from: Some(l.from), to: Some(l.to), ..p.subject.filter() };
            Go::Records(format!("{}, {}", p.title, label(l)), vec![filter])
        })
    }

    pub fn load_columns(&mut self, hidden: &str) {
        let known = RECORD_COLS.iter().map(|c| c.name);
        self.hidden = known.filter(|name| hidden.split(',').any(|h| h == *name)).collect();
    }

    /// Returns where to go, and the hidden columns if the user changed them.
    pub fn show_table(&mut self, ui: &mut Ui, books: &Books, back: Option<&str>) -> (Option<Go>, Option<String>) {
        let mut go = None;
        let a = Around { books, choices: &self.choices, docs: &self.docs, busy: self.busy };
        if let Some(to) = self.desk.show(ui, a) {
            go = Some(to);
        }
        let mut columns = None;
        ui.add_space(8.0);
        ui.heading("Data table");
        if let Some(d) = &self.drill {
            ui.horizontal_wrapped(|ui| {
                if let Some(back) = back
                    && ui.button(format!("◄ Back to {back}")).clicked()
                {
                    go = Some(Go::Back);
                }
                ui.strong(&d.title);
            });
        }
        if self.nothing(ui, books) {
            return (go, None);
        }
        ui.horizontal_wrapped(|ui| {
            for (receipts, name) in [(false, "Attendant records"), (true, "Site receipts")] {
                if ui.selectable_label(self.receipts == receipts, name).clicked() {
                    self.receipts = receipts;
                }
            }
            if !self.receipts {
                let before = self.hidden.clone();
                choose_columns(ui, &mut self.hidden);
                if self.hidden != before {
                    self.version += 1;
                    columns = Some(self.hidden.iter().copied().collect::<Vec<_>>().join(","));
                }
            }
        });
        if self.receipts {
            self.show_receipts(ui, books);
            return (go, columns);
        }
        let n = self.listed.records.len();
        let all = format!(
            "{} {}. Net {}, gross {}. Every figure shows the cell it came from.",
            count(n as u64),
            if n == 1 { "record" } else { "records" },
            self.listed_sum.net(),
            self.listed_sum.gross()
        );
        catch::label(ui, all);
        ui.add_space(4.0);
        if n == 0 {
            ui.label("There are no records here. Blank cells mean no error, and have no record.");
            return (go, columns);
        }
        let cols: Vec<Col> = RECORD_COLS.into_iter().filter(|c| !self.hidden.contains(c.name)).collect();
        let rows = &self.listed.records;
        let open = Some("Show the details, and add notes");
        let clicked = self
            .records_grid
            .show(ui, self.version, &cols, n, open, |r, col| record_cell(&books.records[rows[r]], col));
        if let Some(r) = clicked.map(|r| &books.records[rows[r]]) {
            self.desk.open(About::record(r.person, &r.site, r.day));
        }
        (go, columns)
    }

    fn show_receipts(&mut self, ui: &mut Ui, books: &Books) {
        let rows = &self.listed.receipts;
        catch::label(ui, format!("{} site days. Every figure shows the cells it came from.", count(rows.len() as u64)));
        self.whole_site_note(ui);
        ui.add_space(4.0);
        if rows.is_empty() {
            ui.label("No receipts were imported for these days.");
            return;
        }
        const COLS: [Col; 6] = [
            Col::text("Date", 132.0, ""),
            Col::text("Site", 120.0, ""),
            Col::number("Cash", 110.0, "Cash receipts for the day."),
            Col::number("Card", 110.0, "Card receipts for the day."),
            Col::number("Receipts", 110.0, "Cash plus card."),
            Col::text("Source", 280.0, "The file, tab and cells: cash first, then card."),
        ];
        let open = Some("Show the details, and add notes");
        let clicked = self.receipts_grid.show(ui, self.version, &COLS, rows.len(), open, |r, col| {
            let r = &books.receipts[rows[r]];
            match col {
                "Date" => Cell::Day(r.day),
                "Site" => Cell::Text((&r.site).into()),
                "Cash" => Cell::Money(r.cash),
                "Card" => Cell::Money(r.card),
                "Receipts" => Cell::Money(r.total()),
                _ => {
                    let and = if r.card_cells.is_empty() { "" } else { ", " };
                    Cell::Text(format!("{} › {} › {}{and}{}", r.file, r.tab, r.cash_cell, r.card_cells).into())
                }
            }
        });
        if let Some(r) = clicked.map(|r| &books.receipts[rows[r]]) {
            self.desk.open(About { when: When::Day(r.day), ..About::site(&r.site) });
        }
    }
}

pub const ERRORS: &str = "One error is one attendant on one day with an amount that is not zero.";
pub const NET: &str = "Overs plus shorts. They cancel each other out, so read this beside gross.";
pub const GROSS: &str = "All amounts added up as if every one were positive.";
pub const SHARE_ERRORS: &str = "Their errors as a share of all errors at the same sites, for the same filters.";
pub const SHARE_DOLLARS: &str = "Their gross as a share of the gross at the same sites, for the same filters.";
pub const ERROR_SHARE: &str =
    "Gross error dollars as a share of cash plus card receipts. Only days that have receipts count.";

pub const RECORD_COLS: [Col; 7] = [
    Col::text("Date", 132.0, ""),
    Col::text("Site", 110.0, ""),
    Col::text("Attendant", 150.0, ""),
    Col::number("Amount", 80.0, "Overs are plain. Shorts are red, in parentheses."),
    Col::text("Comment", 150.0, "Comments on this figure in the spreadsheet."),
    Col::text("Your notes", 110.0, "Notes you added to this figure."),
    Col::text("Source", 260.0, "The file, tab and cell this figure came from."),
];

fn choose_columns(ui: &mut Ui, hidden: &mut BTreeSet<&'static str>) {
    use egui::containers::menu::{MenuButton, MenuConfig};
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::new("Columns ▼").config(config).ui(ui, |ui| {
        for c in RECORD_COLS {
            let mut on = !hidden.contains(c.name);
            // At least one column stays.
            let last = on && hidden.len() + 1 == RECORD_COLS.len();
            if ui.add_enabled(!last, egui::Checkbox::new(&mut on, format!("Show {}", c.name.to_lowercase()))).changed()
            {
                if on {
                    hidden.remove(c.name);
                } else {
                    hidden.insert(c.name);
                }
            }
        }
    });
}

pub fn record_cell<'a>(r: &'a Record, col: &str) -> Cell<'a> {
    match col {
        "Date" => Cell::Day(r.day),
        "Site" => Cell::Text((&r.site).into()),
        "Attendant" => Cell::Text((&r.attendant).into()),
        "Amount" => Cell::Money(r.amount),
        "Comment" => Cell::Text(one_line(&r.comment)),
        "Your notes" => Cell::Text(one_line(&r.note)),
        _ => Cell::Text(format!("{} › {} › {}", r.file, r.tab, r.cell).into()),
    }
}

pub fn people_cols(rows: &[PersonLine]) -> Vec<Col> {
    let mut cols = vec![
        Col::text("Attendant", 146.0, ""),
        Col::text("Site", 100.0, "Every site with a record for them."),
        Col::number("Errors", 62.0, ERRORS),
        Col::number("Overs", 60.0, "How many errors were over."),
        Col::number("Shorts", 62.0, "How many errors were short."),
        Col::number("Net", 80.0, NET),
        Col::number("Gross", 74.0, GROSS),
        Col::number("Largest short", 106.0, "The biggest single short."),
        Col::number("Error share", 96.0, SHARE_ERRORS),
        Col::number("Dollar share", 96.0, SHARE_DOLLARS),
    ];
    add_rate_cols(&mut cols, rows.iter().map(|p| &p.sum));
    cols
}

pub fn person_cell<'a>(p: &'a PersonLine, col: &str) -> Cell<'a> {
    match col {
        "Attendant" => Cell::Text((&p.name).into()),
        "Site" => Cell::Text(p.sites.iter().map(String::as_str).collect::<Vec<_>>().join(", ").into()),
        "Errors" => Cell::Count(p.sum.errors()),
        "Overs" => Cell::Count(p.sum.over_days),
        "Shorts" => Cell::Count(p.sum.short_days),
        "Net" => Cell::Money(p.sum.net()),
        "Gross" => Cell::Money(p.sum.gross()),
        "Largest short" => p.sum.largest_short.map_or(Cell::Text("".into()), Cell::Money),
        "Error share" => Cell::Share(p.error_share()),
        "Dollar share" => Cell::Share(p.dollar_share()),
        _ => rates_cell(&p.sum, col),
    }
}

pub fn site_cols(rows: &[SiteLine]) -> Vec<Col> {
    let mut cols = vec![
        Col::text("Site", 130.0, ""),
        Col::number("Attendants", 94.0, "How many have a record here."),
        Col::number("Errors", 62.0, ERRORS),
        Col::number("Net", 80.0, NET),
        Col::number("Gross", 74.0, GROSS),
        Col::number("Cash", 110.0, "Cash receipts."),
        Col::number("Card", 110.0, "Card receipts."),
        Col::number("Receipts", 110.0, "Cash plus card."),
        Col::number("% of receipts", 100.0, ERROR_SHARE),
    ];
    add_rate_cols(&mut cols, rows.iter().map(|s| &s.sum));
    cols
}

pub fn site_cell<'a>(s: &'a SiteLine, col: &str) -> Cell<'a> {
    match col {
        "Site" => Cell::Text((&s.site).into()),
        "Attendants" => Cell::Count(s.people as u64),
        "Errors" => Cell::Count(s.sum.errors()),
        "Net" => Cell::Money(s.sum.net()),
        "Gross" => Cell::Money(s.sum.gross()),
        "Per 100" | "% of volume" => rates_cell(&s.sum, col),
        _ => takings_cell(&s.takings, col),
    }
}

/// `receipts` adds the columns for whole sites.
pub fn period_cols(name: &'static str, receipts: bool, rows: &[PeriodLine]) -> Vec<Col> {
    let mut cols = vec![
        Col::text(name, 124.0, ""),
        Col::number("Errors", 62.0, ERRORS),
        Col::number("Overs", 72.0, "All the over amounts added up."),
        Col::number("Shorts", 80.0, "All the short amounts added up."),
        Col::number("Net", 80.0, NET),
        Col::number("Gross", 74.0, GROSS),
    ];
    if receipts {
        cols.extend([
            Col::number("Cash", 94.0, "Cash receipts."),
            Col::number("Card", 94.0, "Card receipts."),
            Col::number("Receipts", 96.0, "Cash plus card."),
            Col::number("% of receipts", 100.0, ERROR_SHARE),
        ]);
    }
    add_rate_cols(&mut cols, rows.iter().map(|l| &l.sum));
    cols
}

pub fn period_cell(l: &PeriodLine, col: &str, format: &str) -> Cell<'static> {
    match col {
        "Errors" => Cell::Count(l.sum.errors()),
        "Overs" => Cell::Money(l.sum.overs),
        "Shorts" => Cell::Money(l.sum.shorts),
        "Net" => Cell::Money(l.sum.net()),
        "Gross" => Cell::Money(l.sum.gross()),
        "Per 100" | "% of volume" => rates_cell(&l.sum, col),
        "Cash" | "Card" | "Receipts" | "% of receipts" => takings_cell(&l.takings, col),
        _ => Cell::Dated(l.from, l.from.format(format).to_string()),
    }
}

fn takings_cell(t: &Takings, col: &str) -> Cell<'static> {
    match col {
        "Cash" => Cell::Money(t.cash),
        "Card" => Cell::Money(t.card),
        "Receipts" => Cell::Money(t.total()),
        _ => Cell::Share(t.error_share()),
    }
}

pub fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(['\n', '\r']) { text.split_whitespace().collect::<Vec<_>>().join(" ").into() } else { text.into() }
}

fn show_remarks(ui: &mut Ui, grid: &mut Grid, version: u64, books: &Books, view: &View, is_site: bool) {
    let cols = remark_cols(is_site);
    grid.show(ui, version, &cols, view.remarks.len(), None, |r, col| remark_cell(&books.remarks[view.remarks[r]], col));
}

pub fn remark_cols(names: bool) -> Vec<Col> {
    let mut cols = vec![Col::text("Date", 132.0, "")];
    if names {
        cols.push(Col::text("Attendant", 160.0, "Empty when the comment is on a cash or card cell."));
    }
    cols.extend([
        Col::text("Comment", 300.0, ""),
        Col::text("Written by", 110.0, ""),
        Col::text("Type", 80.0, "A plain note, or part of a threaded conversation."),
        Col::text("Source", 260.0, "The file, tab and cell the comment is on."),
    ]);
    cols
}

pub fn remark_cell<'a>(r: &'a Remark, col: &str) -> Cell<'a> {
    match col {
        "Date" => Cell::Day(r.day),
        "Attendant" => Cell::Text((&r.attendant).into()),
        "Comment" => Cell::Text(one_line(&r.text)),
        "Written by" => Cell::Text((&r.author).into()),
        "Type" => Cell::Text(if r.kind == CommentKind::Note { "Note" } else { "Threaded" }.into()),
        _ => Cell::Text(format!("{} › {} › {}", r.file, r.tab, r.cell).into()),
    }
}

pub fn long(d: NaiveDate) -> String {
    d.format("%B %-d, %Y").to_string()
}

const CARD_WIDTH: f32 = 180.0;
const CARD_GAP: f32 = 12.0;
const CARD_PADDING: f32 = 14.0;

/// What a click on a card opens.
enum Behind {
    Records(Filter),
    Receipts,
}

pub struct Card {
    title: &'static str,
    value: Value,
    /// A line under the number, such as how many records it comes from.
    note: String,
    help: &'static str,
    behind: Option<Behind>,
}

impl Card {
    fn new(title: &'static str, value: impl Into<Value>, help: &'static str, behind: Filter) -> Card {
        let behind = Some(Behind::Records(behind));
        Card { title, value: value.into(), note: String::new(), help, behind }
    }
    fn money(title: &'static str, amount: Cents, help: &'static str, behind: Filter) -> Card {
        Card::new(title, Value::Money(amount), help, behind)
    }
    /// For a number that may not exist, which is said and never shown as zero.
    fn maybe(title: &'static str, amount: Option<Cents>, help: &'static str, behind: Filter) -> Card {
        match amount {
            Some(a) => Card::money(title, a, help, behind),
            None => Card { behind: None, ..Card::new(title, "None", help, behind) },
        }
    }
    fn note(self, note: String) -> Card {
        Card { note, ..self }
    }

    /// The records a click opens, for whoever `base` is.
    fn filter(&self, base: &Filter) -> Option<Filter> {
        let Some(Behind::Records(f)) = &self.behind else { return None };
        Some(Filter { sites: base.sites.clone(), people: base.people.clone(), ..f.clone() })
    }

    pub fn figure(&self, base: &Filter, trace: Trace<'_>, facts: &Facts) -> Figure {
        let mut meaning = meaning(self.title, self.help, facts);
        // The Legend names the records behind this very number.
        if let Some(f) = self.filter(base)
            && meaning.source == facts.records
        {
            meaning.source = trace.records(base, &f);
        }
        let (name, value, note) = (self.title.to_owned(), self.value.clone(), self.note.clone());
        Figure { name, value, note, meaning, mark: String::new() }
    }
}

/// Finds the records behind a number.
#[derive(Clone, Copy)]
pub struct Trace<'a> {
    pub books: &'a Books,
    /// The filter in use.
    pub filter: &'a Filter,
}

impl Trace<'_> {
    fn records(self, base: &Filter, behind: &Filter) -> String {
        let b = self.books;
        let all = [self.filter, base, behind];
        let found: Vec<_> = (0..b.records.len()).filter(|i| all.iter().all(|f| f.has(b, &b.records[*i]))).collect();
        records_text(b, &found)
    }
}

pub fn totals(s: &Summary) -> Vec<Card> {
    let of = |n: u64, what: &str| format!("{} {what}{}", count(n), if n == 1 { "" } else { "s" });
    let all = of(s.errors(), "error");
    vec![
        Card::new("Errors", Value::Count(s.errors()), ERRORS, Filter::kind(Kind::Errors)),
        Card::money("Net", s.net(), NET, Filter::kind(Kind::Errors)).note(all.clone()),
        Card::money("Gross", s.gross(), GROSS, Filter::kind(Kind::Errors)).note(all),
        Card::money("Total overs", s.overs, "All the over amounts added up.", Filter::kind(Kind::Overs))
            .note(of(s.over_days, "over")),
        Card::money("Total shorts", s.shorts, "All the short amounts added up.", Filter::kind(Kind::Shorts))
            .note(of(s.short_days, "short")),
        Card::new(
            "Over days",
            Value::Count(s.over_days),
            "Attendant days that came out over.",
            Filter::kind(Kind::Overs),
        ),
        Card::new(
            "Short days",
            Value::Count(s.short_days),
            "Attendant days that came out short.",
            Filter::kind(Kind::Shorts),
        ),
    ]
}

/// Errors against what was handled, once that is known.
pub fn rate_cards(s: &Summary) -> Vec<Card> {
    let r = &s.rates;
    let card = |title, value: Value, n: u64, help, dollars| {
        let value = if n < ENOUGH { Value::Few } else { value };
        Card::new(title, value, help, r.behind(dollars))
    };
    let mut out = Vec::new();
    if r.transactions > 0 {
        let n = count(r.transactions.unsigned_abs());
        out.push(
            card("Errors per 100", Value::Rate(r.per_hundred()), r.errors, PER_HUNDRED, false)
                .note(format!("{} in {n} transactions", count(r.errors))),
        );
    }
    if r.dollars > Cents::ZERO {
        out.push(
            card("Share of volume", Value::Share(r.dollar_share()), r.paid_errors, OF_VOLUME, true)
                .note(format!("{} of {}", r.gross, r.dollars)),
        );
    }
    out
}

/// Adds the columns for rates when any row has one.
fn add_rate_cols<'a>(cols: &mut Vec<Col>, sums: impl Iterator<Item = &'a Summary> + Clone) {
    if sums.clone().any(|s| s.rates.transactions > 0) {
        cols.push(Col::number("Per 100", 118.0, PER_HUNDRED));
    }
    if sums.clone().any(|s| s.rates.dollars > Cents::ZERO) {
        cols.push(Col::number("% of volume", 118.0, OF_VOLUME));
    }
}

fn rates_cell(s: &Summary, col: &str) -> Cell<'static> {
    if col == "Per 100" { rate_cell(&s.rates) } else { volume_cell(&s.rates) }
}

/// Under five errors a rate or ratio says little, so it is not shown.
pub const ENOUGH: u64 = 5;

pub fn enough(s: &Summary) -> bool {
    s.errors() >= ENOUGH
}

pub const SHORT_DAY: &str = "%b %-d, %Y";

fn show_summary(ui: &mut Ui, p: &Profile, one_sided: bool, trace: Trace<'_>, go: &mut Option<Go>) {
    for (title, list) in summary(p, one_sided) {
        ui.add_space(8.0);
        ui.strong(title);
        ui.add_space(4.0);
        if list.is_empty() {
            ui.label("No receipts were imported for these days.");
        } else {
            cards(ui, title, list, &p.title, &p.subject.filter(), trace, go);
        }
    }
    ui.add_space(12.0);
}

/// Everything about one attendant or site in single numbers. Only receipts can
/// be empty.
pub fn summary(p: &Profile, one_sided: bool) -> Vec<(&'static str, Vec<Card>)> {
    let s = &p.sum;
    let is_site = matches!(p.subject, Subject::Site(_));
    let mut out = vec![("Totals", totals(s))];

    let (overs, shorts) = (Filter::kind(Kind::Overs), Filter::kind(Kind::Shorts));
    let exactly = |f: &Filter, a: Option<Cents>| {
        let size = a.map(Cents::abs);
        Filter { least: size, most: size, ..f.clone() }
    };
    let from = |n: u64| format!("from {}", count(n));
    out.push((
        "Size of an error",
        vec![
            Card::maybe("Average over", s.average_over(), "Total overs divided by over days.", overs.clone())
                .note(from(s.over_days)),
            Card::maybe("Average short", s.average_short(), "Total shorts divided by short days.", shorts.clone())
                .note(from(s.short_days)),
            Card::maybe("Largest over", s.largest_over, "The biggest single over.", exactly(&overs, s.largest_over)),
            Card::maybe(
                "Largest short",
                s.largest_short,
                "The biggest single short.",
                exactly(&shorts, s.largest_short),
            ),
        ],
    ));

    let mut patterns = vec![
        streak_card("Longest error streak", p.streaks.map(|s| s.errors), ERROR_STREAK),
        streak_card("Longest clean streak", p.streaks.map(|s| s.clean), CLEAN_STREAK),
        ratio_card(
            "Overs/shorts, days",
            s.day_ratio(),
            s,
            one_sided,
            "Over days divided by short days. 1.00 is an even split.",
        ),
        ratio_card(
            "Overs/shorts, dollars",
            s.dollar_ratio(),
            s,
            one_sided,
            "Total overs divided by total shorts. 1.00 is an even split.",
        ),
    ];
    if let Some(person) = &p.person {
        let errors = Filter::kind(Kind::Errors);
        let all = person.everyone;
        patterns.push(
            Card::new("Share of site errors", Value::Share(person.error_share()), SHARE_ERRORS, errors.clone())
                .note(format!("{} of {}", count(s.errors()), count(all.errors()))),
        );
        patterns.push(
            Card::new("Share of site dollars", Value::Share(person.dollar_share()), SHARE_DOLLARS, errors)
                .note(format!("{} of {}", s.gross(), all.gross())),
        );
    }
    let rates = rate_cards(s);
    if !rates.is_empty() {
        out.push(("Against transactions", rates));
    }
    out.push((if is_site { "Streaks and balance" } else { "Streaks, balance and shares" }, patterns));

    if is_site {
        let t = &p.takings;
        let list = if p.view.receipts.is_empty() {
            Vec::new()
        } else {
            let receipts = |c: Card| Card { behind: Some(Behind::Receipts), ..c };
            let share = t.cash_share();
            let card = share.map(|c| 1.0 - c);
            let any = Filter::default;
            vec![
                receipts(Card::money("Receipts", t.total(), "Cash plus card.", any()))
                    .note(format!("{} days", count(p.view.receipts.len() as u64))),
                receipts(Card::money("Cash", t.cash, "Cash receipts.", any()))
                    .note(format!("{} of receipts", percent(share))),
                receipts(Card::money("Card", t.card, "Card receipts.", any()))
                    .note(format!("{} of receipts", percent(card))),
                Card::new("Share of receipts", Value::Share(t.error_share()), ERROR_SHARE, Filter::kind(Kind::Errors))
                    .note(format!("{} in errors", t.errors)),
            ]
        };
        out.push(("Receipts", list));
    }
    out
}

const ERROR_STREAK: &str =
    "The most days in a row with an error. A blank cell or 0.00 ends it. Days that no file covers end it too.";
const CLEAN_STREAK: &str = "The most days in a row without an error, between the first and last record. The files cannot show days off, so those count as clean.";

fn streak_card(title: &'static str, streak: Option<Option<Streak>>, help: &'static str) -> Card {
    let short = |d: NaiveDate| d.format("%b %-d, %Y").to_string();
    match streak {
        None => Card {
            behind: None,
            ..Card::new(
                title,
                "Not shown",
                "Streaks need every day. Clear the weekday, record type, amount and comment filters to see them.",
                Filter::default(),
            )
        }
        .note("needs every day".to_owned()),
        Some(None) => Card { behind: None, ..Card::new(title, "None", help, Filter::default()) },
        Some(Some(s)) => {
            let days = if s.days() == 1 { "1 day".to_owned() } else { format!("{} days", count(s.days() as u64)) };
            Card::new(title, Value::Text(days), help, Filter::days(s.from, s.to)).note(format!("ended {}", short(s.to)))
        }
    }
}

fn ratio_card(title: &'static str, ratio: Option<f64>, s: &Summary, one_sided: bool, help: &'static str) -> Card {
    if one_sided {
        let help = "This compares overs with shorts, and the filter hides one of them.";
        return Card { behind: None, ..Card::new(title, "Not shown", help, Filter::default()) }
            .note("needs overs and shorts".to_owned());
    }
    let value = match ratio {
        _ if s.errors() < ENOUGH => Value::Few,
        None => "No shorts".into(),
        Some(_) => Value::Rate(ratio),
    };
    Card::new(title, value, help, Filter::kind(Kind::Errors)).note(format!("from {} errors", count(s.errors())))
}

/// As many cards to a row as fit, so none run off a small or scaled screen.
/// `who` and `base` say whose records a click opens.
fn cards(ui: &mut Ui, id: &str, list: Vec<Card>, who: &str, base: &Filter, trace: Trace<'_>, go: &mut Option<Go>) {
    catch::figures(id, |facts| list.iter().map(|c| c.figure(base, trace, facts)).collect());
    let per_row = ((ui.available_width() + CARD_GAP) / (CARD_WIDTH + CARD_GAP)).floor().max(1.0) as usize;
    let notes = list.iter().any(|c| !c.note.is_empty());
    egui::Grid::new(id).spacing([CARD_GAP; 2]).show(ui, |ui| {
        for row in list.chunks(per_row) {
            for c in row {
                if show_card(ui, c, notes) {
                    let title = if who.is_empty() { c.title.to_owned() } else { format!("{who}, {}", lower(c.title)) };
                    *go = match &c.behind {
                        Some(Behind::Records(_)) => Some(Go::Records(title, c.filter(base).into_iter().collect())),
                        Some(Behind::Receipts) => Some(Go::Receipts(title, vec![base.clone()])),
                        None => None,
                    };
                }
            }
            ui.end_row();
        }
    });
}

fn lower(title: &str) -> String {
    let mut chars = title.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

fn show_card(ui: &mut Ui, c: &Card, notes: bool) -> bool {
    let color = amount_color(ui, if let Value::Money(a) = c.value { a } else { Cents::ZERO });
    let value = c.value.text();
    let inner = egui::Frame::group(ui.style()).inner_margin(CARD_PADDING).show(ui, |ui| {
        // The outline adds one point on each side.
        ui.set_width(CARD_WIDTH - 2.0 * CARD_PADDING - 2.0);
        ui.style_mut().interaction.selectable_labels = false;
        ui.vertical(|ui| {
            ui.label(c.title);
            // Words are longer than numbers, so they get a smaller size.
            let size = if value.len() > 12 { 16.0 } else { 22.0 };
            let line = egui::vec2(ui.available_width(), 28.0);
            ui.allocate_ui_with_layout(line, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_size(line);
                ui.add(egui::Label::new(RichText::new(value).size(size).strong().color(color)));
            });
            if notes {
                ui.label(RichText::new(if c.note.is_empty() { " " } else { &c.note }).small());
            }
        });
    });
    if c.behind.is_none() {
        inner.response.on_hover_text(c.help);
        return false;
    }
    let r = ui.interact(inner.response.rect, ui.scope_id().with(c.title), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Show records: {}", c.title)));
    if r.hovered() || r.has_focus() {
        let stroke = egui::Stroke::new(2.0, ui.visuals().selection.bg_fill);
        ui.painter().rect_stroke(r.rect, 4.0, stroke, egui::StrokeKind::Inside);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{}\nClick to see the records.", c.help))
        .clicked()
}
