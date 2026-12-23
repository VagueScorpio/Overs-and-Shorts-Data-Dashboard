//! Saves what is on screen, or a report, as files.

use crate::catch::Seen;
use crate::dashboard::{Dashboard, Done, Page, Stage};
use crate::filters::menu;
use crate::folder::cloud_note;
use crate::importing::text;
use crate::job::{Job, Progress};
use eframe::egui::{self, Ui};
use osd_export::{ExportError, Fonts, Report, csv, docx, legend, mark, markdown, pdf, xlsx};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Word,
    Markdown,
    Excel,
    Csv,
    Png,
    Svg,
}

impl Kind {
    pub const REPORTS: [Kind; 3] = [Kind::Pdf, Kind::Word, Kind::Markdown];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Word => "Word",
            Kind::Markdown => "Markdown",
            Kind::Excel => "Excel",
            Kind::Csv => "CSV",
            Kind::Png => "PNG picture",
            Kind::Svg => "SVG drawing",
        }
    }

    pub fn ending(self) -> &'static str {
        match self {
            Kind::Pdf => "pdf",
            Kind::Word => "docx",
            Kind::Markdown => "md",
            Kind::Excel => "xlsx",
            Kind::Csv => "csv",
            Kind::Png => "png",
            Kind::Svg => "svg",
        }
    }
}

/// Something to save, once the user has said where.
#[derive(Clone)]
pub struct Export {
    pub kind: Kind,
    pub report: Report,
}

impl Export {
    /// A name to offer, without anything Windows does not allow.
    pub fn file_name(&self) -> String {
        format!("{}.{}", safe_name(&self.report.title), self.kind.ending())
    }
}

/// Fit for a file name, whatever a site or attendant is called.
fn safe_name(name: &str) -> String {
    let keep = |c: char| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c };
    let name: String = name.chars().map(keep).take(80).collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() { "Export".to_owned() } else { name.to_owned() }
}

pub const READABLE: &str = "Anyone who has a file you save here can read it. It is not encrypted.";

/// The menu in the sidebar. Says what the user picked.
pub fn show_menu(ui: &mut Ui, seen: Seen, page: Page, busy: bool) -> Option<Kind> {
    let mut picked = None;
    menu(ui, "Export", |ui| {
        ui.set_max_width(320.0);
        if page == Page::Reports {
            ui.label("Use the save buttons on this page.");
        } else if seen == Seen::default() {
            ui.label("There is nothing on this page to export.");
        }
        let mut row = |title: &str, kinds: &[Kind], ok: bool| {
            ui.label(title);
            ui.horizontal(|ui| {
                for k in kinds {
                    if ui.add_enabled(ok && !busy, egui::Button::new(format!("{}…", k.name()))).clicked() {
                        picked = Some(*k);
                        ui.close();
                    }
                }
            });
            ui.add_space(4.0);
        };
        row("This page as a report", &Kind::REPORTS, seen.parts > 0);
        row("The tables on it, with every row", &[Kind::Excel, Kind::Csv], seen.tables > 0);
        row("The charts on it", &[Kind::Png, Kind::Svg], seen.charts > 0);
        ui.weak("Filters stay as they are on the page.");
        ui.weak(READABLE);
    });
    picked
}

/// Windows' own fonts, so the app does not have to carry any.
fn fonts() -> Result<Fonts, String> {
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("Fonts");
    let read = |name: &str| fs::read(dir.join(name)).ok();
    let pair = |a: &str, b: &str| read(a).zip(read(b));
    let (regular, bold) = pair("segoeui.ttf", "segoeuib.ttf")
        .or_else(|| pair("arial.ttf", "arialbd.ttf"))
        .ok_or("Windows is missing its Segoe UI and Arial fonts, which files with text need.")?;
    Ok(Fonts::new(regular, bold, ["seguisym.ttf", "arial.ttf"].into_iter().filter_map(read).collect()))
}

/// A name nothing has yet, so no file is ever replaced without asking.
fn free(dir: &Path, stem: &str, ending: &str, taken: &[PathBuf]) -> PathBuf {
    let name = |n: usize| match n {
        1 => format!("{stem}.{ending}"),
        n => format!("{stem} {n}.{ending}"),
    };
    let mut n = 1;
    loop {
        let path = dir.join(name(n));
        if !path.exists() && !taken.contains(&path) {
            return path;
        }
        n += 1;
    }
}

type Files = Vec<(PathBuf, Vec<u8>)>;

