//! The pivot builder: the user picks rows, columns, a measure and a look.

use crate::catch;
use crate::charts::{Column, Columns, Ink, Unit};
use crate::desk::scope_help;
use crate::filters::{Choices, WEEKDAYS, menu};
use crate::lens::{quarters, told};
use crate::log::{OF_VOLUME, PER_HUNDRED};
use crate::look::{amount_color, count, marks, scrolled};
use crate::views::{ENOUGH, ERRORS, GROSS, Go, NET, SHORT_DAY, enough};
use eframe::egui::{self, Align2, Rect, Sense, Ui, pos2, vec2};
use osd_engine::{Books, Cents, Field, Group, Measure, Period, Pivot, Summary, Value, View};
use osd_export::Value as Shown;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

const FIELDS: [(Field, &str, &str); 10] = [
    (Field::Site, "Site", ""),
    (Field::Attendant, "Attendant", ""),
    (Field::Year, "Year", ""),
    (Field::Month, "Month", "Each month of each year, such as March 2025."),
    (Field::Week, "Week", "Sunday to Saturday."),
    (Field::Day, "Day", ""),
    (Field::MonthOfYear, "Month of the year", "Every March together, whatever the year."),
    (Field::Weekday, "Weekday", ""),
    (Field::Third, "Part of the month", "Days 1 to 10, 11 to 20, and 21 to the end."),
    (Field::Kind, "Over or short", ""),
];

const MEASURES: [(Measure, &str, &str); 16] = [
    (Measure::Errors, "Errors", ERRORS),
    (Measure::OverDays, "Over days", "Attendant days that came out over."),
    (Measure::ShortDays, "Short days", "Attendant days that came out short."),
    (Measure::Net, "Net", NET),
    (Measure::Gross, "Gross", GROSS),
    (Measure::Overs, "Total overs", "All the over amounts added up."),
    (Measure::Shorts, "Total shorts", "All the short amounts added up."),
    (Measure::AverageSize, "Average size", "Gross divided by errors."),
    (Measure::AverageOver, "Average over", "Total overs divided by over days."),
    (Measure::AverageShort, "Average short", "Total shorts divided by short days."),
    (Measure::LargestOver, "Largest over", "The biggest single over."),
    (Measure::LargestShort, "Largest short", "The biggest single short."),
    (Measure::ShareOfErrors, "% of errors", "Errors as a share of all errors in view."),
    (Measure::ShareOfGross, "% of gross", "Gross as a share of the gross of everything in view."),
    (Measure::PerHundred, "Errors per 100 transactions", PER_HUNDRED),
    (Measure::ShareOfVolume, "% of dollar volume", OF_VOLUME),
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Look {
    Table,
    Shaded,
    Bars,
    Line,
}

const LOOKS: [(Look, &str); 4] =
    [(Look::Table, "Table"), (Look::Shaded, "Shaded table"), (Look::Bars, "Bars"), (Look::Line, "Lines")];

/// What the user picked, as saved views keep it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Picks {
    rows: Field,
    cols: Option<Field>,
    measure: Measure,
    look: Look,
    /// The column to sort by, or `None` for the total, and whether the biggest
    /// comes first. Nothing here means the usual order.
    sort: Option<(Option<usize>, bool)>,
}

impl Default for Picks {
    fn default() -> Picks {
        Picks {
            rows: Field::Attendant,
            cols: Some(Field::Year),
            measure: Measure::Errors,
            look: Look::Table,
            sort: None,
        }
    }
}

#[derive(Default)]
pub struct PivotPage {
    pub picks: Picks,
    made_for: Option<(u64, Field, Option<Field>)>,
    pivot: Pivot,
}

fn is_time(f: Field) -> bool {
    matches!(f, Field::Year | Field::Month | Field::Week | Field::Day)
}

fn field_name(f: Field, choices: &Choices) -> &str {
    match f {
        Field::Custom(id) => choices.field(id).map_or("", |f| &f.name),
        _ => FIELDS.iter().find(|(x, ..)| *x == f).map_or("", |(_, name, _)| name),
    }
}

/// Every field there is, the user's own last.
fn fields(choices: &Choices) -> impl Iterator<Item = (Field, &str, &'static str)> {
    let own = choices.fields.iter().map(|(f, _)| (Field::Custom(f.id), f.name.as_str(), scope_help(f.scope)));
    FIELDS.into_iter().chain(own)
}

