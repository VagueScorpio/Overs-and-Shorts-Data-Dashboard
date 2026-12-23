//! Draws the charts: columns, a calendar and box plots.
//!
//! Each chart is one stop for the Tab key. The arrow keys move along it and
//! Enter opens what is marked, the same as pointing and clicking.

use crate::look::{Marks, amount_color, count, marks, money};
use chrono::{Datelike, Days, NaiveDate};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use osd_engine::{Cents, Spread};

const SMALL: FontId = FontId::proportional(12.0);

/// What the user is pointing at, by mouse or keyboard, and what they opened.
struct Aim {
    at: Option<usize>,
    opened: Option<usize>,
}

/// Follows the mouse and keyboard over a chart of `len` marks.
fn aim(
    ui: &Ui,
    rect: Rect,
    name: &str,
    len: usize,
    find: impl Fn(Pos2) -> Option<usize>,
    steps: &[(Key, isize)],
    tell: impl Fn(usize) -> String,
) -> Aim {
    let id = ui.scope_id().with(name);
    let r = ui.interact(rect, id, Sense::click());
    let mut chosen = ui.data(|d| d.get_temp::<usize>(id)).filter(|i| *i < len);
    let pointed = r.hover_pos().and_then(&find);
    if r.has_focus() {
        let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        for (key, step) in steps {
            if ui.input(|i| i.key_pressed(*key)) {
                chosen =
                    Some(chosen.map_or(len.saturating_sub(1), |c| {
                        c.checked_add_signed(*step).filter(|i| *i < len).unwrap_or(c)
                    }));
            }
        }
        if let Some(i) = chosen {
            ui.data_mut(|d| d.insert_temp(id, i));
        }
        ui.painter().rect_stroke(rect, 2.0, ui.visuals().selection.stroke, StrokeKind::Inside);
    }
    let by_keyboard = if r.has_focus() { chosen } else { None };
    let at = pointed.or(by_keyboard);
    // Enter and Space also count as clicks, but have no pointer position.
    let opened = r.clicked().then(|| r.interact_pointer_pos().map_or(by_keyboard, &find)).flatten();
    r.widget_info(|| {
        let what = at.map_or_else(|| "use the arrow keys to read it".to_owned(), |i| tell(i).replace('\n', ", "));
        WidgetInfo::labeled(Role::Button, true, format!("{name}: {what}"))
    });
    if let Some(i) = at {
        let text = format!("{}\nClick to see the records.", tell(i));
        if pointed.is_some() {
            r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text_at_pointer(text);
        } else {
            r.show_tooltip_text(text);
        }
    }
    Aim { at, opened }
}

/// Colors for a chart's bars.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// Overs plain and shorts red, as everywhere in the app.
    OverShort,
    /// One color, for sizes and counts.
    Plain,
}

/// What the numbers in a chart are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Count,
    /// In cents.
    Money,
    /// In hundredths of a percent.
    Percent,
    /// In hundredths.
    Rate,
}

pub struct Column {
    /// Under the bar, when there is room.
    pub label: String,
    /// Zero or more, drawn upward.
    pub up: i64,
    /// Zero or less, drawn downward.
    pub down: i64,
    /// Draw it as a short even though it goes up, as when counting shorts.
    pub red: bool,
    /// False when no file covers it, which must not look like zero.
    pub known: bool,
    pub tip: String,
}

pub struct Columns<'a> {
    /// Different for every chart on a page.
    pub name: &'a str,
    pub columns: &'a [Column],
    /// A line over the bars, and what it is called.
    pub line: Option<(&'a str, &'a [Option<f64>])>,
    pub ink: Ink,
    pub unit: Unit,
    pub height: f32,
    /// Write each bar's value on it. Only for a few bars.
    pub values: bool,
    /// Join the values with a line in place of bars.
    pub joined: bool,
    /// The lowest and highest value to leave room for, so charts can match.
    pub scale: Option<(i64, i64)>,
}

/// A round number at or above `rough`: 1, 2 or 5 and zeros.
fn round_step(rough: f64, least: f64) -> f64 {
    let rough = rough.max(least);
    let power = 10f64.powf(rough.log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|n| n * power).into_iter().find(|s| *s >= rough * 0.999).unwrap_or(rough)
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), SMALL, Color32::BLACK).size().x
}

fn crisp(ui: &Ui, y: f32) -> f32 {
    let scale = ui.pixels_per_point();
    ((y * scale).floor() + 0.5) / scale
}

