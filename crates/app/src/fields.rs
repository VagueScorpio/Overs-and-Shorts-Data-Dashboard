//! The page for the user's own fields, and the form for attendant info.

use crate::desk::{Around, Edit, field, scope_help, scope_name, typed_day};
use crate::look::{count, scrolled};
use crate::views::Go;
use eframe::egui::{self, Ui};
use osd_engine::{FieldKind, Happening, Info, Scope, Status, read_date};

const KINDS: [(FieldKind, &str); 4] = [
    (FieldKind::Text, "Text"),
    (FieldKind::Number, "Number"),
    (FieldKind::Date, "Date"),
    (FieldKind::YesNo, "Yes or no"),
];
const SCOPES: [Scope; 4] = [Scope::Attendant, Scope::Site, Scope::Day, Scope::Record];

pub struct FieldsPage {
    name: String,
    kind: FieldKind,
    scope: Scope,
    renaming: Option<(i64, String)>,
    deleting: Option<i64>,
}

impl Default for FieldsPage {
    fn default() -> FieldsPage {
        FieldsPage {
            name: String::new(),
            kind: FieldKind::Text,
            scope: Scope::Attendant,
            renaming: None,
            deleting: None,
        }
    }
}

impl FieldsPage {
    pub fn saved(&mut self) {
        *self = FieldsPage { kind: self.kind, scope: self.scope, ..FieldsPage::default() };
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        ui.add_space(8.0);
        ui.heading("Own fields");
        ui.label(
            "A field is a fact you want to keep that the spreadsheets do not have, like a blank column you add yourself. \
             Use it in the filters above every page, and in the pivot builder.",
        );
        ui.add_space(8.0);
        let mut out = None;
        scrolled(ui, "Own fields", |ui| {
            egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("Make a field");
                field(ui, "Field name", &mut self.name, 220.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("It holds");
                    for (kind, name) in KINDS {
                        ui.radio_value(&mut self.kind, kind, name);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("One answer for");
                    for s in SCOPES {
                        ui.radio_value(&mut self.scope, s, scope_name(s)).on_hover_text(scope_help(s));
                    }
                });
                ui.weak(scope_help(self.scope));
                let ok = !self.name.trim().is_empty() && !a.busy;
                if ui.add_enabled(ok, egui::Button::new("Make this field")).clicked() {
                    out = Some(Edit::AddField(self.name.trim().to_owned(), self.kind, self.scope));
                }
            });
            ui.add_space(8.0);
            for f in &a.books.extras.customs {
                egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(&f.name);
                    let kind = KINDS.iter().find(|(k, _)| *k == f.kind).map_or("", |(_, n)| n);
                    let n = a.books.extras.answers.get(&f.id).map_or(0, |a| a.len());
                    ui.label(format!("{kind}. {}. {} filled in.", scope_name(f.scope), count(n as u64)));
                    ui.weak(match f.scope {
                        Scope::Attendant => "Fill it in on an attendant's Info tab, or read it from a table.",
                        Scope::Site => "Fill it in on a site's Info tab, or read it from a table.",
                        Scope::Day => "Fill it in from the data table: click a record or a site day.",
                        Scope::Record => "Fill it in from the data table: click a record.",
                    });
                    ui.push_id(f.id, |ui| out = self.change(ui, a, f.id, &f.name, n).or(out.take()));
                });
                ui.add_space(8.0);
            }
        });
        out.map(|e| Go::Edit(vec![e]))
    }

    fn change(&mut self, ui: &mut Ui, a: Around<'_>, id: i64, name: &str, answers: usize) -> Option<Edit> {
        let mut out = None;
        ui.horizontal_wrapped(|ui| {
            if let Some((_, text)) = self.renaming.as_mut().filter(|(r, _)| *r == id) {
                field(ui, "New name", text, 200.0);
                let new = text.trim().to_owned();
                if ui.add_enabled(!new.is_empty() && !a.busy, egui::Button::new("Save the name")).clicked() {
                    out = Some(Edit::RenameField(id, new));
                }
                if ui.button("Cancel").clicked() {
                    self.renaming = None;
                }
            } else if self.deleting == Some(id) {
                ui.label(format!("Delete this field and its {} answers?", count(answers as u64)));
                if ui.add_enabled(!a.busy, egui::Button::new("Yes, delete it")).clicked() {
                    out = Some(Edit::DeleteField(id));
                }
                if ui.button("Keep it").clicked() {
                    self.deleting = None;
                }
            } else {
                if ui.button("Rename").clicked() {
                    self.renaming = Some((id, name.to_owned()));
                }
                if ui.button("Delete").clicked() {
                    self.deleting = Some(id);
                }
            }
        });
        out
    }
}