impl Picks {
    /// Drops fields that were deleted, and returns false if there were any.
    pub fn keep_known(&mut self, books: &Books) -> bool {
        let known = |f: Field| !matches!(f, Field::Custom(id) if books.extras.custom(id).is_none());
        if known(self.rows) && self.cols.is_none_or(known) {
            return true;
        }
        *self = Picks::default();
        false
    }
}

fn measure_help(m: Measure) -> &'static str {
    MEASURES.iter().find(|(x, ..)| *x == m).map_or("", |(.., help)| help)
}

fn measure_name(m: Measure) -> &'static str {
    MEASURES.iter().find(|(x, ..)| *x == m).map_or("", |(_, name, _)| name)
}

fn group_name(g: &Group, short: bool, choices: &Choices) -> String {
    match g {
        Group::Site(name) => name.clone(),
        Group::Person(_, id) => choices.person(*id).unwrap_or_default().to_owned(),
        Group::Span(from, to) => {
            let format = |f: &str| from.format(f).to_string();
            if (*from, *to) == Period::Year.around(*from) {
                format("%Y")
            } else if (*from, *to) == Period::Month.around(*from) {
                format(if short { "%b %Y" } else { "%B %Y" })
            } else if short {
                format("%b %-d, %y")
            } else if from == to {
                format("%a %b %-d, %Y")
            } else {
                format!("{} to {}", format("%b %-d"), to.format(SHORT_DAY))
            }
        }
        Group::MonthOfYear(m) => {
            let day = chrono::NaiveDate::from_ymd_opt(2000, *m, 1).unwrap_or_default();
            day.format(if short { "%b" } else { "%B" }).to_string()
        }
        Group::Weekday(d) => if short { &WEEKDAYS[*d][..3] } else { WEEKDAYS[*d] }.to_owned(),
        Group::Third(n) => ["Days 1 to 10", "Days 11 to 20", "Day 21 to the end"][*n].to_owned(),
        Group::Over => "Over".to_owned(),
        Group::Short => "Short".to_owned(),
        Group::Clean => "No error".to_owned(),
        Group::Custom { val: Some(v), .. } => v.to_string(),
        Group::Custom { val: None, .. } => "Not filled in".to_owned(),
    }
}

/// What a cell says. A dash means there are no records.
fn written(m: Measure, s: Option<&Summary>, whole: &Summary) -> Shown {
    let Some(s) = s else { return "—".into() };
    let few = m.needs_enough() && m.sample(s) < ENOUGH;
    match m.of(s, whole) {
        Value::Rate(None) | Value::Share(None) => "—".into(),
        Value::Money(None) => "None".into(),
        _ if few => Shown::Few,
        Value::Count(n) => Shown::Count(n),
        Value::Money(Some(c)) => Shown::Money(c),
        Value::Rate(rate) => Shown::Rate(rate),
        Value::Share(share) => Shown::Share(share),
    }
}

fn is_number(v: &Shown) -> bool {
    !matches!(v, Shown::Text(_) | Shown::Few)
}

/// The same cell as a whole number to sort, shade and draw by. Shares are in
/// hundredths of a percent.
fn size(m: Measure, s: Option<&Summary>, whole: &Summary) -> Option<i64> {
    let s = s.filter(|s| is_number(&written(m, Some(s), whole)))?;
    match m.of(s, whole) {
        Value::Count(n) => i64::try_from(n).ok(),
        Value::Money(c) => c.map(|c| c.0),
        Value::Share(share) => share.map(|p| (p * 10_000.0).round() as i64),
        Value::Rate(rate) => rate.map(|r| (r * 100.0).round() as i64),
    }
}

