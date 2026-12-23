//! The Imports and Names pages.

use crate::catch;
use crate::look::count;
use crate::views::ERRORS;
use crate::wizard::show_issues;
use eframe::egui::{self, Ui};
use osd_export::Value;
use osd_import::{Level, issues_from_json};
use osd_storage::{BatchKind, ImportRow, PersonRow};

#[derive(Default)]
pub struct ImportsPage {
    /// The import whose checks are open, with what they found.
    open: Option<(i64, Vec<osd_import::Issue>)>,
    level: Option<Level>,
    undo: Option<i64>,
}

pub enum ImportsAction {
    Choose,
    Undo(i64),
}

impl ImportsPage {
    pub fn show(&mut self, ui: &mut Ui, imports: &[ImportRow], busy: bool) -> Option<ImportsAction> {
        let mut action = None;
        ui.add_space(8.0);
        ui.heading("Imports");
        ui.label("Choose files, or drop them anywhere on this window. Your originals are never changed.");
        ui.add_space(8.0);
        if ui.add_enabled(!busy, egui::Button::new("Import spreadsheets…")).clicked() {
            action = Some(ImportsAction::Choose);
        }
        ui.add_space(12.0);
        if imports.is_empty() {
            ui.weak("Nothing has been imported yet.");
            return action;
        }
        catch::table(|| {
            let cols = [
                ("Files", false),
                ("Imported", false),
                ("Figures", true),
                ("Comments", true),
                ("First day", false),
                ("Last day", false),
            ];
            let line = |i: &ImportRow| {
                let files =
                    if i.kind == BatchKind::Sample { "Made-up sample data".to_owned() } else { i.files.join(", ") };
                let day = |d: Option<chrono::NaiveDate>| d.map_or("".into(), Value::Day);
                let n = |v: i64| Value::Count(v.unsigned_abs());
                vec![
                    Value::Text(files),
                    Value::Text(i.when.clone()),
                    n(i.entries),
                    n(i.comments),
                    day(i.first),
                    day(i.last),
                ]
            };
            (cols.map(|(name, number)| catch::col(name, number, "")).into(), imports.iter().map(line).collect())
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for i in imports {
                egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(if i.kind == BatchKind::Sample {
                        "Made-up sample data".to_owned()
                    } else {
                        i.files.join(", ")
                    });
                    let mut about = format!("Imported {}", i.when);
                    if !i.profile.is_empty() {
                        about += &format!(" with the profile \"{}\"", i.profile);
                    }
                    ui.weak(about);
                    let n = |v: i64| count(v.unsigned_abs());
                    let mut holds = format!("{} figures and {} comments", n(i.entries), n(i.comments));
                    if let (Some(a), Some(b)) = (i.first, i.last) {
                        holds += &format!(", {} to {}", a.format("%b %-d, %Y"), b.format("%b %-d, %Y"));
                    }
                    ui.label(holds + ".");
                    if i.live < i.entries {
                        ui.label(format!(
                            "A newer import covers {} of these figures. They come back if you undo that import.",
                            n(i.entries - i.live)
                        ));
                    }
                    ui.push_id(i.id, |ui| {
                        ui.horizontal(|ui| {
                            let is_open = self.open.as_ref().is_some_and(|(id, _)| *id == i.id);
                            if i.kind == BatchKind::Import
                                && ui.button(if is_open { "Hide the checks" } else { "Show the checks" }).clicked()
                            {
                                self.level = None;
                                self.open = (!is_open).then(|| (i.id, issues_from_json(&i.report)));
                            }
                            if self.undo != Some(i.id) {
                                if ui.add_enabled(!busy, egui::Button::new("Undo this import")).clicked() {
                                    self.undo = Some(i.id);
                                }
                                return;
                            }
                            ui.label("This removes its figures, comments and stored files.");
                            if ui.add_enabled(!busy, egui::Button::new("Yes, undo it")).clicked() {
                                self.undo = None;
                                action = Some(ImportsAction::Undo(i.id));
                            }
                            if ui.button("Keep it").clicked() {
                                self.undo = None;
                            }
                        });
                        if let Some((_, issues)) = self.open.as_ref().filter(|(id, _)| *id == i.id) {
                            show_issues(ui, issues, &mut self.level);
                        }
                    });
                });
                ui.add_space(8.0);
            }
        });
        action
    }
}

#[derive(Default)]
pub struct PeoplePage {
    find: String,
    /// The name waiting to be joined to another.
    joining: Option<i64>,
}

pub enum PeopleAction {
    Join(i64, i64),
    Part(i64),
}

impl PeoplePage {
    pub fn show(&mut self, ui: &mut Ui, people: &[PersonRow], busy: bool) -> Option<PeopleAction> {
        let mut action = None;
        ui.add_space(8.0);
        ui.heading("Names");
        ui.label("One row for each spelling at each site. Join two rows if they are the same person. You can undo that at any time.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = ui.label("Find");
            ui.add(egui::TextEdit::singleline(&mut self.find).desired_width(200.0)).labelled_by(label.id);
        });
        let joining = self.joining.and_then(|id| people.iter().find(|p| p.id == id));
        if let Some(p) = joining {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "Who is \"{}\" ({}) the same person as? Their name will be used for both.",
                    p.name, p.site
                ));
                if ui.button("Cancel").clicked() {
                    self.joining = None;
                }
            });
        }
        let joining = joining.map(|p| p.id);
        ui.add_space(8.0);
        let find = self.find.trim().to_lowercase();
        let hit = |t: &str| t.to_lowercase().contains(&find);
        let shown: Vec<_> = people.iter().filter(|p| hit(&p.name) || hit(&p.site)).collect();
        catch::table(|| {
            let cols = [
                ("Name in the files", false, ""),
                ("Site", false, ""),
                ("Records", true, ""),
                ("Errors", true, ERRORS),
                ("Joined to", false, ""),
            ];
            let line = |p: &&PersonRow| {
                let joined = p.joined_to.as_ref().map(|(name, site)| format!("{name} ({site})")).unwrap_or_default();
                let n = |v: i64| Value::Count(v.unsigned_abs());
                vec![p.name.as_str().into(), p.site.as_str().into(), n(p.records), n(p.errors), Value::Text(joined)]
            };
            (cols.map(|(name, number, help)| catch::col(name, number, help)).into(), shown.iter().map(line).collect())
        });
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("people").striped(true).spacing([24.0, 5.0]).show(ui, |ui| {
                for name in ["Name in the files", "Site", "Records", "Errors", ""] {
                    ui.strong(name);
                }
                ui.end_row();
                for p in shown {
                    ui.label(&p.name);
                    ui.label(&p.site);
                    ui.label(count(p.records.unsigned_abs()));
                    ui.label(count(p.errors.unsigned_abs()));
                    ui.push_id(p.id, |ui| {
                        ui.horizontal(|ui| {
                            if let Some((name, site)) = &p.joined_to {
                                ui.label(format!("Same person as {name} ({site})"));
                                if ui.add_enabled(!busy, egui::Button::new("Separate")).clicked() {
                                    action = Some(PeopleAction::Part(p.id));
                                }
                            } else if joining == Some(p.id) {
                                ui.weak("Choose the other row");
                            } else if let Some(from) = joining {
                                if ui.add_enabled(!busy, egui::Button::new("This one")).clicked() {
                                    self.joining = None;
                                    action = Some(PeopleAction::Join(from, p.id));
                                }
                            } else if ui.add_enabled(!busy, egui::Button::new("Same person as…")).clicked() {
                                self.joining = Some(p.id);
                            }
                        });
                    });
                    ui.end_row();
                }
            });
        });
        action
    }
}