/// Makes the files in memory. The first goes where the user said.
fn make(mut e: Export, path: &Path, p: &Progress) -> Result<Files, ExportError> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let stem = path.file_stem().map_or_else(|| "Export".to_owned(), |s| s.to_string_lossy().into_owned());
    let ending = e.kind.ending();
    let mut files = Files::new();
    // Every file after the first gets a name of its own.
    let mut add = |title: &str, bytes: Vec<u8>| {
        let taken: Vec<_> = files.iter().map(|(p, _)| p.clone()).chain([path.to_owned()]).collect();
        let to = if files.is_empty() {
            path.to_owned()
        } else {
            free(dir, &format!("{stem} - {}", safe_name(title)), ending, &taken)
        };
        files.push((to, bytes));
    };
    let fonts = || fonts().map_err(ExportError::Failed);
    match e.kind {
        Kind::Excel => add("", xlsx(&e.report, &mut |f| p.report(f * 0.95))?),
        Kind::Csv => {
            let all = e.report.tables().count() as f32;
            for (i, t) in e.report.tables().enumerate() {
                add(&t.title, csv(t, &mut |f| p.report((i as f32 + f) / all * 0.95))?);
            }
        }
        Kind::Png | Kind::Svg => {
            let fonts = fonts()?;
            let all = e.report.charts().count() as f32;
            for (i, c) in e.report.charts().enumerate() {
                if !p.report(i as f32 / all * 0.95) {
                    return Err(ExportError::Cancelled);
                }
                add(&c.title, if e.kind == Kind::Png { c.png(&fonts)? } else { c.svg(&fonts)?.into_bytes() });
            }
        }
        Kind::Pdf | Kind::Word | Kind::Markdown => {
            let beside = free(dir, &format!("{stem} Legend"), ending, &[path.to_owned()]);
            e.report.legend = beside.file_name().unwrap_or_default().to_string_lossy().into_owned();
            mark(&mut e.report);
            let explained = legend(&e.report);
            let fonts = fonts()?;
            let write = |r: &Report, from: f32, to: f32| {
                let mut go = |f: f32| p.report(from + (to - from) * f);
                match e.kind {
                    Kind::Pdf => pdf(r, &fonts, &mut go),
                    Kind::Word => docx(r, &fonts, &mut go),
                    _ if !go(0.5) => Err(ExportError::Cancelled),
                    _ => Ok(markdown(r).into_bytes()),
                }
            };
            files = vec![(path.to_owned(), write(&e.report, 0.0, 0.8)?), (beside, write(&explained, 0.8, 0.95)?)];
        }
    }
    Ok(files)
}

/// Puts whole files in place, or none at all.
fn put(files: &Files, p: &Progress) -> Result<(), String> {
    let part = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(".part");
        PathBuf::from(name)
    };
    let work = || {
        for (path, bytes) in files {
            fs::write(part(path), bytes).map_err(text)?;
        }
        if !p.report(0.98) {
            return Err(text(ExportError::Cancelled));
        }
        for (path, _) in files {
            fs::rename(part(path), path).map_err(|e| {
                format!("Nothing was saved. If the file is open in another app, close it there first. ({e})")
            })?;
        }
        Ok(())
    };
    work().inspect_err(|_| {
        for (path, _) in files {
            // It may never have been made.
            let _ = fs::remove_file(part(path));
        }
    })
}

/// Such as `Months.pdf and Months Legend.pdf`.
fn names(files: &Files) -> String {
    let all: Vec<_> =
        files.iter().map(|(p, _)| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    match &all[..] {
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [first, rest @ ..] => format!("{first} and {} more", rest.len()),
        [] => String::new(),
    }
}

impl Dashboard {
    /// Saves what the user picked in the Export menu or on the Reports page.
    pub fn save_export(&mut self, path: &Path, ctx: &egui::Context) {
        let Some(e) = self.pending.take() else { return };
        if self.job.is_some() || !self.may_save_to(path) {
            return;
        }
        let mut path = path.to_owned();
        if path.extension().is_none_or(|x| !x.eq_ignore_ascii_case(e.kind.ending())) {
            let mut name = path.into_os_string();
            name.push(format!(".{}", e.kind.ending()));
            path = name.into();
            if path.exists() {
                self.problem = Some(format!("{} is already there. Choose another name.", path.display()));
                return;
            }
        }
        self.problem = None;
        self.job = Some(Job::start("Saving", true, ctx, move |p| {
            let done = make(e, &path, p).map_err(text).and_then(|files| {
                put(&files, p)?;
                let dir = path.parent().unwrap_or(Path::new(""));
                let (cloud, dir) = (cloud_note(dir), dir.display());
                let it = if files.len() == 1 { "it" } else { "them" };
                Ok(format!("Saved {} in {dir}. Anyone who has {it} can read {it}.{cloud}", names(&files)))
            });
            Ok(Done::Saved(done.unwrap_or_else(|why| why)))
        }));
    }

    /// The data folder is the app's own. With encryption on, a readable file
    /// in it would also be a hole in the safe.
    pub(crate) fn may_save_to(&mut self, path: &Path) -> bool {
        let Stage::Ready(s) = &self.stage else { return false };
        let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        let inside = path.parent().is_some_and(|p| full(p).starts_with(full(&s.dir)));
        if inside {
            self.problem = Some("Save it somewhere else. The app keeps the data folder for itself.".to_owned());
        }
        !inside
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_takes() {
        assert_eq!(safe_name("Ann / Lee: \"May\"?"), "Ann - Lee- -May--");
        assert_eq!(safe_name(" .. "), "Export");
        assert_eq!(safe_name("Zoë"), "Zoë");
    }

    #[test]
    fn a_free_name_leaves_other_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("May Legend.pdf"), "mine").unwrap();
        let taken = [dir.path().join("May Legend 2.pdf")];
        assert_eq!(free(dir.path(), "May Legend", "pdf", &taken), dir.path().join("May Legend 3.pdf"));
    }
}
