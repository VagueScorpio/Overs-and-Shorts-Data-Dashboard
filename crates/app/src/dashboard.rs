use crate::folder;
use crate::job::Job;
use eframe::egui::{self, Align, Color32, Layout, RichText, Theme, Ui};
use egui_extras::{Column, TableBuilder};
use osd_engine::synthetic::{Plan, SyntheticError, generate};
use osd_engine::{Cents, Summary};
use osd_storage::{BatchKind, Counts, EntryRow, FILE_NAME, StorageError, Store};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Table,
}

enum Stage {
    /// The data folder cannot be written to.
    NeedFolder {
        tried: PathBuf,
        reason: String,
    },
    /// The folder is fine but the database in it will not open.
    Unopened {
        path: PathBuf,
        reason: String,
    },
    Ready(Box<Session>),
}

struct Session {
    dir: PathBuf,
    store: Store,
    rows: Vec<EntryRow>,
    summary: Summary,
    counts: Counts,
    has_sample: bool,
}

impl Session {
    fn open(dir: &Path) -> Result<Session, StorageError> {
        let mut s = Session {
            dir: dir.to_owned(),
            store: Store::open(&dir.join(FILE_NAME), None)?,
            rows: Vec::new(),
            summary: Summary::default(),
            counts: Counts::default(),
            has_sample: false,
        };
        s.reload()?;
        Ok(s)
    }

    fn reload(&mut self) -> Result<(), StorageError> {
        self.rows = self.store.entries()?;
        self.summary = Summary::of(self.rows.iter().map(|r| r.amount));
        self.counts = self.store.counts()?;
        self.has_sample = !self.store.batches(BatchKind::Sample)?.is_empty();
        Ok(())
    }
}

pub struct Dashboard {
    // Declared first so a running job stops before the database closes.
    job: Option<Job>,
    stage: Stage,
    page: Page,
    problem: Option<String>,
    /// A theme choice not saved yet, because a job is using the database.
    unsaved_theme: Option<Theme>,
    sample_plan: Plan,
}

impl Dashboard {
    pub fn start(dir: PathBuf, ctx: &egui::Context) -> Dashboard {
        set_look(ctx);
        let mut d = Dashboard {
            job: None,
            stage: Stage::NeedFolder { tried: PathBuf::new(), reason: String::new() },
            page: Page::Home,
            problem: None,
            unsaved_theme: None,
            sample_plan: Plan::FULL,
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
        self.stage = match folder::check(&dir) {
            Err(e) => Stage::NeedFolder { tried: dir, reason: e.to_string() },
            Ok(()) => match Session::open(&dir) {
                Err(e) => Stage::Unopened { path: dir.join(FILE_NAME), reason: e.to_string() },
                Ok(s) => {
                    match s.store.setting("theme") {
                        Ok(Some(t)) if t == "dark" => ctx.set_theme(Theme::Dark),
                        Ok(Some(t)) if t == "light" => ctx.set_theme(Theme::Light),
                        _ => {}
                    }
                    Stage::Ready(Box::new(s))
                }
            },
        };
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.finish_job();
        self.save_theme();
        match &self.stage {
            Stage::Ready(_) => self.show_ready(ui),
            Stage::NeedFolder { tried, reason } => {
                let text = format!(
                    "The app keeps everything in a \"data\" folder beside itself, but it cannot write there.\n\n\
                     Folder: {}\nReason: {reason}\n\n\
                     Choose another folder. Nothing is remembered between runs in a read-only place, so the app will ask again next time.",
                    tried.display()
                );
                self.show_blocked(ui, "This folder is read-only", &text);
            }
            Stage::Unopened { path, reason } => {
                let text = format!(
                    "{reason}\n\nFile: {}\n\nThe file has not been changed. You can choose another folder to work in.",
                    path.display()
                );
                self.show_blocked(ui, "The database did not open", &text);
            }
        }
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
                    chosen = rfd::FileDialog::new().set_title("Choose where to keep the data").pick_folder();
                }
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
            for (page, name) in [(Page::Home, "Home"), (Page::Table, "Data table")] {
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
        egui::CentralPanel::default().show(ui, |ui| {
            let Stage::Ready(s) = &self.stage else { return };
            if s.rows.is_empty() {
                self.show_empty(ui);
            } else if self.page == Page::Home {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.show_home(ui));
            } else {
                show_table(ui, &s.rows);
            }
        });
    }

