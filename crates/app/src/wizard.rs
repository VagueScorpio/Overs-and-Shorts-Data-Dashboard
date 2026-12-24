//! The import wizard: show how the sheet is laid out, check it, bring it in.
//! It draws and remembers choices. The dashboard does the actual work.

use crate::catch;
use crate::look::{amount_color, count};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Ui, pos2, vec2};
use osd_import::{
    Book, Choices, Cols, Level, MonthRule, Profile, Reading, Rows, SiteName, SiteRule, Tab, Value, names, profile, show,
};
use osd_storage::{Change, Changes, NameAnswer};
use std::collections::BTreeSet;
use std::sync::Arc;

pub enum Action {
    Close,
    Check,
    Compare,
    Import,
    SaveProfile,
    DeleteProfile,
    OpenProfile,
    ExportProfile,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Layout,
    Check,
    Confirm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Dates,
    Names,
    People,
    Days,
    Net,
    Shorts,
    Overs,
    Cash,
    Cards,
}

impl Tool {
    const ALL: [Tool; 9] = [
        Tool::Dates,
        Tool::Names,
        Tool::People,
        Tool::Days,
        Tool::Net,
        Tool::Shorts,
        Tool::Overs,
        Tool::Cash,
        Tool::Cards,
    ];
    fn name(self) -> &'static str {
        match self {
            Tool::Dates => "Date column",
            Tool::Names => "Name rows",
            Tool::People => "Attendant columns",
            Tool::Days => "Daily rows",
            Tool::Net => "Net total row",
            Tool::Shorts => "Shorts total row",
            Tool::Overs => "Overs total row",
            Tool::Cash => "Cash column",
            Tool::Cards => "Card columns",
        }
    }
    fn help(self) -> &'static str {
        match self {
            Tool::Dates => "The column that holds the date, or the day number.",
            Tool::Names => "The row or rows above the figures with attendant names. Several rows join into one name.",
            Tool::People => "One column for each attendant. Columns with no name are skipped.",
            Tool::Days => "The rows with one day each. Leave the totals out.",
            Tool::Net => "Optional. The app adds up the days itself and reports any total that differs.",
            Tool::Shorts => "Optional. Checked against the short days.",
            Tool::Overs => "Optional. Checked against the over days.",
            Tool::Cash => "Optional. The site's cash for the day.",
            Tool::Cards => "Optional. The site's card totals. Several columns are added together.",
        }
    }
    fn picks_columns(self) -> bool {
        matches!(self, Tool::Dates | Tool::People | Tool::Cash | Tool::Cards)
    }
    fn only_one(self) -> bool {
        matches!(self, Tool::Dates | Tool::Net | Tool::Shorts | Tool::Overs | Tool::Cash)
    }
    fn color(self) -> Color32 {
        let (r, g, b) = match self {
            Tool::Dates => (90, 140, 255),
            Tool::Names => (170, 110, 240),
            Tool::People => (40, 170, 140),
            Tool::Days => (240, 180, 40),
            Tool::Net => (240, 120, 60),
            Tool::Shorts => (225, 80, 100),
            Tool::Overs => (120, 175, 60),
            Tool::Cash => (0, 165, 205),
            Tool::Cards => (205, 105, 190),
        };
        Color32::from_rgb(r, g, b)
    }
    fn cols(self, p: &mut Profile) -> &mut Cols {
        match self {
            Tool::Dates => &mut p.date_column,
            Tool::People => &mut p.attendant_columns,
            Tool::Cash => &mut p.cash_column,
            _ => &mut p.card_columns,
        }
    }
    fn rows(self, p: &mut Profile) -> &mut Rows {
        match self {
            Tool::Names => &mut p.name_rows,
            Tool::Days => &mut p.day_rows,
            Tool::Net => &mut p.net_row,
            Tool::Shorts => &mut p.shorts_row,
            _ => &mut p.overs_row,
        }
    }
    fn text(self, p: &mut Profile) -> String {
        if self.picks_columns() { self.cols(p).to_string() } else { self.rows(p).to_string() }
    }
    /// False if the text cannot be understood. The profile is then unchanged.
    fn set_text(self, p: &mut Profile, text: &str) -> bool {
        if self.picks_columns() {
            Cols::parse(text).map(|c| *self.cols(p) = c).is_some()
        } else {
            Rows::parse(text).map(|r| *self.rows(p) = r).is_some()
        }
    }
    fn picked(self, p: &mut Profile) -> BTreeSet<u32> {
        if self.picks_columns() {
            self.cols(p).0.iter().map(|c| u32::from(*c)).collect()
        } else {
            self.rows(p).0.clone()
        }
    }
    fn set_picked(self, p: &mut Profile, picked: BTreeSet<u32>) {
        if self.picks_columns() {
            self.cols(p).0 = picked.into_iter().map(|c| c as u16).collect();
        } else {
            self.rows(p).0 = picked;
        }
    }
}

