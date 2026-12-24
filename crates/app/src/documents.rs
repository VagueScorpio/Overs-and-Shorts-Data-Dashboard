//! The Documents page: attached files, what they are about, and reading tables
//! of counts out of them.

use crate::desk::{Around, Edit, FigureForm, Pick, about_text, field};
use crate::filters::menu;
use crate::look::{count, scrolled};
use crate::scans::{ScanAction, Scans, can_open, waiting};
use crate::views::Go;
use eframe::egui::{self, RichText, Ui};
use osd_engine::{About, Custom};
use osd_import::{Book, Role, TableMap, TableRead, guess_heading, is_table, profile::col_name, read_table, show};
use osd_storage::{DocumentRow, LoadPlan, PageState};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

fn size_text(bytes: i64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// The text of a file, then of its scanned pages.
fn all_text(d: &DocumentRow) -> String {
    let mut out = d.text.clone();
    for p in d.pages.iter().filter(|p| !p.text.is_empty()) {
        let checked = if p.state == PageState::Checked { "" } else { ", not checked" };
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out += &format!("[Page {}{checked}]\n{}", p.number, p.text);
    }
    out
}

/// Where the text was found, unless it is the file's own.
fn found_on(d: &DocumentRow, find: &str) -> Option<String> {
    if let Some(part) = around(&d.text, find) {
        return Some(part);
    }
    d.pages.iter().find_map(|p| {
        let checked = if p.state == PageState::Checked { "" } else { ", not checked" };
        around(&p.text, find).map(|part| format!("Page {}{checked}: {part}", p.number))
    })
}

/// The documents about exactly this, each with a way to open it.
pub fn linked(ui: &mut Ui, a: Around<'_>, about: &About) -> Option<Go> {
    let mut go = None;
    for d in a.docs.iter().filter(|d| d.links.iter().any(|(_, l)| l == about)) {
        if ui.link(&d.name).on_hover_text("Open it on the Documents page").clicked() {
            go = Some(Go::Document(d.id));
        }
    }
    if ui.add_enabled(!a.busy, egui::Button::new("Attach files here…")).clicked() {
        go = Some(Go::Attach(Some(about.clone())));
    }
    go
}

/// The part of the text around the first match, on one line.
fn around(text: &str, find: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let at = lower.find(find)?;
    // Lower case can change lengths, so count letters and not bytes.
    let letters = lower[..at].chars().count();
    let start = letters.saturating_sub(60);
    let part: String = text.chars().skip(start).take(60 + find.chars().count() + 80).collect();
    let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{}{part}…", if start > 0 { "…" } else { "" }))
}

#[derive(Default)]
pub struct DocumentsPage {
    find: String,
    /// Open at this document, then let the user scroll.
    pub focus: Option<i64>,
    text_of: Option<i64>,
    linking: Option<(i64, Pick)>,
    typing: Option<(i64, Pick, FigureForm)>,
    deleting: Option<i64>,
    pub loader: Option<Box<Loader>>,
    pub scans: Scans,
}

const READ_HELP: &str = "Windows turns the pictures into text on this PC. Handwriting and poor scans may read badly, so compare each page before you rely on it.";

/// How far the pages of a scan have come.
fn pages_text(d: &DocumentRow) -> String {
    let of = |s| d.pages.iter().filter(|p| p.state == s).count() as u64;
    if waiting(d).is_none() {
        return "This file has no text of its own. The PC can try to read its pages.".to_owned();
    }
    if d.pages.is_empty() {
        return "Every page has text of its own.".to_owned();
    }
    let said: Vec<String> = [
        (PageState::Waiting, "not read yet"),
        (PageState::Read, "read but not checked"),
        (PageState::Checked, "checked"),
    ]
    .into_iter()
    .filter(|(s, _)| of(*s) > 0)
    .map(|(s, what)| format!("{} {what}", count(of(s))))
    .collect();
    format!("Scanned pages: {}.", said.join(", "))
}

/// More text than this is slow to lay out. All of it can still be searched.
const MOST_TEXT: usize = 20_000;

impl DocumentsPage {
    /// Call once a change is saved.
    pub fn saved(&mut self) {
        self.linking = None;
        self.deleting = None;
        self.scans.saved();
        if let Some((.., form)) = &mut self.typing {
            form.saved();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        if let Some(l) = &mut self.loader {
            return l.show(ui, a);
        }
        if self.scans.is_open() {
            return self.scans.show(ui, a);
        }
        ui.add_space(8.0);
        ui.heading("Documents");
        ui.label("Attach a PDF, Word, spreadsheet, CSV, text or picture file. A copy is kept in your data, and the original is never changed.");
        ui.add_space(6.0);
        let mut go = None;
        ui.horizontal(|ui| {
            if ui.add_enabled(!a.busy, egui::Button::new("Attach files…")).clicked() {
                go = Some(Go::Attach(None));
            }
            field(ui, "Search names and text", &mut self.find, 220.0);
        });
        let unread: Vec<i64> = a.docs.iter().filter(|d| waiting(d) != Some(0)).map(|d| d.id).collect();
        if unread.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} files have pages the PC has not read yet.", count(unread.len() as u64)));
                if ui.add_enabled(!a.busy, egui::Button::new("Read them all")).on_hover_text(READ_HELP).clicked() {
                    go = Some(Go::ReadPages(unread));
                }
            });
        }
        ui.add_space(8.0);
        if a.docs.is_empty() {
            ui.weak("Nothing is attached yet. You can also drop files on this page.");
            return go;
        }
        let find = self.find.trim().to_lowercase();
        let hit =
            |d: &&DocumentRow| find.is_empty() || d.name.to_lowercase().contains(&find) || found_on(d, &find).is_some();
        // Searching long texts again for every frame would be slow.
        let id = ui.scope_id().with("found");
        // The list gets a new address whenever something in it changes.
        let key = (find.clone(), vec![a.docs.as_ptr() as i64, a.docs.len() as i64]);
        let found = ui.data(|d| d.get_temp::<((String, Vec<i64>), Vec<i64>)>(id)).filter(|(k, _)| *k == key);
        let found = found.map(|(_, f)| f).unwrap_or_else(|| {
            let f: Vec<i64> = a.docs.iter().filter(hit).map(|d| d.id).collect();
            ui.data_mut(|d| d.insert_temp(id, (key, f.clone())));
            f
        });
        if found.is_empty() {
            ui.label("No document has that in its name or text.");
        }
        scrolled(ui, "Documents", |ui| {
            for d in a.docs.iter().filter(|d| found.contains(&d.id)) {
                let r = egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.push_id(d.id, |ui| go = self.one(ui, a, d, &find).or(go.take()));
                });
                if self.focus == Some(d.id) {
                    self.focus = None;
                    r.response.scroll_to_me(Some(egui::Align::TOP));
                }
                ui.add_space(8.0);
            }
        });
        go
    }

    fn one(&mut self, ui: &mut Ui, a: Around<'_>, d: &DocumentRow, find: &str) -> Option<Go> {
        let mut go = None;
        ui.strong(&d.name);
        ui.weak(format!("{}, attached {}", size_text(d.size), d.added));
        if !d.problem.is_empty() {
            ui.label(&d.problem);
        }
        if can_open(d) {
            ui.label(pages_text(d));
        }
        if !find.is_empty()
            && let Some(part) = found_on(d, find)
        {
            ui.label(RichText::new(part).italics());
        }
        for (link, about) in &d.links {
            ui.horizontal_wrapped(|ui| {
                let name = about.person.and_then(|p| a.choices.person(p));
                ui.label(format!("About: {}", about_text(about, name)));
                if ui.add_enabled(!a.busy, egui::Button::new("Remove link").small()).clicked() {
                    go = Some(Go::Edit(vec![Edit::Unlink(*link)]));
                }
            });
        }
        for (load, when, n) in &d.loads {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Figures read from it on {when}: {}.", count(n.unsigned_abs())));
                let r = ui.add_enabled(!a.busy, egui::Button::new("Take them back").small());
                if r.on_hover_text("Figures they covered come back.").clicked() {
                    go = Some(Go::UndoLoad(*load));
                }
            });
        }
        if d.typed > 0 {
            ui.label(format!("Typed figures that name it as their source: {}.", count(d.typed.unsigned_abs())));
        }
        ui.horizontal_wrapped(|ui| {
            if can_open(d) {
                if waiting(d) != Some(0)
                    && ui.add_enabled(!a.busy, egui::Button::new("Read the pages")).on_hover_text(READ_HELP).clicked()
                {
                    go = Some(Go::ReadPages(vec![d.id]));
                }
                let next = d.pages.iter().find(|p| p.state != PageState::Checked).or(d.pages.first());
                let label = if d.pages.iter().any(|p| p.state == PageState::Read) {
                    "Check the pages…"
                } else {
                    "Open the pages…"
                };
                let r = ui.add_enabled(!a.busy, egui::Button::new(label));
                if r.on_hover_text("See each page beside its text, and take figures from it.").clicked() {
                    go = Some(Go::Scan(ScanAction::Open(d.id, next.map_or(1, |p| p.number))));
                }
            }
            if !d.text.is_empty() || d.pages.iter().any(|p| !p.text.is_empty()) {
                let open = self.text_of == Some(d.id);
                if ui.button(if open { "Hide the text" } else { "Show the text" }).clicked() {
                    self.text_of = (!open).then_some(d.id);
                }
            }
            if ui.button("Link it to…").on_hover_text("Say which attendant, site or day it is about.").clicked() {
                self.linking = Some((d.id, Pick::default()));
            }
            if is_table(&d.name) && ui.add_enabled(!a.busy, egui::Button::new("Read figures from it…")).clicked() {
                go = Some(Go::OpenTable(d.id));
            }
            if ui.button("Type in figures from it…").clicked() {
                let form = FigureForm::from_document(d.id);
                self.typing = Some((d.id, Pick::default(), form));
            }
            if ui.add_enabled(!a.busy, egui::Button::new("Save a copy…")).clicked() {
                go = Some(Go::SaveCopy(d.id));
            }
            if self.deleting != Some(d.id) && ui.button("Delete").clicked() {
                self.deleting = Some(d.id);
            }
        });
        if self.deleting == Some(d.id) {
            ui.horizontal_wrapped(|ui| {
                ui.label("Delete the copy kept here? Figures read from it go too. Typed figures stay.");
                if ui.add_enabled(!a.busy, egui::Button::new("Yes, delete it")).clicked() {
                    go = Some(Go::DeleteDocument(d.id));
                }
                if ui.button("Keep it").clicked() {
                    self.deleting = None;
                }
            });
        }
        if let Some((_, pick)) = self.linking.as_mut().filter(|(id, _)| *id == d.id) {
            pick.show(ui, a.choices, "anyone", "anywhere");
            let about = pick.about().filter(|p| *p != About::default() && !a.busy);
            let mut close = false;
            ui.horizontal(|ui| {
                if ui.add_enabled(about.is_some(), egui::Button::new("Add this link")).clicked() {
                    go = about.map(|p| Go::Edit(vec![Edit::Link(d.id, p)]));
                }
                close = ui.button("Cancel").clicked();
            });
            if close {
                self.linking = None;
            }
        }
        let mut done = false;
        if let Some((_, pick, form)) = self.typing.as_mut().filter(|(id, ..)| *id == d.id) {
            ui.separator();
            ui.label(
                "Say who and when the figures are for, then type them in. The app does not guess them from the text.",
            );
            pick.show(ui, a.choices, "the whole site", "no site");
            match pick.about() {
                Some(about) if about != About::default() => {
                    go = form.show(ui, a, &about).or(go.take());
                }
                _ => {
                    ui.weak("Choose who or where, and when.");
                }
            }
            done = ui.button("Done").clicked();
        }
        if done {
            self.typing = None;
        }
        if self.text_of == Some(d.id) {
            let all = all_text(d);
            let shown: String = all.chars().take(MOST_TEXT).collect();
            egui::ScrollArea::vertical().id_salt("text").max_height(260.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(&shown);
                if shown.len() < all.len() {
                    ui.weak("The rest is not shown here, but a search looks through all of it.");
                }
            });
        }
        go
    }
}

