//! What happens behind notes, figures, own fields and documents.

use crate::dashboard::{Dashboard, Done, Page, Stage};
use crate::desk::Edit;
use crate::documents::{Checked, Loader, LoaderAction};
use crate::importing::{Ask, text};
use crate::job::Job;
use crate::scans::pages_without_text;
use eframe::egui;
use osd_engine::About;
use osd_import::{Book, ReadError, find_text};
use osd_storage::{FILE_NAME, Source, StorageError, Store};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The setting that remembers what the headings of tables meant.
pub(crate) const HEADINGS: &str = "table_headings";
pub(crate) const WAIT: &str = "Please wait for the current work to finish, then try again.";

fn save(store: &mut Store, edit: Edit) -> Result<(), StorageError> {
    match edit {
        Edit::AddNote(about, text) => store.add_note(&about, &text).map(drop),
        Edit::ChangeNote(id, text) => store.change_note(id, &text),
        Edit::DeleteNote(id) => store.delete_note(id),
        Edit::Info(person, info) => store.set_info(person, &info),
        Edit::Type { about, what, document, place, region } => {
            store.type_in(&about, &what, Source { document, place: &place, region: &region })
        }
        Edit::AddField(name, kind, scope) => store.add_field(&name, kind, scope).map(drop),
        Edit::RenameField(id, name) => store.rename_field(id, &name),
        Edit::DeleteField(id) => store.delete_field(id),
        Edit::Link(id, about) => store.link_document(id, &about),
        Edit::Unlink(link) => store.unlink_document(link),
        Edit::Page(document, page) => store.save_page(document, &page),
    }
}

impl Dashboard {
    /// Saves small changes at once. What was typed stays on screen if it fails.
    pub(crate) fn run_edits(&mut self, edits: Vec<Edit>) {
        if self.job.is_some() {
            self.problem = Some(WAIT.to_owned());
            return;
        }
        let Stage::Ready(s) = &mut self.stage else { return };
        let saved = edits.into_iter().try_for_each(|e| save(&mut s.store, e));
        let shown = s.reload_extras();
        self.problem = saved.as_ref().err().or(shown.as_ref().err()).map(|e| match e {
            StorageError::FieldExists(_) => text(e),
            e => format!("That was not saved. {e}"),
        });
        self.views.edited(&s.books, &s.saved, Arc::clone(&s.documents), saved.is_ok());
    }

    /// Stores copies of the files. With `about`, each is linked to it.
    pub fn attach_files(&mut self, mut paths: Vec<PathBuf>, about: Option<About>, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        if self.job.is_some() || paths.is_empty() {
            return;
        }
        paths.sort();
        paths.dedup();
        let db = s.dir.join(FILE_NAME);
        if self.page == Page::Counts {
            // Tables are read from the Documents page.
            self.page = Page::Documents;
        }
        self.problem = None;
        self.job = Some(Job::start("Attaching the files", true, ctx, move |p| {
            let mut store = Store::open(&db, None).map_err(text)?;
            let (mut said, mut new, mut unread) = (Vec::new(), 0, 0);
            let total = paths.len() as f32;
            for (i, path) in paths.iter().enumerate() {
                if !p.report(i as f32 / total) {
                    said.push("Cancelled. The files before this were attached.".to_owned());
                    break;
                }
                let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let done =
                    std::fs::read(path).map_err(|e| format!("The file could not be opened. ({e})")).and_then(|bytes| {
                        let mut found = find_text(&name, &bytes)?;
                        // A file that cannot be shown is still kept.
                        let pages = if found.problem.is_empty() {
                            pages_without_text(&name, &bytes, &found).unwrap_or_else(|why| {
                                if found.text.is_empty() {
                                    found.problem = why;
                                }
                                Vec::new()
                            })
                        } else {
                            Vec::new()
                        };
                        let added = store.add_document(&name, &bytes, &found.text, &found.problem).map_err(text)?;
                        if added.1 {
                            store.add_pages(added.0, &pages).map_err(text)?;
                            unread += pages.len();
                        }
                        if let Some(about) = &about {
                            store.link_document(added.0, about).map_err(text)?;
                        }
                        Ok(added)
                    });
                match done {
                    Ok((_, true)) => new += 1,
                    Ok((_, false)) => said.push(format!("{name}: A copy of this file was already attached.")),
                    Err(why) => said.push(format!("{name}: {why}")),
                }
            }
            if new > 0 {
                said.insert(0, if new == 1 { "Attached 1 file.".to_owned() } else { format!("Attached {new} files.") });
            }
            if unread > 0 {
                let pages = if unread == 1 { "1 page has".to_owned() } else { format!("{unread} pages have") };
                said.push(format!("{pages} no text, like a scan. Press “Read the pages” to let the PC read them."));
            }
            Ok(Done::Said(said.join("\n")))
        }));
    }