/// "Are these two names the same person?"
#[derive(Clone, Debug)]
pub struct Question {
    pub site: String,
    pub name: String,
    pub other: String,
    pub same: Option<bool>,
}

/// Pairs worth asking about: at least one of the two is new to the app.
/// `known` and `different` come from the database.
pub fn questions(
    reading: &Reading,
    known: &[(String, String)],
    different: &[(String, String, String)],
) -> Vec<Question> {
    use osd_engine::name_key;
    let mut have: Vec<(String, String)> = known.to_vec();
    let mut seen: BTreeSet<(String, String)> = known.iter().map(|(s, n)| (name_key(s), name_key(n))).collect();
    let settled: BTreeSet<(String, String, String)> = different
        .iter()
        .flat_map(|(s, a, b)| {
            let (s, a, b) = (name_key(s), name_key(a), name_key(b));
            [(s.clone(), a.clone(), b.clone()), (s, b, a)]
        })
        .collect();
    let mut out = Vec::new();
    for e in &reading.data.entries {
        let key = (name_key(&e.site), name_key(&e.attendant));
        if !seen.insert(key.clone()) {
            continue;
        }
        for (site, other) in &have {
            let pair = (key.0.clone(), key.1.clone(), name_key(other));
            if name_key(site) == key.0 && names::similar(&e.attendant, other) && !settled.contains(&pair) {
                out.push(Question { site: site.clone(), name: e.attendant.clone(), other: other.clone(), same: None });
            }
        }
        have.push((e.site.clone(), e.attendant.clone()));
    }
    out
}

pub struct Checked {
    pub reading: Arc<Reading>,
    pub questions: Vec<Question>,
}

struct Drag {
    from: u32,
    base: BTreeSet<u32>,
}

pub struct Wizard {
    pub books: Arc<Vec<Book>>,
    /// Files that could not be read, and why.
    pub failed: Vec<(String, String)>,
    /// Files imported before, and when.
    pub before: Vec<(String, String)>,
    pub step: Step,
    pub profile: Profile,
    pub saved: Vec<(String, String)>,
    pub choices: Choices,
    pub checked: Option<Checked>,
    pub changes: Option<Changes>,
    pub keep_missing: bool,
    pub has_sample: bool,
    pub drop_sample: bool,
    texts: [String; 9],
    tool: Tool,
    drag: Option<Drag>,
    /// The file and tab in the preview.
    at: (usize, usize),
    year: String,
    level: Option<Level>,
    confirm_delete: bool,
}

pub const EXAMPLE: &str = "Example layout";

impl Wizard {
    pub fn new(books: Vec<Book>, failed: Vec<(String, String)>, before: Vec<(String, String)>) -> Wizard {
        let mut w = Wizard {
            books: Arc::new(books),
            failed,
            before,
            step: Step::Layout,
            profile: Profile::example(),
            saved: Vec::new(),
            choices: Choices::default(),
            checked: None,
            changes: None,
            keep_missing: false,
            has_sample: false,
            drop_sample: true,
            texts: Default::default(),
            tool: Tool::Dates,
            drag: None,
            at: (0, 0),
            year: String::new(),
            level: None,
            confirm_delete: false,
        };
        w.at.0 = w.books.iter().position(|b| !b.tabs.is_empty()).unwrap_or(0);
        w.use_profile(Profile::example());
        w
    }

    pub fn use_profile(&mut self, p: Profile) {
        self.profile = p;
        self.suggest_sites();
        self.texts = Tool::ALL.map(|t| t.text(&mut self.profile));
        self.confirm_delete = false;
    }

    /// Lists the tab prefixes found, for the user to name. It fills in the
    /// text only. Which site each one means is the user's call.
    fn suggest_sites(&mut self) {
        if let SiteRule::TabPrefix(sites) = &mut self.profile.sites
            && sites.is_empty()
        {
            let found: BTreeSet<&str> =
                self.books.iter().flat_map(|b| &b.tabs).map(|t| profile::tab_prefix(&t.name)).collect();
            sites.extend(
                found.into_iter().filter(|p| !p.is_empty()).map(|p| SiteName { text: p.into(), site: String::new() }),
            );
        }
    }

    pub fn answers(&self) -> Vec<NameAnswer> {
        let asked = self.checked.iter().flat_map(|c| &c.questions);
        asked
            .filter_map(|q| {
                Some(NameAnswer { site: q.site.clone(), name: q.name.clone(), other: q.other.clone(), same: q.same? })
            })
            .collect()
    }

