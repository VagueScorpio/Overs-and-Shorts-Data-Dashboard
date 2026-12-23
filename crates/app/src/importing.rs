//! What happens behind the import wizard and the Imports and Names pages.

use crate::dashboard::{Dashboard, Done, Page, Stage};
use crate::folder;
use crate::job::Job;
use crate::pages::{ImportsAction, PeopleAction};
use crate::wizard::{Action, Checked, Step, Wizard, questions};
use eframe::egui;
use osd_engine::About;
use osd_import::{ATTACHABLE, Book, Profile, ReadError, issues_to_json, read};
use osd_storage::{BatchKind, Changes, Import, StorageError, Store};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A file dialog the window should open next.
#[derive(Clone)]
pub(crate) enum Ask {
    Folder,
    Spreadsheets,
    OpenProfile,
    ExportProfile,
    /// Files to attach, and what to link them to.
    Documents(Option<About>),
    /// Where to write a copy of this document, and its name.
    SaveCopy(i64, String),
    RecoveryKey,
    /// Where to save what is waiting to be exported.
    Export,
    /// Where to save a full backup.
    Backup,
    /// Which backup to restore.
    OpenBackup,
}

const ENDINGS: [&str; 7] = ["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv"];

pub struct ReadFiles {
    books: Vec<Book>,
    failed: Vec<(String, String)>,
    before: Vec<(String, String)>,
}