    fn show_messages(&mut self, ui: &mut Ui) {
        if let Some(job) = &self.job {
            egui::Panel::bottom("job").show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(if job.is_stopping() { "Stopping…" } else { job.label });
                    ui.add(egui::ProgressBar::new(job.fraction()).desired_width(260.0).show_percentage());
                    if ui.add_enabled(!job.is_stopping(), egui::Button::new("Cancel")).clicked() {
                        job.cancel();
                    }
                });
                ui.add_space(6.0);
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
                "This version sets the foundation. Importing your own spreadsheets arrives in version 1.1. \
                 To look around now, load made-up sample data. You can remove it at any time.",
            );
            ui.add_space(16.0);
            if ui.add_enabled(self.job.is_none(), egui::Button::new("Load sample data")).clicked() {
                self.load_sample(ui.ctx());
            }
        });
    }

    fn show_home(&mut self, ui: &mut Ui) {
        let Stage::Ready(s) = &self.stage else { return };
        let (sum, counts, dir) = (s.summary, s.counts, s.dir.display().to_string());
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
        self.job = Some(Job::start("Making sample data", ctx, move |p| {
            let data = match generate(plan, |f| p.report(f * 0.5)) {
                Err(SyntheticError::Cancelled) => return Ok(()),
                other => other.map_err(|e| e.to_string())?,
            };
            let mut store = Store::open(&path, None).map_err(|e| e.to_string())?;
            match store.add(BatchKind::Sample, &data, |f| p.report(0.5 + f * 0.5)) {
                Err(StorageError::Cancelled) | Ok(_) => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    fn remove_sample(&mut self, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let path = s.dir.join(FILE_NAME);
        self.problem = None;
        self.job = Some(Job::start("Removing sample data", ctx, move |p| {
            let remove = || -> Result<(), StorageError> {
                let mut store = Store::open(&path, None)?;
                let batches = store.batches(BatchKind::Sample)?;
                for (i, batch) in batches.iter().enumerate() {
                    if !p.report(i as f32 / batches.len() as f32) {
                        break;
                    }
                    store.roll_back(*batch)?;
                }
                Ok(())
            };
            remove().map_err(|e| e.to_string())
        }));
    }

    fn finish_job(&mut self) {
        let Some(outcome) = self.job.as_mut().and_then(Job::finished) else { return };
        self.job = None;
        self.problem = outcome.err();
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

fn set_look(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        for (style, size) in [
            (egui::TextStyle::Body, 15.0),
            (egui::TextStyle::Button, 15.0),
            (egui::TextStyle::Heading, 24.0),
            (egui::TextStyle::Small, 12.0),
        ] {
            s.text_styles.insert(style, egui::FontId::proportional(size));
        }
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.visuals.override_text_color =
            Some(if s.visuals.dark_mode { Color32::from_gray(230) } else { Color32::BLACK });
    });
}

/// Overs in the normal text color, shorts in red.
fn amount_color(ui: &Ui, amount: Cents) -> Color32 {
    match (amount.is_short(), ui.visuals().dark_mode) {
        (false, _) => ui.visuals().text_color(),
        (true, true) => Color32::from_rgb(255, 138, 128),
        (true, false) => Color32::from_rgb(179, 38, 30),
    }
}

fn count(n: u64) -> String {
    // Money already has thousands separators, so borrow them.
    let text = Cents(n as i64 * 100).to_string();
    text.trim_end_matches(".00").to_owned()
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

fn show_table(ui: &mut Ui, rows: &[EntryRow]) {
    ui.add_space(8.0);
    ui.heading("Data table");
    ui.label(format!("{} records, newest first. Every figure shows the cell it came from.", count(rows.len() as u64)));
    ui.add_space(8.0);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        TableBuilder::new(ui)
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
                body.rows(24.0, rows.len(), |mut row| {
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
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.colored_label(color, r.amount.to_string())
                        });
                    });
                    row.col(|ui| {
                        ui.add_space(16.0);
                        ui.label(format!("{} › {} › {}", r.file, r.tab, r.cell));
                    });
                });
            });
    });
}