    fn problems(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (tool, text) in Tool::ALL.iter().zip(&self.texts) {
            let ok = if tool.picks_columns() { Cols::parse(text).is_some() } else { Rows::parse(text).is_some() };
            if !ok {
                let hint = if tool.picks_columns() { "columns, such as B-W" } else { "rows, such as 5-35" };
                out.push(format!("{}: type {hint}.", tool.name()));
            }
        }
        out.extend(self.profile.problems());
        if self.profile.sites == SiteRule::Chosen && self.choices.site.trim().is_empty() {
            out.push("Type the site these files belong to.".to_owned());
        }
        if !self.year.trim().is_empty() && self.choices.year.is_none() {
            out.push("The year must be four digits.".to_owned());
        }
        if self.books.iter().all(|b| b.tabs.is_empty()) {
            out.push("There is nothing to import.".to_owned());
        }
        out
    }

    pub fn show(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading("Import");
            ui.add_space(12.0);
            for (step, name) in [(Step::Layout, "1. Layout"), (Step::Check, "2. Check"), (Step::Confirm, "3. Import")] {
                let text = RichText::new(name);
                ui.label(if step == self.step { text.strong().underline() } else { text.weak() });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new("Close")).clicked() {
                    action = Some(Action::Close);
                }
            });
        });
        for (file, why) in &self.failed {
            ui.colored_label(ui.visuals().warn_fg_color, format!("{file}: {why}"));
        }
        ui.separator();
        let next = match self.step {
            Step::Layout => self.show_layout(ui, busy),
            Step::Check => self.show_check(ui, busy),
            Step::Confirm => self.show_confirm(ui, busy),
        };
        action.or(next)
    }

    fn show_layout(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        let problems = self.problems();
        egui::Panel::bottom("layout-next").resizable(false).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(problems.is_empty() && !busy, egui::Button::new("Check the files")).clicked() {
                    action = Some(Action::Check);
                }
                if let Some(first) = problems.first() {
                    let more =
                        if problems.len() > 1 { format!(" ({} more)", problems.len() - 1) } else { String::new() };
                    ui.label(format!("{first}{more}")).on_hover_text(problems.join("\n"));
                }
            });
            ui.add_space(6.0);
        });
        egui::Panel::left("layout-tools").resizable(false).exact_size(318.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let next = self.show_profile_picker(ui, busy);
                action = action.take().or(next);
                ui.add_space(8.0);
                ui.strong("Where things are");
                ui.weak("Pick a part, then click or drag on the sheet. Or type it here.");
                ui.add_space(4.0);
                self.show_tools(ui);
                ui.add_space(10.0);
                self.show_sites(ui);
                ui.add_space(10.0);
                self.show_month(ui);
                ui.add_space(10.0);
                ui.strong("Meaning");
                ui.checkbox(&mut self.profile.blank_means_no_error, "A blank cell means no error")
                    .on_hover_text("Untick this to have every blank listed in the checks.");
                ui.checkbox(&mut self.profile.zero_means_no_error, "0.00 means no error")
                    .on_hover_text("Untick this to have every 0.00 listed in the checks.");
                ui.add_space(8.0);
            });
        });
        egui::CentralPanel::default().show(ui, |ui| self.show_preview(ui));
        action
    }

    fn show_profile_picker(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        let mut chosen = None;
        let title = ui.strong("Layout profile");
        ui.horizontal(|ui| {
            let list = egui::ComboBox::from_id_salt("profile")
                .selected_text(if self.saved.iter().any(|(n, _)| n == self.profile.name.trim()) {
                    self.profile.name.trim()
                } else {
                    "Choose a layout…"
                })
                .width(150.0)
                .truncate()
                .show_ui(ui, |ui| {
                    if ui.selectable_label(false, EXAMPLE).clicked() {
                        chosen = Some(Profile::example());
                    }
                    if ui.selectable_label(false, "Start from nothing").clicked() {
                        chosen = Some(Profile::blank());
                    }
                    for (name, json) in &self.saved {
                        if ui.selectable_label(self.profile.name == *name, name).clicked() {
                            match Profile::from_json(json) {
                                Ok(p) => chosen = Some(p),
                                Err(e) => self.failed.push((name.clone(), e)),
                            }
                        }
                    }
                });
            list.response.labelled_by(title.id);
            if ui.button("Open…").on_hover_text("Use a profile someone shared with you.").clicked() {
                action = Some(Action::OpenProfile);
            }
        });
        if let Some(p) = chosen {
            self.use_profile(p);
        }
        ui.horizontal(|ui| {
            let label = ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut self.profile.name).desired_width(212.0)).labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            let name = self.profile.name.trim();
            let is_saved = self.saved.iter().any(|(n, _)| n == name);
            let can_save = !busy && !name.is_empty() && name != EXAMPLE;
            let save =
                ui.add_enabled(can_save, egui::Button::new(if is_saved { "Save changes" } else { "Save profile" }));
            if save.clicked() {
                action = Some(Action::SaveProfile);
            }
            if ui
                .button("Export…")
                .on_hover_text(
                    "Save a copy to share. It holds the layout and site names, but no attendants or figures.",
                )
                .clicked()
            {
                action = Some(Action::ExportProfile);
            }
            if is_saved && !self.confirm_delete && ui.add_enabled(!busy, egui::Button::new("Delete")).clicked() {
                self.confirm_delete = true;
            }
        });
        if matches!(self.profile.name.trim(), "" | EXAMPLE) {
            ui.weak("To save this layout as a profile, give it a name of its own.");
        }
        if self.confirm_delete {
            ui.horizontal(|ui| {
                ui.label("Delete this profile?");
                if ui.button("Yes, delete it").clicked() {
                    self.confirm_delete = false;
                    action = Some(Action::DeleteProfile);
                }
                if ui.button("Keep it").clicked() {
                    self.confirm_delete = false;
                }
            });
        }
        action
    }

    fn show_tools(&mut self, ui: &mut Ui) {
        egui::Grid::new("tools").num_columns(3).spacing([6.0, 5.0]).show(ui, |ui| {
            for (i, tool) in Tool::ALL.into_iter().enumerate() {
                let (swatch, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, tool.color());
                let label = ui.selectable_label(self.tool == tool, tool.name()).on_hover_text(tool.help());
                if label.clicked() {
                    self.tool = tool;
                }
                let edit = egui::TextEdit::singleline(&mut self.texts[i]).desired_width(104.0);
                let edit = ui.add(edit).labelled_by(label.id);
                if edit.gained_focus() {
                    self.tool = tool;
                }
                if edit.changed() {
                    tool.set_text(&mut self.profile, &self.texts[i]);
                }
                ui.end_row();
            }
        });
    }

    fn show_sites(&mut self, ui: &mut Ui) {
        let title = ui.strong("Site");
        let names = match &self.profile.sites {
            SiteRule::TabPrefix(_) => "The tab name starts with…",
            SiteRule::FileName(_) => "The file name contains…",
            SiteRule::Chosen => "I type it for each import",
        };
        let mut rule = None;
        let list = egui::ComboBox::from_id_salt("sites").selected_text(names).width(230.0).show_ui(ui, |ui| {
            let sites = match &self.profile.sites {
                SiteRule::TabPrefix(n) | SiteRule::FileName(n) => n.clone(),
                SiteRule::Chosen => Vec::new(),
            };
            let is = |r: &SiteRule| std::mem::discriminant(r) == std::mem::discriminant(&self.profile.sites);
            for (r, text) in [
                (SiteRule::TabPrefix(sites.clone()), "The tab name starts with…"),
                (SiteRule::FileName(sites), "The file name contains…"),
                (SiteRule::Chosen, "I type it for each import"),
            ] {
                if ui.selectable_label(is(&r), text).clicked() {
                    rule = Some(r);
                }
            }
        });
        list.response.labelled_by(title.id);
        if let Some(r) = rule {
            self.profile.sites = r;
            self.suggest_sites();
        }
        match &mut self.profile.sites {
            SiteRule::Chosen => {
                ui.horizontal(|ui| {
                    let label = ui.label("Site name");
                    ui.add(egui::TextEdit::singleline(&mut self.choices.site).desired_width(180.0))
                        .labelled_by(label.id);
                });
            }
            SiteRule::TabPrefix(sites) | SiteRule::FileName(sites) => {
                let mut remove = None;
                for (i, s) in sites.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.text).desired_width(56.0).hint_text("Text"));
                        let label = ui.label("means");
                        ui.add(egui::TextEdit::singleline(&mut s.site).desired_width(118.0).hint_text("Site name"))
                            .labelled_by(label.id);
                        if ui.small_button("×").on_hover_text("Leave these tabs out").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    sites.remove(i);
                }
                if ui.button("Add a site").clicked() {
                    sites.push(SiteName::default());
                }
            }
        }
    }

    fn show_month(&mut self, ui: &mut Ui) {
        ui.strong("Month and year");
        ui.radio_value(&mut self.profile.month, MonthRule::Dates, "From the date column");
        ui.radio_value(&mut self.profile.month, MonthRule::Names, "From the tab or file name").on_hover_text(
            "For sheets whose date column only holds day numbers. It reads names such as Jan 2025, 1-25 or 2025-01.",
        );
        if self.profile.month == MonthRule::Names {
            ui.horizontal(|ui| {
                let label = ui.label("Year, if the names have none");
                let edit = ui.add(egui::TextEdit::singleline(&mut self.year).desired_width(60.0)).labelled_by(label.id);
                if edit.changed() {
                    self.choices.year = self.year.trim().parse().ok().filter(|y| (2000..2100).contains(y));
                }
            });
        }
    }

    fn show_preview(&mut self, ui: &mut Ui) {
        let books = Arc::clone(&self.books);
        let name = |(b, t): (usize, usize)| {
            books.get(b).and_then(|b| Some(format!("{} › {}", b.name, b.tabs.get(t)?.name))).unwrap_or_default()
        };
        ui.horizontal(|ui| {
            let title = ui.label("Preview");
            let width = (ui.available_width() - 8.0).clamp(80.0, 300.0);
            let list = egui::ComboBox::from_id_salt("tab")
                .selected_text(name(self.at))
                .width(width)
                .truncate()
                .show_ui(ui, |ui| {
                    for (b, book) in books.iter().enumerate() {
                        for t in 0..book.tabs.len() {
                            ui.selectable_value(&mut self.at, (b, t), name((b, t)));
                        }
                    }
                });
            list.response.labelled_by(title.id);
        });
        let Some(tab) = books.get(self.at.0).and_then(|b| b.tabs.get(self.at.1)) else {
            ui.label("None of the files could be read.");
            return;
        };
        let how = if self.tool.only_one() { "Click" } else { "Drag across" };
        let what = if self.tool.picks_columns() { "column" } else { "row" };
        let s = if self.tool.only_one() { "" } else { "s" };
        ui.weak(format!("{how} the {what}{s} for: {}", self.tool.name().to_lowercase()));
        self.show_grid(ui, tab);
    }

    /// Paints only the cells in view, so a big sheet costs no more than a
    /// small one.
    fn show_grid(&mut self, ui: &mut Ui, tab: &Tab) {
        const CELL: egui::Vec2 = vec2(84.0, 21.0);
        const HEAD: egui::Vec2 = vec2(46.0, 21.0);
        let marks = Tool::ALL.map(|t| (t, t.picked(&mut self.profile)));
        let furthest = |cols: bool| {
            marks
                .iter()
                .filter(|(t, _)| t.picks_columns() == cols)
                .filter_map(|(_, p)| p.last())
                .max()
                .map_or(0, |n| n + 1)
        };
        let rows = tab.rows.max(furthest(false)).clamp(1, 5_000);
        let cols = u32::from(tab.cols).max(furthest(true)).clamp(1, 400);
        egui::ScrollArea::both().id_salt(self.at).auto_shrink(false).show_viewport(ui, |ui, view| {
            let size = HEAD + vec2(cols as f32 * CELL.x, rows as f32 * CELL.y);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let clip = ui.clip_rect();
            // The headings stay put while the cells move under them.
            let corner = pos2(clip.left().max(rect.left()), clip.top().max(rect.top()));
            let col_x = |c: u32| rect.left() + HEAD.x + c as f32 * CELL.x;
            let row_y = |r: u32| rect.top() + HEAD.y + r as f32 * CELL.y;
            let first = ((view.left() / CELL.x) as u32, (view.top() / CELL.y) as u32);
            let last =
                (((view.right() / CELL.x) as u32 + 1).min(cols), ((view.bottom() / CELL.y) as u32 + 1).min(rows));

            let v = ui.visuals();
            let (ink, line, back) = (v.text_color(), v.widgets.noninteractive.bg_stroke.color, v.extreme_bg_color);
            let head_back = v.panel_fill;
            // Mixed with the background, so the text stays readable on every color.
            let mix = |color: Color32| head_back.lerp_to_gamma(color, 0.4);
            let tint = |at: u32, cols: bool| {
                let hit = marks.iter().filter(|(t, p)| t.picks_columns() == cols && p.contains(&at));
                hit.map(|(t, _)| t.color()).next()
            };
            let paint = ui.painter_at(clip);
            paint.rect_filled(clip, 0.0, back);
            let font = FontId::proportional(13.0);
            for r in first.1..last.1 {
                for c in first.0..last.0 {
                    let cell = egui::Rect::from_min_size(pos2(col_x(c), row_y(r)), CELL);
                    for color in [tint(r, false), tint(c, true)].into_iter().flatten() {
                        paint.rect_filled(cell, 0.0, color.gamma_multiply(0.22));
                    }
                    paint.rect_stroke(cell, 0.0, (0.5, line), egui::StrokeKind::Middle);
                    let Some(found) = tab.cell(r, c as u16) else { continue };
                    let Some(text) = preview_text(found) else { continue };
                    let red = found.look.red == Some(true);
                    let color = if red { amount_color(ui, osd_engine::Cents(-1)) } else { ink };
                    let right = matches!(found.value, Value::Number(_));
                    let (at, align) = if right {
                        (cell.right_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER)
                    } else {
                        (cell.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER)
                    };
                    paint.with_clip_rect(cell.intersect(clip)).text(at, align, text, font.clone(), color);
                }
            }
            for c in first.0..last.0 {
                let cell = egui::Rect::from_min_size(pos2(col_x(c), corner.y), vec2(CELL.x, HEAD.y));
                paint.rect_filled(cell, 0.0, tint(c, true).map_or(head_back, mix));
                paint.rect_stroke(cell, 0.0, (0.5, line), egui::StrokeKind::Middle);
                paint.text(cell.center(), Align2::CENTER_CENTER, profile::col_name(c as u16), font.clone(), ink);
            }
            for r in first.1..last.1 {
                let cell = egui::Rect::from_min_size(pos2(corner.x, row_y(r)), vec2(HEAD.x, CELL.y));
                paint.rect_filled(cell, 0.0, tint(r, false).map_or(head_back, mix));
                paint.rect_stroke(cell, 0.0, (0.5, line), egui::StrokeKind::Middle);
                paint.text(cell.center(), Align2::CENTER_CENTER, (r + 1).to_string(), font.clone(), ink);
            }
            paint.rect_filled(egui::Rect::from_min_size(corner, HEAD), 0.0, head_back);

            // Press picks one. Dragging picks a run. Ctrl adds to what is there.
            let pressed = response.is_pointer_button_down_on().then(|| response.interact_pointer_pos()).flatten();
            let Some(pos) = pressed else {
                self.drag = None;
                return;
            };
            let across = self.tool.picks_columns();
            // The corner and the wrong kind of heading mean nothing here.
            let off = if across { pos.x < corner.x + HEAD.x } else { pos.y < corner.y + HEAD.y };
            if off && self.drag.is_none() {
                return;
            }
            let spot = if across { (pos.x - col_x(0)) / CELL.x } else { (pos.y - row_y(0)) / CELL.y };
            let here = (spot.max(0.0) as u32).min(if across { cols } else { rows } - 1);
            if self.drag.is_none() {
                let add = !self.tool.only_one() && ui.input(|i| i.modifiers.command);
                let base = if add { self.tool.picked(&mut self.profile) } else { BTreeSet::new() };
                self.drag = Some(Drag { from: here, base });
            }
            if let Some(Drag { from, base }) = &self.drag {
                let from = if self.tool.only_one() { here } else { *from };
                let mut picked = base.clone();
                picked.extend(from.min(here)..=from.max(here));
                self.tool.set_picked(&mut self.profile, picked);
                self.texts[self.tool as usize] = self.tool.text(&mut self.profile);
            }
        });
    }

    fn show_check(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        let Some(checked) = &mut self.checked else {
            self.step = Step::Layout;
            return None;
        };
        let reading = Arc::clone(&checked.reading);
        let (blockers, open) =
            (reading.count(Level::Blocker), checked.questions.iter().filter(|q| q.same.is_none()).count());
        let empty = reading.data.entries.is_empty() && reading.data.site_days.is_empty();
        let mut back = false;
        egui::Panel::bottom("check-next").resizable(false).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                back = ui.add_enabled(!busy, egui::Button::new("Back to the layout")).clicked();
                let ready = blockers == 0 && open == 0 && !empty && !busy;
                if ui.add_enabled(ready, egui::Button::new("See what will change")).clicked() {
                    action = Some(Action::Compare);
                }
                if empty {
                    ui.label("No figures were found. Go back and check the layout.");
                } else if blockers > 0 {
                    ui.label(format!("{} to settle before this can be imported.", things(blockers, "problem")));
                } else if open > 0 {
                    ui.label(format!("{} about names to answer first.", things(open, "question")));
                }
            });
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let found: usize = reading.tabs.iter().map(|t| t.comments_found).sum();
                let errors = reading.data.entries.iter().filter(|e| e.amount.0 != 0).count();
                ui.label(format!(
                    "Found {} figures, of which {} are not zero, {} days of receipts, and {} of {} comments.",
                    count(reading.data.entries.len() as u64),
                    count(errors as u64),
                    count(reading.data.site_days.len() as u64),
                    count(reading.data.comments.len() as u64),
                    count(found as u64),
                ));
                for (file, when) in &self.before {
                    ui.label(format!("{file} was already imported on {when}."));
                }
                if !checked.questions.is_empty() {
                    ui.add_space(10.0);
                    ui.strong("Are these the same person?");
                    ui.weak("The app never joins names by itself. You can change your mind later on the Names page.");
                    for (i, q) in checked.questions.iter_mut().enumerate() {
                        ui.push_id(("question", i), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{}: \"{}\" and \"{}\"", q.site, q.name, q.other));
                                ui.radio_value(&mut q.same, Some(true), "Same person");
                                ui.radio_value(&mut q.same, Some(false), "Different people");
                            });
                        });
                    }
                }
                ui.add_space(10.0);
                ui.strong("What the checks found");
                show_issues(ui, &reading.issues, &mut self.level);
                ui.add_space(12.0);
                ui.strong("Tabs");
                let mut again = false;
                egui::ScrollArea::horizontal().id_salt("tabs across").show(ui, |ui| {
                    egui::Grid::new("tabs").striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                        for name in ["Use", "File", "Tab", "Site", "Month", "Figures", "Not zero", "Comments"] {
                            ui.strong(name);
                        }
                        ui.end_row();
                        for t in &reading.tabs {
                            let key = (t.file, t.tab.clone());
                            let mut used = !self.choices.skip.contains(&key);
                            let tick = ui.add_enabled(!busy, egui::Checkbox::without_text(&mut used));
                            tick.widget_info(|| {
                                let name = format!("Use the tab {}", t.tab);
                                egui::WidgetInfo::selected(egui::Role::CheckBox, !busy, used, name)
                            });
                            if tick.on_hover_text(format!("Use the tab {}", t.tab)).changed() {
                                if used {
                                    self.choices.skip.remove(&key)
                                } else {
                                    self.choices.skip.insert(key)
                                };
                                again = true;
                            }
                            ui.label(&self.books[t.file].name);
                            ui.label(&t.tab);
                            if let Some(why) = &t.skipped {
                                ui.weak(why);
                            } else {
                                ui.label(&t.site);
                                let month = t.month.and_then(|(y, m)| chrono::NaiveDate::from_ymd_opt(y, m, 1));
                                ui.label(month.map_or(String::new(), |d| d.format("%b %Y").to_string()));
                                ui.label(count(t.records as u64));
                                ui.label(count(t.errors as u64));
                                ui.label(format!("{} of {}", t.comments_read, t.comments_found));
                            }
                            ui.end_row();
                        }
                    });
                });
                if again {
                    action = Some(Action::Check);
                }
                ui.add_space(8.0);
            });
        });
        if back {
            self.step = Step::Layout;
        }
        action
    }

    fn show_confirm(&mut self, ui: &mut Ui, busy: bool) -> Option<Action> {
        let mut action = None;
        let Some(changes) = &self.changes else {
            self.step = Step::Check;
            return None;
        };
        let nothing_new = changes.is_empty();
        let mut back = false;
        egui::Panel::bottom("confirm-next").resizable(false).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                back = ui.add_enabled(!busy, egui::Button::new("Back to the checks")).clicked();
                let name = if changes.touches_old() { "Replace and import" } else { "Import" };
                if ui.add_enabled(!nothing_new && !busy, egui::Button::new(name)).clicked() {
                    action = Some(Action::Import);
                }
                ui.weak("You can undo an import at any time.");
            });
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if nothing_new {
                ui.label("Everything in these files is already in the app, so there is nothing to import.");
                return;
            }
            let n = |v: usize| count(v as u64);
            egui::Grid::new("changes").spacing([24.0, 4.0]).show(ui, |ui| {
                for name in ["", "New", "Changed", "Not in the new files"] {
                    ui.strong(name);
                }
                ui.end_row();
                for (name, new, changed, missing) in [
                    ("Attendant figures", changes.added, changes.changed.len(), changes.missing.len()),
                    ("Days of receipts", changes.receipts_added, changes.receipts_changed, changes.receipts_missing),
                ] {
                    ui.label(name);
                    ui.label(n(new));
                    ui.label(n(changed));
                    ui.label(n(missing));
                    ui.end_row();
                }
                ui.label("Comments");
                ui.label(n(changes.comments_added));
                ui.label("");
                ui.label(n(changes.comments_missing));
                ui.end_row();
            });
            if changes.same > 0 {
                ui.weak(format!("{} are the same as before.", things(changes.same, "figure")));
            }
            if !changes.missing.is_empty() || changes.receipts_missing + changes.comments_missing > 0 {
                ui.add_space(10.0);
                ui.strong("Some records in the app are not in the new files. What should happen to them?");
                ui.radio_value(
                    &mut self.keep_missing,
                    false,
                    "Take them out of view. The new files replace those days.",
                );
                ui.radio_value(&mut self.keep_missing, true, "Keep them, and add the new files alongside.");
            }
            if self.has_sample {
                ui.add_space(10.0);
                ui.checkbox(&mut self.drop_sample, "Remove the made-up sample data, so it does not mix with yours");
            }
            if !changes.changed.is_empty() || !changes.missing.is_empty() {
                ui.add_space(10.0);
                ui.strong("Figures that change");
                show_changes(ui, changes);
            }
        });
        if back {
            self.step = Step::Check;
        }
        action
    }
}

