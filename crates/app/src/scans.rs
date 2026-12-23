//! Scanned pages: the picture beside its text, the tools that tidy it, and
//! taking figures from it. Nothing read here counts until the user saves it.

use crate::dashboard::{Dashboard, Done, Page, Stage};
use crate::desk::{Around, Edit, FigureForm, Pick};
use crate::documents::Loader;
use crate::editing::{HEADINGS, WAIT};
use crate::filters::menu;
use crate::importing::text;
use crate::job::{Job, Progress};
use crate::look::{count, marks, scrolled};
use crate::views::Go;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use osd_engine::{About, cell_name};
use osd_import::{Book, Found, find_text, has_pages};
use osd_scan::{Area, Grid, Language, Pages, Picture, Recipe, Word, lines, read, tidy_and_read};
use osd_storage::{DocumentRow, FILE_NAME, PageRow, PageState, Store};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The setting that remembers the language to read.
const LANGUAGE: &str = "scan_language";

pub enum ScanAction {
    /// Open this page, counted from 1.
    Open(i64, u32),
    /// Show the part of a page that a figure came from.
    Show(i64, String),
    Close,
    /// The user has compared the text with the page.
    Save,
    Language(String),
    /// Hand the table to the screen that matches its columns.
    Table,
    LookForLanguages,
}

/// Part of a page, and how the page was tidied when it was chosen.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Spot {
    page: u32,
    recipe: Recipe,
    area: Area,
}

impl Spot {
    fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// True for a file whose pages can be shown.
pub fn can_open(d: &DocumentRow) -> bool {
    has_pages(&d.name) && d.problem.is_empty()
}

/// How many pages are waiting to be read. `None` when nobody has looked yet.
pub fn waiting(d: &DocumentRow) -> Option<usize> {
    if d.pages.is_empty() && d.text.is_empty() && can_open(d) {
        return None;
    }
    Some(d.pages.iter().filter(|p| p.state == PageState::Waiting).count())
}

/// The pages of a file that have no text, counted from 1.
pub fn pages_without_text(name: &str, bytes: &[u8], found: &Found) -> Result<Vec<u32>, String> {
    if !has_pages(name) {
        return Ok(Vec::new());
    }
    let count = Pages::open(name, bytes)?.count;
    Ok((1..=count).filter(|n| !found.pages.get(*n as usize - 1).is_some_and(|has| *has)).collect())
}

/// A page, ready to show.
pub(crate) struct Opened {
    document: i64,
    name: String,
    page: u32,
    count: u32,
    picture: Picture,
    languages: Vec<Language>,
    language: Option<String>,
    spot: Option<Spot>,
}

/// What the picture work hands back.
enum Worked {
    Shown(Recipe, Picture, Picture, bool),
    Straight(Recipe),
    /// Text for the whole page.
    Page(Recipe, String),
    /// Text for the box, to add to the page's own.
    Part(String),
    Figure(Spot, String),
    Table(Table),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Text,
    Figure,
    Table,
}

struct TableCell {
    text: String,
    area: Option<Area>,
    missed: bool,
}

struct Table {
    rows: Vec<Vec<TableCell>>,
    spot: Spot,
    checked: bool,
}

struct Shown {
    recipe: Recipe,
    picture: Arc<Picture>,
    small: Picture,
    faint: bool,
    /// The large one is for looking closely.
    textures: Option<[TextureHandle; 2]>,
}

/// One page on screen.
pub struct Scan {
    document: i64,
    name: String,
    page: u32,
    count: u32,
    languages: Vec<Language>,
    language: String,
    original: Arc<Picture>,
    recipe: Recipe,
    shown: Option<Shown>,
    /// The box the user drew.
    area: Option<Area>,
    drag_from: Option<Pos2>,
    /// The cell being corrected.
    looking_at: Option<Area>,
    /// Bring this part of the page into view.
    jump: Option<Area>,
    zoom: f32,
    side: Side,
    text: String,
    /// Something changed that is not saved.
    touched: bool,
    figure: Option<(String, Pick, FigureForm)>,
    table: Option<Table>,
    work: Option<Job<Worked>>,
    said: Option<String>,
}

const MOST_ROWS: usize = 200;
/// Below this many dots across, the small picture is sharp enough.
const SMALL: usize = 1100;

impl Scan {
    fn new(o: Opened, docs: &[DocumentRow]) -> Scan {
        let saved = docs.iter().find(|d| d.id == o.document).and_then(|d| d.pages.iter().find(|p| p.number == o.page));
        let own = saved.and_then(|p| serde_json::from_str(&p.recipe).ok()).unwrap_or_default();
        let first = o.languages.first().map(|l| l.tag.clone()).unwrap_or_default();
        let known = |tag: &String| o.languages.iter().any(|l| l.tag == *tag);
        Scan {
            document: o.document,
            name: o.name,
            page: o.page,
            count: o.count,
            language: o.language.filter(known).unwrap_or(first),
            languages: o.languages,
            original: Arc::new(o.picture),
            recipe: o.spot.as_ref().map_or(own, |s| s.recipe),
            shown: None,
            // Close enough to read the figure a link leads to.
            zoom: if o.spot.is_some() { 2.25 } else { 1.0 },
            jump: o.spot.as_ref().map(|s| s.area),
            area: o.spot.map(|s| s.area),
            drag_from: None,
            looking_at: None,
            side: Side::Text,
            text: saved.map(|p| p.text.clone()).unwrap_or_default(),
            touched: false,
            figure: None,
            table: None,
            work: None,
            said: None,
        }
    }