fn number(value: i64, unit: Unit) -> String {
    match unit {
        Unit::Money => money(Cents(value)),
        Unit::Count => count(value.unsigned_abs()),
        Unit::Percent => format!("{}%", value as f64 / 100.0),
        Unit::Rate => format!("{}", value as f64 / 100.0),
    }
}

/// A row of small samples that say what each color means.
pub fn legend(ui: &mut Ui, items: &[(Color32, bool, &str)]) {
    ui.horizontal_wrapped(|ui| {
        for (color, line, text) in items {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            if *line {
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(2.0, *color));
            } else {
                ui.painter().rect_filled(rect.shrink(2.0), 2.0, *color);
            }
            ui.label(egui::RichText::new(*text).small());
            ui.add_space(8.0);
        }
    });
}

impl Columns<'_> {
    /// Returns the bar the user opened.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        let ink = marks(ui);
        if self.ink == Ink::OverShort {
            let mut items = vec![(ink.over, false, "Over"), (ink.short, false, "Short")];
            items.extend(self.line.map(|(name, _)| (ink.accent, true, name)));
            legend(ui, &items);
        } else if let Some((name, _)) = self.line {
            legend(ui, &[(ink.accent, false, "Each day"), (ui.visuals().text_color(), true, name)]);
        }
        let on_line = self.line.iter().flat_map(|(_, l)| l.iter().flatten().copied());
        let (low, high) = self.scale.unwrap_or_default();
        let top = self.columns.iter().map(|c| c.up as f64).chain(on_line.clone()).fold(high as f64, f64::max);
        let bottom = self.columns.iter().map(|c| c.down as f64).chain(on_line).fold(low as f64, f64::min);
        let step = round_step((top - bottom) / 5.0, if self.unit == Unit::Count { 1.0 } else { 10.0 });
        let (first, last) = ((bottom / step).floor() as i64, ((top / step).ceil() as i64).max(1));
        let ticks: Vec<_> = (first..=last).map(|n| (n as f64 * step) as i64).collect();
        let (floor, ceiling) = (first as f64 * step, last as f64 * step);
        let names: Vec<_> = ticks.iter().map(|t| number(*t, self.unit)).collect();
        let axis = names.iter().map(|n| text_width(ui, n)).fold(0.0, f32::max) + 8.0;
        // Room for a value above the highest bar and below the lowest.
        let margin = if self.values { 18.0 } else { 8.0 };
        let labels = 20.0;

        let mut opened = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (side, _) = ui.allocate_exact_size(vec2(axis, self.height), Sense::hover());
            let plot = side.y_range().shrink(margin).min..=(side.max.y - labels - margin);
            let y = |v: f64| egui::remap(v as f32, floor as f32..=ceiling as f32, *plot.end()..=*plot.start());
            for (tick, name) in ticks.iter().zip(&names) {
                let color =
                    if self.unit == Unit::Money { amount_color(ui, Cents(*tick)) } else { ui.visuals().text_color() };
                let at = pos2(side.max.x - 6.0, y(*tick as f64));
                ui.painter().text(at, Align2::RIGHT_CENTER, name, SMALL, color);
            }
            egui::ScrollArea::horizontal().id_salt(self.name).stick_to_right(true).show(ui, |ui| {
                let room = ui.available_width();
                let slot = (room / self.columns.len().max(1) as f32).clamp(8.0, 110.0);
                let width = (slot * self.columns.len() as f32).max(room);
                let (rect, _) = ui.allocate_exact_size(vec2(width, self.height), Sense::hover());
                opened = self.draw(ui, rect, slot, &ticks, y, &ink);
            });
        });
        opened
    }

    fn draw(
        &self,
        ui: &Ui,
        rect: Rect,
        slot: f32,
        ticks: &[i64],
        y: impl Fn(f64) -> f32,
        ink: &Marks,
    ) -> Option<usize> {
        let all = self.columns;
        let foot = rect.max.y - 20.0;
        let aim = aim(
            ui,
            rect,
            self.name,
            all.len(),
            |p| Some(((p.x - rect.min.x) / slot) as usize).filter(|i| *i < all.len()),
            &[(Key::ArrowLeft, -1), (Key::ArrowRight, 1)],
            |i| all[i].tip.clone(),
        );
        let paint = ui.painter();
        // Only what is on screen, since five years of days is a long chart.
        let seen = paint.clip_rect().x_range();
        let left = |i: usize| rect.min.x + i as f32 * slot;
        let start = (((seen.min - rect.min.x) / slot).floor().max(0.0) as usize).min(all.len());
        let end = (((seen.max - rect.min.x) / slot).ceil().max(0.0) as usize + 1).min(all.len());
        if let Some(i) = aim.at {
            let area = Rect::from_x_y_ranges(left(i)..=left(i) + slot, rect.min.y..=foot);
            paint.rect_filled(area, 0.0, ink.hover);
        }
        for tick in ticks {
            let color = if *tick == 0 { ink.axis } else { ink.grid };
            paint.hline(rect.x_range(), crisp(ui, y(*tick as f64)), Stroke::new(1.0, color));
        }
        let bar = (slot * 0.7).min(24.0).min(slot - 2.0);
        for (i, c) in all.iter().enumerate().take(end).skip(start) {
            let x = left(i) + slot / 2.0;
            if !c.known {
                unknown(paint, Rect::from_x_y_ranges(left(i)..=left(i) + slot, rect.min.y..=foot), ink);
                continue;
            }
            if self.joined {
                continue;
            }
            let round = (bar / 3.0).min(4.0) as u8;
            let across = x - bar / 2.0..=x + bar / 2.0;
            let (up, down) = if self.ink == Ink::Plain { (ink.accent, ink.accent) } else { (ink.over, ink.short) };
            if c.up > 0 {
                let r = Rect::from_x_y_ranges(across.clone(), y(c.up as f64).min(y(0.0) - 1.0)..=y(0.0));
                paint.rect_filled(
                    r,
                    CornerRadius { nw: round, ne: round, sw: 0, se: 0 },
                    if c.red { ink.short } else { up },
                );
            }
            if c.down < 0 {
                let r = Rect::from_x_y_ranges(across, y(0.0)..=y(c.down as f64).max(y(0.0) + 1.0));
                paint.rect_filled(r, CornerRadius { nw: 0, ne: 0, sw: round, se: round }, down);
            }
            if self.values {
                let text = |v: i64| {
                    (number(v, self.unit), amount_color(ui, if self.unit == Unit::Money { Cents(v) } else { Cents(0) }))
                };
                if c.up > 0 || c.down == 0 {
                    let (t, color) = text(c.up);
                    paint.text(pos2(x, y(c.up as f64) - 3.0), Align2::CENTER_BOTTOM, t, SMALL, color);
                }
                if c.down < 0 {
                    let (t, color) = text(c.down);
                    paint.text(pos2(x, y(c.down as f64) + 3.0), Align2::CENTER_TOP, t, SMALL, color);
                }
            }
        }
        if let Some((_, line)) = self.line {
            let color = if self.ink == Ink::Plain { ui.visuals().text_color() } else { ink.accent };
            let mut run = Vec::new();
            for i in start.saturating_sub(1)..=end.min(line.len()) {
                match line.get(i).copied().flatten().filter(|_| i < end) {
                    Some(v) => run.push(pos2(left(i) + slot / 2.0, y(v))),
                    None => {
                        paint.add(Shape::line(std::mem::take(&mut run), Stroke::new(2.0, color)));
                    }
                }
            }
        }
        if self.joined {
            let at = |i: usize| pos2(left(i) + slot / 2.0, y((all[i].up + all[i].down) as f64));
            let near = start.saturating_sub(1)..(end + 1).min(all.len());
            for i in near.clone().filter(|i| all[*i].known) {
                if i + 1 < near.end && all[i + 1].known {
                    paint.line_segment([at(i), at(i + 1)], Stroke::new(2.0, ink.accent));
                }
                let alone = (i == 0 || !all[i - 1].known) && all.get(i + 1).is_none_or(|c| !c.known);
                if slot >= 14.0 || alone || aim.at == Some(i) {
                    paint.circle_filled(at(i), if slot >= 14.0 { 4.0 } else { 3.0 }, ink.accent);
                }
            }
        }
        // Skip labels that would run into each other.
        let widest = all.iter().map(|c| text_width(ui, &c.label)).fold(0.0, f32::max) + 12.0;
        let every = ((widest / slot).ceil() as usize).max(1);
        // The last label is moved in from the edge, so it can meet the one before.
        let mut free = f32::INFINITY;
        for i in (0..all.len()).rev().step_by(every) {
            let half = text_width(ui, &all[i].label) / 2.0;
            let x = (left(i) + slot / 2.0).min(rect.max.x - half).max(rect.min.x + half);
            if x + half + 6.0 > free {
                continue;
            }
            free = x - half;
            if !(start..end).contains(&i) {
                continue;
            }
            paint.text(pos2(x, foot + 4.0), Align2::CENTER_TOP, &all[i].label, SMALL, ui.visuals().text_color());
        }
        aim.opened
    }
}