pub enum LoaderAction {
    Close,
    Check,
    Load,
}

/// What reading the table would do.
pub struct Checked {
    pub read: Arc<TableRead>,
    pub plan: LoadPlan,
}

/// Turns a table in an attached file into counts and answers.
pub struct Loader {
    pub document: i64,
    name: String,
    pub book: Arc<Book>,
    pub tab: usize,
    pub map: TableMap,
    /// What was chosen for headings before, by their text in lower case.
    known: BTreeMap<String, Role>,
    /// What each choice is called, in lower case.
    named: BTreeMap<String, Role>,
    pub checked: Option<Checked>,
    pub add_unknown: bool,
    /// For a scanned page, which part of it each cell is.
    pub regions: HashMap<String, String>,
}

const STANDARD: [Role; 5] = [Role::Date, Role::Site, Role::Attendant, Role::Transactions, Role::Dollars];
const FIRST_ROWS: usize = 12;
const MOST_COLS: u16 = 60;
const MOST_LISTED: usize = 200;

impl Loader {
    pub fn new(document: i64, name: String, book: Book, known: BTreeMap<String, Role>, fields: &[Custom]) -> Loader {
        let tab = book.tabs.iter().position(|t| !t.hidden && !t.cells.is_empty()).unwrap_or(0);
        let mut l = Loader {
            document,
            name,
            book: Arc::new(book),
            tab,
            map: TableMap::default(),
            known,
            named: names(fields),
            checked: None,
            add_unknown: false,
            regions: HashMap::new(),
        };
        l.start();
        l
    }