/// Money typed into the sheet shows as money. Everything else shows as text.
fn preview_text(cell: &osd_import::Cell) -> Option<String> {
    match (&cell.value, cell.look.parentheses) {
        (Value::Number(n), Some(true)) => Some(format!("({:.2})", n.abs())),
        (Value::Number(n), _) if n.fract() != 0.0 => Some(format!("{n:.2}")),
        _ => show(cell),
    }
}

fn things(n: usize, name: &str) -> String {
    format!("{} {name}{}", count(n as u64), if n == 1 { "" } else { "s" })
}

fn show_changes(ui: &mut Ui, changes: &Changes) {
    let all: Vec<&Change> = changes.changed.iter().chain(&changes.missing).collect();
    let height = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::both().auto_shrink(false).show_rows(ui, height, all.len(), |ui, rows| {
        for c in &all[rows] {
            ui.horizontal(|ui| {
                ui.label(format!("{}  {}, {}:", c.day.format("%b %-d, %Y"), c.attendant, c.site));
                let amount = |ui: &mut Ui, a: Option<osd_engine::Cents>| match a {
                    Some(a) => ui.colored_label(amount_color(ui, a), a.to_string()),
                    None => ui.weak("not in the new files"),
                };
                amount(ui, c.old);
                ui.label("→");
                amount(ui, c.new);
            });
        }
    });
}

