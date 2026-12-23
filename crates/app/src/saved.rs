//! Saved views: a page with its filters and choices, kept under a name.

use crate::compare;
use crate::dashboard::Page;
use crate::filters::menu;
use crate::views::Tab;
use crate::{lens, pivot};
use eframe::egui::{self, Ui};
use osd_engine::{Books, Filter, name_key};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Records opened from a number, within the filter in use.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Drill {
    pub title: String,
    pub filters: Vec<Filter>,
}

/// How a table is sorted: the column, and whether the biggest comes first.
pub type Sort = Option<(String, bool)>;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub page: Page,
    pub came_from: Option<Page>,
    pub filter: Filter,
    pub person: Option<i64>,
    pub site: Option<String>,
    pub tab: Tab,
    pub drill: Option<Drill>,
    pub receipts: bool,
    pub lens: lens::Picks,
    pub compare: compare::Picks,
    pub pivot: pivot::Picks,
    pub sorts: BTreeMap<String, Sort>,
    /// Attendants by site and name. Their numbers can change when files are
    /// taken out and imported again, and names do not.
    pub names: BTreeMap<i64, (String, String)>,
}

impl Saved {
    fn filters(&self) -> impl Iterator<Item = &Filter> {
        std::iter::once(&self.filter).chain(self.drill.iter().flat_map(|d| &d.filters))
    }

    /// Call before saving.
    pub fn note_names(&mut self, books: &Books) {
        let mut used: HashSet<i64> = self.filters().flat_map(|f| f.people.iter().copied()).collect();
        used.extend(self.person);
        used.extend(&self.compare.people);
        for (person, site, name) in everyone(books) {
            if used.remove(&person) {
                self.names.insert(person, (site.to_owned(), name.to_owned()));
            }
        }
    }

    /// Points it at the attendants and sites in the data now. Fails if it would
    /// otherwise show far more than was saved, and says how many are missing.
    fn settle(mut self, books: &Books) -> Result<(Saved, usize), String> {
        let mut now: HashMap<(&str, String), i64> = HashMap::new();
        let mut sites: HashSet<&str> = books.receipts.iter().map(|r| r.site.as_str()).collect();
        sites.extend(books.extras.volumes.iter().map(|v| v.site.as_str()));
        if self.names.is_empty() {
            sites.extend(books.records.iter().map(|r| r.site.as_str()));
        } else {
            let wanted: HashSet<_> = self.names.values().map(|(_, n)| name_key(n)).collect();
            let mut keys: HashMap<&str, String> = HashMap::new();
            for (person, site, name) in everyone(books) {
                sites.insert(site);
                let key = keys.entry(name).or_insert_with(|| name_key(name));
                if wanted.contains(key) {
                    now.entry((site, key.clone())).or_insert(person);
                }
            }
        }
        let names = std::mem::take(&mut self.names);
        let person = |id: i64| names.get(&id).and_then(|(s, n)| now.get(&(s.as_str(), name_key(n))).copied());
        let gone = "None of the attendants or sites it shows are in the data now.";
        let mut missing = 0;
        let drills = self.drill.iter_mut().flat_map(|d| &mut d.filters);
        for f in std::iter::once(&mut self.filter).chain(drills) {
            if f.fields.keys().any(|id| books.extras.custom(*id).is_none()) {
                return Err("It uses one of your own fields that was deleted.".to_owned());
            }
            let (people, places) = (f.people.len(), f.sites.len());
            f.people = f.people.iter().filter_map(|p| person(*p)).collect();
            f.sites.retain(|s| sites.contains(s.as_str()));
            if people > 0 && f.people.is_empty() || places > 0 && f.sites.is_empty() {
                return Err(gone.to_owned());
            }
            missing += people.saturating_sub(f.people.len()) + places - f.sites.len();
        }
        if let Some(id) = self.person {
            self.person = Some(person(id).ok_or(gone)?);
        }
        if self.site.as_ref().is_some_and(|s| !sites.contains(s.as_str())) {
            return Err(gone.to_owned());
        }
        if !self.pivot.keep_known(books) && self.page == Page::Pivot {
            return Err("It uses one of your own fields that was deleted.".to_owned());
        }
        let picks = &mut self.compare;
        let before = picks.people.len() + picks.sites.len();
        picks.people = picks.people.iter().filter_map(|p| person(*p)).collect();
        picks.sites.retain(|s| sites.contains(s.as_str()));
        if self.page == Page::Compare {
            missing += before - picks.people.len() - picks.sites.len();
        }
        Ok((self, missing))
    }