    pub fn is_working(&self) -> bool {
        self.work.is_some() || self.shown.as_ref().is_none_or(|s| s.recipe != self.recipe)
    }

    /// Call once a change is saved.
    pub fn saved(&mut self) {
        if let Some((.., form)) = &mut self.figure {
            form.saved();
        }
    }

    fn row(&self, checked: bool) -> PageRow {
        PageRow {
            number: self.page,
            state: if checked { PageState::Checked } else { PageState::Read },
            recipe: serde_json::to_string(&self.recipe).unwrap_or_default(),
            text: self.text.trim().to_owned(),
        }
    }

    /// Takes in finished work, and redraws the page if the tools changed.
    fn catch_up(&mut self, ctx: &egui::Context) {
        if let Some(done) = self.work.as_mut().and_then(Job::finished) {
            self.work = None;
            match done {
                Err(why) => self.said = Some(why),
                Ok(Worked::Shown(recipe, picture, small, faint)) => {
                    self.shown = Some(Shown { recipe, picture: Arc::new(picture), small, faint, textures: None });
                }
                Ok(Worked::Straight(recipe)) => self.tidy(recipe),
                Ok(Worked::Page(recipe, text)) => {
                    if recipe != self.recipe {
                        self.tidy(recipe);
                    }
                    self.said = text.is_empty().then(|| NOTHING.to_owned());
                    (self.text, self.touched) = (text, true);
                }
                Ok(Worked::Part(text)) if text.is_empty() => self.said = Some(NOTHING.to_owned()),
                Ok(Worked::Part(text)) => {
                    if !self.text.is_empty() {
                        self.text.push('\n');
                    }
                    self.text += &text;
                    self.touched = true;
                }
                Ok(Worked::Figure(spot, text)) => {
                    self.said = text.is_empty().then(|| NOTHING.to_owned());
                    let form =
                        FigureForm::from_scan(self.document, format!("Page {}", self.page), spot.json(), text.clone());
                    // The next figure is often for the same day.
                    let pick = self.figure.take().map(|(_, pick, _)| pick).unwrap_or_default();
                    self.figure = Some((text, pick, form));
                }
                Ok(Worked::Table(table)) => {
                    self.said = table.rows.is_empty().then(|| NOTHING.to_owned());
                    self.table = Some(table).filter(|t| !t.rows.is_empty());
                }
            }
        }
        if self.work.is_none() && self.is_working() {
            let (page, recipe) = (Arc::clone(&self.original), self.recipe);
            self.work = Some(Job::start("Showing the page", false, ctx, move |_| {
                let picture = recipe.apply(&page);
                let long = picture.width.max(picture.height);
                let small = if long > SMALL {
                    picture.sized(picture.width * SMALL / long, picture.height * SMALL / long)
                } else {
                    picture.clone()
                };
                let faint = picture.is_faint();
                Ok(Worked::Shown(recipe, picture, small, faint))
            }));
        }
    }

    /// Changes how the page is tidied. A box or table would no longer fit it.
    fn tidy(&mut self, recipe: Recipe) {
        if (recipe.turns, recipe.tilt, recipe.crop) != (self.recipe.turns, self.recipe.tilt, self.recipe.crop) {
            self.area = None;
            self.looking_at = None;
        }
        self.recipe = recipe;
        self.touched = true;
    }

    fn spot(&self) -> Spot {
        Spot { page: self.page, recipe: self.recipe, area: self.area.unwrap_or(Area::WHOLE) }
    }

    /// Reads the box, or the page if there is none.
    fn read_part(&mut self, ctx: &egui::Context, then: impl FnOnce(&Picture, Vec<Word>) -> Worked + Send + 'static) {
        let Some(shown) = &self.shown else { return };
        let (picture, language, area) = (Arc::clone(&shown.picture), self.language.clone(), self.spot().area);
        self.said = None;
        self.work = Some(Job::start("Reading", false, ctx, move |_| {
            let part = picture.cut(&area);
            let words = read(&part, &language)?;
            Ok(then(&part, words))
        }));
    }

    fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        self.catch_up(ui.ctx());
        let mut go = None;
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!a.busy, egui::Button::new("◄ Back to documents")).clicked() {
                go = Some(Go::Scan(ScanAction::Close));
            }
            ui.strong(&self.name);
            let turn = |ui: &mut Ui, label: &str, to: u32| {
                let ok = (1..=self.count).contains(&to) && !a.busy;
                ui.add_enabled(ok, egui::Button::new(label))
                    .clicked()
                    .then_some(Go::Scan(ScanAction::Open(self.document, to)))
            };
            if self.count > 1 {
                go = turn(ui, "◄ Page before", self.page - 1).or(go.take());
            }
            ui.label(format!("Page {} of {}", self.page, self.count));
            if self.count > 1 {
                go = turn(ui, "Next page ►", self.page + 1).or(go.take());
            }
            if self.is_working() {
                ui.weak(self.work.as_ref().map_or("Showing the page", |w| w.label).to_owned() + "…");
            }
        });
        if self.languages.is_empty() {
            go = no_language(ui, a.busy).or(go);
        }
        self.tools(ui);
        if let Some(said) = &self.said {
            ui.label(said);
        }
        ui.add_space(4.0);
        let half = (ui.available_width() * 0.5).max(220.0);
        egui::Panel::left("page picture")
            .resizable(true)
            .default_size(half)
            .size_range(200.0..=(ui.available_width() - 220.0).max(201.0))
            .show(ui, |ui| self.picture(ui));
        let frame = egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..Default::default() });
        egui::CentralPanel::default().frame(frame).show(ui, |ui| go = self.side(ui, a).or(go.take()));
        go
    }

    fn tools(&mut self, ui: &mut Ui) {
        let free = !self.is_working();
        let mut to = self.recipe;
        ui.horizontal_wrapped(|ui| {
            let button = |ui: &mut Ui, on: bool, label: &str, help: &str| {
                ui.add_enabled(on, egui::Button::new(label)).on_hover_text(help).clicked()
            };
            let mut quarter = 0;
            if button(ui, free, "Turn left", "Turn the page a quarter to the left.") {
                quarter = 3;
            }
            if button(ui, free, "Turn right", "Turn the page a quarter to the right.") {
                quarter = 1;
            }
            if quarter > 0 {
                to = Recipe { turns: (to.turns + quarter) % 4, crop: None, ..to };
            }
            let help = "Turns the page upright and levels the lines of text by itself.";
            if button(ui, free && !self.languages.is_empty(), "Straighten", help) {
                let (page, language, contrast) = (Arc::clone(&self.original), self.language.clone(), to.contrast);
                self.said = None;
                self.work = Some(Job::start("Straightening", false, ui.ctx(), move |_| {
                    let clear = Recipe { contrast, ..Recipe::default() }.apply(&page);
                    let turns = osd_scan::upright(&clear, &language)?;
                    let tilt = clear.turned(turns).leveling();
                    Ok(Worked::Straight(Recipe { turns, tilt, crop: None, contrast }))
                }));
            }
            let label = ui.label("Tilt");
            let tilt = egui::DragValue::new(&mut to.tilt).range(-15.0..=15.0).speed(0.05).max_decimals(1).suffix("°");
            if ui.add(tilt).labelled_by(label.id).on_hover_text("Fine turning. Drag, or click and type.").changed() {
                to.crop = None;
            }
            let label = ui.label("Contrast");
            ui.add(egui::Slider::new(&mut to.contrast, 0..=100)).labelled_by(label.id);
            let help = "Keeps only what is in the box you drew on the page.";
            if button(ui, free && self.area.is_some(), "Crop to the box", help)
                && let Some(area) = self.area
            {
                to.crop = Some(to.crop.map_or(area, |old| old.inside(&area)));
            }
            let help = "Shows the page as it was scanned. The file itself never changes.";
            if button(ui, to != Recipe::default(), "Undo these", help) {
                to = Recipe::default();
            }
        });
        if to != self.recipe {
            self.tidy(to);
        }
    }

    fn picture(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, times) in [("Zoom in", 1.5f32), ("Zoom out", 1.0 / 1.5)] {
                let next = (self.zoom * times).clamp(1.0, 8.0);
                if ui.add_enabled((next - self.zoom).abs() > 0.01, egui::Button::new(label)).clicked() {
                    self.zoom = next;
                }
            }
            if ui.add_enabled(self.area.is_some(), egui::Button::new("Remove the box")).clicked() {
                self.area = None;
            }
        });
        // The same box with the keyboard. It is always here, or the page would move
        // while the user draws on it.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().interact_size.x = 48.0;
            ui.weak("Box, %:");
            let mut area = self.area.unwrap_or(Area::WHOLE);
            let mut changed = false;
            for (name, v) in [
                ("left", &mut area.left),
                ("top", &mut area.top),
                ("right", &mut area.right),
                ("bottom", &mut area.bottom),
            ] {
                let label = ui.weak(name);
                let mut percent = *v * 100.0;
                let drag = egui::DragValue::new(&mut percent).range(0.0..=100.0).speed(0.1).fixed_decimals(1);
                if ui.add(drag).labelled_by(label.id).changed() {
                    *v = percent / 100.0;
                    changed = true;
                }
            }
            if changed {
                self.area = Some(area);
            }
        });
        let Some(shown) = &mut self.shown else { return };
        let most = ui.input(|i| i.max_texture_side);
        let ctx = ui.ctx().clone();
        let [small, large] = shown.textures.get_or_insert_with(|| {
            let load = |name: &str, p: &Picture| {
                let long = p.width.max(p.height);
                let fit = (long > most).then(|| p.sized(p.width * most / long, p.height * most / long));
                let p = fit.as_ref().unwrap_or(p);
                let image = egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.dots);
                ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
            };
            [load("page, small", &shown.small), load("page", &shown.picture)]
        });
        let (w, h) = (shown.picture.width as f32, shown.picture.height as f32);
        let room = ui.available_size() - vec2(16.0, 16.0);
        let size = vec2(w, h) * (room.x / w).min(room.y / h).max(0.01) * self.zoom;
        let accent = marks(ui).accent;
        egui::ScrollArea::both().id_salt("page").auto_shrink(false).show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let label = format!("Picture of page {}", self.page);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
            let sharp = rect.width().max(rect.height()) * ui.ctx().pixels_per_point();
            let texture = if sharp > SMALL as f32 * 1.2 { large } else { small };
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
            let on_page = |p: Pos2| ((p.x - rect.left()) / rect.width(), (p.y - rect.top()) / rect.height());
            if r.drag_started() {
                self.drag_from = ui.input(|i| i.pointer.press_origin());
            }
            let to = ui.input(|i| i.pointer.latest_pos());
            if let (Some(from), Some(to), true) = (self.drag_from, to, r.dragged() || r.drag_stopped()) {
                self.area = Some(Area::between(on_page(from), on_page(to)));
            }
            if r.drag_stopped() {
                self.drag_from = None;
                self.area = self.area.filter(|a| !a.is_tiny());
            }
            let at = |a: &Area| {
                let corner = |x: f32, y: f32| pos2(rect.left() + x * rect.width(), rect.top() + y * rect.height());
                Rect::from_min_max(corner(a.left, a.top), corner(a.right, a.bottom))
            };
            if let Some(area) = &self.area {
                ui.painter().rect(
                    // A little larger, so it does not touch the figure.
                    at(area).expand(3.0),
                    0.0,
                    accent.gamma_multiply(0.10),
                    egui::Stroke::new(2.0, accent),
                    egui::StrokeKind::Outside,
                );
            }
            if let Some(cell) = &self.looking_at {
                let yellow = Color32::from_rgba_unmultiplied(255, 200, 0, 90);
                ui.painter().rect_filled(at(cell).expand(3.0), 2.0, yellow);
            }
            if let Some(part) = self.jump.take() {
                ui.scroll_to_rect(at(&part).expand(40.0), None);
            }
            r.on_hover_cursor(egui::CursorIcon::Crosshair);
        });
    }

    fn side(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            let before = self.side;
            for (side, name) in
                [(Side::Text, "Text of the page"), (Side::Figure, "Take one figure"), (Side::Table, "Take a table")]
            {
                ui.selectable_value(&mut self.side, side, name);
            }
            if self.side != before {
                self.looking_at = None;
                self.said = None;
            }
        });
        ui.weak("Drag on the page to draw a box around a part of it.");
        let help = "The PC can misread a page. Handwriting and poor scans may read badly. Compare every word and number with the picture.";
        ui.label(help);
        if self.shown.as_ref().is_some_and(|s| s.faint) {
            ui.strong("This page is faint, so figures may be missed. Raise the contrast, then read it.");
        }
        if self.languages.len() > 1 {
            let now = self.languages.iter().find(|l| l.tag == self.language).map_or("", |l| &l.name).to_owned();
            menu(ui, &format!("Language: {now}"), |ui| {
                for l in &self.languages {
                    if ui.radio(l.tag == self.language, &l.name).clicked() {
                        self.language.clone_from(&l.tag);
                        go = Some(Go::Scan(ScanAction::Language(l.tag.clone())));
                    }
                }
            });
        }
        let sound = self.area.is_none_or(|a| !Area::between((a.left, a.top), (a.right, a.bottom)).is_tiny());
        if !sound {
            ui.label("The box is too small to read.");
        }
        let can = !self.is_working() && !self.languages.is_empty() && sound;
        scrolled(ui, ("page side", self.side as u8), |ui| match self.side {
            Side::Text => self.text_side(ui, a, can),
            Side::Figure => self.figure_side(ui, a, can),
            Side::Table => self.table_side(ui, a, can),
        })
        .or(go)
    }

    fn text_side(&mut self, ui: &mut Ui, a: Around<'_>, can: bool) -> Option<Go> {
        let state = a.docs.iter().find(|d| d.id == self.document);
        let state = state.and_then(|d| d.pages.iter().find(|p| p.number == self.page)).map(|p| p.state);
        ui.strong(match state {
            _ if self.touched => "Changed, and not saved as checked yet",
            None => "This page already has text of its own",
            Some(PageState::Waiting) => "Not read yet",
            Some(PageState::Read) => "Read, and not checked yet",
            Some(PageState::Checked) => "Checked",
        });
        ui.horizontal_wrapped(|ui| {
            let fresh = self.recipe == Recipe::default();
            let help = if fresh {
                "Straightens the page by itself, then reads it. It replaces the text below."
            } else {
                "Reads the page the way it is shown. It replaces the text below."
            };
            if ui.add_enabled(can, egui::Button::new("Read the page")).on_hover_text(help).clicked() {
                self.area = None;
                if fresh {
                    let (page, language) = (Arc::clone(&self.original), self.language.clone());
                    self.said = None;
                    self.work = Some(Job::start("Reading", false, ui.ctx(), move |_| {
                        let (recipe, words) = tidy_and_read(&page, &language)?;
                        Ok(Worked::Page(recipe, lines(&words)))
                    }));
                } else {
                    let recipe = self.recipe;
                    self.read_part(ui.ctx(), move |_, words| Worked::Page(recipe, lines(&words)));
                }
            }
            if self.area.is_some() {
                let r = ui.add_enabled(can, egui::Button::new("Read only the box"));
                if r.on_hover_text("Adds what is in the box to the end of the text below.").clicked() {
                    self.read_part(ui.ctx(), |_, words| Worked::Part(lines(&words)));
                }
            }
        });
        let label = ui.label("Correct the text here");
        let edit = egui::TextEdit::multiline(&mut self.text).desired_rows(12).desired_width(f32::INFINITY);
        if ui.add(edit).labelled_by(label.id).changed() {
            self.touched = true;
        }
        let ok = !a.busy && (self.touched || state == Some(PageState::Read)) && self.work.is_none();
        let r = ui.add_enabled(ok, egui::Button::new("I checked this text. Save it"));
        ui.weak("Search finds this text. It is never used as a figure.");
        r.clicked().then_some(Go::Scan(ScanAction::Save))
    }

    fn figure_side(&mut self, ui: &mut Ui, a: Around<'_>, can: bool) -> Option<Go> {
        ui.label("1. Draw a box around one figure on the page.");
        if ui.add_enabled(can && self.area.is_some(), egui::Button::new("2. Read the box")).clicked() {
            let spot = self.spot();
            // One figure has no spaces in it, but words do.
            self.read_part(ui.ctx(), move |_, words| Worked::Figure(spot, lines(&words).replace('\n', " ")));
        }
        let (read, pick, form) = self.figure.as_mut()?;
        ui.label("It was read as:");
        ui.strong(if read.is_empty() { "nothing" } else { read.as_str() });
        ui.label("3. Say who and when it is for, put it in the right place, and correct it.");
        pick.show(ui, a.choices, "the whole site", "no site");
        let mut go = None;
        match pick.about() {
            Some(about) if about != About::default() => go = form.show(ui, a, &about),
            _ => {
                ui.weak("Choose who or where, and when.");
            }
        }
        ui.weak("It counts once you save it, and it keeps a link to this box.");
        go
    }

    fn table_side(&mut self, ui: &mut Ui, a: Around<'_>, can: bool) -> Option<Go> {
        ui.label("1. Draw a box around the table, with its headings. Without a box, the whole page is read.");
        if ui.add_enabled(can, egui::Button::new("2. Read the table")).clicked() {
            let spot = self.spot();
            self.read_part(ui.ctx(), move |part, words| {
                let cell = |c: osd_scan::GridCell| TableCell {
                    text: c.text,
                    area: c.area.map(|a| spot.area.inside(&a)),
                    missed: c.missed,
                };
                let rows = Grid::of(&words, part).rows;
                let rows = rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect();
                Worked::Table(Table { rows, spot, checked: false })
            });
            (self.table, self.looking_at) = (None, None);
        }
        let table = self.table.as_mut()?;
        ui.label("3. Compare each cell with the page. The one you click is marked on the picture.");
        let missed = table.rows.iter().flatten().filter(|c| c.missed && c.text.is_empty()).count();
        if missed > 0 {
            ui.strong(format!(
                "{} has something on the page that could not be read. Look for “not read”.",
                if missed == 1 { "1 cell".to_owned() } else { format!("{} cells", count(missed as u64)) }
            ));
        }
        let wide: Vec<f32> = (0..table.rows.first().map_or(0, Vec::len))
            .map(|c| {
                let longest = table.rows.iter().map(|r| r[c].text.chars().count()).max().unwrap_or(0);
                (longest as f32 * 8.5 + 14.0).clamp(64.0, 220.0)
            })
            .collect();
        let mut look = None;
        egui::ScrollArea::horizontal().id_salt("cells").show(ui, |ui| {
            egui::Grid::new("cells").spacing([4.0, 4.0]).show(ui, |ui| {
                for (r, row) in table.rows.iter_mut().take(MOST_ROWS).enumerate() {
                    for (c, cell) in row.iter_mut().enumerate() {
                        let hint = if cell.missed { "not read" } else { "" };
                        let edit = egui::TextEdit::singleline(&mut cell.text)
                            .id_salt((r, c))
                            .hint_text(hint)
                            .desired_width(wide[c]);
                        let response = ui.add_sized([wide[c], 26.0], edit);
                        let label = format!("Cell {}", cell_name(r as u32, c as u16));
                        response.widget_info(|| {
                            let mut info = egui::WidgetInfo::text_edit(true, &cell.text, &cell.text, hint);
                            info.label = Some(label.clone());
                            info
                        });
                        if response.gained_focus() {
                            look = Some(cell.area);
                        }
                        if response.changed() {
                            table.checked = false;
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(area) = look {
            (self.looking_at, self.jump) = (area, area);
        }
        if table.rows.len() > MOST_ROWS {
            ui.label(format!("Only the first {MOST_ROWS} rows are used. Draw a box around the rest to read it next."));
        }
        ui.checkbox(&mut table.checked, "I compared every cell with the page");
        let ok = table.checked && !a.busy;
        let r = ui.add_enabled(ok, egui::Button::new("4. Say what each column holds…"));
        ui.weak("Nothing counts yet. The next screen shows what would change before you save it.");
        r.clicked().then_some(Go::Scan(ScanAction::Table))
    }
}

const NOTHING: &str = "Nothing could be read here. Try Straighten, more contrast, or a box around less of the page.";

const COMMAND: &str = "Add-WindowsCapability -Online -Name \"Language.OCR~~~en-US~0.0.1.0\"";

fn no_language(ui: &mut Ui, busy: bool) -> Option<Go> {
    let mut go = None;
    egui::Frame::group(ui.style()).inner_margin(10.0).show(ui, |ui| {
        ui.strong("Windows has no language for reading pages on this PC");
        ui.label("You can look at pages and type their text in yourself. To let the PC read them, add a language once. Windows downloads it, so this step needs the internet:");
        ui.label("1. Open Windows Settings, then Time & language, then Language & region.");
        ui.label("2. Choose Add a language, pick yours, such as English (United States), and install it.");
        ui.label("3. Come back here and press Look again.");
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Look again")).clicked() {
                go = Some(Go::Scan(ScanAction::LookForLanguages));
            }
            let help = "If the language is there and this message stays, someone who manages this PC can run this in PowerShell as an administrator.";
            if ui.button("Copy a command for an administrator").on_hover_text(help).clicked() {
                ui.ctx().copy_text(COMMAND.to_owned());
            }
        });
    });
    go
}

/// The page on screen, if one is open.
#[derive(Default)]
pub struct Scans {
    open: Option<Box<Scan>>,
}

impl Scans {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
    pub fn is_working(&self) -> bool {
        self.open.as_ref().is_some_and(|s| s.is_working())
    }
    pub fn saved(&mut self) {
        if let Some(s) = &mut self.open {
            s.saved();
        }
    }
    /// The table is saved, so it is not offered again.
    pub fn table_used(&mut self) {
        if let Some(s) = &mut self.open {
            (s.table, s.looking_at) = (None, None);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, a: Around<'_>) -> Option<Go> {
        self.open.as_mut()?.show(ui, a)
    }
    /// Lets go of the page if its document is gone.
    pub fn keep_known(&mut self, docs: &[DocumentRow]) {
        self.open = self.open.take().filter(|s| docs.iter().any(|d| d.id == s.document));
    }
}

impl Dashboard {
    /// Pretends that Windows has only these languages, for tests.
    pub fn with_languages(mut self, languages: Vec<Language>) -> Dashboard {
        self.languages = Some(languages);
        self
    }

    /// Keeps what was changed on the page, marked as not checked.
    pub(crate) fn keep_draft(&mut self) -> bool {
        let Some(s) = self.views.documents.scans.open.as_ref().filter(|s| s.touched) else { return true };
        let edit = Edit::Page(s.document, s.row(false));
        self.save_page(edit)
    }

    fn save_page(&mut self, edit: Edit) -> bool {
        self.run_edits(vec![edit]);
        let saved = self.problem.is_none();
        if saved && let Some(s) = &mut self.views.documents.scans.open {
            s.touched = false;
        }
        saved
    }

    pub(crate) fn run_scan(&mut self, action: ScanAction, ctx: &egui::Context) {
        if self.job.is_some() {
            self.problem = Some(WAIT.to_owned());
            return;
        }
        match action {
            ScanAction::Open(document, page) => {
                if self.keep_draft() {
                    self.open_page(document, Some(page), None, ctx);
                }
            }
            ScanAction::Show(document, region) => {
                if !self.keep_draft() {
                    return;
                }
                match serde_json::from_str::<Spot>(&region) {
                    Ok(spot) => self.open_page(document, Some(spot.page), Some(spot), ctx),
                    Err(_) => self.problem = Some("The link to the page is damaged.".to_owned()),
                }
            }
            ScanAction::LookForLanguages => {
                let at = self.views.documents.scans.open.as_ref().map(|s| (s.document, s.page));
                if let Some((document, page)) = at.filter(|_| self.keep_draft()) {
                    self.open_page(document, Some(page), None, ctx);
                }
            }
            ScanAction::Close => {
                if self.keep_draft() {
                    self.views.documents.focus = self.views.documents.scans.open.take().map(|s| s.document);
                }
            }
            ScanAction::Save => {
                let edit = self.views.documents.scans.open.as_ref().map(|s| Edit::Page(s.document, s.row(true)));
                if let Some(edit) = edit {
                    self.save_page(edit);
                }
            }
            ScanAction::Language(tag) => self.remember(LANGUAGE, tag),
            ScanAction::Table => self.use_table(),
        }
    }

    fn open_page(&mut self, document: i64, page: Option<u32>, spot: Option<Spot>, ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        let Some(name) = self.views.docs.iter().find(|d| d.id == document).map(|d| d.name.clone()) else { return };
        let (db, pretend) = (s.dir.join(FILE_NAME), self.languages.clone());
        self.problem = None;
        self.job = Some(Job::start("Opening the page", false, ctx, move |_| {
            let mut store = Store::open(&db, None).map_err(text)?;
            let bytes = store.document_bytes(document).map_err(text)?;
            list_pages(&mut store, document, &name, &bytes)?;
            let pages = Pages::open(&name, &bytes)?;
            let page = page.unwrap_or(1).clamp(1, pages.count.max(1));
            Ok(Done::Page(Box::new(Opened {
                document,
                page,
                count: pages.count,
                picture: pages.page(page - 1)?,
                languages: pretend.unwrap_or_else(osd_scan::languages),
                language: store.setting(LANGUAGE).map_err(text)?,
                spot,
                name,
            })))
        }));
    }

    pub(crate) fn page_opened(&mut self, o: Opened) {
        let Stage::Ready(s) = &mut self.stage else { return };
        // The pages may have been listed just now.
        if let Err(e) = s.reload_extras() {
            self.problem = Some(e.to_string());
        }
        self.views.docs = Arc::clone(&s.documents);
        self.page = Page::Documents;
        let old = self.views.documents.scans.open.take();
        let mut new = Scan::new(o, &self.views.docs);
        if let Some(old) = old.filter(|old| old.document == new.document) {
            new.side = old.side;
            if new.jump.is_none() {
                new.zoom = old.zoom;
            }
        }
        self.views.documents.loader = None;
        self.views.documents.scans.open = Some(Box::new(new));
    }

    /// Reads every waiting page of these documents, one after another.
    pub(crate) fn read_pages(&mut self, documents: &[i64], ctx: &egui::Context) {
        let Stage::Ready(s) = &self.stage else { return };
        if self.job.is_some() {
            return;
        }
        let names = documents.iter().filter_map(|id| self.views.docs.iter().find(|d| d.id == *id));
        let list: Vec<(i64, String)> = names.map(|d| (d.id, d.name.clone())).collect();
        let (db, pretend) = (s.dir.join(FILE_NAME), self.languages.clone());
        self.problem = None;
        self.job = Some(Job::start("Reading the pages", true, ctx, move |p| {
            let mut store = Store::open(&db, None).map_err(text)?;
            let languages = pretend.unwrap_or_else(osd_scan::languages);
            let chosen = store.setting(LANGUAGE).map_err(text)?;
            let language = chosen.filter(|c| languages.iter().any(|l| l.tag == *c));
            let Some(language) = language.or(languages.first().map(|l| l.tag.clone())) else {
                return Err("Windows has no language for reading pages on this PC. Open a page to see how to add one."
                    .to_owned());
            };
            read_all(&mut store, &list, &language, p).map(Done::Said)
        }));
    }

    fn use_table(&mut self) {
        let Stage::Ready(s) = &self.stage else { return };
        let Some(scan) = &self.views.documents.scans.open else { return };
        let Some(t) = &scan.table else { return };
        let tab = format!("Page {}", scan.page);
        let rows: Vec<Vec<String>> =
            t.rows.iter().take(MOST_ROWS).map(|r| r.iter().map(|c| c.text.clone()).collect()).collect();
        let mut regions = HashMap::new();
        for (r, row) in t.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let area = cell.area.unwrap_or(t.spot.area);
                let place = format!("{tab} › {}", cell_name(r as u32, c as u16));
                regions.insert(place, Spot { area, ..t.spot.clone() }.json());
            }
        }
        let known: BTreeMap<_, _> =
            s.store.setting(HEADINGS).ok().flatten().and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
        match Book::from_rows(&scan.name, &tab, &rows) {
            Ok(book) => {
                let loader = Loader::new(scan.document, scan.name.clone(), book, known).with_regions(regions);
                self.views.documents.loader = Some(Box::new(loader));
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
    }
}

/// Finds the pages without text of a file attached by an older version.
fn list_pages(store: &mut Store, document: i64, name: &str, bytes: &[u8]) -> Result<(), String> {
    let known = store.documents().map_err(text)?.into_iter().any(|d| d.id == document && !d.pages.is_empty());
    if known {
        return Ok(());
    }
    let without = pages_without_text(name, bytes, &find_text(name, bytes)?)?;
    store.add_pages(document, &without).map_err(text)
}

fn read_all(store: &mut Store, list: &[(i64, String)], language: &str, p: &Progress) -> Result<String, String> {
    let mut said = Vec::new();
    let (mut done, mut empty, mut stopped) = (0, 0, false);
    'files: for (i, (id, name)) in list.iter().enumerate() {
        let start = i as f32 / list.len() as f32;
        if !p.report(start) {
            stopped = true;
            break;
        }
        let bytes = store.document_bytes(*id).map_err(text)?;
        let opened = list_pages(store, *id, name, &bytes).and_then(|()| Pages::open(name, &bytes));
        let pages = match opened {
            Ok(pages) => pages,
            Err(why) => {
                said.push(format!("{name}: {why}"));
                continue;
            }
        };
        let rows = store.documents().map_err(text)?.into_iter().find(|d| d.id == *id).map(|d| d.pages);
        let waiting: Vec<u32> =
            rows.into_iter().flatten().filter(|r| r.state == PageState::Waiting).map(|r| r.number).collect();
        for (k, number) in waiting.iter().enumerate() {
            if !p.report(start + k as f32 / waiting.len() as f32 / list.len() as f32) {
                stopped = true;
                break 'files;
            }
            match pages.page(number - 1).and_then(|page| tidy_and_read(&page, language)) {
                Err(why) => said.push(format!("{name}: {why}")),
                Ok((recipe, words)) => {
                    let row = PageRow {
                        number: *number,
                        state: PageState::Read,
                        recipe: serde_json::to_string(&recipe).unwrap_or_default(),
                        text: lines(&words),
                    };
                    done += 1;
                    empty += usize::from(row.text.is_empty());
                    store.save_page(*id, &row).map_err(text)?;
                }
            }
        }
    }
    let pages = |n: usize| if n == 1 { "1 page".to_owned() } else { format!("{} pages", count(n as u64)) };
    if done > 0 {
        said.insert(0, format!("Read {}. Compare each one with its picture before you rely on it.", pages(done)));
    }
    if empty > 0 {
        said.push(format!("Nothing could be read on {}.", pages(empty)));
    }
    if stopped {
        said.push("Cancelled. The pages read before this were kept.".to_owned());
    }
    if said.is_empty() {
        said.push("Every page has text already.".to_owned());
    }
    Ok(said.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_page_keeps_everything() {
        let recipe = Recipe { turns: 3, tilt: -1.3, crop: Some(Area::WHOLE), contrast: 40 };
        let spot = Spot { page: 7, recipe, area: Area { left: 0.1, top: 0.2, right: 0.33, bottom: 0.4 } };
        assert_eq!(serde_json::from_str::<Spot>(&spot.json()).unwrap(), spot);
    }
}