/// One row of training or site history, as typed.
#[derive(Clone, Default, PartialEq)]
struct Row {
    what: String,
    from: String,
    to: String,
}

impl Row {
    fn of(h: &Happening) -> Row {
        Row { what: h.what.clone(), from: typed_day(h.from), to: h.to.map(typed_day).unwrap_or_default() }
    }

    fn read(&self) -> Option<Happening> {
        let what = self.what.trim().to_owned();
        let to = if self.to.trim().is_empty() { None } else { Some(read_date(&self.to)?) };
        let from = read_date(&self.from)?;
        (!what.is_empty() && to.is_none_or(|t| t >= from)).then_some(Happening { what, from, to })
    }
}

/// Hire date, status, training and site history for one attendant.
#[derive(Default)]
pub struct InfoForm {
    made_for: Option<i64>,
    hired: String,
    status: Option<Status>,
    training: Vec<Row>,
    sites: Vec<Row>,
}

impl InfoForm {
    pub fn saved(&mut self) {
        self.made_for = None;
    }

    fn read(&self) -> Option<Info> {
        let hired = if self.hired.trim().is_empty() { None } else { Some(read_date(&self.hired)?) };
        let mut training = self.training.iter().map(Row::read).collect::<Option<Vec<_>>>()?;
        let mut sites = self.sites.iter().map(Row::read).collect::<Option<Vec<_>>>()?;
        training.sort_by_key(|h| h.from);
        sites.sort_by_key(|h| h.from);
        Some(Info { hired, status: self.status, training, sites })
    }

    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>, person: i64) -> Option<Edit> {
        let info = a.books.extras.info.get(&person).cloned().unwrap_or_default();
        if self.made_for != Some(person) {
            self.made_for = Some(person);
            self.hired = info.hired.map(typed_day).unwrap_or_default();
            self.status = info.status;
            self.training = info.training.iter().map(Row::of).collect();
            self.sites = info.sites.iter().map(Row::of).collect();
        }
        ui.strong("About this attendant");
        field(ui, "Hire date", &mut self.hired, 110.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Status");
            for (s, name) in [
                (None, "Not set"),
                (Some(Status::Active), "Active"),
                (Some(Status::OnLeave), "On leave"),
                (Some(Status::Left), "Left"),
            ] {
                ui.radio_value(&mut self.status, s, name);
            }
        });
        ui.add_space(6.0);
        ui.strong("Training");
        rows(ui, "Training", &mut self.training, false);
        ui.add_space(6.0);
        ui.strong("Site history");
        rows(ui, "Site", &mut self.sites, true);
        self.seen(ui, a, person);
        ui.add_space(6.0);
        let new = self.read();
        if new.is_none() {
            ui.label("Each row needs a name and a date such as 3/14/2024. A last day cannot come before the first.");
        }
        let can = new.as_ref().is_some_and(|n| *n != info) && !a.busy;
        let pressed = ui.add_enabled(can, egui::Button::new("Save this info")).clicked();
        new.filter(|_| pressed).map(|n| Edit::Info(person, n))
    }

    /// What the records themselves say, which is not the same as being assigned.
    fn seen(&self, ui: &mut Ui, a: Around<'_>, person: i64) {
        let mut spans = std::collections::BTreeMap::new();
        for r in a.books.records.iter().filter(|r| r.person == person) {
            let (first, last) = spans.entry(&r.site).or_insert((r.day, r.day));
            (*first, *last) = ((*first).min(r.day), (*last).max(r.day));
        }
        for (site, (first, last)) in spans {
            let day = |d: chrono::NaiveDate| d.format("%b %-d, %Y").to_string();
            ui.weak(format!("The records show {site} from {} to {}.", day(first), day(last)));
        }
    }
}

fn rows(ui: &mut Ui, what: &str, list: &mut Vec<Row>, has_end: bool) {
    let mut gone = None;
    for (i, row) in list.iter_mut().enumerate() {
        ui.push_id((what, i), |ui| {
            ui.horizontal_wrapped(|ui| {
                field(ui, what, &mut row.what, 180.0);
                field(ui, if has_end { "First day" } else { "Date" }, &mut row.from, 90.0);
                if has_end {
                    field(ui, "Last day", &mut row.to, 90.0).on_hover_text("Leave it empty if they are still there.");
                }
                if ui.button("Remove").clicked() {
                    gone = Some(i);
                }
            });
        });
    }
    if let Some(i) = gone {
        list.remove(i);
    }
    if ui.button(if has_end { "Add a site" } else { "Add training" }).clicked() {
        list.push(Row::default());
    }
}
