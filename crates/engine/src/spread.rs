//! How the sizes of errors are spread out.

use crate::{Cents, Filter, Kind};

/// The parts of a box plot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spread {
    pub count: usize,
    /// A quarter of the amounts are at or below this.
    pub low_quarter: Cents,
    pub middle: Cents,
    pub high_quarter: Cents,
    /// The furthest amounts within one and a half box lengths of the box.
    pub low: Cents,
    pub high: Cents,
    /// Amounts further out, in order.
    pub outside: Vec<Cents>,
}

impl Spread {
    /// Leaves out zeros. `None` if nothing is left.
    pub fn of(amounts: impl IntoIterator<Item = Cents>) -> Option<Spread> {
        let mut all: Vec<_> = amounts.into_iter().filter(|a| *a != Cents::ZERO).collect();
        all.sort_unstable();
        let (q1, middle, q3) = (at(&all, 25)?, at(&all, 50)?, at(&all, 75)?);
        // Doubled, to stay in whole cents.
        let reach = 3 * (q3.0 - q1.0);
        let inside = |a: &Cents| 2 * a.0 >= 2 * q1.0 - reach && 2 * a.0 <= 2 * q3.0 + reach;
        Some(Spread {
            count: all.len(),
            low_quarter: q1,
            middle,
            high_quarter: q3,
            low: all.iter().copied().find(inside)?,
            high: all.iter().rev().copied().find(inside)?,
            outside: all.iter().copied().filter(|a| !inside(a)).collect(),
        })
    }
}

/// The amount this percent of the way through a sorted list, going between two
/// neighbors in proportion, as spreadsheets do.
fn at(sorted: &[Cents], percent: usize) -> Option<Cents> {
    let steps = sorted.len().checked_sub(1)? * percent;
    let (i, part) = (steps / 100, (steps % 100) as i64);
    let here = sorted[i].0;
    let next = sorted.get(i + 1).map_or(here, |n| n.0);
    let extra = (next - here) * part;
    Some(Cents(here + (extra + 50) / 100))
}

/// One bar of a histogram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bin {
    pub short: bool,
    /// Sizes, without the sign. Both ends count.
    pub least: Cents,
    /// `None` for the last bar on each side, which holds everything further out.
    pub most: Option<Cents>,
    pub count: u64,
}

impl Bin {
    /// Lets through exactly the amounts in this bar.
    pub fn filter(&self) -> Filter {
        let kind = if self.short { Kind::Shorts } else { Kind::Overs };
        Filter { least: Some(self.least), most: self.most, ..Filter::kind(kind) }
    }
}

/// Counts errors by size, from the biggest shorts to the biggest overs. Rare
/// huge amounts share the end bars, so they cannot squash the rest.
pub fn bins(amounts: impl IntoIterator<Item = Cents>) -> Vec<Bin> {
    let all: Vec<_> = amounts.into_iter().filter(|a| *a != Cents::ZERO).collect();
    let mut sizes: Vec<_> = all.iter().map(|a| a.abs()).collect();
    sizes.sort_unstable();
    let Some(most) = at(&sizes, 99) else { return Vec::new() };
    let width = (0..)
        .flat_map(|power| [1, 2, 5].map(|n| n * 10i64.pow(power)))
        .find(|w| w * 10 >= most.0)
        .unwrap_or(i64::MAX / 32);
    let bars = most.0 / width + 1;
    let side = |short: bool| {
        let mut counts = vec![0u64; bars as usize];
        for a in all.iter().filter(|a| a.is_short() == short) {
            counts[(a.abs().0 / width).min(bars - 1) as usize] += 1;
        }
        let empty = counts.iter().all(|c| *c == 0);
        let bar = move |(i, count): (usize, u64)| {
            let from = i as i64 * width;
            let last = i as i64 == bars - 1;
            Bin { short, least: Cents(from.max(1)), most: (!last).then_some(Cents(from + width - 1)), count }
        };
        counts.into_iter().enumerate().map(bar).filter(move |_| !empty).collect::<Vec<_>>()
    };
    let mut out = side(true);
    out.reverse();
    out.extend(side(false));
    out
}
