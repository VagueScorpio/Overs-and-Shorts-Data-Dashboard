//! Draws the app's charts for files, always on white.

use crate::Result;
use crate::fonts::{Fonts, Ruler};
use crate::model::{Col, Meaning, Table, Value};
use crate::picture::{Anchor, Color, Picture, RED, Shape, TEXT, gray};
use crate::words::{count, money};
use chrono::{Datelike, NaiveDate};
use osd_engine::{Cents, Spread};

/// Colors for a chart's bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// Overs plain and shorts red, as everywhere in the app.
    OverShort,
    /// One color, for sizes and counts.
    Plain,
}

/// What the numbers in a chart are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Count,
    /// In cents.
    Money,
    /// In hundredths of a percent.
    Percent,
    /// In hundredths.
    Rate,
}

impl Unit {
    /// For a scale, so without `.00`.
    pub fn write(self, value: i64) -> String {
        match self {
            Unit::Money => money(Cents(value)),
            Unit::Count => count(value.unsigned_abs()),
            Unit::Percent => format!("{}%", value as f64 / 100.0),
            Unit::Rate => format!("{}", value as f64 / 100.0),
        }
    }

    fn value(self, v: i64) -> Value {
        match self {
            Unit::Money => Value::Money(Cents(v)),
            Unit::Count => Value::Count(v.unsigned_abs()),
            Unit::Percent => Value::Share(Some(v as f64 / 10_000.0)),
            Unit::Rate => Value::Rate(Some(v as f64 / 100.0)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    /// Zero or more, drawn upward.
    pub up: i64,
    /// Zero or less, drawn downward.
    pub down: i64,
    /// Draw it as a short even though it goes up.
    pub red: bool,
    /// False when nothing is known, which must not look like zero.
    pub known: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bars {
    pub bars: Vec<Bar>,
    /// A line over the bars, and what it is called.
    pub line: Option<(String, Vec<Option<f64>>)>,
    pub ink: Ink,
    pub unit: Unit,
    /// Write each bar's value on it.
    pub values: bool,
    /// Join the values with a line in place of bars.
    pub joined: bool,
    /// The lowest and highest value to leave room for.
    pub scale: Option<(i64, i64)>,
}

/// How dark a day's square is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    /// No file covers the day.
    Unknown,
    Zero,
    /// Counts up from 0 for the smallest.
    Over(usize),
    Short(usize),
    Size(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub day: NaiveDate,
    pub shade: Shade,
    pub value: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Calendar {
    /// Every day of every year shown, newest year first.
    pub years: Vec<(i32, Vec<Day>)>,
    /// What each shade means.
    pub key: Vec<(Vec<Shade>, String)>,
    pub unit: Unit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Boxes {
    /// A name, how many errors, and their spread if there are enough.
    pub rows: Vec<(String, u64, Option<Spread>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Drawing {
    Bars(Bars),
    Calendar(Calendar),
    Boxes(Boxes),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub title: String,
    pub drawing: Drawing,
    /// A table in the same report already lists these figures.
    pub listed: bool,
    pub meaning: Meaning,
    pub mark: String,
}

/// A round number at or above `rough`: 1, 2 or 5 and zeros.
pub fn round_step(rough: f64, least: f64) -> f64 {
    let rough = rough.max(least);
    let power = 10f64.powf(rough.log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|n| n * power).into_iter().find(|s| *s >= rough * 0.999).unwrap_or(rough)
}

/// Round values for the scale, from below the lowest to above the highest.
pub fn axis(low: f64, high: f64, steps: f64, least: f64) -> Vec<i64> {
    let step = round_step((high - low) / steps, least);
    let (first, last) = ((low / step).floor() as i64, ((high / step).ceil() as i64).max(1));
    (first..=last).map(|n| (n as f64 * step) as i64).collect()
}

const OVER: Color = gray(80);
const SHORT: Color = [0xec, 0x46, 0x47];
const ACCENT: Color = [0x25, 0x7d, 0xe0];
const GRID: Color = gray(222);
const AXIS: Color = gray(130);
const SMALL: f32 = 12.0;
/// The narrowest picture. Charts with many bars are wider when on their own.
const WIDTH: f32 = 720.0;

impl Shade {
    fn color(self) -> Color {
        const OVERS: [Color; 4] = [gray(185), gray(140), gray(90), gray(25)];
        const SHORTS: [Color; 4] = [[0xf7, 0xb9, 0xb5], [0xee, 0x84, 0x80], [0xdc, 0x4a, 0x47], [0x9c, 0x1c, 0x17]];
        const SIZES: [Color; 4] = [[0xb6, 0xd5, 0xf8], [0x6a, 0xab, 0xf1], ACCENT, [0x0f, 0x4a, 0x96]];
        match self {
            Shade::Unknown => gray(255),
            Shade::Zero => gray(232),
            Shade::Over(n) => OVERS[n.min(3)],
            Shade::Short(n) => SHORTS[n.min(3)],
            Shade::Size(n) => SIZES[n.min(3)],
        }
    }
}

/// Collects shapes from the top down.
struct Pen<'a> {
    ruler: &'a Ruler<'a>,
    shapes: Vec<Shape>,
    y: f32,
}

impl Pen<'_> {
    fn text(&mut self, x: f32, y: f32, anchor: Anchor, color: Color, text: impl Into<String>) {
        self.shapes.push(Shape::Text { at: [x, y], size: SMALL, bold: false, anchor, color, text: text.into() });
    }
    fn line(&mut self, points: Vec<[f32; 2]>, width: f32, color: Color) {
        self.shapes.push(Shape::Line { points, width, color });
    }
    fn square(&mut self, x: f32, y: f32, side: f32, shade: Shade) {
        let at = [x, y, side, side];
        self.shapes.push(match shade {
            Shade::Unknown => Shape::Outline { at, round: 2.0, line: GRID },
            _ => Shape::Box { at, round: 2.0, fill: shade.color() },
        });
    }
    fn width(&self, text: &str) -> f32 {
        self.ruler.width(text, SMALL, false)
    }

    /// Samples of each color with their names, on as many lines as needed.
    fn key(&mut self, items: &[(Vec<Shade>, String)], width: f32) {
        let mut x = 0.0;
        for (shades, name) in items {
            let wide = shades.len() as f32 * 16.0 + self.width(name) + 20.0;
            if x > 0.0 && x + wide > width {
                x = 0.0;
                self.y += 20.0;
            }
            for (i, shade) in shades.iter().enumerate() {
                self.square(x + i as f32 * 16.0, self.y, 13.0, *shade);
            }
            self.text(x + shades.len() as f32 * 16.0 + 2.0, self.y + 11.0, Anchor::Start, TEXT, name.clone());
            x += wide;
        }
        self.y += 24.0;
    }

    fn legend(&mut self, items: &[(Color, bool, &str)]) {
        let mut x = 0.0;
        for (color, line, name) in items {
            if *line {
                self.line(vec![[x, self.y + 7.0], [x + 14.0, self.y + 7.0]], 2.0, *color);
            } else {
                self.shapes.push(Shape::Box { at: [x + 2.0, self.y + 2.0, 10.0, 10.0], round: 2.0, fill: *color });
            }
            self.text(x + 20.0, self.y + 11.0, Anchor::Start, TEXT, *name);
            x += 36.0 + self.width(name);
        }
        self.y += 22.0;
    }
}

fn ink_of(unit: Unit, v: i64) -> Color {
    if unit == Unit::Money && v < 0 { RED } else { TEXT }
}

impl Chart {
    /// With its title when it stands on its own. In a report the title is
    /// written above it.
    pub(crate) fn picture(&self, ruler: &Ruler<'_>, alone: bool) -> Picture {
        let mut p = Pen { ruler, shapes: Vec::new(), y: 0.0 };
        let mut width = WIDTH;
        if alone && let Drawing::Bars(b) = &self.drawing {
            width = (b.bars.len() as f32 * 6.0).clamp(960.0, 8000.0);
        }
        let mut wide = width;
        if alone {
            let title = self.title.clone();
            wide = wide.max(ruler.width(&title, 18.0, true) + 4.0);
            let at = [0.0, 18.0];
            p.shapes.push(Shape::Text { at, size: 18.0, bold: true, anchor: Anchor::Start, color: TEXT, text: title });
            p.y = 34.0;
        }
        match &self.drawing {
            Drawing::Bars(b) => b.draw(&mut p, width, if alone { 400.0 } else { 260.0 }),
            Drawing::Calendar(c) => c.draw(&mut p, width),
            Drawing::Boxes(b) => b.draw(&mut p, width),
        }
        let height = p.y;
        if !alone {
            return Picture { width: wide, height, shapes: p.shapes };
        }
        // A white edge all around.
        let mut shapes = p.shapes;
        shapes.iter_mut().for_each(|s| s.place(1.0, 16.0, 16.0));
        Picture { width: wide + 32.0, height: height + 32.0, shapes }
    }

    pub fn svg(&self, fonts: &Fonts) -> Result<String> {
        Ok(self.picture(&fonts.ruler()?, true).svg(&self.title))
    }

    pub fn png(&self, fonts: &Fonts) -> Result<Vec<u8>> {
        self.picture(&fonts.ruler()?, true).png(&self.title, fonts, 2.0)
    }

    /// The figures behind it, for Markdown, which has no pictures.
    pub fn table(&self) -> Table {
        let col = |name: &str, number| Col::new(name, number, Meaning::default());
        let (cols, rows) = match &self.drawing {
            Drawing::Bars(b) => {
                let both = b.bars.iter().any(|c| c.up != 0 && c.down != 0);
                let value = |c: &Bar, v: i64| if c.known { b.unit.value(v) } else { Value::from("Not in view") };
                let mut cols = vec![col("Group", false)];
                cols.extend(if both {
                    vec![col("Overs", true), col("Shorts", true)]
                } else {
                    vec![col("Figure", true)]
                });
                let row = |c: &Bar| {
                    let mut row = vec![Value::Text(c.label.clone())];
                    row.extend(if both {
                        vec![value(c, c.up), value(c, c.down)]
                    } else {
                        vec![value(c, c.up + c.down)]
                    });
                    row
                };
                (cols, b.bars.iter().map(row).collect())
            }
            Drawing::Calendar(c) => {
                let days = c.years.iter().flat_map(|(_, days)| days.iter().rev());
                let some = days.filter(|d| !matches!(d.shade, Shade::Unknown | Shade::Zero));
                let rows = some.map(|d| vec![Value::Day(d.day), c.unit.value(d.value)]).collect();
                (vec![col("Day", false), col("Figure", true)], rows)
            }
            Drawing::Boxes(b) => {
                let names = ["Lowest usual", "A quarter are below", "Middle", "A quarter are above", "Highest usual"];
                let mut cols = vec![col("Group", false), col("Errors", true)];
                cols.extend(names.map(|n| col(n, true)));
                cols.push(col("Far from the rest", true));
                let row = |(name, n, s): &(String, u64, Option<Spread>)| {
                    let mut row = vec![Value::Text(name.clone()), Value::Count(*n)];
                    match s {
                        Some(s) => {
                            row.extend([s.low, s.low_quarter, s.middle, s.high_quarter, s.high].map(Value::Money));
                            row.push(Value::Count(s.outside.len() as u64));
                        }
                        None => row.extend(vec![Value::Few; 6]),
                    }
                    row
                };
                (cols, b.rows.iter().map(row).collect())
            }
        };
        Table { title: self.title.clone(), cols, rows }
    }
}

impl Shape {
    /// Makes it bigger or smaller, then moves it.
    pub(crate) fn place(&mut self, by: f32, dx: f32, dy: f32) {
        let spot = |[x, y]: [f32; 2]| [x * by + dx, y * by + dy];
        match self {
            Shape::Box { at, round, .. } | Shape::Outline { at, round, .. } => {
                let [x, y] = spot([at[0], at[1]]);
                *at = [x, y, at[2] * by, at[3] * by];
                *round *= by;
            }
            Shape::Line { points, width, .. } => {
                points.iter_mut().for_each(|p| *p = spot(*p));
                *width *= by;
            }
            Shape::Dot { at, radius, .. } => {
                *at = spot(*at);
                *radius *= by;
            }
            Shape::Text { at, size, .. } => {
                *at = spot(*at);
                *size *= by;
            }
        }
    }
}

impl Bars {
    fn draw(&self, p: &mut Pen<'_>, width: f32, height: f32) {
        let line_ink = if self.ink == Ink::Plain { TEXT } else { ACCENT };
        if self.ink == Ink::OverShort {
            let mut items = vec![(OVER, false, "Over"), (SHORT, false, "Short")];
            items.extend(self.line.as_ref().map(|(name, _)| (line_ink, true, name.as_str())));
            p.legend(&items);
        } else if let Some((name, _)) = &self.line {
            p.legend(&[(ACCENT, false, "Each day"), (line_ink, true, name)]);
        }
        let on_line = || self.line.iter().flat_map(|(_, l)| l.iter().flatten().copied());
        let (low, high) = self.scale.unwrap_or_default();
        let top = self.bars.iter().map(|c| c.up as f64).chain(on_line()).fold(high as f64, f64::max);
        let bottom = self.bars.iter().map(|c| c.down as f64).chain(on_line()).fold(low as f64, f64::min);
        let ticks = axis(bottom, top, 5.0, if self.unit == Unit::Count { 1.0 } else { 10.0 });
        let names: Vec<_> = ticks.iter().map(|t| self.unit.write(*t)).collect();
        let side = names.iter().map(|n| p.width(n)).fold(0.0, f32::max) + 8.0;
        let margin = if self.values { 18.0 } else { 8.0 };
        let (head, foot) = (p.y + margin, p.y + height - 20.0 - margin);
        let (floor, ceiling) = (ticks[0] as f64, ticks[ticks.len() - 1] as f64);
        let y = |v: f64| foot - ((v - floor) / (ceiling - floor)) as f32 * (foot - head);
        let slot = ((width - side) / self.bars.len().max(1) as f32).min(110.0);
        let left = |i: usize| side + i as f32 * slot;
        for (i, _) in self.bars.iter().enumerate().filter(|(_, c)| !c.known) {
            // Stripes, so a gap in what is known never looks like zero.
            let mut x = left(i) + 1.0;
            while x < left(i) + slot {
                p.line(vec![[x, head], [x, foot]], 0.5, GRID);
                x += 4.0;
            }
        }
        for (tick, name) in ticks.iter().zip(&names) {
            let at = y(*tick as f64);
            p.line(vec![[side, at], [width, at]], 1.0, if *tick == 0 { AXIS } else { GRID });
            p.text(side - 6.0, at + 4.0, Anchor::End, ink_of(self.unit, *tick), name.clone());
        }
        let bar = (slot * 0.7).min(24.0).max(slot.min(0.8));
        let round = (bar / 3.0).min(3.0);
        for (i, c) in self.bars.iter().enumerate().filter(|(_, c)| c.known && !self.joined) {
            let x = left(i) + slot / 2.0;
            let (up, down) = if self.ink == Ink::Plain { (ACCENT, ACCENT) } else { (OVER, SHORT) };
            if c.up > 0 {
                let tall = (y(0.0) - y(c.up as f64)).max(1.0);
                let fill = if c.red { SHORT } else { up };
                p.shapes.push(Shape::Box { at: [x - bar / 2.0, y(0.0) - tall, bar, tall], round, fill });
            }
            if c.down < 0 {
                let tall = (y(c.down as f64) - y(0.0)).max(1.0);
                p.shapes.push(Shape::Box { at: [x - bar / 2.0, y(0.0), bar, tall], round, fill: down });
            }
            if self.values {
                if c.up > 0 || c.down == 0 {
                    p.text(x, y(c.up as f64) - 5.0, Anchor::Middle, ink_of(self.unit, c.up), self.unit.write(c.up));
                }
                if c.down < 0 {
                    let at = y(c.down as f64) + 14.0;
                    p.text(x, at, Anchor::Middle, ink_of(self.unit, c.down), self.unit.write(c.down));
                }
            }
        }
        let mut join = |values: &[Option<f64>], color: Color, dots: bool| {
            let mut run: Vec<[f32; 2]> = Vec::new();
            for i in 0..=values.len() {
                match values.get(i).copied().flatten() {
                    Some(v) => run.push([left(i) + slot / 2.0, y(v)]),
                    None => {
                        if dots && (slot >= 14.0 || run.len() == 1) {
                            let dot = |at: &[f32; 2]| Shape::Dot { at: *at, radius: 3.0, color, filled: true };
                            p.shapes.extend(run.iter().map(dot));
                        }
                        if run.len() > 1 {
                            p.line(std::mem::take(&mut run), 2.0, color);
                        }
                        run.clear();
                    }
                }
            }
        };
        if self.joined {
            let values: Vec<_> = self.bars.iter().map(|c| c.known.then_some((c.up + c.down) as f64)).collect();
            join(&values, ACCENT, true);
        }
        if let Some((_, line)) = &self.line {
            join(line, line_ink, false);
        }
        // Skip labels that would run into each other, from the newest back.
        let widest = self.bars.iter().map(|c| p.width(&c.label)).fold(0.0, f32::max) + 12.0;
        let every = ((widest / slot).ceil() as usize).max(1);
        let mut free = f32::INFINITY;
        for i in (0..self.bars.len()).rev().step_by(every) {
            let half = p.width(&self.bars[i].label) / 2.0;
            let x = (left(i) + slot / 2.0).min(width - half).max(half);
            if x + half + 6.0 <= free {
                free = x - half;
                p.text(x, foot + margin + 14.0, Anchor::Middle, TEXT, self.bars[i].label.clone());
            }
        }
        p.y += height;
    }
}

impl Calendar {
    fn draw(&self, p: &mut Pen<'_>, width: f32) {
        p.key(&self.key, width);
        let side = 34.0;
        let cell = ((width - side) / 54.0).min(20.0);
        for (year, days) in &self.years {
            let Some(first) = days.first() else { continue };
            let lead = first.day.weekday().num_days_from_sunday() as usize;
            let at = [0.0, p.y + 14.0];
            let text = year.to_string();
            p.shapes.push(Shape::Text { at, size: 14.0, bold: true, anchor: Anchor::Start, color: TEXT, text });
            let top = p.y + 38.0;
            for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
                p.text(side - 6.0, top + (row as f32 + 0.5) * cell + 3.0, Anchor::End, TEXT, name);
            }
            for (i, d) in days.iter().enumerate() {
                let (week, row) = ((i + lead) / 7, (i + lead) % 7);
                let x = side + week as f32 * cell;
                if d.day.day() == 1 {
                    // A month starting midweek is named over its first whole week.
                    let shift = if row == 0 { 0.0 } else { cell };
                    p.text(x + shift, top - 6.0, Anchor::Start, TEXT, d.day.format("%b").to_string());
                }
                p.square(x, top + row as f32 * cell, cell - 2.0, d.shade);
            }
            p.y = top + 7.0 * cell + 10.0;
        }
    }
}

impl Boxes {
    fn draw(&self, p: &mut Pen<'_>, width: f32) {
        const ROW: f32 = 26.0;
        let all = || self.rows.iter().filter_map(|r| r.2.as_ref());
        let low = all().map(|s| s.outside.first().map_or(s.low, |o| s.low.min(*o)).0).min().unwrap_or(0).min(0);
        let high = all().map(|s| s.outside.last().map_or(s.high, |o| s.high.max(*o)).0).max().unwrap_or(0).max(0);
        let ticks = axis(low as f64, high as f64, 8.0, 10.0);
        let name = |r: &(String, u64, Option<Spread>)| format!("{} ({})", r.0, count(r.1));
        let side = (self.rows.iter().map(|r| p.width(&name(r))).fold(60.0, f32::max) + 12.0).min(260.0);
        let (from, to) = (side + 24.0, width - 24.0);
        let (first, last) = (ticks[0] as f32, ticks[ticks.len() - 1] as f32);
        let x = |c: i64| from + (c as f32 - first) / (last - first) * (to - from);
        let top = p.y + 20.0;
        let foot = top + ROW * self.rows.len() as f32;
        for t in &ticks {
            p.line(vec![[x(*t), top], [x(*t), foot]], 1.0, if *t == 0 { AXIS } else { GRID });
            p.text(x(*t), top - 7.0, Anchor::Middle, ink_of(Unit::Money, *t), money(Cents(*t)));
        }
        for (i, row) in self.rows.iter().enumerate() {
            let y = top + (i as f32 + 0.5) * ROW;
            let mut label = name(row);
            while p.width(&label) > side - 4.0 && label.pop().is_some() {}
            p.text(0.0, y + 4.0, Anchor::Start, TEXT, label);
            let Some(s) = &row.2 else {
                p.text(from, y + 4.0, Anchor::Start, TEXT, "Not enough data");
                continue;
            };
            p.line(vec![[x(s.low.0), y], [x(s.high.0), y]], 1.5, OVER);
            for end in [s.low, s.high] {
                p.line(vec![[x(end.0), y - 4.0], [x(end.0), y + 4.0]], 1.5, OVER);
            }
            let (a, b) = (x(s.low_quarter.0), x(s.high_quarter.0));
            p.shapes.push(Shape::Box { at: [a, y - 7.0, (b - a).max(1.0), 14.0], round: 2.0, fill: ACCENT });
            p.line(vec![[x(s.middle.0), y - 9.0], [x(s.middle.0), y + 9.0]], 3.0, TEXT);
            for o in &s.outside {
                let color = if o.is_short() { SHORT } else { OVER };
                p.shapes.push(Shape::Dot { at: [x(o.0), y], radius: 3.0, color, filled: false });
            }
        }
        p.y = foot + 6.0;
    }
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
        assert_eq!(axis(-730.0, 1210.0, 5.0, 10.0), [-1000, -500, 0, 500, 1000, 1500]);
        assert_eq!(axis(0.0, 0.0, 5.0, 1.0), [0, 1]);
    }
}
