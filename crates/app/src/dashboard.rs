use crate::catch::{self, Seen};
use crate::documents::{Checked as TableChecked, Loader};
use crate::export::{self, Export};
use crate::folder;
use crate::importing::{Ask, ReadFiles, remove_sample};
use crate::job::Job;
use crate::lens;
use crate::locks::{Fresh, LOCK_AFTER, LockScreen, SettingsPage};
use crate::look::{scrolled, set_look};
use crate::pages::{ImportsPage, PeoplePage};
use crate::saved::Action;
use crate::scans::Opened;
use crate::views::{Go, Views};
use crate::wizard::{Checked, Wizard};
use eframe::egui::{self, RichText, Theme, Ui};
use osd_engine::Books;
use osd_engine::synthetic::{Plan, SyntheticError, generate};
use osd_export::Report;
use osd_storage::{
    Backup, BatchKind, Changes, DataKey, Db, DocumentRow, FILE_NAME, Import, ImportRow, PersonRow, State, StorageError,
    Store, look, settle, today,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NOT_LOADED: &str = "Cancelled. Nothing was loaded.";
// Names of settings kept in the database.
const THEME: &str = "theme";
const COLUMNS: &str = "hidden_columns";
const RULES: &str = "flag_rules";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Attendants,
    Sites,
    Lens(lens::Page),
    Compare,
    Pivot,
    Flags,
    Reports,
    Table,
    Notes,
    Counts,
    Documents,
    Fields,
    Imports,
    People,
    Settings,
}

const PAGES: [(Page, &str); 19] = [
    (Page::Home, "Home"),
    (Page::Attendants, "Attendants"),
    (Page::Sites, "Sites"),
    (Page::Lens(lens::Page::Trends), "Trends"),
    (Page::Lens(lens::Page::Calendar), "Calendar"),
    (Page::Lens(lens::Page::Patterns), "Patterns"),
    (Page::Lens(lens::Page::Distribution), "Distribution"),
    (Page::Compare, "Compare"),
    (Page::Pivot, "Pivot builder"),
    (Page::Flags, "Flags"),
    (Page::Reports, "Reports"),
    (Page::Table, "Data table"),
    (Page::Notes, "Notes"),
    (Page::Counts, "Transactions"),
    (Page::Documents, "Documents"),
    (Page::Fields, "Own fields"),
    (Page::Imports, "Imports"),
    (Page::People, "Names"),
    (Page::Settings, "Settings"),
];

impl Page {
    pub fn name(self) -> &'static str {
        PAGES.iter().find(|(p, _)| *p == self).map_or("", |(_, name)| name)
    }

    /// The filters above work on it.
    fn is_view(self) -> bool {
        !matches!(self, Page::Imports | Page::People | Page::Documents | Page::Fields | Page::Settings)
    }
}

