//! One page as a picture, and the tools that tidy it.

use serde::{Deserialize, Serialize};

/// Four bytes for each dot: red, green, blue and a spare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub dots: Vec<u8>,
}

/// Part of a page, as fractions from its top left corner.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub const WHOLE: Area = Area { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };

    /// The area between two corners, in any order, kept on the page.
    pub fn between(a: (f32, f32), b: (f32, f32)) -> Area {
        let fit = |v: f32| v.clamp(0.0, 1.0);
        Area { left: fit(a.0.min(b.0)), top: fit(a.1.min(b.1)), right: fit(a.0.max(b.0)), bottom: fit(a.1.max(b.1)) }
    }

    /// True if it is too small to have been meant.
    pub fn is_tiny(&self) -> bool {
        self.right - self.left < 0.003 || self.bottom - self.top < 0.003
    }

    /// Where a part of this area lies on the whole page.
    pub fn inside(&self, part: &Area) -> Area {
        let (w, h) = (self.right - self.left, self.bottom - self.top);
        Area {
            left: self.left + part.left * w,
            top: self.top + part.top * h,
            right: self.left + part.right * w,
            bottom: self.top + part.bottom * h,
        }
    }

    pub fn joined(&self, o: &Area) -> Area {
        Area {
            left: self.left.min(o.left),
            top: self.top.min(o.top),
            right: self.right.max(o.right),
            bottom: self.bottom.max(o.bottom),
        }
    }
}

/// How a page was tidied. The original is kept, so this can always be redone.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Recipe {
    /// Quarter turns to the right.
    pub turns: u8,
    /// Degrees to the right, on top of the quarter turns.
    pub tilt: f32,
    pub crop: Option<Area>,
    /// From 0, as it is, to 100.
    pub contrast: u8,
}

impl Recipe {
    pub fn apply(&self, page: &Picture) -> Picture {
        let mut out = page.turned(self.turns);
        if self.tilt != 0.0 {
            out = out.tilted(self.tilt);
        }
        if let Some(area) = &self.crop {
            out = out.cut(area);
        }
        if self.contrast > 0 {
            out.sharpen(self.contrast);
        }
        out
    }
}

impl Picture {
    pub fn white(width: usize, height: usize) -> Picture {
        Picture { width, height, dots: vec![255; width * height * 4] }
    }

    fn dot(&self, x: usize, y: usize) -> [u8; 4] {
        let at = (y * self.width + x) * 4;
        [self.dots[at], self.dots[at + 1], self.dots[at + 2], self.dots[at + 3]]
    }

    fn set(&mut self, x: usize, y: usize, dot: [u8; 4]) {
        let at = (y * self.width + x) * 4;
        self.dots[at..at + 4].copy_from_slice(&dot);
    }

    /// How bright a dot looks, from 0 to 255.
    pub fn light(&self, x: usize, y: usize) -> u8 {
        let [r, g, b, _] = self.dot(x, y);
        ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8
    }