    /// Everything that narrows its records.
    pub fn narrowed_by(&self) -> Vec<Filter> {
        let own = self.person.map(Filter::person).or(self.site.as_deref().map(Filter::site));
        let own = own.filter(|_| matches!(self.page, Page::Attendants | Page::Sites));
        let drill = self.drill.iter().flat_map(|d| d.filters.clone());
        std::iter::once(self.filter.clone()).chain(own).chain(drill).filter(|f| !f.is_empty()).collect()
    }
}

/// Everyone with a record or a count, as (person, site, name).
fn everyone(books: &Books) -> impl Iterator<Item = (i64, &str, &str)> {
    let records = books.records.iter().map(|r| (r.person, r.site.as_str(), r.attendant.as_str()));
    let counts = books.extras.volumes.iter();
    records.chain(counts.filter_map(|v| Some((v.person?, v.site.as_str(), v.attendant.as_str()))))
}

/// One saved view, ready to open, or why it cannot be.
pub struct Named {
    pub name: String,
    pub view: Result<(Saved, usize), String>,
}

pub fn read(list: &[(String, String)], books: &Books) -> Vec<Named> {
    let read = |json: &str| match serde_json::from_str::<Saved>(json) {
        Ok(saved) => saved.settle(books),
        Err(_) => Err("A different version of the app saved it, and this one cannot read it.".to_owned()),
    };
    list.iter().map(|(name, json)| Named { name: name.clone(), view: read(json) }).collect()
}

pub enum Action {
    Save(String),
    Open(usize),
    Delete(String),
}

/// The menu above the list of pages.
#[derive(Default)]
pub struct Shelf {
    pub list: Vec<Named>,
    name: String,
    /// Asking whether to delete this one.
    deleting: Option<String>,
}

impl Shelf {
    pub fn show(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        menu(ui, "Saved views", |ui| {
            ui.set_min_width(260.0);
            ui.horizontal(|ui| {
                let label = ui.label("Name");
                let edit = egui::TextEdit::singleline(&mut self.name).char_limit(60).desired_width(200.0);
                ui.add(edit).labelled_by(label.id);
            });
            let name = self.name.trim();
            let taken = self.list.iter().find(|n| n.name.to_lowercase() == name.to_lowercase());
            if let Some(n) = taken {
                ui.label(format!("“{}” is already saved.", n.name));
            }
            let text = if taken.is_some() { "Replace it with what is on screen" } else { "Save what is on screen" };
            if ui.add_enabled(!name.is_empty() && !busy, egui::Button::new(text)).clicked() {
                action = Some(Action::Save(name.to_owned()));
                self.name.clear();
                ui.close();
            }
            ui.separator();
            if self.list.is_empty() {
                ui.set_max_width(300.0);
                ui.weak("A saved view keeps the page, its filters and your choices, so you can open them again.");
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (i, n) in self.list.iter().enumerate() {
                    if self.deleting.as_ref() == Some(&n.name) {
                        ui.label(format!("Delete “{}”? Your records stay.", n.name));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!busy, egui::Button::new("Yes, delete it")).clicked() {
                                action = Some(Action::Delete(n.name.clone()));
                                self.deleting = None;
                            }
                            if ui.button("Keep it").clicked() {
                                self.deleting = None;
                            }
                        });
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let open = ui.add_enabled(n.view.is_ok(), egui::Button::new(&n.name));
                        let open = match &n.view {
                            Ok(_) => open.on_hover_text("Open this view"),
                            Err(why) => open.on_disabled_hover_text(why),
                        };
                        if open.clicked() {
                            action = Some(Action::Open(i));
                            ui.close();
                        }
                        let delete = ui.add(egui::Button::new("Delete").frame(false));
                        let label = format!("Delete {}", n.name);
                        delete.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                        if delete.clicked() {
                            self.deleting = Some(n.name.clone());
                        }
                    });
                }
            });
        });
        action
    }
}