impl PivotPage {
    pub fn show(&mut self, ui: &mut Ui, books: &Books, view: &View, choices: &Choices, version: u64) -> Option<Go> {
        self.choose(ui, choices);
        let p = self.picks;
        let wanted = (version, p.rows, p.cols);
        if self.made_for != Some(wanted) {
            self.made_for = Some(wanted);
            self.pivot = books.pivot(view, p.rows, p.cols);
        }
        if p.sort.is_some_and(|(col, _)| col.is_some_and(|c| c >= self.pivot.cols.len())) {
            self.picks.sort = None;
        }
        let shares = matches!(p.measure, Measure::ShareOfErrors | Measure::ShareOfGross);
        if shares && !enough(&self.pivot.whole) {
            ui.add_space(16.0);
            ui.label(format!("Not enough data. A share needs at least {ENOUGH} errors in view."));
            return None;
        }
        let volume = matches!(p.measure, Measure::PerHundred | Measure::ShareOfVolume);
        if volume && self.pivot.whole.rates == Default::default() {
            ui.add_space(16.0);
            ui.label("No comparison data available. Add transactions on the Transactions page first.");
            return None;
        }
        let note = match p.look {
            Look::Table => {
                "Point at a number for the errors behind it, and click it for the records. A dash means no records."
            }
            Look::Shaded => {
                "Stronger colors are further from zero. Click a number for the records. A dash means no records."
            }
            Look::Bars | Look::Line => {
                "Point at the chart for the figures, and click it for the records. Stripes mean no records."
            }
        };
        ui.weak(if volume { note.replace("no records.", "no counts.") } else { note.to_owned() });
        ui.add_space(4.0);
        match p.look {
            Look::Table | Look::Shaded => self.table(ui, choices),
            Look::Bars | Look::Line => scrolled(ui, "Pivot", |ui| self.charts(ui, choices)),
        }
    }

    fn choose(&mut self, ui: &mut Ui, choices: &Choices) {
        let p = &mut self.picks;
        let before = *p;
        ui.horizontal_wrapped(|ui| {
            menu(ui, &format!("Rows: {}", field_name(p.rows, choices)), |ui| {
                for (f, name, help) in fields(choices) {
                    if ui.radio(p.rows == f, name).on_hover_text(help).clicked() {
                        // Picking what the columns already show swaps the two.
                        if p.cols == Some(f) {
                            p.cols = Some(p.rows);
                        }
                        p.rows = f;
                    }
                }
            });
            menu(ui, &format!("Columns: {}", p.cols.map_or("none", |c| field_name(c, choices))), |ui| {
                ui.radio_value(&mut p.cols, None, "No columns");
                for (f, name, help) in fields(choices) {
                    if ui.radio(p.cols == Some(f), name).on_hover_text(help).clicked() {
                        if p.rows == f {
                            p.rows =
                                p.cols.unwrap_or(if f == Field::Attendant { Field::Site } else { Field::Attendant });
                        }
                        p.cols = Some(f);
                    }
                }
            });
            menu(ui, &format!("Measure: {}", measure_name(p.measure)), |ui| {
                for (m, name, help) in MEASURES {
                    ui.radio_value(&mut p.measure, m, name).on_hover_text(help);
                }
            });
            if let Some(cols) = p.cols
                && ui.button("Swap rows and columns").clicked()
            {
                (p.rows, p.cols) = (cols, Some(p.rows));
            }
            ui.separator();
            for (look, name) in LOOKS {
                ui.selectable_value(&mut p.look, look, name);
            }
        });
        if (before.rows, before.cols) != (p.rows, p.cols) {
            p.sort = None;
        }
    }

    /// The summary a cell shows. Column `None` is the total.
    fn cell(&self, row: Option<usize>, col: Option<usize>) -> Option<&Summary> {
        match (row, col) {
            (None, None) => Some(&self.pivot.whole),
            (Some(r), None) => Some(&self.pivot.rows[r].sum),
            (None, Some(c)) => Some(&self.pivot.cols[c].sum),
            (Some(r), Some(c)) => self.pivot.cell(r, c),
        }
    }

    fn open(&self, row: Option<usize>, col: Option<usize>, choices: &Choices) -> Option<Go> {
        let s = self.cell(row, col)?;
        let row = row.map(|r| &self.pivot.rows[r].group);
        let col = col.map(|c| &self.pivot.cols[c].group);
        let mut title: Vec<_> = [row, col].into_iter().flatten().map(|g| group_name(g, false, choices)).collect();
        title.push(measure_name(self.picks.measure).to_lowercase());
        let mut filters: Vec<_> = [row, col].into_iter().flatten().map(Group::filter).collect();
        filters.push(self.picks.measure.behind(s));
        Some(Go::Records(title.join(", "), filters))
    }

