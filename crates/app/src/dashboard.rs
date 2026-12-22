use crate::folder;
use crate::importing::{ReadFiles, remove_sample};
use crate::job::Job;
use crate::look::{amount_color, count, set_look};
use crate::pages::{ImportsPage, PeoplePage};
use crate::wizard::{Checked, Wizard};
use eframe::egui::{self, Align, Color32, Layout, RichText, Theme, Ui};
use egui_extras::{Column, TableBuilder};
use osd_engine::synthetic::{Plan, SyntheticError, generate};
use osd_engine::{Cents, Summary};
use osd_storage::{BatchKind, Changes, Counts, EntryRow, FILE_NAME, Import, ImportRow, PersonRow, StorageError, Store};
use std::fs::File;
use std::path::{Path, PathBuf};

const NOT_LOADED: &str = "Cancelled. Nothing was loaded.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Home,
    Table,
    Imports,
    People,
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
}

pub(crate) enum Stage {
    /// The app cannot work in this folder, and says why.
    Blocked {
        title: &'static str,
        text: String,
    },
    Ready(Box<Session>),
}

pub(crate) struct Session {
    pub(crate) dir: PathBuf,
    pub(crate) store: Store,
    rows: Vec<EntryRow>,
    summary: Summary,
    counts: Counts,
    pub(crate) has_sample: bool,
    imports: Vec<ImportRow>,
    people: Vec<PersonRow>,
    in_onedrive: bool,
    /// Held open so a second copy of the app cannot use the same folder.
    _claim: File,
}

impl Session {
    fn open(dir: &Path, claim: File) -> Result<Session, StorageError> {
        let mut s = Session {
            dir: dir.to_owned(),
            store: Store::open(&dir.join(FILE_NAME), None)?,
            rows: Vec::new(),
            summary: Summary::default(),
            counts: Counts::default(),
            has_sample: false,
            imports: Vec::new(),
            people: Vec::new(),
            in_onedrive: folder::is_in_onedrive(dir),
            _claim: claim,
        };
        s.reload()?;
        Ok(s)
    }

    pub(crate) fn reload(&mut self) -> Result<(), StorageError> {
        self.rows = self.store.entries()?;
        self.summary = Summary::of(self.rows.iter().map(|r| r.amount));
        self.counts = self.store.counts()?;
        self.imports = self.store.imports()?;
        self.people = self.store.people()?;
        self.has_sample = self.imports.iter().any(|i| i.kind == BatchKind::Sample);
        Ok(())
    }
}

pub struct Dashboard {
    // Declared first so a running job stops before the database closes.
    pub(crate) job: Option<Job<Done>>,
    pub(crate) stage: Stage,
    pub(crate) page: Page,
    pub(crate) problem: Option<String>,
    pub(crate) wizard: Option<Box<Wizard>>,
    imports: ImportsPage,
    people: PeoplePage,
    /// A theme choice not saved yet, because a job is using the database.
    unsaved_theme: Option<Theme>,
    sample_plan: Plan,
    table: TableScroll,
}

impl Dashboard {
    pub fn start(dir: PathBuf, ctx: &egui::Context) -> Dashboard {
        set_look(ctx);
        let mut d = Dashboard {
            job: None,
            stage: Stage::Blocked { title: "", text: String::new() },
            page: Page::Home,
            problem: None,
            wizard: None,
            imports: ImportsPage::default(),
            people: PeoplePage::default(),
            unsaved_theme: None,
            sample_plan: Plan::FULL,
            table: TableScroll::default(),
        };
        d.use_folder(dir, ctx);
        d
    }