    pub fn turned(&self, turns: u8) -> Picture {
        let (w, h) = (self.width, self.height);
        let turns = turns % 4;
        if turns == 0 {
            return self.clone();
        }
        let mut out = if turns == 2 { Picture::white(w, h) } else { Picture::white(h, w) };
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = match turns {
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (y, w - 1 - x),
                };
                out.set(nx, ny, self.dot(x, y));
            }
        }
        out
    }

    /// Turned to the right by any angle, on a larger white sheet.
    pub fn tilted(&self, degrees: f32) -> Picture {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let (w, h) = (self.width as f64, self.height as f64);
        let mut out = Picture::white(
            (w * cos.abs() + h * sin.abs()).ceil() as usize,
            (w * sin.abs() + h * cos.abs()).ceil() as usize,
        );
        let (cx, cy) = (out.width as f64 / 2.0, out.height as f64 / 2.0);
        for y in 0..out.height {
            for x in 0..out.width {
                let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
                let from = (dx * cos + dy * sin + w / 2.0 - 0.5, dy * cos - dx * sin + h / 2.0 - 0.5);
                if let Some(dot) = self.blend(from.0, from.1) {
                    out.set(x, y, dot);
                }
            }
        }
        out
    }

    /// The color between dots. `None` is off the page.
    fn blend(&self, x: f64, y: f64) -> Option<[u8; 4]> {
        if x < -0.5 || y < -0.5 || x > self.width as f64 - 0.5 || y > self.height as f64 - 0.5 {
            return None;
        }
        let (x, y) = (x.clamp(0.0, self.width as f64 - 1.0), y.clamp(0.0, self.height as f64 - 1.0));
        let (left, top) = (x as usize, y as usize);
        let (right, below) = ((left + 1).min(self.width - 1), (top + 1).min(self.height - 1));
        let (fx, fy) = ((x - left as f64) as f32, (y - top as f64) as f32);
        let corners = [self.dot(left, top), self.dot(right, top), self.dot(left, below), self.dot(right, below)];
        let shares = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        Some(std::array::from_fn(|i| {
            corners.iter().zip(shares).map(|(c, s)| f32::from(c[i]) * s).sum::<f32>().round() as u8
        }))
    }

    fn bounds(&self, area: &Area) -> (usize, usize, usize, usize) {
        let at = |v: f32, n: usize| ((v.clamp(0.0, 1.0) * n as f32).round() as usize).min(n);
        let (l, t) = (at(area.left, self.width), at(area.top, self.height));
        (
            l,
            t,
            at(area.right, self.width).max(l + 1).min(self.width),
            at(area.bottom, self.height).max(t + 1).min(self.height),
        )
    }

    pub fn cut(&self, area: &Area) -> Picture {
        let (l, t, r, b) = self.bounds(area);
        let (l, t) = (l.min(r.saturating_sub(1)), t.min(b.saturating_sub(1)));
        let mut dots = Vec::with_capacity((r - l) * (b - t) * 4);
        for y in t..b {
            dots.extend_from_slice(&self.dots[(y * self.width + l) * 4..(y * self.width + r) * 4]);
        }
        Picture { width: r - l, height: b - t, dots }
    }

    /// Resized. Shrinking averages, so thin strokes stay visible.
    pub fn sized(&self, width: usize, height: usize) -> Picture {
        let (width, height) = (width.max(1), height.max(1));
        let mut out = Picture::white(width, height);
        let (sx, sy) = (self.width as f64 / width as f64, self.height as f64 / height as f64);
        for y in 0..height {
            for x in 0..width {
                if sx <= 1.0 && sy <= 1.0 {
                    let at = ((x as f64 + 0.5) * sx - 0.5, (y as f64 + 0.5) * sy - 0.5);
                    if let Some(dot) = self.blend(at.0, at.1) {
                        out.set(x, y, dot);
                    }
                    continue;
                }
                let span = |i: usize, s: f64, n: usize| {
                    let from = ((i as f64 * s) as usize).min(n - 1);
                    from..(((i + 1) as f64 * s).ceil() as usize).clamp(from + 1, n)
                };
                let (mut sum, mut n) = ([0u32; 4], 0);
                for yy in span(y, sy, self.height) {
                    for xx in span(x, sx, self.width) {
                        let dot = self.dot(xx, yy);
                        (0..4).for_each(|i| sum[i] += u32::from(dot[i]));
                        n += 1;
                    }
                }
                out.set(x, y, sum.map(|s| (s / n) as u8));
            }
        }
        out
    }

    /// Each dot becomes the average of itself and its neighbors, which hides specks.
    fn softened(&self) -> Picture {
        let mut out = self.clone();
        for y in 1..self.height.saturating_sub(1) {
            for x in 1..self.width.saturating_sub(1) {
                let mut sum = [0u32; 3];
                for (dx, dy, share) in
                    [(0, 0, 1), (1, 0, 2), (2, 0, 1), (0, 1, 2), (1, 1, 4), (2, 1, 2), (0, 2, 1), (1, 2, 2), (2, 2, 1)]
                {
                    let dot = self.dot(x + dx - 1, y + dy - 1);
                    (0..3).for_each(|i| sum[i] += u32::from(dot[i]) * share);
                }
                out.set(x, y, [(sum[0] / 16) as u8, (sum[1] / 16) as u8, (sum[2] / 16) as u8, 255]);
            }
        }
        out
    }

    /// Finds how bright the darkest share of the dots is at most.
    fn levels(&self) -> impl Fn(f64) -> f32 + use<> {
        let mut counts = [0usize; 256];
        for y in 0..self.height {
            (0..self.width).for_each(|x| counts[usize::from(self.light(x, y))] += 1);
        }
        let all = self.width as f64 * self.height as f64;
        move |share| {
            let mut left = (all * share) as usize;
            for (i, n) in counts.iter().enumerate() {
                if left < *n {
                    return i as f32;
                }
                left -= n;
            }
            255.0
        }
    }

    /// True if something is printed here, but so pale that the reader may miss some.
    pub fn is_faint(&self) -> bool {
        let level = self.softened().levels();
        (20.0..110.0).contains(&(level(0.5) - level(0.0005)))
    }

    /// Makes paper whiter and ink darker, from 0 to 100. Specks are hidden first,
    /// or they would turn dark too.
    pub fn sharpen(&mut self, amount: u8) {
        *self = self.softened();
        let level = self.levels();
        // The paper is taken a little dark, so what is left of the specks goes white.
        let (ink, paper) = (level(0.004), level(0.15));
        if paper - ink < 6.0 {
            return;
        }
        let share = f32::from(amount.min(100)) / 100.0;
        let table: Vec<u8> = (0..256)
            .map(|v| {
                let v = v as f32;
                let full = (v - ink) / (paper - ink) * 255.0;
                (v + (full - v) * share).clamp(0.0, 255.0) as u8
            })
            .collect();
        for d in self.dots.as_chunks_mut::<4>().0 {
            (0..3).for_each(|i| d[i] = table[usize::from(d[i])]);
        }
    }

    /// Dots that are clearly darker than the paper, on a small copy.
    fn ink_dots(&self) -> (Vec<(f32, f32)>, usize) {
        let longest = self.width.max(self.height);
        let small = if longest > 1000 {
            self.sized(self.width * 1000 / longest, self.height * 1000 / longest)
        } else {
            self.clone()
        };
        let mut lights: Vec<u8> = Vec::with_capacity(small.width * small.height);
        (0..small.height).for_each(|y| (0..small.width).for_each(|x| lights.push(small.light(x, y))));
        let mut sorted = lights.clone();
        sorted.sort_unstable();
        let (ink, paper) = (f32::from(sorted[sorted.len() / 200]), f32::from(sorted[sorted.len() * 6 / 10]));
        if paper - ink < 25.0 {
            return (Vec::new(), small.height);
        }
        let limit = ink + (paper - ink) * 0.5;
        let dots = lights.iter().enumerate().filter(|(_, l)| f32::from(**l) < limit);
        (dots.map(|(i, _)| ((i % small.width) as f32, (i / small.width) as f32)).collect(), small.height)
    }

    /// The tilt that would make the lines of text level, up to 15 degrees.
    /// Level text gives sharp stripes when each row's ink is added up.
    pub fn leveling(&self) -> f32 {
        let (mut dots, height) = self.ink_dots();
        if dots.len() < 50 {
            return 0.0;
        }
        let skip = dots.len() / 40_000 + 1;
        dots = dots.into_iter().step_by(skip).collect();
        let score = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let mut rows = vec![0f64; height * 3];
            for (x, y) in &dots {
                let row = x * sin + y * cos + height as f32;
                if let Some(r) = rows.get_mut(row as usize) {
                    *r += 1.0;
                }
            }
            rows.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f64>()
        };
        let best = |from: f32, step: f32, n: i32| {
            let all = (-n..=n).map(|i| from + i as f32 * step);
            all.map(|d| (score(d), d)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |b| b.1)
        };
        let fine = best(best(0.0, 0.5, 30), 0.1, 6);
        if fine.abs() < 0.15 { 0.0 } else { (fine * 10.0).round() / 10.0 }
    }

    /// True if something is drawn in this area, such as a character that the
    /// reader missed.
    pub fn has_ink(&self, area: &Area) -> bool {
        let (l, t, r, b) = self.bounds(area);
        let mut all: Vec<u8> =
            (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).map(|(x, y)| self.light(x, y)).collect();
        if all.is_empty() {
            return false;
        }
        let half = all.len() / 2;
        let paper = *all.select_nth_unstable(half).1;
        let dark = all.iter().filter(|l| u32::from(**l) + 70 < u32::from(paper)).count();
        dark > 12.max(all.len() / 400)
    }
}
