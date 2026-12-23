//! The filter bar above the views. Every view obeys it.

use crate::look::count;
use chrono::{Datelike, Months, NaiveDate};
use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::{self, PopupCloseBehavior, Ui};
use osd_engine::{Books, Cents, Custom, FieldKind, Filter, Kind, Rule, Val, read_date};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What there is to choose from.
#[derive(Default)]
pub struct Choices {
    pub sites: Vec<String>,
    /// Sorted by name. The site is added where two people share a name.
    pub people: Vec<(i64, String)>,
    pub years: BTreeSet<i32>,
    pub last: Option<NaiveDate>,
    /// Who is known at which site.
    homes: BTreeSet<(i64, String)>,
    /// The user's own fields, each with the answers given so far.
    pub fields: Vec<(Custom, BTreeSet<Val>)>,
}

impl Choices {
    pub fn of(books: &Books) -> Choices {
        let mut people: BTreeMap<i64, (&str, &str)> = BTreeMap::new();
        let mut sites = BTreeSet::new();
        let mut years = BTreeSet::new();
        let mut homes = BTreeSet::new();
        let mut at = BTreeSet::new();
        for r in &books.records {
            people.entry(r.person).or_insert((&r.attendant, &r.site));
            sites.insert(r.site.as_str());
            at.insert((r.person, r.site.as_str()));
            years.insert(r.day.year());
        }
        sites.extend(books.receipts.iter().map(|r| r.site.as_str()));
        for v in &books.extras.volumes {
            sites.insert(&v.site);
            if let Some(p) = v.person {
                people.entry(p).or_insert((&v.attendant, &v.site));
                at.insert((p, v.site.as_str()));
            }
        }
        homes.extend(at.into_iter().map(|(p, s)| (p, s.to_owned())));
        let answers = |f: &Custom| books.extras.answers.get(&f.id).into_iter().flatten().map(|(_, a)| a.val.clone());
        let mut shared: HashMap<String, usize> = HashMap::new();
        for (name, _) in people.values() {
            *shared.entry(name.to_lowercase()).or_default() += 1;
        }
        let mut people: Vec<_> = people
            .into_iter()
            .map(|(id, (name, site))| {
                let twice = shared[&name.to_lowercase()] > 1;
                (id, if twice { format!("{name} ({site})") } else { name.to_owned() })
            })
            .collect();
        people.sort_by_cached_key(|(id, name)| (name.to_lowercase(), *id));
        Choices {
            sites: sites.into_iter().map(str::to_owned).collect(),
            people,
            years,
            last: books.records.iter().map(|r| r.day).max(),
            homes,
            fields: books.extras.customs.iter().map(|f| (f.clone(), answers(f).collect())).collect(),
        }
    }

    pub fn is_at(&self, person: i64, site: &str) -> bool {
        self.homes.contains(&(person, site.to_owned()))
    }

    pub fn field(&self, id: i64) -> Option<&Custom> {
        self.fields.iter().map(|(f, _)| f).find(|f| f.id == id)
    }

    pub fn person(&self, id: i64) -> Option<&str> {
        self.people.iter().find(|(p, _)| *p == id).map(|(_, name)| name.as_str())
    }
}

#[derive(Default)]
pub struct FilterBar {
    pub filter: Filter,
    from: String,
    to: String,
    least: String,
    most: String,
    find: String,
    /// What was typed for the ends of a range, by field.
    ends: BTreeMap<i64, [String; 2]>,
}

pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const KINDS: [(Kind, &str, &str); 5] = [
    (Kind::All, "All records", "Every figure, including 0.00."),
    (Kind::Errors, "Errors only", "Every figure that is not 0.00."),
    (Kind::Overs, "Overs only", ""),
    (Kind::Shorts, "Shorts only", ""),
    (Kind::Clean, "No error", "Figures of 0.00. Blank cells have no record."),
];

impl FilterBar {
    pub fn clear(&mut self) {
        *self = FilterBar::default();
    }

    pub fn set(&mut self, filter: Filter) {
        let day = |d: Option<NaiveDate>| d.map(typed_date).unwrap_or_default();
        let cents = |c: Option<Cents>| c.map(|c| c.to_string()).unwrap_or_default();
        let end = |v: &Option<Val>| v.as_ref().map(Val::to_string).unwrap_or_default();
        let ends = filter.fields.iter().map(|(id, r)| (*id, [end(&r.from), end(&r.to)])).collect();
        *self = FilterBar {
            ends,
            from: day(filter.from),
            to: day(filter.to),
            least: cents(filter.least),
            most: cents(filter.most),
            find: String::new(),
            filter,
        };
    }

