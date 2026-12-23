//! Fits a table's columns to the width of a page.

use crate::fonts::Ruler;
use crate::model::{Table, Value};

pub(crate) const PAD: f32 = 5.0;
/// Text wider than this wraps.
const WIDEST: f32 = 230.0;
const NARROWEST: f32 = 58.0;
/// A word that fits exactly must not break over a rounding error.
const HAIR: f32 = 0.1;

/// Columns that go side by side, with their widths.
pub(crate) struct Piece {
    pub cols: Vec<usize>,
    pub widths: Vec<f32>,
}

/// How wide each column would like to be, and how narrow it may get.
fn wishes(ruler: &Ruler<'_>, t: &Table, rows: &[Vec<Value>], size: f32) -> Vec<(f32, f32)> {
    let longest_word = |text: &str| text.split(' ').map(|w| ruler.width(w, size, true)).fold(0.0, f32::max);
    t.cols
        .iter()
        .enumerate()
        .map(|(c, col)| {
            let title = col.title();
            let head = longest_word(&title);
            let cells = || rows.iter().map(|r| &r[c]);
            let body = cells().map(|v| ruler.width(&v.text(), size, false)).fold(0.0, f32::max);
            // Numbers and dates never wrap. Words may.
            let words = cells().any(|v| matches!(v, Value::Text(_)));
            let head_all = ruler.width(&title, size, true).min(90.0);
            let wish = body.max(head).max(head_all).min(if words { WIDEST } else { f32::MAX });
            let least = if words { wish.min(NARROWEST.max(head)) } else { body.max(head) };
            (wish + 2.0 * PAD + HAIR, least + 2.0 * PAD + HAIR)
        })
        .collect()
}

/// The width a table would like.
pub(crate) fn wish(ruler: &Ruler<'_>, t: &Table, rows: &[Vec<Value>], size: f32) -> f32 {
    wishes(ruler, t, rows, size).iter().map(|w| w.0).sum()
}

/// One piece if the table fits, or several that each start with the first
/// column again.
pub(crate) fn fit(ruler: &Ruler<'_>, t: &Table, rows: &[Vec<Value>], size: f32, room: f32) -> Vec<Piece> {
    let want = wishes(ruler, t, rows, size);
    let mut pieces = Vec::new();
    let mut next = 0;
    while next < want.len() {
        let mut cols = if next == 0 { vec![] } else { vec![0] };
        let mut used: f32 = cols.iter().map(|c: &usize| want[*c].1).sum();
        let first = next;
        while next < want.len() && (next == first || used + want[next].1 <= room) {
            used += want[next].1;
            cols.push(next);
            next += 1;
        }
        // Share out what is left, in proportion to what each still wants.
        let spare = (room - used).max(0.0);
        let more: f32 = cols.iter().map(|c| want[*c].0 - want[*c].1).sum();
        let part = if more > 0.0 { (spare / more).min(1.0) } else { 0.0 };
        let mut widths: Vec<f32> = cols.iter().map(|c| want[*c].1 + part * (want[*c].0 - want[*c].1)).collect();
        // One column wider than the whole page is cut down to it.
        let all: f32 = widths.iter().sum();
        if all > room {
            widths.iter_mut().for_each(|w| *w *= room / all);
        }
        pieces.push(Piece { cols, widths });
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Col, Fonts, Meaning};

    /// A tight page once cut "Marker" into "Marke" and "r".
    #[test]
    fn headings_break_between_words_only() {
        let read = |name: &str| std::fs::read(format!("C:/Windows/Fonts/{name}")).unwrap();
        let fonts = Fonts::new(read("segoeui.ttf"), read("segoeuib.ttf"), Vec::new());
        let ruler = fonts.ruler().unwrap();
        let names = ["Marker", "Name", "What it means", "How it is worked out", "Where it comes from"];
        let cols: Vec<_> = names.map(|n| Col::new(n, false, Meaning::default())).into();
        for long in 1..80 {
            let text = |n: usize| Value::Text("some words ".repeat(n));
            let rows = vec![vec!["[A1]".into(), "Net".into(), text(long), text(long / 2), text(long)]];
            let t = Table { title: String::new(), cols: Vec::clone(&cols), rows: rows.clone() };
            for size in [7.5, 8.0, 8.5, 9.0] {
                for piece in fit(&ruler, &t, &rows, size, 480.0) {
                    for (c, w) in piece.cols.iter().zip(&piece.widths) {
                        let lines = ruler.wrap(names[*c], size, true, w - 2.0 * PAD);
                        assert_eq!(lines.join(" "), names[*c], "{long} at {size}");
                    }
                }
            }
        }
    }
}