    /// Runs something slow that changes the database and cannot be stopped.
    fn change(
        &mut self,
        label: &'static str,
        ctx: &egui::Context,
        work: impl FnOnce(&mut Store) -> Result<(), StorageError> + Send + 'static,
    ) {
        let Stage::Ready(s) = &self.stage else { return };
        if self.job.is_some() {
            self.problem = Some(WAIT.to_owned());
            return;
        }
        let db = s.dir.join(FILE_NAME);
        self.problem = None;
        self.job = Some(Job::start(label, false, ctx, move |_| {
            Store::open(&db, None).and_then(|mut store| work(&mut store)).map_err(text)?;
            Ok(Done::Changed)
        }));
    }

    pub(crate) fn delete_document(&mut self, id: i64, ctx: &egui::Context) {
        self.change("Deleting the document", ctx, move |s| s.delete_document(id));
    }

    pub(crate) fn undo_load(&mut self, id: i64, ctx: &egui::Context) {
        self.change("Taking the figures back", ctx, move |s| s.undo_load(id));
    }

    pub(crate) fn save_copy(&mut self, id: i64) {
        if let Some(d) = self.views.docs.iter().find(|d| d.id == id) {
            self.ask = Some(Ask::SaveCopy(id, d.name.clone()));
        }
    }

    pub fn write_copy(&mut self, id: i64, path: &Path) {
        let Stage::Ready(s) = &self.stage else { return };
        let bytes = s.store.document_bytes(id).map_err(text);
        let done = bytes.and_then(|b| std::fs::write(path, b).map_err(text));
        self.problem = Some(match done {
            Ok(()) => format!("Saved a copy to {}.", path.display()),
            Err(e) => format!("The copy was not saved. ({e})"),
        });
    }

    pub(crate) fn open_table(&mut self, id: i64, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let Some(name) = self.views.docs.iter().find(|d| d.id == id).map(|d| d.name.clone()) else { return };
        if self.job.is_some() {
            return;
        }
        let db = s.dir.join(FILE_NAME);
        self.problem = None;
        self.job = Some(Job::start("Opening the table", true, ctx, move |p| {
            let store = Store::open(&db, None).map_err(text)?;
            let bytes = store.document_bytes(id).map_err(text)?;
            let book = match Book::read(&name, bytes, || p.report(0.5)) {
                Err(ReadError::Cancelled) => return Ok(Done::Cancelled("Cancelled. Nothing was changed.")),
                other => other.map_err(text)?,
            };
            let known = store.setting(HEADINGS).map_err(text)?;
            let known = known.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
            Ok(Done::Table(Box::new(Loader::new(id, name, book, known))))
        }));
    }

    pub(crate) fn run_loader(&mut self, action: LoaderAction, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        if self.job.is_some() {
            return;
        }
        let db = s.dir.join(FILE_NAME);
        let Some(l) = &mut self.views.documents.loader else { return };
        self.problem = None;
        match action {
            LoaderAction::Close => self.views.documents.loader = None,
            LoaderAction::Check => {
                l.checked = None;
                let read = Arc::new(l.read(&s.books.extras.customs));
                self.job = Some(Job::start("Checking the table", false, ctx, move |_| {
                    let store = Store::open(&db, None).map_err(text)?;
                    let plan = store.plan_load(&read.rows).map_err(text)?;
                    Ok(Done::Planned(Checked { read, plan }))
                }));
            }
            LoaderAction::Load => {
                let Some(c) = &l.checked else { return };
                let (read, id, add) = (Arc::clone(&c.read), l.document, l.add_unknown);
                let regions = l.regions.clone();
                let known = serde_json::to_string(&l.known()).unwrap_or_default();
                self.job = Some(Job::start("Saving the figures", true, ctx, move |p| {
                    let mut store = Store::open(&db, None).map_err(text)?;
                    match store.load(id, &read.rows, add, &regions, |f| p.report(f)) {
                        Err(StorageError::Cancelled) => {
                            return Ok(Done::Cancelled("Cancelled. No figures were saved."));
                        }
                        other => other.map_err(text)?,
                    }
                    store.set_setting(HEADINGS, &known).map_err(text)?;
                    Ok(Done::Loaded)
                }));
            }
        }
    }

    /// Where dropped files go. `None` means they are spreadsheets to import.
    pub(crate) fn takes_documents(&self) -> bool {
        self.page == Page::Documents
    }
}