    pub fn with_regions(mut self, regions: HashMap<String, String>) -> Loader {
        self.regions = regions;
        self
    }

    /// Finds the headings on this tab, and what they meant last time.
    fn start(&mut self) {
        let heading = self.book.tabs.get(self.tab).map_or(0, guess_heading);
        self.map = TableMap { heading, roles: BTreeMap::new(), site: self.map.site.take() };
        self.use_known();
    }

    fn use_known(&mut self) {
        self.checked = None;
        self.map.roles.clear();
        for col in 0..self.cols() {
            let role = self.known.get(&self.heading(col).to_lowercase()).copied();
            if let Some(role) = role.filter(|r| !self.map.roles.values().any(|used| used == r)) {
                self.map.roles.insert(col, role);
            }
        }
        // A heading that is exactly the name of a choice needs no asking. If two
        // columns have the same heading, which one is meant is not clear.
        let headings: Vec<_> = (0..self.cols()).map(|c| self.heading(c).to_lowercase()).collect();
        for (col, heading) in headings.iter().enumerate() {
            let Some(role) = self.named.get(heading).copied() else { continue };
            let once = headings.iter().filter(|h| *h == heading).count() == 1;
            let col = col as u16;
            if once && !self.map.roles.contains_key(&col) && !self.map.roles.values().any(|used| *used == role) {
                self.map.roles.insert(col, role);
            }
        }
    }