/// Slanted lines where nothing is known.
fn unknown(paint: &egui::Painter, rect: Rect, ink: &Marks) {
    let paint = paint.with_clip_rect(rect.intersect(paint.clip_rect()));
    let mut x = rect.min.x - rect.height();
    while x < rect.max.x {
        paint.line_segment([pos2(x, rect.max.y), pos2(x + rect.height(), rect.min.y)], Stroke::new(1.0, ink.grid));
        x += 6.0;
    }
}

/// How dark a day's square is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shade {
    /// No file covers the day.
    Unknown,
    Zero,
    /// Counts up from 0 for the smallest.
    Over(usize),
    Short(usize),
    Size(usize),
}

impl Shade {
    pub fn color(self, ink: &Marks) -> Color32 {
        match self {
            Shade::Unknown => Color32::TRANSPARENT,
            Shade::Zero => ink.zero,
            Shade::Over(n) => ink.overs[n.min(3)],
            Shade::Short(n) => ink.shorts[n.min(3)],
            Shade::Size(n) => ink.sizes[n.min(3)],
        }
    }
}

pub fn square(paint: &egui::Painter, rect: Rect, shade: Shade, ink: &Marks) {
    if shade == Shade::Unknown {
        paint.rect_stroke(rect, 2.0, Stroke::new(1.0, ink.grid), StrokeKind::Inside);
    } else {
        paint.rect_filled(rect, 2.0, shade.color(ink));
    }
}