    /// Lets go of sites and people that are no longer there.
    pub fn keep_known(&mut self, choices: &Choices) {
        self.filter.sites.retain(|s| choices.sites.contains(s));
        self.filter.people.retain(|p| choices.person(*p).is_some());
        self.filter.fields.retain(|id, _| choices.field(*id).is_some());
    }

    /// Returns true if the filter changed.
    pub fn show(&mut self, ui: &mut Ui, choices: &Choices, in_view: usize, all: usize) -> bool {
        let before = self.filter.clone();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let text = pick_text(self.filter.sites.len(), "All sites", "sites", || {
                self.filter.sites.first().cloned().unwrap_or_default()
            });
            menu(ui, &text, |ui| {
                for site in &choices.sites {
                    tick(ui, &mut self.filter.sites, site, site);
                }
                none_button(ui, "All sites", &mut self.filter.sites);
            });
            let text = pick_text(self.filter.people.len(), "All attendants", "attendants", || {
                let one = self.filter.people.first().and_then(|p| choices.person(*p));
                one.unwrap_or_default().to_owned()
            });
            menu(ui, &text, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label("Find");
                    ui.add(egui::TextEdit::singleline(&mut self.find).desired_width(180.0)).labelled_by(label.id);
                });
                let find = self.find.trim().to_lowercase();
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (id, name) in choices.people.iter().filter(|(_, n)| n.to_lowercase().contains(&find)) {
                        tick(ui, &mut self.filter.people, id, name);
                    }
                });
                none_button(ui, "All attendants", &mut self.filter.people);
            });
            self.show_dates(ui, choices);
            let text = self.weekdays_text();
            menu(ui, &text, |ui| {
                for (on, name) in self.filter.weekdays.iter_mut().zip(WEEKDAYS) {
                    ui.checkbox(on, name);
                }
            });
            let text = self.kind_text();
            menu(ui, text, |ui| {
                for (kind, name, help) in KINDS {
                    let r = ui.radio_value(&mut self.filter.kind, kind, name);
                    if !help.is_empty() {
                        r.on_hover_text(help);
                    }
                }
            });
            self.show_amounts(ui);
            let text = match self.filter.commented {
                None => "Comments: any",
                Some(true) => "With a comment",
                Some(false) => "Without a comment",
            };
            menu(ui, text, |ui| {
                ui.radio_value(&mut self.filter.commented, None, "With or without comments");
                ui.radio_value(&mut self.filter.commented, Some(true), "With a comment");
                ui.radio_value(&mut self.filter.commented, Some(false), "Without a comment");
                ui.weak("Notes you added count too.");
            });
            if !choices.fields.is_empty() {
                self.show_fields(ui, choices);
            }
            if !self.filter.is_empty() && ui.button("Clear filters").clicked() {
                self.clear();
            }
            let text = if in_view == all {
                format!("{} records", count(all as u64))
            } else {
                format!("{} of {} records", count(in_view as u64), count(all as u64))
            };
            ui.add(egui::Label::new(egui::RichText::new(text).weak()).extend());
        });
        ui.add_space(4.0);
        self.filter != before
    }

    pub fn dates_text(&self) -> String {
        let short = |d: NaiveDate| d.format("%b %-d, %Y").to_string();
        match (self.filter.from, self.filter.to) {
            (None, None) => "Any date".to_owned(),
            (Some(a), None) => format!("From {}", short(a)),
            (None, Some(b)) => format!("Up to {}", short(b)),
            (Some(a), Some(b)) if a == b => short(a),
            (Some(a), Some(b)) => format!("{} to {}", short(a), short(b)),
        }
    }

    fn weekdays_text(&self) -> String {
        let ticked: Vec<_> = (0..7).filter(|d| self.filter.weekdays[*d]).collect();
        match ticked[..] {
            [] => "Any weekday".to_owned(),
            [one] => format!("{}s", WEEKDAYS[one]),
            _ => ticked.iter().map(|d| &WEEKDAYS[*d][..3]).collect::<Vec<_>>().join(", "),
        }
    }

    fn kind_text(&self) -> &'static str {
        KINDS.iter().find(|(k, ..)| *k == self.filter.kind).map_or("", |(_, name, _)| name)
    }

    fn amounts_text(&self) -> String {
        match (self.filter.least, self.filter.most) {
            (None, None) => "Any amount".to_owned(),
            (Some(a), None) => format!("{a} or more"),
            (None, Some(b)) => format!("{b} or less"),
            (Some(a), Some(b)) => format!("{a} to {b}"),
        }
    }

    /// The filters in use, one to a line, with every choice named.
    pub fn told(&self, choices: &Choices) -> Vec<String> {
        let f = &self.filter;
        let mut out = Vec::new();
        if !f.sites.is_empty() {
            out.push(format!("Sites: {}.", f.sites.iter().map(String::as_str).collect::<Vec<_>>().join(", ")));
        }
        if !f.people.is_empty() {
            let names: Vec<_> = f.people.iter().filter_map(|p| choices.person(*p)).collect();
            out.push(format!("Attendants: {}.", names.join(", ")));
        }
        if f.from.is_some() || f.to.is_some() {
            out.push(format!("Dates: {}.", self.dates_text()));
        }
        if f.weekdays.contains(&true) {
            out.push(format!("Weekdays: {}.", self.weekdays_text()));
        }
        if f.kind != Kind::All {
            out.push(format!("Records: {}.", self.kind_text()));
        }
        if f.least.is_some() || f.most.is_some() {
            out.push(format!("Size of the amount: {}.", self.amounts_text()));
        }
        if let Some(with) = f.commented {
            out.push(if with { "Only records with a comment." } else { "Only records without a comment." }.to_owned());
        }
        for (id, rule) in f.fields.iter().filter(|(_, r)| !r.is_empty()) {
            let name = choices.field(*id).map_or("", |f| &f.name);
            out.push(format!("{name}: {}.", rule_parts(rule).join(" or ")));
        }
        if out.is_empty() {
            out.push("No filters are in use.".to_owned());
        }
        out
    }

    fn show_dates(&mut self, ui: &mut Ui, choices: &Choices) {
        let text = self.dates_text();
        menu(ui, &text, |ui| {
            let mut span = None;
            ui.horizontal(|ui| {
                if ui.button("Any date").clicked() {
                    span = Some((None, None));
                }
                if let Some(last) = choices.last {
                    if ui.button("Newest month").on_hover_text("The latest month with records.").clicked() {
                        span = Some((last.with_day(1), Some(last)));
                    }
                    if ui.button("Last 12 months").on_hover_text("Up to the newest record.").clicked() {
                        let start = last.checked_sub_months(Months::new(12)).and_then(|d| d.succ_opt());
                        span = Some((start, Some(last)));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(320.0);
                for year in choices.years.iter().rev() {
                    if ui.button(year.to_string()).clicked() {
                        span = Some((NaiveDate::from_ymd_opt(*year, 1, 1), NaiveDate::from_ymd_opt(*year, 12, 31)));
                    }
                }
            });
            if let Some((from, to)) = span {
                (self.filter.from, self.filter.to) = (from, to);
                let typed = |d: Option<NaiveDate>| d.map(typed_date).unwrap_or_default();
                (self.from, self.to) = (typed(from), typed(to));
            }
            text_limit(ui, "From", &mut self.from, &mut self.filter.from, read_date, "a date such as 3/14/2024");
            text_limit(ui, "To", &mut self.to, &mut self.filter.to, read_date, "a date such as 3/14/2024");
            if self.filter.from.zip(self.filter.to).is_some_and(|(a, b)| a > b) {
                ui.label("The first date is after the last one, so nothing matches.");
            }
        });
    }

    fn show_fields(&mut self, ui: &mut Ui, choices: &Choices) {
        let used: Vec<_> = self.filter.fields.iter().filter(|(_, r)| !r.is_empty()).collect();
        let text = match used[..] {
            [] => "Own fields: any".to_owned(),
            [(id, r)] => format!("{}: {}", choices.field(*id).map_or("", |f| &f.name), rule_text(r)),
            _ => format!("{} own fields", used.len()),
        };
        menu(ui, &text, |ui| {
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (f, answers) in &choices.fields {
                    ui.push_id(f.id, |ui| self.show_field(ui, f, answers));
                    ui.separator();
                }
            });
        });
    }

    fn show_field(&mut self, ui: &mut Ui, f: &Custom, answers: &BTreeSet<Val>) {
        let mut rule = self.filter.fields.remove(&f.id).unwrap_or_else(|| Rule::new(f.scope));
        ui.strong(&f.name);
        if matches!(f.kind, FieldKind::Number | FieldKind::Date) {
            let ends = self.ends.entry(f.id).or_default();
            let wanted = if f.kind == FieldKind::Date { "a date such as 3/14/2024" } else { "a number such as 2.5" };
            let [from, to] = ends;
            let read = |t: &str| Val::parse(f.kind, t);
            text_limit(ui, "From", from, &mut rule.from, read, wanted);
            text_limit(ui, "To", to, &mut rule.to, read, wanted);
        } else {
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                for v in answers {
                    tick(ui, &mut rule.among, v, &v.to_string());
                }
            });
        }
        ui.checkbox(&mut rule.blank, "Nothing filled in");
        if !rule.is_empty() {
            self.filter.fields.insert(f.id, rule);
        }
    }

    fn show_amounts(&mut self, ui: &mut Ui) {
        let text = self.amounts_text();
        menu(ui, &text, |ui| {
            ui.label("Size of the amount, over or short");
            let read = |t: &str| Cents::parse(t).ok().filter(|c| !c.is_short());
            text_limit(ui, "At least", &mut self.least, &mut self.filter.least, read, "an amount such as 5.00");
            text_limit(ui, "At most", &mut self.most, &mut self.filter.most, read, "an amount such as 5.00");
            if self.filter.least.zip(self.filter.most).is_some_and(|(a, b)| a > b) {
                ui.label("The smallest is more than the largest, so nothing matches.");
            }
        });
    }
}