pub fn show_issues(ui: &mut Ui, issues: &[osd_import::Issue], level: &mut Option<Level>) {
    if issues.is_empty() {
        ui.label("Nothing. Every cell was clear and every total adds up.");
        return;
    }
    let names = [
        (Level::Blocker, "Must be settled"),
        (Level::LeftOut, "Left out"),
        (Level::Check, "Worth a look"),
        (Level::Info, "For your information"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(level, None, format!("All ({})", count(issues.len() as u64)));
        for (l, name) in names {
            let n = issues.iter().filter(|i| i.level == l).count();
            if n > 0 {
                ui.selectable_value(level, Some(l), format!("{name} ({})", count(n as u64)));
            }
        }
    });
    let one_file = issues.windows(2).all(|w| w[0].file == w[1].file);
    let shown: Vec<_> = issues.iter().filter(|i| level.is_none_or(|l| l == i.level)).collect();
    let place_of = |i: &osd_import::Issue, skip: usize| {
        let place = [&i.file, &i.tab, &i.cell].into_iter().map(String::as_str).filter(|p| !p.is_empty());
        let place: Vec<&str> = place.collect();
        place[skip.min(place.len().saturating_sub(1))..].join(" › ")
    };
    let name_of = |i: &osd_import::Issue| names.iter().find(|n| n.0 == i.level).map_or("", |n| n.1);
    catch::name("What the checks found");
    catch::table(|| {
        let line = |i: &&osd_import::Issue| {
            vec![name_of(i).into(), osd_export::Value::Text(place_of(i, 0)), i.text.as_str().into()]
        };
        let cols = ["Result", "Place", "What was found"].map(|n| catch::col(n, false, ""));
        (cols.into(), shown.iter().map(line).collect())
    });
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let tall = (shown.len() as f32 * (height + ui.spacing().item_spacing.y) + 16.0).min(320.0);
    egui::ScrollArea::both()
        .id_salt("issues")
        .max_height(tall)
        .min_scrolled_height(tall)
        .auto_shrink([false, true])
        .show_rows(ui, height, shown.len(), |ui, rows| {
            for i in &shown[rows] {
                let (place, name) = (place_of(i, usize::from(one_file)), name_of(i));
                ui.horizontal(|ui| {
                    let color = match i.level {
                        Level::Blocker => ui.visuals().error_fg_color,
                        Level::LeftOut => ui.visuals().warn_fg_color,
                        _ => ui.visuals().weak_text_color(),
                    };
                    ui.colored_label(color, name);
                    ui.weak(&place);
                    ui.label(&i.text).on_hover_text(&i.text);
                });
            }
        });
}
