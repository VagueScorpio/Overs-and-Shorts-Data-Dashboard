//! Trends over time and patterns within the week and month.

use crate::books::{Books, Period, Takings, View};
use crate::{Filter, Part, Summary};
use chrono::{Datelike, Days, NaiveDate};
use std::collections::BTreeMap;

/// One step along a trend.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    /// Both ends of the calendar period.
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sum: Summary,
    pub takings: Takings,
    /// How many of its days are in view and covered by a file. With none,
    /// nothing is known, which is not the same as no errors.
    pub known: u32,
}

impl Point {
    pub fn days(&self) -> u32 {
        (self.to - self.from).num_days() as u32 + 1
    }
}

/// How to split days into groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Weekdays,
    /// Days 1-10, 11-20 and 21 to the end.
    Thirds,
    /// The first and last few days of each month, and the days between.
    Edges(u32),
}

/// One group of days, such as every Monday.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    /// Lets through this group and nothing else.
    pub filter: Filter,
    /// Calendar days in the group that are in view and covered by a file.
    pub days: usize,
    pub sum: Summary,
}

impl Split {
    fn filters(self) -> Vec<Filter> {
        let part = |p| Filter { part: Some(p), ..Filter::default() };
        match self {
            Split::Weekdays => (0..7)
                .map(|d| {
                    let mut weekdays = [false; 7];
                    weekdays[d] = true;
                    Filter { weekdays, ..Filter::default() }
                })
                .collect(),
            Split::Thirds => [Part::Days(1, 10), Part::Days(11, 20), Part::Days(21, 31)].map(part).into(),
            Split::Edges(n) => [Part::Days(1, n), Part::Between(n), Part::Last(n)].map(part).into(),
        }
    }
}

impl Books {
    /// Every period from the first known day to the last, oldest first, with
    /// none skipped.
    pub fn trend(&self, view: &View, period: Period) -> Vec<Point> {
        let mut known: BTreeMap<NaiveDate, u32> = BTreeMap::new();
        for day in &view.days {
            *known.entry(period.around(*day).0).or_default() += 1;
        }
        let mut lines: BTreeMap<_, _> = self.periods(view, period).into_iter().map(|l| (l.from, l)).collect();
        let (Some(first), Some(last)) = (view.days.first(), view.days.last()) else { return Vec::new() };
        let mut out = Vec::new();
        let mut day = *first;
        while day <= *last {
            let (from, to) = period.around(day);
            let line = lines.remove(&from);
            out.push(Point {
                from,
                to,
                sum: line.as_ref().map(|l| l.sum).unwrap_or_default(),
                takings: line.map(|l| l.takings).unwrap_or_default(),
                known: known.get(&from).copied().unwrap_or(0),
            });
            let Some(next) = to.checked_add_days(Days::new(1)) else { break };
            day = next;
        }
        out
    }

    /// The groups in order, even those with nothing in them.
    pub fn split(&self, view: &View, how: Split) -> Vec<Slice> {
        let mut slices: Vec<_> =
            how.filters().into_iter().map(|filter| Slice { filter, days: 0, sum: Summary::default() }).collect();
        let find = |slices: &[Slice], day| slices.iter().position(|s| s.filter.has_day(day));
        for day in &view.days {
            if let Some(i) = find(&slices, *day) {
                slices[i].days += 1;
            }
        }
        for i in &view.records {
            let r = &self.records[*i];
            if let Some(i) = find(&slices, r.day) {
                slices[i].sum.add(r.amount);
            }
        }
        slices
    }
}

/// The average of each day and the six before it, for points one day apart. A
/// day without errors counts as zero. `None` unless all seven days are known.
pub fn rolling(points: &[Point], value: impl Fn(&Summary) -> i64) -> Vec<Option<f64>> {
    (0..points.len())
        .map(|i| {
            let week = points.get(i.checked_sub(6)?..=i)?;
            let whole = week.iter().all(|p| p.known > 0 && p.from == p.to);
            whole.then(|| week.iter().map(|p| value(&p.sum)).sum::<i64>() as f64 / 7.0)
        })
        .collect()
}

/// The difference, and how much bigger or smaller it got as a share of the
/// first. Only sizes matter to the share, so more shorts is an increase.
/// There is no share of zero, or across a change from over to short.
pub fn change(first: i64, second: i64) -> (i64, Option<f64>) {
    let same_side = first != 0 && first.signum() * second.signum() >= 0;
    (second - first, same_side.then(|| second.abs() as f64 / first.abs() as f64 - 1.0))
}

impl Part {
    pub fn has(self, day: NaiveDate) -> bool {
        let (n, length) = (day.day(), u32::from(day.num_days_in_month()));
        match self {
            Part::Days(from, to) => (from..=to).contains(&n),
            Part::Between(edge) => n > edge && n + edge <= length,
            Part::Last(edge) => n + edge > length,
        }
    }
}