/// One year as a square for each day. Columns are weeks from Sunday down to
/// Saturday. Returns the day the user opened.
pub fn year(
    ui: &mut Ui,
    year: i32,
    shade: impl Fn(NaiveDate) -> Shade,
    tell: impl Fn(NaiveDate) -> String,
) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, 1, 1)?;
    let length = if first.leap_year() { 366 } else { 365 };
    let lead = first.weekday().num_days_from_sunday() as usize;
    let ink = marks(ui);
    let mut opened = None;
    egui::ScrollArea::horizontal().id_salt(year).show(ui, |ui| {
        let (side, head) = (34.0, 18.0);
        let cell = ((ui.available_width() - side) / 54.0).floor().clamp(12.0, 20.0);
        let (rect, _) = ui.allocate_exact_size(vec2(side + 54.0 * cell, head + 7.0 * cell), Sense::hover());
        let grid = rect.min + vec2(side, head);
        let day = |i: usize| first + Days::new(i as u64);
        let place = |i: usize| {
            let n = i + lead;
            let at = grid + vec2((n / 7) as f32 * cell, (n % 7) as f32 * cell);
            Rect::from_min_size(at, vec2(cell - 2.0, cell - 2.0))
        };
        let find = |p: Pos2| {
            let at = p - grid;
            let (week, row) = ((at.x / cell).floor(), (at.y / cell).floor());
            (at.x >= 0.0 && (0.0..7.0).contains(&row)).then_some(())?;
            (week as usize * 7 + row as usize).checked_sub(lead).filter(|i| *i < length)
        };
        let name = format!("Calendar {year}");
        let keys = [(Key::ArrowLeft, -7), (Key::ArrowRight, 7), (Key::ArrowUp, -1), (Key::ArrowDown, 1)];
        let aim = aim(ui, rect, &name, length, find, &keys, |i| tell(day(i)));
        let (paint, text) = (ui.painter(), ui.visuals().text_color());
        for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
            let y = grid.y + (row as f32 + 0.5) * cell - 1.0;
            paint.text(pos2(grid.x - 6.0, y), Align2::RIGHT_CENTER, name, SMALL, text);
        }
        for i in 0..length {
            let d = day(i);
            let r = place(i);
            if d.day() == 1 {
                // A month starting midweek is named over its first whole week.
                let shift = if (i + lead).is_multiple_of(7) { 0.0 } else { cell };
                paint.text(pos2(r.min.x + shift, rect.min.y), Align2::LEFT_TOP, d.format("%b"), SMALL, text);
            }
            square(paint, r, shade(d), &ink);
        }
        if let Some(i) = aim.at {
            paint.rect_stroke(place(i).expand(1.0), 2.0, Stroke::new(2.0, text), StrokeKind::Outside);
        }
        opened = aim.opened.map(day);
    });
    opened
}