pub(crate) fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Dashboard {
    /// Reads the files and opens the wizard on them.
    pub fn import_files(&mut self, mut paths: Vec<PathBuf>, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        if self.job.is_some() || paths.is_empty() {
            return;
        }
        paths.sort();
        paths.dedup();
        let db = s.db.clone();
        self.page = Page::Imports;
        self.problem = None;
        self.job = Some(Job::start("Reading the files", true, ctx, move |p| {
            let store = db.open().map_err(text)?;
            let mut out = ReadFiles { books: Vec::new(), failed: Vec::new(), before: Vec::new() };
            let total = paths.len() as f32;
            for (i, path) in paths.iter().enumerate() {
                let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let go = || p.report(i as f32 / total);
                let read = std::fs::read(path)
                    .map_err(|e| {
                        format!("The file could not be opened. If it is open in Excel, close it and try again. ({e})")
                    })
                    .and_then(|bytes| match Book::read(&name, bytes, go) {
                        Err(ReadError::Cancelled) => Ok(None),
                        other => other.map(Some).map_err(text),
                    });
                match read {
                    Ok(None) => return Ok(Done::Cancelled("Cancelled. Nothing was read.")),
                    Ok(Some(book)) if out.books.iter().any(|b| b.bytes == book.bytes) => {
                        out.failed
                            .push((name, "This is a copy of another file you chose, so it was skipped.".to_owned()));
                    }
                    Ok(Some(book)) => {
                        if let Some(when) = store.imported_before(&book.bytes).map_err(text)? {
                            out.before.push((name, when));
                        }
                        out.books.push(book);
                    }
                    Err(why) => out.failed.push((name, why)),
                }
            }
            Ok(Done::Read(Box::new(out)))
        }));
    }

    pub(crate) fn take_dropped(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if paths.is_empty() || !matches!(self.stage, Stage::Ready(_)) {
            return;
        }
        if self.job.is_some() {
            self.problem = Some("Please wait for the current work to finish, then drop the files again.".to_owned());
        } else if self.takes_documents() {
            self.attach_files(paths, None, ctx);
        } else if self.wizard.is_some() {
            self.problem = Some("Finish or close this import first, then drop the files again.".to_owned());
        } else {
            self.import_files(paths, ctx);
        }
    }

    /// Opens the file dialog that was asked for, if any. It belongs to the
    /// given window, so it opens over it and cannot get lost behind it.
    pub fn open_dialog(&mut self, window: &(impl HasWindowHandle + HasDisplayHandle), ctx: &egui::Context) {
        let Some(ask) = self.ask.take() else { return };
        self.run_dialog(ask, window, ctx);
        // The time spent choosing a file is not idle time.
        self.active = std::time::Instant::now();
    }

    fn run_dialog(&mut self, ask: Ask, window: &(impl HasWindowHandle + HasDisplayHandle), ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new().set_parent(window);
        let profiles = |d: rfd::FileDialog| d.add_filter("Layout profile", &["json"]);
        match ask {
            Ask::Folder => {
                let dialog = dialog.set_title("Choose where to keep the data").set_directory(folder::app_folder());
                if let Some(dir) = dialog.pick_folder() {
                    self.use_folder(dir, ctx);
                }
            }
            Ask::Spreadsheets => {
                let dialog = dialog
                    .set_title("Choose spreadsheets to import")
                    .add_filter("Spreadsheets", &ENDINGS)
                    .add_filter("All files", &["*"]);
                self.import_files(dialog.pick_files().unwrap_or_default(), ctx);
            }
            Ask::Documents(about) => {
                let dialog = dialog
                    .set_title("Choose files to attach")
                    .add_filter("PDF, Word, spreadsheet, CSV, text and pictures", &ATTACHABLE);
                self.attach_files(dialog.pick_files().unwrap_or_default(), about, ctx);
            }
            Ask::SaveCopy(id, name) => {
                let dialog = dialog.set_title("Save a copy").set_file_name(name).set_directory(folder::app_folder());
                if let Some(path) = dialog.save_file() {
                    self.write_copy(id, &path);
                }
            }
            Ask::Export => {
                let Some(e) = &self.pending else { return };
                let dialog = dialog.set_title("Save as").set_file_name(e.file_name());
                match dialog.add_filter(e.kind.name(), &[e.kind.ending()]).save_file() {
                    Some(path) => self.save_export(&path, ctx),
                    None => self.pending = None,
                }
            }
            Ask::Backup => {
                let name = format!("Over and short backup {}.zip", osd_storage::today());
                let dialog = dialog.set_title("Save a full backup").set_file_name(name);
                if let Some(path) = dialog.add_filter("Backup", &["zip"]).save_file() {
                    self.save_backup(&path, ctx);
                }
            }
            Ask::OpenBackup => {
                let dialog = dialog.set_title("Choose a backup to restore");
                if let Some(path) = dialog.add_filter("Backup", &["zip"]).pick_file() {
                    self.open_backup(&path, ctx);
                }
            }
            Ask::RecoveryKey => {
                let dialog = dialog.set_title("Save the recovery key").set_file_name("Recovery key.txt");
                if let Some(path) = dialog.add_filter("Text", &["txt"]).save_file() {
                    self.save_recovery(&path);
                }
            }
            Ask::OpenProfile => {
                if let Some(path) = profiles(dialog).pick_file() {
                    self.open_profile(&path);
                }
            }
            Ask::ExportProfile => {
                let Some(w) = &self.wizard else { return };
                let keep = |c: char| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' };
                let safe: String = w.profile.name.trim().chars().map(keep).collect();
                let name = if safe.is_empty() { "Layout profile" } else { &safe };
                let dialog = dialog.set_file_name(format!("{name}.json")).set_directory(folder::app_folder());
                if let Some(path) = profiles(dialog).save_file() {
                    self.export_profile(&path);
                }
            }
        }
    }

    pub fn open_profile(&mut self, path: &Path) {
        let Some(w) = &mut self.wizard else { return };
        let read = std::fs::read_to_string(path)
            .map_err(|e| format!("The profile could not be opened. ({e})"))
            .and_then(|json| Profile::from_json(&json));
        match read {
            Ok(p) => w.use_profile(p),
            Err(e) => self.problem = Some(e),
        }
    }

    pub fn export_profile(&mut self, path: &Path) {
        let Some(w) = &self.wizard else { return };
        self.problem = Some(match std::fs::write(path, w.profile.to_json()) {
            Ok(()) => format!("Exported to {}.{}", path.display(), self.plain_copy_note()),
            Err(e) => format!("The profile was not exported. ({e})"),
        });
    }

    pub(crate) fn open_wizard(&mut self, files: ReadFiles) {
        let Stage::Ready(s) = &self.stage else { return };
        if files.books.is_empty() {
            let why: Vec<String> = files.failed.iter().map(|(f, why)| format!("{f}: {why}")).collect();
            self.problem = Some(why.join("\n"));
            return;
        }
        let mut w = Wizard::new(files.books, files.failed, files.before);
        w.has_sample = s.has_sample;
        match s.store.profiles() {
            Ok(saved) => w.saved = saved,
            Err(e) => self.problem = Some(text(e)),
        }
        // Start from the profile used last time, if it is still there.
        if let Ok(Some(last)) = s.store.setting("last_profile")
            && let Some(p) =
                w.saved.iter().find(|(n, _)| *n == last).and_then(|(_, json)| Profile::from_json(json).ok())
        {
            w.use_profile(p);
        }
        self.wizard = Some(Box::new(w));
    }

    pub(crate) fn run_wizard(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Close => self.wizard = None,
            Action::Check => self.check(ctx),
            Action::Compare => self.compare(ctx),
            Action::Import => self.import(ctx),
            Action::OpenProfile => self.ask = Some(Ask::OpenProfile),
            Action::ExportProfile => self.ask = Some(Ask::ExportProfile),
            Action::SaveProfile | Action::DeleteProfile => {
                if let Err(e) = self.change_profile(&action) {
                    self.problem = Some(e);
                }
            }
        }
    }

    fn change_profile(&mut self, action: &Action) -> Result<(), String> {
        let (Stage::Ready(s), Some(w)) = (&self.stage, &mut self.wizard) else { return Ok(()) };
        let name = w.profile.name.trim().to_owned();
        match action {
            Action::SaveProfile => {
                w.profile.name.clone_from(&name);
                s.store.save_profile(&name, &w.profile.to_json()).map_err(text)?;
                self.problem = Some(format!("Saved the profile \"{name}\"."));
            }
            _ => {
                s.store.delete_profile(&name).map_err(text)?;
                self.problem = Some(format!("Deleted the profile \"{name}\". The layout on screen is unchanged."));
            }
        }
        w.saved = s.store.profiles().map_err(text)?;
        Ok(())
    }

    fn check(&mut self, ctx: &egui::Context) {
        let (Stage::Ready(s), Some(w)) = (&self.stage, &self.wizard) else { return };
        let (db, books) = (s.db.clone(), Arc::clone(&w.books));
        let (profile, choices) = (w.profile.clone(), w.choices.clone());
        self.problem = None;
        self.job = Some(Job::start("Checking the files", false, ctx, move |_| {
            let reading = read(&books, &profile, &choices);
            let store = db.open().map_err(text)?;
            let known: Vec<_> = store.people().map_err(text)?.into_iter().map(|p| (p.site, p.name)).collect();
            let questions = questions(&reading, &known, &store.known_different().map_err(text)?);
            Ok(Done::Checked(Checked { reading: Arc::new(reading), questions }))
        }));
    }

    pub(crate) fn checked(&mut self, mut new: Checked) {
        let Some(w) = &mut self.wizard else { return };
        // Keep the answers already given, when only a tab was switched.
        for q in &mut new.questions {
            let old = w.checked.iter().flat_map(|c| &c.questions);
            q.same = old.filter(|o| (&o.site, &o.name, &o.other) == (&q.site, &q.name, &q.other)).find_map(|o| o.same);
        }
        w.checked = Some(new);
        w.changes = None;
        w.step = Step::Check;
    }

    fn compare(&mut self, ctx: &egui::Context) {
        let (Stage::Ready(s), Some(w)) = (&self.stage, &self.wizard) else { return };
        let Some(checked) = &w.checked else { return };
        let (db, reading, answers) = (s.db.clone(), Arc::clone(&checked.reading), w.answers());
        self.problem = None;
        self.job = Some(Job::start("Comparing with what is here", false, ctx, move |_| {
            let store = db.open().map_err(text)?;
            store.compare(&reading.data, &answers).map(Done::Compared).map_err(text)
        }));
    }

    pub(crate) fn compared(&mut self, changes: Changes) {
        if let Some(w) = &mut self.wizard {
            w.changes = Some(changes);
            w.keep_missing = false;
            w.step = Step::Confirm;
        }
    }

    fn import(&mut self, ctx: &egui::Context) {
        let (Stage::Ready(s), Some(w)) = (&self.stage, &self.wizard) else { return };
        let Some(checked) = &w.checked else { return };
        let (db, reading, answers) = (s.db.clone(), Arc::clone(&checked.reading), w.answers());
        let (profile, keep_missing, drop_sample) = (w.profile.clone(), w.keep_missing, w.has_sample && w.drop_sample);
        self.problem = None;
        self.job = Some(Job::start("Importing", true, ctx, move |p| {
            let mut store = db.open().map_err(text)?;
            let import = Import {
                kind: BatchKind::Import,
                data: &reading.data,
                profile: &profile.name,
                profile_json: &profile.to_json(),
                report: &issues_to_json(&reading.issues),
                keep_missing,
                answers: &answers,
            };
            match store.add(import, |f| p.report(f)) {
                Err(StorageError::Cancelled) => return Ok(Done::Cancelled("Cancelled. Nothing was imported.")),
                other => other.map_err(text)?,
            };
            store.set_setting("last_profile", &profile.name).map_err(text)?;
            if drop_sample {
                remove_sample(&mut store).map_err(text)?;
            }
            Ok(Done::Imported)
        }));
    }

    pub(crate) fn run_imports(&mut self, action: &ImportsAction, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        match action {
            ImportsAction::Choose => self.ask = Some(Ask::Spreadsheets),
            ImportsAction::Undo(id) => {
                let (db, id) = (s.db.clone(), *id);
                self.problem = None;
                self.job = Some(Job::start("Undoing the import", false, ctx, move |_| {
                    db.open().and_then(|mut store| store.roll_back(id)).map_err(text)?;
                    Ok(Done::Changed)
                }));
            }
        }
    }

    pub(crate) fn run_people(&mut self, action: &PeopleAction) {
        let Stage::Ready(s) = &mut self.stage else { return };
        let done = match action {
            PeopleAction::Join(id, other) => s.store.join(*id, *other),
            PeopleAction::Part(id) => s.store.part(*id),
        };
        self.problem = done.and_then(|()| s.reload()).err().map(|e| match e {
            StorageError::DuplicateDay { site, day, .. } => format!(
                "These two cannot be the same person. Both have a figure at {site} on {}.",
                day.format("%B %-d, %Y")
            ),
            e => text(e),
        });
        self.views.docs = Arc::clone(&s.documents);
        self.views.new_books(&s.books, &s.saved);
    }
}

pub fn remove_sample(store: &mut Store) -> Result<(), StorageError> {
    for batch in store.batches(BatchKind::Sample)? {
        store.roll_back(batch)?;
    }
    Ok(())
}