    /// Rows in the order to show them.
    fn order(&self, newest_first: bool) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.pivot.rows.len()).collect();
        if let Some((col, down)) = self.picks.sort {
            let key = |r: &usize| size(self.picks.measure, self.cell(Some(*r), col), &self.pivot.whole);
            // Rows without a number go last either way.
            order.sort_by(|a, b| match (key(a), key(b)) {
                (Some(a), Some(b)) if down => b.cmp(&a),
                (Some(a), Some(b)) => a.cmp(&b),
                (a, b) => a.is_none().cmp(&b.is_none()),
            });
        } else if newest_first && is_time(self.picks.rows) {
            order.reverse();
        }
        order
    }

    fn title(&self, choices: &Choices) -> String {
        let Picks { rows, cols, measure, .. } = self.picks;
        let by = cols.map(|c| format!(" and {}", field_name(c, choices).to_lowercase())).unwrap_or_default();
        format!("{} by {}{by}", measure_name(measure), field_name(rows, choices).to_lowercase())
    }

    /// Every cell, for a file. The first row is the total.
    fn sheet(
        &self,
        order: &[usize],
        columns: &[Option<usize>],
        choices: &Choices,
    ) -> (Vec<osd_export::Col>, Vec<Vec<Shown>>) {
        let measure = self.picks.measure;
        let about = catch::col(measure_name(measure), true, measure_help(measure)).meaning;
        let field = field_name(self.picks.rows, choices);
        let first = format!("Each row is one {}.", field.to_lowercase());
        let mut cols = vec![catch::col_of(field, false, first, "Records with the same answer are put together.")];
        cols.extend(columns.iter().map(|c| {
            let name = c.map_or("Total".to_owned(), |c| group_name(&self.pivot.cols[c].group, false, choices));
            let what =
                format!("{} for {}. {}", measure_name(measure), c.map_or("the whole row", |_| &name), about.what);
            catch::col_of(&name, true, what, &about.how)
        }));
        let line = |row: Option<usize>| {
            let name = row.map_or("Total".to_owned(), |r| group_name(&self.pivot.rows[r].group, false, choices));
            let cells = columns.iter().map(|c| written(measure, self.cell(row, *c), &self.pivot.whole));
            std::iter::once(Shown::Text(name)).chain(cells).collect()
        };
        (cols, std::iter::once(None).chain(order.iter().copied().map(Some)).map(line).collect())
    }

    /// Only the cells on screen are drawn, so any size stays quick.
    fn table(&mut self, ui: &mut Ui, choices: &Choices) -> Option<Go> {
        const ROW: f32 = 24.0;
        const NAME: f32 = 190.0;
        let measure = self.picks.measure;
        let order = self.order(true);
        // The total, then each column.
        let columns: Vec<Option<usize>> = std::iter::once(None).chain((0..self.pivot.cols.len()).map(Some)).collect();
        let heads: Vec<String> = columns
            .iter()
            .map(|c| c.map_or_else(|| "Total".to_owned(), |c| group_name(&self.pivot.cols[c].group, true, choices)))
            .collect();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let wide = |t: &str| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), egui::Color32::BLACK).size().x;
        let least = if measure.needs_enough() { wide("Not enough data") } else { 72.0 };
        let width = heads.iter().map(|h| wide(h) + 14.0).fold(least, f32::max) + 16.0;
        // Shorts end in a parenthesis. Other numbers get the same room.
        let bracket = wide(")");
        let shaded = self.picks.look == Look::Shaded;
        let cuts = if shaded {
            let cells = (0..self.pivot.rows.len()).flat_map(|r| {
                let cols = if self.pivot.cols.is_empty() { &columns[..1] } else { &columns[1..] };
                cols.iter().map(move |c| (r, *c))
            });
            quarters(cells.filter_map(|(r, c)| size(measure, self.cell(Some(r), c), &self.pivot.whole)).map(i64::abs))
        } else {
            Vec::new()
        };
        catch::name(self.title(choices));
        catch::table(|| self.sheet(&order, &columns, choices));
        let ink = marks(ui);
        let mut go = None;
        let mut sort = None;
        egui::ScrollArea::both().id_salt("pivot table").auto_shrink(false).show(ui, |ui| {
            let whole = vec2(NAME + width * columns.len() as f32, ROW * (order.len() + 2) as f32);
            let (rect, _) = ui.allocate_exact_size(whole, Sense::hover());
            let seen = ui.clip_rect().intersect(rect);
            // The headings and names stay put while the rest scrolls under them.
            let (left, top) = (seen.min.x + NAME, seen.min.y + 2.0 * ROW);
            let x = |c: usize| rect.min.x + NAME + c as f32 * width;
            let y = |r: usize| rect.min.y + (r + 2) as f32 * ROW;
            // One more each way, so the Tab key can move past the edge.
            let near = |from: f32, to: f32, step: f32, len: usize| {
                let first = (from / step).floor().max(0.0) as usize;
                first.saturating_sub(1)..((to / step).ceil().max(0.0) as usize + 1).min(len)
            };
            let some_rows = near(top - y(0), seen.max.y - y(0), ROW, order.len());
            let some_cols = near(left - x(0), seen.max.x - x(0), width, columns.len());
            let id = ui.scope_id().with("cell");
            let hover = ui.visuals().widgets.hovered.weak_bg_fill;
            let focus = ui.visuals().selection.stroke;

            let mut show_cell = |ui: &mut Ui, place: Rect, row: Option<usize>, column: usize, clip: Rect| {
                let col = columns[column];
                let s = self.cell(row, col);
                let value = written(measure, s, &self.pivot.whole);
                let (text, is_number) = (value.text(), is_number(&value));
                let amount = if let Shown::Money(c) = value { c } else { Cents::ZERO };
                let paint = ui.painter().with_clip_rect(clip);
                if is_number && row.is_some() && (col.is_some() || self.pivot.cols.is_empty()) && shaded {
                    let v = size(measure, s, &self.pivot.whole).unwrap_or(0);
                    let level = cuts.iter().filter(|c| v.abs() > **c).count();
                    let base = if v < 0 {
                        ink.short
                    } else if matches!(measure, Measure::Net) {
                        ink.over
                    } else {
                        ink.accent
                    };
                    if v != 0 {
                        let fill = base.gamma_multiply(0.08 + 0.06 * level as f32);
                        paint.rect_filled(place.shrink(1.0), 2.0, fill);
                    }
                }
                let color = if is_number { amount_color(ui, amount) } else { ui.visuals().weak_text_color() };
                if is_number {
                    let r = ui.interact(place.intersect(clip), id.with((row, column)), Sense::click());
                    if r.gained_focus() {
                        // Clear of the headings and names.
                        ui.scroll_to_rect(Rect::from_min_max(place.min - vec2(NAME, 2.0 * ROW), place.max), None);
                    }
                    if r.hovered() {
                        paint.rect_filled(place, 2.0, hover);
                    }
                    if r.has_focus() {
                        paint.rect_stroke(place, 2.0, focus, egui::StrokeKind::Inside);
                    }
                    let name = |short| {
                        let r = row.map(|r| group_name(&self.pivot.rows[r].group, short, choices));
                        let c = col.map(|c| group_name(&self.pivot.cols[c].group, short, choices));
                        let all: Vec<_> = r.into_iter().chain(c).collect();
                        if all.is_empty() { "Everything in view".to_owned() } else { all.join(", ") }
                    };
                    r.widget_info(|| {
                        let text = format!("{}: {} {text}", name(false), measure_name(measure));
                        egui::WidgetInfo::labeled(egui::Role::Button, true, text)
                    });
                    if r.clicked() {
                        go = self.open(row, col, choices);
                    }
                    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
                        ui.label(format!(
                            "{}\n{}\nClick to see the records.",
                            name(false),
                            s.map(told).unwrap_or_default()
                        ));
                    });
                }
                let gap = if amount.is_short() { 8.0 } else { 8.0 + bracket };
                let at = pos2(place.max.x - gap, place.center().y);
                paint.text(at, Align2::RIGHT_CENTER, text, font.clone(), color);
            };

            let stripe = ui.visuals().faint_bg_color;
            let place = |c: usize, y: f32| Rect::from_min_size(pos2(x(c), y), vec2(width, ROW));
            let body = Rect::from_min_max(pos2(left, top), seen.max);
            let paint = ui.painter().with_clip_rect(seen);
            for n in some_rows.clone() {
                let clip = Rect::from_min_max(pos2(seen.min.x, top), seen.max);
                let line = Rect::from_min_size(pos2(seen.min.x, y(n)), vec2(seen.width(), ROW));
                if n % 2 == 1 {
                    paint.with_clip_rect(clip).rect_filled(line, 0.0, stripe);
                }
                let name = group_name(&self.pivot.rows[order[n]].group, false, choices);
                let names = clip.intersect(Rect::everything_left_of(left - 6.0));
                let at = pos2(seen.min.x + 4.0, line.center().y);
                paint.with_clip_rect(names).text(
                    at,
                    Align2::LEFT_CENTER,
                    name,
                    font.clone(),
                    ui.visuals().text_color(),
                );
                for c in some_cols.clone() {
                    show_cell(ui, place(c, y(n)), Some(order[n]), c, body);
                }
            }
            let totals = Rect::from_min_max(pos2(left, seen.min.y + ROW), pos2(seen.max.x, top));
            for c in some_cols.clone() {
                show_cell(ui, place(c, seen.min.y + ROW), None, c, totals);
            }
            let strong = ui.visuals().strong_text_color();
            let at = |line: f32| pos2(seen.min.x + 4.0, seen.min.y + ROW * (line + 0.5));
            paint.text(at(0.0), Align2::LEFT_CENTER, field_name(self.picks.rows, choices), font.clone(), strong);
            paint.text(at(1.0), Align2::LEFT_CENTER, "Total", font.clone(), strong);
            paint.hline(seen.x_range(), top, egui::Stroke::new(1.0, ink.axis));
            let headings = Rect::from_min_max(pos2(left, seen.min.y), pos2(seen.max.x, seen.min.y + ROW));
            for c in some_cols {
                let r = place(c, seen.min.y);
                let down = self.picks.sort.filter(|(col, _)| *col == columns[c]).map(|(_, down)| down);
                let button = ui.interact(r.intersect(headings), id.with(("sort", c)), Sense::click());
                button.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sort by {}", heads[c]))
                });
                let paint = paint.with_clip_rect(headings);
                if button.hovered() {
                    paint.rect_filled(r, 2.0, hover);
                }
                if button.has_focus() {
                    paint.rect_stroke(r, 2.0, focus, egui::StrokeKind::Inside);
                }
                let arrow = match down {
                    Some(true) => " ▼",
                    Some(false) => " ▲",
                    None => "",
                };
                let at = pos2(r.max.x - 8.0 - bracket, r.center().y);
                paint.text(at, Align2::RIGHT_CENTER, format!("{}{arrow}", heads[c]), font.clone(), strong);
                if button.on_hover_text("Click to sort. The third click goes back to the usual order.").clicked() {
                    sort = Some(match down {
                        None => Some((columns[c], true)),
                        Some(true) => Some((columns[c], false)),
                        Some(false) => None,
                    });
                }
            }
        });
        if let Some(sort) = sort {
            self.picks.sort = sort;
            ui.ctx().request_repaint();
        }
        go
    }

    /// One chart, or a small one for each column, all on the same scale.
    fn charts(&self, ui: &mut Ui, choices: &Choices) -> Option<Go> {
        const MOST: usize = 24;
        let Picks { rows, measure, look, .. } = self.picks;
        // Periods without records keep their place, so time is never squeezed.
        let order: Vec<(Group, Option<usize>)> = if is_time(rows) && self.picks.sort.is_none() {
            self.with_gaps(rows)
        } else {
            self.order(false).into_iter().map(|r| (self.pivot.rows[r].group.clone(), Some(r))).collect()
        };
        let panels: Vec<Option<usize>> = if self.pivot.cols.is_empty() {
            vec![None]
        } else {
            (0..self.pivot.cols.len()).take(MOST).map(Some).collect()
        };
        let value =
            |row: Option<usize>, col| size(measure, row.and_then(|r| self.cell(Some(r), col)), &self.pivot.whole);
        let all = || panels.iter().flat_map(|c| order.iter().filter_map(|(_, r)| value(*r, *c)));
        let scale = (all().min().unwrap_or(0).min(0), all().max().unwrap_or(0).max(0));
        let unit = match measure.of(&self.pivot.whole, &self.pivot.whole) {
            Value::Count(_) => Unit::Count,
            Value::Money(_) => Unit::Money,
            Value::Share(_) => Unit::Percent,
            Value::Rate(_) => Unit::Rate,
        };
        let signed = matches!(measure, Measure::Net | Measure::Overs | Measure::Shorts | Measure::AverageOver)
            || matches!(measure, Measure::AverageShort | Measure::LargestOver | Measure::LargestShort);
        if self.pivot.cols.len() > MOST {
            catch::label(
                ui,
                format!(
                    "Showing the first {MOST} of {}. Filter to see the others, or swap rows and columns.",
                    count(self.pivot.cols.len() as u64)
                ),
            );
        }
        // The same for every chart, so worked out once.
        let labels: Vec<_> =
            order.iter().map(|(g, _)| (group_name(g, false, choices), group_name(g, true, choices))).collect();
        let mut size_of_one: Option<f32> = None;
        let mut go = None;
        for col in &panels {
            // Charts far out of sight only take up their room.
            if let Some(height) = size_of_one.filter(|_| !catch::is_on()) {
                let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
                if !ui.clip_rect().expand(height).intersects(room) {
                    ui.allocate_space(room.size());
                    continue;
                }
            }
            let top = ui.cursor().top();
            let title = col.map(|c| group_name(&self.pivot.cols[c].group, false, choices));
            let heading = match &title {
                Some(t) => format!("{t}: {}", measure_name(measure).to_lowercase()),
                None => format!("{} by {}", measure_name(measure), field_name(rows, choices).to_lowercase()),
            };
            ui.add_space(8.0);
            ui.strong(&heading);
            let columns: Vec<_> = order
                .iter()
                .zip(&labels)
                .map(|((_, row), (long, short))| {
                    let s = row.and_then(|r| self.cell(Some(r), *col));
                    let v = value(*row, *col);
                    let mut tip = long.clone();
                    match s {
                        None => tip += "\nNo records.",
                        Some(s) => {
                            let text = written(measure, Some(s), &self.pivot.whole).text();
                            tip += &format!("\n{}: {text}\n{}", measure_name(measure), told(s));
                        }
                    }
                    Column {
                        label: short.clone(),
                        up: v.unwrap_or(0).max(0),
                        down: v.unwrap_or(0).min(0),
                        red: false,
                        known: v.is_some(),
                        tip,
                    }
                })
                .collect();
            let opened = Columns {
                name: &heading,
                columns: &columns,
                line: None,
                ink: if signed && look == Look::Bars { Ink::OverShort } else { Ink::Plain },
                unit,
                height: if col.is_some() { 190.0 } else { 320.0 },
                values: look == Look::Bars && columns.len() <= 12,
                joined: look == Look::Line,
                scale: Some(scale),
                listed: false,
                what: measure_help(measure),
            }
            .show(ui);
            if let Some(row) = opened.and_then(|i| order[i].1).filter(|r| self.cell(Some(*r), *col).is_some()) {
                go = self.open(Some(row), *col, choices);
            }
            size_of_one = Some(ui.cursor().top() - top - ui.spacing().item_spacing.y);
        }
        ui.add_space(12.0);
        go
    }

    /// Every period from the first to the last, with its row if it has one.
    fn with_gaps(&self, field: Field) -> Vec<(Group, Option<usize>)> {
        let period = match field {
            Field::Year => Period::Year,
            Field::Month => Period::Month,
            Field::Week => Period::Week,
            _ => Period::Day,
        };
        let mut out: Vec<(Group, Option<usize>)> = Vec::new();
        let mut next: Option<chrono::NaiveDate> = None;
        for (i, line) in self.pivot.rows.iter().enumerate() {
            let Group::Span(from, to) = line.group else { continue };
            while let Some(day) = next.filter(|d| d.cmp(&from) == Ordering::Less) {
                let (a, b) = period.around(day);
                out.push((Group::Span(a, b), None));
                next = b.succ_opt();
            }
            out.push((line.group.clone(), Some(i)));
            next = to.succ_opt();
        }
        out
    }
}