/// What a finished job hands back.
pub(crate) enum Done {
    /// The database changed, or nothing needs saying.
    Changed,
    Cancelled(&'static str),
    Read(Box<ReadFiles>),
    Checked(Checked),
    Compared(Changes),
    Imported,
    /// The database changed, and this says how.
    Said(String),
    Table(Box<Loader>),
    Planned(TableChecked),
    /// Figures from a table are saved.
    Loaded,
    Page(Box<Opened>),
    /// New keys, to show the recovery key.
    Fresh(Box<Fresh>),
    KeysChanged(&'static str),
    /// Files were saved, or not, and this says so. The database is as it was.
    Saved(String),
    /// A backup the user may want to restore.
    Found(Box<Backup>),
    /// It can be opened, with this key if it is locked.
    CanRestore(Option<DataKey>),
    /// The password was right, so encryption can be turned off.
    TurnOff(DataKey),
    /// The database was opened again, and this says why.
    Opened(Box<Session>, String),
}

pub(crate) enum Stage {
    /// The app cannot work in this folder, and says why.
    Blocked {
        title: &'static str,
        text: String,
    },
    Locked(Box<LockScreen>),
    /// The database is being encrypted or decrypted, so nothing has it open.
    Working,
    Ready(Box<Session>),
}

pub(crate) struct Session {
    pub(crate) dir: PathBuf,
    pub(crate) db: Db,
    pub(crate) store: Store,
    pub(crate) books: Books,
    pub(crate) has_sample: bool,
    imports: Vec<ImportRow>,
    people: Vec<PersonRow>,
    /// Saved views, as (name, JSON).
    pub(crate) saved: Vec<(String, String)>,
    pub(crate) documents: Arc<Vec<DocumentRow>>,
    in_onedrive: bool,
}

impl Session {
    pub(crate) fn open(dir: &Path, db: Db) -> Result<Session, StorageError> {
        let store = db.open()?;
        settle(dir, &db, &store)?;
        let mut s = Session {
            dir: dir.to_owned(),
            db,
            store,
            books: Books::default(),
            has_sample: false,
            imports: Vec::new(),
            people: Vec::new(),
            saved: Vec::new(),
            documents: Arc::default(),
            in_onedrive: folder::is_in_onedrive(dir),
        };
        s.reload()?;
        Ok(s)
    }

    pub(crate) fn reload(&mut self) -> Result<(), StorageError> {
        self.books = self.store.books()?;
        self.imports = self.store.imports()?;
        self.people = self.store.people()?;
        self.saved = self.store.saved_views()?;
        self.documents = Arc::new(self.store.documents()?);
        self.has_sample = self.imports.iter().any(|i| i.kind == BatchKind::Sample);
        Ok(())
    }

    /// Reads again only what the user added.
    pub(crate) fn reload_extras(&mut self) -> Result<(), StorageError> {
        self.documents = Arc::new(self.store.documents()?);
        self.books.set_extras(self.store.extras()?);
        Ok(())
    }
}

pub struct Dashboard {
    // Declared first so a running job stops before the database closes.
    pub(crate) job: Option<Job<Done>>,
    pub(crate) stage: Stage,
    pub(crate) page: Page,
    pub(crate) problem: Option<String>,
    pub(crate) ask: Option<Ask>,
    /// What to save once the user has said where.
    pub(crate) pending: Option<Export>,
    /// What the page on screen has to export.
    seen: Seen,
    pub(crate) wizard: Option<Box<Wizard>>,
    imports: ImportsPage,
    people: PeoplePage,
    pub(crate) views: Views,
    /// Where the records on the data table were opened from.
    came_from: Option<Page>,
    /// Settings not saved yet, because a job is using the database.
    unsaved: BTreeMap<&'static str, String>,
    sample_plan: Plan,
    /// Stands in for the languages Windows can read. Only tests set it.
    pub(crate) languages: Option<Vec<osd_scan::Language>>,
    /// Held open so a second copy of the app cannot use the same folder.
    claim: Option<File>,
    folder: Option<PathBuf>,
    pub(crate) settings: SettingsPage,
    pub(crate) lock_minutes: u64,
    /// When the window was last used.
    pub(crate) active: Instant,
    /// Where the mouse was when it last counted as use.
    pub(crate) pointer: Option<egui::Pos2>,
    pub(crate) lock_asked: bool,
    /// A shorter wait before locking. Only tests set it.
    pub(crate) lock_test: Option<Duration>,
}

impl Dashboard {
    pub fn start(dir: PathBuf, ctx: &egui::Context) -> Dashboard {
        set_look(ctx);
        let mut d = Dashboard {
            job: None,
            stage: Stage::Blocked { title: "", text: String::new() },
            page: Page::Home,
            problem: None,
            ask: None,
            pending: None,
            seen: Seen::default(),
            wizard: None,
            imports: ImportsPage::default(),
            people: PeoplePage::default(),
            views: Views::default(),
            came_from: None,
            unsaved: BTreeMap::new(),
            sample_plan: Plan::FULL,
            languages: None,
            claim: None,
            folder: None,
            settings: SettingsPage::default(),
            lock_minutes: 0,
            active: Instant::now(),
            pointer: None,
            lock_asked: false,
            lock_test: None,
        };
        d.use_folder(dir, ctx);
        d
    }

    /// Less sample data, for tests.
    pub fn with_sample_plan(mut self, plan: Plan) -> Dashboard {
        self.sample_plan = plan;
        self
    }

    /// A short wait before locking, for tests.
    pub fn with_lock_after(mut self, wait: Duration) -> Dashboard {
        self.lock_test = Some(wait);
        self
    }

    /// What is waiting for the user to say where to save it.
    pub fn waiting(&self) -> Option<&Report> {
        self.pending.as_ref().map(|e| &e.report)
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some() || self.views.documents.scans.is_working()
    }

    /// Saves a small choice as soon as nothing else is using the database.
    pub(crate) fn remember(&mut self, name: &'static str, value: String) {
        self.unsaved.insert(name, value);
    }

    pub(crate) fn use_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        // Let go of the last folder first, so the same one can be chosen again.
        self.stage = Stage::Working;
        self.forget(ctx);
        self.claim = None;
        self.folder = Some(dir.clone());
        (self.stage, self.claim) = open_folder(&dir);
        self.begin(ctx);
    }

    /// Shows what is in the database that was just opened.
    fn begin(&mut self, ctx: &egui::Context) {
        let mut wait = None;
        if let Stage::Ready(s) = &self.stage {
            match s.store.setting(THEME) {
                Ok(Some(t)) if t == "dark" => ctx.set_theme(Theme::Dark),
                Ok(Some(t)) if t == "light" => ctx.set_theme(Theme::Light),
                _ => {}
            }
            if let Ok(Some(hidden)) = s.store.setting(COLUMNS) {
                self.views.load_columns(&hidden);
            }
            wait = s.store.setting(LOCK_AFTER).ok().flatten();
            // Rules that cannot be read fall back to the standard ones.
            let rules = s.store.setting(RULES).ok().flatten();
            self.views.flags.rules = rules.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
            self.views.docs = Arc::clone(&s.documents);
            self.views.spellings = spellings(&s.people);
            self.views.new_books(&s.books, &s.saved);
        }
        self.read_wait(wait);
    }

    pub(crate) fn clear_pages(&mut self) {
        self.imports = ImportsPage::default();
        self.people = PeoplePage::default();
        self.came_from = None;
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.tick(ui.ctx());
        self.note_use(ui.ctx());
        self.finish_job(ui.ctx());
        self.save_settings();
        self.take_dropped(ui.ctx());
        match &self.stage {
            Stage::Ready(_) => self.show_ready(ui),
            Stage::Locked(_) => self.show_locked(ui),
            Stage::Working => self.show_working(ui),
            Stage::Blocked { title, text } => {
                let (title, text) = (*title, text.clone());
                self.show_blocked(ui, title, &text);
            }
        }
    }

    /// Stops any running job, then saves what is still waiting.
    pub fn close(&mut self) {
        self.job = None;
        self.keep_draft();
        self.save_settings();
    }

    fn show_blocked(&mut self, ui: &mut Ui, title: &str, text: &str) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(620.0);
                ui.heading(title);
                ui.add_space(12.0);
                ui.label(text);
                ui.add_space(16.0);
                if ui.button("Choose a folder…").clicked() {
                    self.ask = Some(Ask::Folder);
                }
                ui.add_space(12.0);
                ui.weak("Avoid folders that copy themselves to the cloud, such as OneDrive.");
            });
        });
    }

    fn show_ready(&mut self, ui: &mut Ui) {
        let side = egui::Panel::left("views").resizable(false).exact_size(190.0);
        let (mut picked, mut files) = (None, Vec::new());
        if let Some(action) = side.show(ui, |ui| self.show_sidebar(ui, &mut picked)).inner {
            self.run_shelf(action);
            ui.ctx().request_repaint();
        }
        self.show_messages(ui);
        if self.page.is_view()
            && let Stage::Ready(s) = &self.stage
            && !s.books.records.is_empty()
        {
            egui::Panel::top("filters").resizable(false).show(ui, |ui| self.views.show_bar(ui, &s.books));
        }
        let busy = self.job.is_some();
        self.views.busy = busy;
        let (mut go, mut remove) = (None, false);
        let ctx = ui.ctx().clone();
        let page = self.page;
        if let Stage::Ready(s) = &self.stage {
            let facts = picked.map(|_| self.views.facts(page, &s.books));
            files = facts.as_ref().filter(|_| page.is_view()).map(|f| f.files.clone()).unwrap_or_default();
            catch::begin(self.views.title(page), facts);
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if self.page == Page::Settings {
                return self.show_settings(ui);
            }
            let Stage::Ready(s) = &self.stage else { return };
            match self.page {
                Page::Imports => {
                    if let Some(w) = &mut self.wizard {
                        if let Some(action) = w.show(ui, busy) {
                            self.run_wizard(action, &ctx);
                        }
                    } else if let Some(action) = self.imports.show(ui, &s.imports, busy) {
                        self.run_imports(&action, &ctx);
                    }
                }
                Page::Documents => go = self.views.show_documents(ui, &s.books),
                Page::Fields => go = self.views.show_fields(ui, &s.books),
                Page::People => {
                    if let Some(action) = self.people.show(ui, &s.people, busy) {
                        self.run_people(&action);
                    }
                }
                Page::Settings => {}
                _ if s.books.records.is_empty() => self.show_empty(ui),
                Page::Notes => go = self.views.show_notes(ui, &s.books),
                Page::Counts => go = self.views.show_counts(ui, &s.books),
                Page::Home => {
                    scrolled(ui, "Home", |ui| {
                        go = self.views.show_home(ui, &s.books);
                        remove = show_storage(ui, s, busy);
                    });
                }
                Page::Attendants => go = self.views.show_people(ui, &s.books),
                Page::Sites => go = self.views.show_sites(ui, &s.books),
                Page::Lens(page) => go = self.views.show_lens(ui, &s.books, page, page.name()),
                Page::Compare => go = self.views.show_compare(ui, &s.books),
                Page::Pivot => go = self.views.show_pivot(ui, &s.books),
                Page::Flags => {
                    let (to, changed) = self.views.show_flags(ui, &s.books);
                    go = to;
                    if changed && let Ok(json) = serde_json::to_string(&self.views.flags.rules) {
                        self.unsaved.insert(RULES, json);
                    }
                }
                Page::Reports => go = self.views.show_reports(ui, &s.books),
                Page::Table => {
                    let back = self.came_from.map(|p| match p {
                        Page::Attendants => "the attendant",
                        Page::Sites => "the site",
                        Page::Pivot => "the pivot builder",
                        page => page.name(),
                    });
                    let (to, hidden) = self.views.show_table(ui, &s.books, back);
                    go = to;
                    if let Some(hidden) = hidden {
                        self.unsaved.insert(COLUMNS, hidden);
                    }
                }
            }
        });
        let (parts, seen) = catch::end();
        self.seen = seen;
        if let Some(kind) = picked {
            let mut about = if page.is_view() { self.views.about() } else { Vec::new() };
            about.retain(|t| !t.is_empty());
            let title = self.views.title(page);
            let sources = std::mem::take(&mut files);
            self.offer(Export { kind, report: Report { title, about, parts, sources, ..Report::default() } });
        }
        if remove {
            self.remove_sample(&ctx);
        }
        if let Some(go) = go {
            self.follow(go, &ctx);
            ui.ctx().request_repaint();
        }
    }

    /// Asks where to save it.
    pub(crate) fn offer(&mut self, mut e: Export) {
        e.report.about.push(format!("Saved from the Overs and Shorts Data Dashboard on {}.", today()));
        self.problem = None;
        self.pending = Some(e);
        self.ask = Some(Ask::Export);
    }

    fn show_sidebar(&mut self, ui: &mut Ui, picked: &mut Option<export::Kind>) -> Option<Action> {
        let footer = egui::Panel::bottom("version").resizable(false).show_separator_line(false);
        footer.frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(6.0);
            let dark = ui.visuals().dark_mode;
            let (name, next) = if dark { ("Use light theme", Theme::Light) } else { ("Use dark theme", Theme::Dark) };
            if ui.button(name).clicked() {
                ui.ctx().set_theme(next);
                let name = if next == Theme::Dark { "dark" } else { "light" };
                self.unsaved.insert(THEME, name.to_owned());
            }
            if matches!(&self.stage, Stage::Ready(s) if s.db.is_encrypted()) && ui.button("Lock now").clicked() {
                self.lock_asked = true;
                ui.ctx().request_repaint();
            }
            let version = env!("CARGO_PKG_VERSION");
            ui.weak(format!("Version {}", version.strip_suffix(".0").unwrap_or(version)));
            ui.add_space(4.0);
        });
        ui.add_space(12.0);
        ui.label(RichText::new("Overs and Shorts").strong().size(17.0));
        ui.add_space(8.0);
        let mut action = None;
        if matches!(&self.stage, Stage::Ready(s) if !s.books.records.is_empty()) {
            action = self.views.shelf.show(ui, self.job.is_some());
            *picked = export::show_menu(ui, self.seen, self.page, self.job.is_some());
            ui.add_space(4.0);
        }
        scrolled(ui, "sidebar", |ui| {
            for (page, name) in PAGES {
                if ui.selectable_label(self.page == page, name).clicked() {
                    if self.page != page {
                        self.problem = None;
                    }
                    self.page = page;
                    self.came_from = None;
                    if let Stage::Ready(s) = &self.stage {
                        self.views.leave(&s.books);
                    }
                }
            }
        });
        action
    }

    fn follow(&mut self, go: Go, ctx: &egui::Context) {
        let go = match go {
            Go::Export(e) => return self.offer(*e),
            Go::Edit(edits) => return self.run_edits(edits),
            Go::Attach(about) => {
                self.ask = Some(Ask::Documents(about));
                return;
            }
            Go::Document(id) => {
                self.page = Page::Documents;
                self.views.documents.focus = Some(id);
                return;
            }
            Go::DeleteDocument(id) => return self.delete_document(id, ctx),
            Go::UndoLoad(id) => return self.undo_load(id, ctx),
            Go::SaveCopy(id) => return self.save_copy(id),
            Go::OpenTable(id) => return self.open_table(id, ctx),
            Go::Loader(action) => return self.run_loader(action, ctx),
            Go::ReadPages(ids) => return self.read_pages(&ids, ctx),
            Go::Scan(action) => return self.run_scan(action, ctx),
            go => go,
        };
        let Stage::Ready(s) = &self.stage else { return };
        match go {
            Go::Records(..) | Go::Receipts(..) => {
                self.came_from = Some(self.page);
                self.page = Page::Table;
            }
            Go::Back => self.page = self.came_from.take().unwrap_or(Page::Home),
            Go::Flags => self.page = Page::Flags,
            _ => {}
        }
        self.views.go(go, &s.books);
    }

    fn run_shelf(&mut self, action: Action) {
        let Stage::Ready(s) = &mut self.stage else { return };
        self.problem = None;
        let done = match action {
            Action::Open(i) => {
                let Some(Ok((saved, missing))) = self.views.shelf.list.get(i).map(|n| n.view.clone()) else { return };
                if missing > 0 {
                    self.problem = Some(format!(
                        "{missing} of the attendants or sites this view was saved with are not in the data now, so they are left out."
                    ));
                }
                (self.page, self.came_from) = (saved.page, saved.came_from);
                self.views.restore(saved, &s.books);
                return;
            }
            Action::Save(name) => {
                let saved = self.views.snapshot(&s.books, self.page, self.came_from);
                match serde_json::to_string(&saved) {
                    Ok(json) => s.store.save_view(&name, &json).map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                }
            }
            Action::Delete(name) => s.store.delete_view(&name).map_err(|e| e.to_string()),
        };
        match done.and_then(|()| s.store.saved_views().map_err(|e| e.to_string())) {
            Ok(list) => s.saved = list,
            Err(e) => self.problem = Some(format!("Your saved views did not change. {e}")),
        }
        self.views.new_saved(&s.books, &s.saved);
    }

    fn show_messages(&mut self, ui: &mut Ui) {
        if let Some(notice) = self.lock_notice() {
            egui::Panel::top("lock notice").show(ui, |ui| {
                ui.add_space(6.0);
                ui.strong(notice);
                ui.add_space(6.0);
            });
        }
        if self.wizard.is_some() && self.page != Page::Imports && self.job.is_none() {
            egui::Panel::top("import waiting").show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("An import is waiting. Nothing from it is saved yet.");
                    if ui.button("Go back to it").clicked() {
                        self.page = Page::Imports;
                    }
                });
                ui.add_space(6.0);
            });
        }
        if let Some(job) = &self.job {
            egui::Panel::bottom("job").resizable(false).exact_size(44.0).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(if job.is_stopping() { "Stopping…" } else { job.label });
                    if job.shows_progress {
                        ui.add(egui::ProgressBar::new(job.fraction()).desired_width(260.0).show_percentage());
                        if ui.add_enabled(!job.is_stopping(), egui::Button::new("Cancel")).clicked() {
                            job.cancel();
                        }
                    } else {
                        ui.spinner();
                    }
                });
            });
        }
        if let Some(problem) = self.problem.clone() {
            egui::Panel::top("problem").show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(problem);
                    if ui.button("Dismiss").clicked() {
                        self.problem = None;
                    }
                });
                ui.add_space(6.0);
            });
        }
    }

    fn show_empty(&mut self, ui: &mut Ui) {
        ui.add_space(64.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(520.0);
            ui.heading("Nothing here yet");
            ui.add_space(8.0);
            ui.label(
                "Import your cash over and short spreadsheets, or drop them on this window. \
                 To look around first, load made-up sample data. You can remove it at any time.",
            );
            ui.add_space(16.0);
            let free = self.job.is_none();
            if ui.add_enabled(free, egui::Button::new("Import spreadsheets…")).clicked() {
                self.ask = Some(Ask::Spreadsheets);
            }
            ui.add_space(4.0);
            if ui.add_enabled(free, egui::Button::new("Load sample data")).clicked() {
                self.load_sample(ui.ctx());
            }
            ui.add_space(4.0);
            if ui.add_enabled(free, egui::Button::new("Restore a backup…")).clicked() {
                self.offer_restore();
            }
            if matches!(&self.stage, Stage::Ready(s) if !s.db.is_encrypted()) {
                ui.add_space(24.0);
                ui.label("If other people can use this PC, you can lock your data with a password. You can also do this later, in Settings.");
                ui.add_space(4.0);
                if ui.add_enabled(free, egui::Button::new("Protect it with a password…")).clicked() {
                    self.offer_encryption();
                }
            }
        });
    }

    fn load_sample(&mut self, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let (path, plan) = (s.db.clone(), self.sample_plan);
        self.problem = None;
        self.job = Some(Job::start("Making sample data", true, ctx, move |p| {
            let data = match generate(plan, |f| p.report(f * 0.5)) {
                Err(SyntheticError::Cancelled) => return Ok(Done::Cancelled(NOT_LOADED)),
                other => other.map_err(|e| e.to_string())?,
            };
            let mut store = path.open().map_err(|e| e.to_string())?;
            match store.add(Import::new(BatchKind::Sample, &data), |f| p.report(0.5 + f * 0.5)) {
                Ok(_) => Ok(Done::Changed),
                Err(StorageError::Cancelled) => Ok(Done::Cancelled(NOT_LOADED)),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    fn remove_sample(&mut self, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let path = s.db.clone();
        self.problem = None;
        self.job = Some(Job::start("Removing sample data", false, ctx, move |_| {
            path.open().and_then(|mut store| remove_sample(&mut store)).map_err(|e| e.to_string())?;
            Ok(Done::Changed)
        }));
    }

    fn finish_job(&mut self, ctx: &egui::Context) {
        let Some(outcome) = self.job.as_mut().and_then(Job::finished) else { return };
        self.job = None;
        self.problem = None;
        match outcome {
            Err(e) if matches!(self.stage, Stage::Working) => {
                // Start over from what is in the folder.
                if let Some(dir) = self.folder.clone() {
                    self.use_folder(dir, ctx);
                }
                self.problem = Some(e);
                return;
            }
            Err(e) => self.problem = Some(e),
            Ok(Done::Opened(session, said)) => {
                self.stage = Stage::Ready(session);
                self.begin(ctx);
                self.problem = Some(said).filter(|t| !t.is_empty());
                return;
            }
            Ok(Done::Fresh(fresh)) => return self.show_fresh(fresh, ctx),
            Ok(Done::Saved(said)) => {
                self.problem = Some(said);
                return;
            }
            Ok(Done::Found(b)) => return self.show_backup(b),
            Ok(Done::CanRestore(key)) => return self.restore(key, ctx),
            Ok(Done::TurnOff(key)) => return self.turn_off(key, ctx),
            Ok(Done::KeysChanged(said)) => {
                self.keys_changed(ctx);
                self.problem = Some(said.to_owned());
                return;
            }
            Ok(Done::Cancelled(text)) => self.problem = Some(text.to_owned()),
            // These leave the database as it was.
            Ok(Done::Read(files)) => return self.open_wizard(*files),
            Ok(Done::Checked(c)) => return self.checked(c),
            Ok(Done::Compared(c)) => return self.compared(c),
            Ok(Done::Table(l)) => {
                self.page = Page::Documents;
                self.views.documents.loader = Some(l);
                return;
            }
            Ok(Done::Page(opened)) => return self.page_opened(*opened),
            Ok(Done::Planned(c)) => {
                if let Some(l) = &mut self.views.documents.loader {
                    l.checked = Some(c);
                }
                return;
            }
            Ok(Done::Said(text)) => self.problem = Some(text).filter(|t| !t.is_empty()),
            Ok(Done::Loaded) => {
                self.views.documents.loader = None;
                self.views.documents.scans.table_used();
                self.problem =
                    Some("Saved. You can take these figures back on the Documents page at any time.".to_owned());
            }
            Ok(Done::Changed) => {}
            Ok(Done::Imported) => {
                self.wizard = None;
                self.problem = Some("Imported. You can undo it on this page at any time.".to_owned());
            }
        }
        self.reload();
    }

    fn reload(&mut self) {
        let Stage::Ready(s) = &mut self.stage else { return };
        if let Err(e) = s.reload() {
            self.problem = Some(e.to_string());
        }
        self.came_from = None;
        self.views.docs = Arc::clone(&s.documents);
        self.views.spellings = spellings(&s.people);
        self.views.new_books(&s.books, &s.saved);
    }

    pub(crate) fn save_settings(&mut self) {
        if self.job.is_none()
            && let Stage::Ready(s) = &self.stage
        {
            for (name, value) in std::mem::take(&mut self.unsaved) {
                if let Err(e) = s.store.set_setting(name, &value) {
                    self.problem = Some(format!("Your choice was not saved. {e}"));
                }
            }
        }
    }
}

/// Each spelling, and the name it counts as.
fn spellings(people: &[PersonRow]) -> Vec<(String, String)> {
    people.iter().map(|p| (p.name.clone(), p.joined_to.as_ref().map_or(&p.name, |(name, _)| name).clone())).collect()
}

fn open_folder(dir: &Path) -> (Stage, Option<File>) {
    let read_only = |e: std::io::Error| Stage::Blocked {
        title: "This folder is read-only",
        text: format!(
            "The app keeps everything in a \"data\" folder beside itself, but it cannot write there.\n\n\
             Folder: {}\nReason: {e}\n\n\
             Choose another folder. Nothing is remembered between runs in a read-only place, so the app will ask again next time.",
            dir.display()
        ),
    };
    if let Err(e) = folder::check(dir) {
        return (read_only(e), None);
    }
    let claim = match folder::claim(dir) {
        Err(e) => return (read_only(e), None),
        Ok(Some(claim)) => claim,
        Ok(None) => {
            let stage = Stage::Blocked {
                title: "The app is already open",
                text: format!(
                    "Another copy of the app is using this folder. Close this window and use the other one, or choose a different folder.\n\nFolder: {}",
                    dir.display()
                ),
            };
            return (stage, None);
        }
    };
    let opened = look(dir).and_then(|state| match state {
        State::Locked(keys) => Ok(Stage::Locked(Box::new(LockScreen::new(dir.to_owned(), *keys)))),
        State::Open => Session::open(dir, Db::new(dir, None)).map(|s| Stage::Ready(Box::new(s))),
    });
    let stage = match opened {
        Ok(stage) => stage,
        Err(e) => Stage::Blocked {
            title: "The database did not open",
            text: format!(
                "{e}\n\nFile: {}\n\nThe file has not been changed. You can choose another folder to work in.",
                dir.join(FILE_NAME).display()
            ),
        },
    };
    (stage, Some(claim))
}

/// Where the data is kept. Returns true if the sample should be removed.
fn show_storage(ui: &mut Ui, s: &Session, busy: bool) -> bool {
    let lock = if s.db.is_encrypted() { "encrypted" } else { "not encrypted" };
    ui.weak(format!("Stored in {}, {lock}. You can change that in Settings.", s.dir.display()));
    if s.in_onedrive {
        ui.label("This folder is inside OneDrive, so Windows may copy your data to the cloud. To keep it on this PC, move the app and its data folder somewhere else.");
    }
    if s.has_sample {
        ui.add_space(16.0);
        ui.label("This is made-up sample data. The names and sites are invented.");
        return ui.add_enabled(!busy, egui::Button::new("Remove sample data")).clicked();
    }
    false
}
