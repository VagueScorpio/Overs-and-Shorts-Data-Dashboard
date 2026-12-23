//! Puts words into rows and columns by where they are on the page.

use crate::picture::{Area, Picture};
use crate::reader::Word;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridCell {
    pub text: String,
    /// Where it is on the picture. `None` for a cell with nothing in it.
    pub area: Option<Area>,
    /// Something is drawn here that was not read.
    pub missed: bool,
}

/// Every row has the same number of cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub rows: Vec<Vec<GridCell>>,
}

fn middle(a: &Area) -> f32 {
    f32::midpoint(a.top, a.bottom)
}

/// How tall a usual word is.
fn height(words: &[Word]) -> f32 {
    let mut heights: Vec<f32> = words.iter().map(|w| w.area.bottom - w.area.top).collect();
    heights.sort_by(f32::total_cmp);
    heights.get(heights.len() / 2).copied().unwrap_or(0.0)
}

/// Words whose middles are at about the same height, from left to right.
pub(crate) fn rows(words: &[Word]) -> Vec<Vec<&Word>> {
    let tall = height(words);
    let mut sorted: Vec<&Word> = words.iter().collect();
    sorted.sort_by(|a, b| middle(&a.area).total_cmp(&middle(&b.area)));
    let mut rows: Vec<Vec<&Word>> = Vec::new();
    let mut at = f32::MIN;
    for w in sorted {
        let m = middle(&w.area);
        if m - at > tall * 0.6 {
            rows.push(Vec::new());
        }
        if let Some(row) = rows.last_mut() {
            row.push(w);
            at = row.iter().map(|w| middle(&w.area)).sum::<f32>() / row.len() as f32;
        }
    }
    rows.iter_mut().for_each(|r| r.sort_by(|a, b| a.area.left.total_cmp(&b.area.left)));
    rows
}

impl Grid {
    pub fn of(words: &[Word], picture: &Picture) -> Grid {
        if words.is_empty() {
            return Grid::default();
        }
        let tall = height(words);
        let mut rows = rows(words);
        // Columns: upright gaps that almost no row crosses. A title may cross.
        const STEPS: usize = 2000;
        let mut crossed = vec![0usize; STEPS + 1];
        let wide = tall * picture.height as f32 / picture.width as f32;
        for row in &mut rows {
            let mut here = vec![false; STEPS + 1];
            for (i, w) in row.iter().enumerate() {
                let mut right = w.area.right;
                // Words of one phrase belong together.
                if let Some(next) = row.get(i + 1).filter(|n| n.area.left - w.area.right < wide * 0.8) {
                    right = right.max(next.area.left);
                }
                let step = |v: f32| (v * STEPS as f32) as usize;
                here[step(w.area.left)..=step(right).min(STEPS)].fill(true);
            }
            here.iter().zip(&mut crossed).for_each(|(h, n)| *n += usize::from(*h));
        }
        let few = if rows.len() < 4 { 0 } else { (rows.len() / 8).max(1) };
        let mut columns: Vec<(f32, f32)> = Vec::new();
        let mut from = None;
        for (i, n) in crossed.iter().chain([&0]).enumerate() {
            match (from, *n > few) {
                (None, true) => from = Some(i),
                (Some(f), false) => {
                    columns.push((f as f32 / STEPS as f32, i as f32 / STEPS as f32));
                    from = None;
                }
                _ => {}
            }
        }
        if columns.is_empty() {
            return Grid::default();
        }
        // A column reaches halfway into the gaps beside it.
        let edges: Vec<f32> = columns.windows(2).map(|c| f32::midpoint(c[0].1, c[1].0)).collect();
        let mut out = Vec::new();
        for row in &rows {
            let mut cells = vec![GridCell::default(); columns.len()];
            for w in row {
                let m = f32::midpoint(w.area.left, w.area.right);
                let cell = &mut cells[edges.iter().filter(|e| m > **e).count()];
                if !cell.text.is_empty() {
                    cell.text.push(' ');
                }
                cell.text += &w.text;
                cell.area = Some(cell.area.map_or(w.area, |a| a.joined(&w.area)));
            }
            let top = row.iter().map(|w| w.area.top).fold(1.0, f32::min);
            let bottom = row.iter().map(|w| w.area.bottom).fold(0.0, f32::max);
            for (c, cell) in cells.iter_mut().enumerate().filter(|(_, c)| c.area.is_none()) {
                // Ruled lines sit between cells, so look only at the inside.
                let area = Area { left: columns[c].0, right: columns[c].1, top, bottom };
                cell.missed = picture.has_ink(&area);
                cell.area = cell.missed.then_some(area);
            }
            out.push(cells);
        }
        Grid { rows: out }
    }

    pub fn columns(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }
}