    /// Less sample data, for tests.
    pub fn with_sample_plan(mut self, plan: Plan) -> Dashboard {
        self.sample_plan = plan;
        self
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    fn use_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        self.stage = open_folder(&dir);
        if let Stage::Ready(s) = &self.stage {
            match s.store.setting("theme") {
                Ok(Some(t)) if t == "dark" => ctx.set_theme(Theme::Dark),
                Ok(Some(t)) if t == "light" => ctx.set_theme(Theme::Light),
                _ => {}
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.finish_job();
        self.save_theme();
        self.take_dropped(ui.ctx());
        match &self.stage {
            Stage::Ready(_) => self.show_ready(ui),
            Stage::Blocked { title, text } => {
                let (title, text) = (*title, text.clone());
                self.show_blocked(ui, title, &text);
            }
        }
    }

    /// Stops any running job, then saves what is still waiting.
    pub fn close(&mut self) {
        self.job = None;
        self.save_theme();
    }

    fn show_blocked(&mut self, ui: &mut Ui, title: &str, text: &str) {
        let mut chosen = None;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(620.0);
                ui.heading(title);
                ui.add_space(12.0);
                ui.label(text);
                ui.add_space(16.0);
                if ui.button("Choose a folder…").clicked() {
                    chosen = rfd::FileDialog::new()
                        .set_title("Choose where to keep the data")
                        .set_directory(folder::app_folder())
                        .pick_folder();
                }
                ui.add_space(12.0);
                ui.weak("Avoid folders that copy themselves to the cloud, such as OneDrive.");
            });
        });
        if let Some(dir) = chosen {
            let ctx = ui.ctx().clone();
            self.use_folder(dir, &ctx);
        }
    }

    fn show_ready(&mut self, ui: &mut Ui) {
        egui::Panel::left("views").resizable(false).exact_size(190.0).show(ui, |ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("Overs and Shorts").strong().size(17.0));
            ui.add_space(12.0);
            for (page, name) in [
                (Page::Home, "Home"),
                (Page::Table, "Data table"),
                (Page::Imports, "Imports"),
                (Page::People, "People"),
            ] {
                ui.selectable_value(&mut self.page, page, name);
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.add_space(10.0);
                ui.weak(concat!("Version ", env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR")));
                let dark = ui.visuals().dark_mode;
                let (name, next) =
                    if dark { ("Use light theme", Theme::Light) } else { ("Use dark theme", Theme::Dark) };
                if ui.button(name).clicked() {
                    ui.ctx().set_theme(next);
                    self.unsaved_theme = Some(next);
                }
            });
        });
        self.show_messages(ui);
        let busy = self.job.is_some();
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |ui| {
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
                _ if s.rows.is_empty() => self.show_empty(ui),
                Page::Home => {
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.show_home(ui));
                }
                Page::Table => show_table(ui, &s.rows, &mut self.table),
                Page::People => {
                    if let Some(action) = self.people.show(ui, &s.people, busy) {
                        self.run_people(&action);
                    }
                }
            }
        });
    }

    fn show_messages(&mut self, ui: &mut Ui) {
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
                self.choose_files(ui.ctx());
            }
            ui.add_space(4.0);
            if ui.add_enabled(free, egui::Button::new("Load sample data")).clicked() {
                self.load_sample(ui.ctx());
            }
        });
    }

    fn show_home(&mut self, ui: &mut Ui) {
        let Stage::Ready(s) = &self.stage else { return };
        let (sum, counts, dir) = (s.summary, s.counts, s.dir.display().to_string());
        let in_onedrive = s.in_onedrive;
        let (has_sample, first, last) = (s.has_sample, s.rows.last().map(|r| r.day), s.rows.first().map(|r| r.day));
        ui.add_space(8.0);
        ui.heading("Home");
        if let (Some(first), Some(last)) = (first, last) {
            ui.label(format!("{} to {}", first.format("%B %-d, %Y"), last.format("%B %-d, %Y")));
        }
        ui.add_space(12.0);
        let cards = [
            (
                "Errors",
                count(sum.errors()),
                None,
                "One error is one attendant on one day with an amount that is not zero.",
            ),
            (
                "Net",
                sum.net().to_string(),
                Some(sum.net()),
                "Overs plus shorts. They cancel each other out, so read this beside gross.",
            ),
            ("Gross", sum.gross().to_string(), None, "All amounts added up as if every one were positive."),
            ("Total overs", sum.overs.to_string(), Some(sum.overs), "All the over amounts added up."),
            ("Total shorts", sum.shorts.to_string(), Some(sum.shorts), "All the short amounts added up."),
            ("Over days", count(sum.over_days), None, "Attendant days that came out over."),
            ("Short days", count(sum.short_days), None, "Attendant days that came out short."),
        ];
        // As many cards to a row as fit, so none run off a small or scaled screen.
        let per_row = ((ui.available_width() + CARD_GAP) / (CARD_WIDTH + CARD_GAP)).floor().max(1.0) as usize;
        egui::Grid::new("cards").spacing([CARD_GAP; 2]).show(ui, |ui| {
            for row in cards.chunks(per_row) {
                for (title, value, amount, help) in row {
                    card(ui, title, value, *amount, help);
                }
                ui.end_row();
            }
        });
        ui.add_space(20.0);
        let n = |v: i64| count(v.unsigned_abs());
        ui.label(format!(
            "From {} attendant records, {} site days and {} comments, for {} attendants at {} sites, in {} source {}.",
            n(counts.entries),
            n(counts.site_days),
            n(counts.comments),
            n(counts.attendants),
            n(counts.sites),
            n(counts.files),
            if counts.files == 1 { "file" } else { "files" }
        ));
        ui.weak(format!("Stored in {dir}"));
        if in_onedrive {
            ui.label("This folder is inside OneDrive, so Windows may copy your data to the cloud. To keep it on this PC, move the app and its data folder somewhere else.");
        }
        if has_sample {
            ui.add_space(16.0);
            ui.label("This is made-up sample data. The names and sites are invented.");
            if ui.add_enabled(self.job.is_none(), egui::Button::new("Remove sample data")).clicked() {
                self.remove_sample(ui.ctx());
            }
        }
    }

    fn load_sample(&mut self, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let (path, plan) = (s.dir.join(FILE_NAME), self.sample_plan);
        self.problem = None;
        self.job = Some(Job::start("Making sample data", true, ctx, move |p| {
            let data = match generate(plan, |f| p.report(f * 0.5)) {
                Err(SyntheticError::Cancelled) => return Ok(Done::Cancelled(NOT_LOADED)),
                other => other.map_err(|e| e.to_string())?,
            };
            let mut store = Store::open(&path, None).map_err(|e| e.to_string())?;
            match store.add(Import::new(BatchKind::Sample, &data), |f| p.report(0.5 + f * 0.5)) {
                Ok(_) => Ok(Done::Changed),
                Err(StorageError::Cancelled) => Ok(Done::Cancelled(NOT_LOADED)),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    fn remove_sample(&mut self, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let path = s.dir.join(FILE_NAME);
        self.problem = None;
        self.job = Some(Job::start("Removing sample data", false, ctx, move |_| {
            Store::open(&path, None).and_then(|mut store| remove_sample(&mut store)).map_err(|e| e.to_string())?;
            Ok(Done::Changed)
        }));
    }

    fn finish_job(&mut self) {
        let Some(outcome) = self.job.as_mut().and_then(Job::finished) else { return };
        self.job = None;
        self.table = TableScroll::default();
        self.problem = None;
        match outcome {
            Err(e) => self.problem = Some(e),
            Ok(Done::Cancelled(text)) => self.problem = Some(text.to_owned()),
            // These leave the database as it was.
            Ok(Done::Read(files)) => return self.open_wizard(*files),
            Ok(Done::Checked(c)) => return self.checked(c),
            Ok(Done::Compared(c)) => return self.compared(c),
            Ok(Done::Changed) => {}
            Ok(Done::Imported) => {
                self.wizard = None;
                self.problem = Some("Imported. You can undo it here at any time.".to_owned());
            }
        }
        if let Stage::Ready(s) = &mut self.stage
            && let Err(e) = s.reload()
        {
            self.problem = Some(e.to_string());
        }
    }

    fn save_theme(&mut self) {
        if self.job.is_none()
            && let Stage::Ready(s) = &self.stage
            && let Some(theme) = self.unsaved_theme.take()
        {
            let name = if theme == Theme::Dark { "dark" } else { "light" };
            if let Err(e) = s.store.set_setting("theme", name) {
                self.problem = Some(format!("The theme choice was not saved. {e}"));
            }
        }
    }
}

fn open_folder(dir: &Path) -> Stage {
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
        return read_only(e);
    }
    let claim = match folder::claim(dir) {
        Err(e) => return read_only(e),
        Ok(Some(claim)) => claim,
        Ok(None) => {
            return Stage::Blocked {
                title: "The app is already open",
                text: format!(
                    "Another copy of the app is using this folder. Close this window and use the other one, or choose a different folder.\n\nFolder: {}",
                    dir.display()
                ),
            };
        }
    };
    match Session::open(dir, claim) {
        Ok(s) => Stage::Ready(Box::new(s)),
        Err(e) => Stage::Blocked {
            title: "The database did not open",
            text: format!(
                "{e}\n\nFile: {}\n\nThe file has not been changed. You can choose another folder to work in.",
                dir.join(FILE_NAME).display()
            ),
        },
    }
}

const CARD_WIDTH: f32 = 180.0;
const CARD_GAP: f32 = 12.0;
const CARD_PADDING: f32 = 14.0;

fn card(ui: &mut Ui, title: &str, value: &str, amount: Option<Cents>, help: &str) {
    let color = amount_color(ui, amount.unwrap_or_default());
    egui::Frame::group(ui.style())
        .inner_margin(CARD_PADDING)
        .show(ui, |ui| {
            // The outline adds one point on each side.
            ui.set_width(CARD_WIDTH - 2.0 * CARD_PADDING - 2.0);
            ui.vertical(|ui| {
                ui.label(title);
                ui.label(RichText::new(value).size(22.0).strong().color(color));
            });
        })
        .response
        .on_hover_text(help);
}

/// Where the data table is scrolled to, as of the last frame.
#[derive(Default)]
struct TableScroll {
    top: f32,
    page: f32,
    max: f32,
}

impl TableScroll {
    /// Where the keyboard asks to go, if anywhere.
    fn key_target(&self, ui: &Ui) -> Option<f32> {
        use egui::Key;
        // The arrows move between buttons while one of them has the focus.
        let free = ui.memory(|m| m.focused().is_none());
        let to = ui.input(|i| {
            if i.key_pressed(Key::Home) {
                Some(0.0)
            } else if i.key_pressed(Key::End) {
                Some(self.max)
            } else if i.key_pressed(Key::PageUp) {
                Some(self.top - self.page)
            } else if i.key_pressed(Key::PageDown) {
                Some(self.top + self.page)
            } else if free && i.key_pressed(Key::ArrowUp) {
                Some(self.top - ROW_HEIGHT)
            } else if free && i.key_pressed(Key::ArrowDown) {
                Some(self.top + ROW_HEIGHT)
            } else {
                None
            }
        })?;
        Some(to.clamp(0.0, self.max))
    }
}

const ROW_HEIGHT: f32 = 24.0;

fn show_table(ui: &mut Ui, rows: &[EntryRow], scroll: &mut TableScroll) {
    let target = scroll.key_target(ui);
    // Shorts end in a parenthesis. Leave overs the same room, so the decimal
    // points line up.
    let font = egui::TextStyle::Body.resolve(ui.style());
    let bracket = ui.painter().layout_no_wrap(")".to_owned(), font, Color32::BLACK).size().x;
    ui.add_space(8.0);
    ui.heading("Data table");
    ui.label(format!("{} records, newest first. Every figure shows the cell it came from.", count(rows.len() as u64)));
    ui.add_space(8.0);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut table = TableBuilder::new(ui);
        if let Some(to) = target {
            table = table.vertical_scroll_offset(to);
        }
        let shown = table
            .striped(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(132.0))
            .column(Column::initial(110.0).resizable(true).clip(true))
            .column(Column::initial(170.0).resizable(true).clip(true))
            .column(Column::exact(88.0))
            .column(Column::remainder().at_least(260.0).clip(true))
            .header(26.0, |mut h| {
                for name in ["Date", "Site", "Attendant"] {
                    h.col(|ui| {
                        ui.strong(name);
                    });
                }
                h.col(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.strong("Amount"));
                });
                h.col(|ui| {
                    ui.add_space(16.0);
                    ui.strong("Source");
                });
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, rows.len(), |mut row| {
                    let r = &rows[row.index()];
                    row.col(|ui| {
                        ui.label(r.day.format("%a %b %-d, %Y").to_string());
                    });
                    row.col(|ui| {
                        ui.label(&r.site);
                    });
                    row.col(|ui| {
                        ui.label(&r.attendant);
                    });
                    row.col(|ui| {
                        let color = amount_color(ui, r.amount);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !r.amount.is_short() {
                                ui.add_space(bracket);
                            }
                            ui.colored_label(color, r.amount.to_string());
                        });
                    });
                    row.col(|ui| {
                        ui.add_space(16.0);
                        ui.label(format!("{} › {} › {}", r.file, r.tab, r.cell));
                    });
                });
            });
        *scroll = TableScroll {
            top: shown.state.clamped_offset().y,
            page: shown.inner_rect.height(),
            max: (shown.content_size.y - shown.inner_rect.height()).max(0.0),
        };
    });
}