/// A date as someone would type it.
fn typed_date(d: NaiveDate) -> String {
    d.format("%-m/%-d/%Y").to_string()
}

fn rule_text(r: &Rule) -> String {
    let parts = rule_parts(r);
    if parts.len() > 2 { format!("{} choices", parts.len()) } else { parts.join(" or ") }
}

fn rule_parts(r: &Rule) -> Vec<String> {
    let end = |v: &Option<Val>| v.as_ref().map(Val::to_string);
    let mut parts: Vec<String> = r.among.iter().map(Val::to_string).collect();
    match (end(&r.from), end(&r.to)) {
        (Some(a), Some(b)) => parts.push(format!("{a} to {b}")),
        (Some(a), None) => parts.push(format!("{a} or more")),
        (None, Some(b)) => parts.push(format!("up to {b}")),
        (None, None) => {}
    }
    if r.blank {
        parts.push("not filled in".to_owned());
    }
    parts
}

pub fn text_limit<T>(
    ui: &mut Ui,
    name: &str,
    text: &mut String,
    limit: &mut Option<T>,
    read: impl Fn(&str) -> Option<T>,
    wanted: &str,
) {
    ui.horizontal(|ui| {
        let label = ui.add_sized([60.0, 20.0], egui::Label::new(name));
        let edit = ui.add(egui::TextEdit::singleline(text).desired_width(120.0)).labelled_by(label.id);
        if edit.changed() {
            *limit = read(text);
        }
        if !text.trim().is_empty() && limit.is_none() {
            ui.label(format!("Type {wanted}."));
        }
    });
}

pub fn menu(ui: &mut Ui, text: &str, content: impl FnOnce(&mut Ui)) {
    let config = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::new(format!("{text} ▼")).config(config).ui(ui, content);
}

fn pick_text(n: usize, all: &str, many: &str, one: impl FnOnce() -> String) -> String {
    match n {
        0 => all.to_owned(),
        1 => one(),
        _ => format!("{n} {many}"),
    }
}

fn tick<T: Ord + Clone>(ui: &mut Ui, set: &mut BTreeSet<T>, item: &T, name: &str) {
    let mut on = set.contains(item);
    if ui.checkbox(&mut on, name).changed() {
        if on {
            set.insert(item.clone());
        } else {
            set.remove(item);
        }
    }
}

fn none_button<T>(ui: &mut Ui, name: &str, set: &mut BTreeSet<T>) {
    if ui.add_enabled(!set.is_empty(), egui::Button::new(name)).clicked() {
        set.clear();
    }
}