    fn cols(&self) -> u16 {
        self.book.tabs.get(self.tab).map_or(0, |t| t.cols.min(MOST_COLS))
    }

    fn heading(&self, col: u16) -> String {
        let cell = self.book.tabs.get(self.tab).and_then(|t| t.cell(self.map.heading, col));
        cell.and_then(show).map(|t| t.trim().to_owned()).unwrap_or_default()
    }

    /// What to remember for next time.
    pub fn known(&self) -> BTreeMap<String, Role> {
        let mut known = self.known.clone();
        for (col, role) in &self.map.roles {
            let heading = self.heading(*col).to_lowercase();
            if !heading.is_empty() {
                known.retain(|_, r| r != role);
                known.insert(heading, *role);
            }
        }
        known
    }

    pub fn read(&self, fields: &[Custom]) -> TableRead {
        self.book.tabs.get(self.tab).map(|t| read_table(t, &self.map, fields)).unwrap_or_default()
    }

    fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        let mut go = None;
        let back = if self.regions.is_empty() { "◄ Back to documents" } else { "◄ Back to the page" };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!a.busy, egui::Button::new(back)).clicked() {
                go = Some(Go::Loader(LoaderAction::Close));
            }
            ui.heading("Read figures from a table");
        });
        ui.label(&self.name);
        scrolled(ui, "Loader", |ui| {
            let fields = &a.books.extras.customs;
            self.choose(ui, a, fields);
            ui.add_space(8.0);
            let missing = self.map.problems(fields);
            for m in &missing {
                ui.label(m);
            }
            let can = missing.is_empty() && !a.busy;
            if ui.add_enabled(can, egui::Button::new("Check the table")).clicked() {
                go = Some(Go::Loader(LoaderAction::Check));
            }
            if self.checked.is_some() && self.result(ui, a) {
                go = Some(Go::Loader(LoaderAction::Load));
            }
            ui.add_space(12.0);
        });
        go
    }

    fn choose(&mut self, ui: &mut Ui, a: Around<'_>, fields: &[Custom]) {
        let book = Arc::clone(&self.book);
        ui.horizontal_wrapped(|ui| {
            if book.tabs.len() > 1 {
                let before = self.tab;
                menu(ui, &format!("Tab: {}", book.tabs[self.tab].name), |ui| {
                    for (i, t) in book.tabs.iter().enumerate() {
                        ui.radio_value(&mut self.tab, i, &t.name);
                    }
                });
                if self.tab != before {
                    self.start();
                }
            }
            let mut row = self.map.heading + 1;
            let label = ui.label("Headings are in row");
            let last = book.tabs.get(self.tab).map_or(1, |t| t.rows.max(1));
            if ui.add(egui::DragValue::new(&mut row).range(1..=last).speed(0.1)).labelled_by(label.id).changed() {
                self.map.heading = row - 1;
                self.use_known();
            }
            if !self.map.roles.values().any(|r| *r == Role::Site) {
                let before = self.map.site.clone();
                let now = before.clone().unwrap_or_else(|| "choose one".to_owned());
                menu(ui, &format!("The whole table is for: {now}"), |ui| {
                    ui.radio_value(&mut self.map.site, None, "A column has the site");
                    for s in &a.choices.sites {
                        ui.radio_value(&mut self.map.site, Some(s.clone()), s);
                    }
                });
                if self.map.site != before {
                    self.checked = None;
                }
            }
        });
        ui.label("Use the menu above each column to say what it holds. Leave the others alone.");
        ui.label("Columns with a heading the app knows are filled in for you. Check them.");
        let Some(tab) = book.tabs.get(self.tab).filter(|t| !t.cells.is_empty()) else {
            ui.label("This tab is empty.");
            return;
        };
        egui::ScrollArea::horizontal().id_salt("preview").show(ui, |ui| {
            egui::Grid::new("preview").striped(true).spacing([18.0, 5.0]).show(ui, |ui| {
                for col in 0..self.cols() {
                    let now = self.map.roles.get(&col).copied();
                    let name = now.map_or("not used".to_owned(), |r| role_name(r, fields));
                    menu(ui, &format!("{}: {name}", col_name(col)), |ui| {
                        let mut pick = now;
                        ui.radio_value(&mut pick, None, "Not used");
                        let own = fields.iter().map(|f| Role::Field(f.id));
                        for r in STANDARD.into_iter().chain(own) {
                            ui.radio_value(&mut pick, Some(r), role_name(r, fields));
                        }
                        if pick != now {
                            self.checked = None;
                            self.map.roles.remove(&col);
                            if let Some(r) = pick {
                                // A role moves here from any other column.
                                self.map.roles.retain(|_, used| *used != r);
                                self.map.roles.insert(col, r);
                            }
                        }
                    });
                }
                ui.end_row();
                let rows = (self.map.heading..tab.rows).take(FIRST_ROWS);
                for row in rows {
                    for col in 0..self.cols() {
                        let mut text = tab.cell(row, col).and_then(show).unwrap_or_default();
                        if text.chars().count() > 40 {
                            text = text.chars().take(39).chain(['…']).collect();
                        }
                        if row == self.map.heading {
                            ui.strong(text)
                        } else {
                            ui.label(text)
                        };
                    }
                    ui.end_row();
                }
            });
        });
        let below = (tab.rows - self.map.heading).saturating_sub(FIRST_ROWS as u32);
        if below > 0 {
            ui.weak(format!("And {} more rows.", count(below.into())));
        }
        if tab.cols > MOST_COLS {
            ui.weak(format!("Only the first {MOST_COLS} columns are shown."));
        }
    }

    /// Returns true if the user wants it loaded.
    fn result(&mut self, ui: &mut Ui, a: Around<'_>) -> bool {
        let Some(c) = &self.checked else { return false };
        let n = |n: usize| count(n as u64);
        ui.add_space(8.0);
        ui.separator();
        let p = &c.plan;
        ui.strong(format!("{} new, {} changed, {} the same", n(p.new), n(p.changed.len()), n(p.same)));
        if !p.changed.is_empty() {
            ui.label("These would replace what is here. Taking the table back brings the old figures back.");
            for (what, old, new) in p.changed.iter().take(MOST_LISTED) {
                ui.label(format!("{what}: {old} becomes {new}"));
            }
            more(ui, p.changed.len());
        }
        if !p.unknown.is_empty() {
            ui.add_space(6.0);
            ui.strong(format!("Names that are not in your data: {}", n(p.unknown.len())));
            for (site, who) in p.unknown.iter().take(MOST_LISTED) {
                ui.label(who.as_ref().map_or(site.clone(), |w| format!("{w}, {site}")));
            }
            more(ui, p.unknown.len());
            ui.checkbox(&mut self.add_unknown, "Add these as new names");
            if !self.add_unknown {
                ui.label(format!("Check the spelling first. Figures left out without that: {}.", n(p.skipped)));
            }
        }
        if !c.read.problems.is_empty() {
            ui.add_space(6.0);
            ui.strong(format!("Cells left out: {}", n(c.read.problems.len())));
            for (at, why) in c.read.problems.iter().take(MOST_LISTED) {
                ui.label(format!("{at}: {why}"));
            }
            more(ui, c.read.problems.len());
        }
        ui.add_space(6.0);
        let total = p.new + p.changed.len() + p.same + if self.add_unknown { p.skipped } else { 0 };
        if total == 0 {
            ui.label("There is nothing to save.");
            return false;
        }
        ui.add_enabled(
            !a.busy,
            egui::Button::new(format!("Save {} {}", n(total), if total == 1 { "figure" } else { "figures" })),
        )
        .clicked()
    }
}