pub struct BoxRow {
    pub name: String,
    /// How many errors, and their spread if there are enough.
    pub count: u64,
    pub spread: Option<Spread>,
    pub tip: String,
}

/// One box plot to a row, on a shared scale. Returns the row the user opened.
pub fn boxes(ui: &mut Ui, name: &str, rows: &[BoxRow]) -> Option<usize> {
    const ROW: f32 = 28.0;
    const HEAD: f32 = 20.0;
    let ink = marks(ui);
    let shown = || rows.iter().filter_map(|r| r.spread.as_ref());
    let low = shown().map(|s| s.outside.first().map_or(s.low, |o| s.low.min(*o)).0).min().unwrap_or(0).min(0) as f64;
    let high = shown().map(|s| s.outside.last().map_or(s.high, |o| s.high.max(*o)).0).max().unwrap_or(0).max(0) as f64;
    let step = round_step((high - low) / 8.0, 10.0);
    let (first, last) = ((low / step).floor() as i64, ((high / step).ceil() as i64).max(1));
    let side = (rows.iter().map(|r| text_width(ui, &format!("{} ({})", r.name, r.count))).fold(60.0, f32::max) + 12.0)
        .min(240.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD + ROW * rows.len() as f32), Sense::hover());
    let plot = rect.min.x + side + 24.0..=rect.max.x - 24.0;
    let x = |cents: f64| {
        egui::remap(cents as f32, (first as f64 * step) as f32..=(last as f64 * step) as f32, plot.clone())
    };
    let aim = aim(
        ui,
        rect,
        name,
        rows.len(),
        |p| (p.y >= rect.min.y + HEAD).then(|| ((p.y - rect.min.y - HEAD) / ROW) as usize).filter(|i| *i < rows.len()),
        &[(Key::ArrowUp, -1), (Key::ArrowDown, 1)],
        |i| rows[i].tip.clone(),
    );
    let (paint, text) = (ui.painter(), ui.visuals().text_color());
    for n in first..=last {
        let cents = n as f64 * step;
        let color = if n == 0 { ink.axis } else { ink.grid };
        paint.vline(x(cents), rect.min.y + HEAD..=rect.max.y, Stroke::new(1.0, color));
        let amount = Cents(cents as i64);
        paint.text(pos2(x(cents), rect.min.y), Align2::CENTER_TOP, money(amount), SMALL, amount_color(ui, amount));
    }
    for (i, row) in rows.iter().enumerate() {
        let top = rect.min.y + HEAD + i as f32 * ROW;
        if top > paint.clip_rect().max.y || top + ROW < paint.clip_rect().min.y {
            continue;
        }
        let y = top + ROW / 2.0;
        if aim.at == Some(i) {
            paint.rect_filled(Rect::from_x_y_ranges(rect.x_range(), top..=top + ROW), 0.0, ink.hover);
        }
        let label = Rect::from_x_y_ranges(rect.min.x..=rect.min.x + side, top..=top + ROW);
        paint.with_clip_rect(label.intersect(paint.clip_rect())).text(
            pos2(label.min.x + 4.0, y),
            Align2::LEFT_CENTER,
            format!("{} ({})", row.name, count(row.count)),
            SMALL,
            text,
        );
        let Some(s) = &row.spread else {
            paint.text(pos2(*plot.start(), y), Align2::LEFT_CENTER, "Not enough data", SMALL, text);
            continue;
        };
        let at = |c: Cents| x(c.0 as f64);
        paint.hline(at(s.low)..=at(s.high), y, Stroke::new(1.5, ink.over));
        for end in [s.low, s.high] {
            paint.vline(at(end), y - 4.0..=y + 4.0, Stroke::new(1.5, ink.over));
        }
        let middle = Rect::from_x_y_ranges(at(s.low_quarter)..=at(s.high_quarter), y - 7.0..=y + 7.0);
        paint.rect_filled(middle, 2.0, ink.accent);
        paint.vline(at(s.middle), y - 9.0..=y + 9.0, Stroke::new(3.0, text));
        for o in &s.outside {
            paint.circle_stroke(
                pos2(at(*o), y),
                3.0,
                Stroke::new(1.0, if o.is_short() { ink.short } else { ink.over }),
            );
        }
    }
    aim.opened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_steps() {
        for (rough, least, want) in
            [(3.2, 1.0, 5.0), (0.0, 1.0, 1.0), (10.0, 1.0, 10.0), (101.0, 1.0, 200.0), (7e6, 10.0, 1e7)]
        {
            assert_eq!(round_step(rough, least), want, "{rough}");
        }
    }
}