fn more(ui: &mut Ui, total: usize) {
    if total > MOST_LISTED {
        ui.weak(format!("And {} more.", count((total - MOST_LISTED) as u64)));
    }
}

/// The standard choices and the own fields by name. A name with two meanings is
/// left out.
fn names(fields: &[Custom]) -> BTreeMap<String, Role> {
    let mut out = BTreeMap::new();
    let mut twice = Vec::new();
    let own = fields.iter().map(|f| Role::Field(f.id));
    for r in STANDARD.into_iter().chain(own) {
        let name = role_name(r, fields).trim().to_lowercase();
        if out.insert(name.clone(), r).is_some() {
            twice.push(name);
        }
    }
    out.retain(|name, _| !twice.contains(name));
    out
}

fn role_name(r: Role, fields: &[Custom]) -> String {
    match r {
        Role::Date => "Date".to_owned(),
        Role::Site => "Site".to_owned(),
        Role::Attendant => "Attendant".to_owned(),
        Role::Transactions => "Transactions".to_owned(),
        Role::Dollars => "Dollar volume".to_owned(),
        Role::Field(id) => fields.iter().find(|f| f.id == id).map_or("a deleted field".to_owned(), |f| f.name.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_with_a_known_name_are_filled_in() {
        let field = Custom {
            id: 7,
            name: "Lanes".to_owned(),
            kind: osd_engine::FieldKind::Number,
            scope: osd_engine::Scope::Record,
        };
        let load = |headings: &[&str], known: BTreeMap<String, Role>| {
            let rows = [headings.iter().map(|h| h.to_string()).collect(), vec!["1".to_owned(); headings.len()]];
            let book = Book::from_rows("t.csv", "t", &rows).unwrap();
            Loader::new(1, "t.csv".to_owned(), book, known, std::slice::from_ref(&field)).map.roles
        };
        let all =
            load(&["Date", " SITE ", "Attendant", "transactions", "Dollar volume", "Lanes", "Other"], BTreeMap::new());
        let want = [Role::Date, Role::Site, Role::Attendant, Role::Transactions, Role::Dollars, Role::Field(7)];
        assert_eq!(all, (0u16..).zip(want).collect());
        // Close is not enough, and two alike are left to the user.
        assert!(load(&["Dates", "Transactions", "Transactions"], BTreeMap::new()).is_empty());
        // What was chosen before comes first.
        let known = BTreeMap::from([("handled".to_owned(), Role::Transactions)]);
        assert_eq!(load(&["Transactions", "Handled"], known), BTreeMap::from([(1, Role::Transactions)]));
    }

    #[test]
    fn a_match_is_shown_with_what_surrounds_it() {
        let text = format!("{}İ the DRAWER was late {}", "x ".repeat(80), "y ".repeat(80));
        let part = around(&text, "drawer").unwrap();
        assert!(part.starts_with('…') && part.contains("the DRAWER was late") && part.len() < 200, "{part}");
        assert_eq!(around("Drawer", "drawer").unwrap(), "Drawer…");
        assert_eq!(around("abc", "z"), None);
    }
}
