//! Flags: figures worth a look. They describe what happened, and never why.
//!
//! Each attendant is measured against their own whole history, so a filter
//! cannot make a flag come or go by hiding what it is measured against.

use crate::books::{Books, Period};
use crate::{Cents, Filter, Kind, Summary};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// When to raise a flag. The user can change all of it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rules {
    pub days: bool,
    /// Standard deviations from the average, in tenths.
    pub day_tenths: u32,
    pub day_errors: u32,
    pub months: bool,
    /// Standard deviations above the average, in tenths.
    pub month_tenths: u32,
    pub month_count: u32,
    pub weekdays: bool,
    pub weekday_percent: u32,
    pub weekday_errors: u32,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            days: true,
            day_tenths: 20,
            day_errors: 8,
            months: true,
            month_tenths: 15,
            month_count: 4,
            weekdays: true,
            weekday_percent: 40,
            weekday_errors: 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// One amount far from the attendant's average error.
    Day { amount: Cents, average: Cents, errors: usize },
    /// A month with more errors or more dollars than the attendant's others.
    /// Each is there only if it is over the limit, beside the average.
    Month { errors: Option<(u64, f64)>, gross: Option<(Cents, Cents)>, months: usize },
    /// Many of the errors fall on one weekday. 0 is Sunday.
    Weekday { weekday: usize, on_it: usize, errors: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    pub person: i64,
    pub reason: Reason,
    /// The first and last day it speaks for.
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The errors behind it, as positions in [`Books::records`].
    pub records: Vec<usize>,
    /// Opens the errors behind it.
    pub filter: Filter,
}

/// The average, and the standard deviation of a sample.
fn spread(values: &[f64]) -> Option<(f64, f64)> {
    let n = values.len() as f64;
    if values.len() < 2 {
        return None;
    }
    let mean = values.iter().sum::<f64>() / n;
    let squares: f64 = values.iter().map(|v| (v - mean).powi(2)).sum();
    Some((mean, (squares / (n - 1.0)).sqrt()))
}

/// Differences smaller than this come from rounding, not from the data.
const TINY: f64 = 1e-6;

impl Books {
    /// Every flag, newest first.
    pub fn flags(&self, rules: &Rules) -> Vec<Flag> {
        let mut people: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for (i, r) in self.records.iter().enumerate() {
            people.entry(r.person).or_default().push(i);
        }
        let mut out = Vec::new();
        for (person, all) in people {
            let errors: Vec<_> = all.iter().copied().filter(|i| self.records[*i].amount != Cents::ZERO).collect();
            if rules.days {
                self.unusual_days(rules, person, &errors, &mut out);
            }
            if rules.months {
                self.unusual_months(rules, person, &all, &errors, &mut out);
            }
            if rules.weekdays {
                self.busy_weekdays(rules, person, &errors, &mut out);
            }
        }
        out.sort_by_key(|f| std::cmp::Reverse((f.to, f.from)));
        out
    }

    fn unusual_days(&self, rules: &Rules, person: i64, errors: &[usize], out: &mut Vec<Flag>) {
        let amounts: Vec<_> = errors.iter().map(|i| self.records[*i].amount.0 as f64).collect();
        let Some((mean, sd)) = spread(&amounts).filter(|_| errors.len() >= rules.day_errors as usize) else { return };
        let limit = sd * f64::from(rules.day_tenths) / 10.0;
        for (i, amount) in errors.iter().zip(&amounts) {
            if (amount - mean).abs() > limit + TINY {
                let r = &self.records[*i];
                out.push(Flag {
                    person,
                    reason: Reason::Day { amount: r.amount, average: Cents(mean.round() as i64), errors: errors.len() },
                    from: r.day,
                    to: r.day,
                    records: vec![*i],
                    filter: Filter {
                        sites: [r.site.clone()].into(),
                        kind: Kind::Errors,
                        people: [person].into(),
                        ..Filter::days(r.day, r.day)
                    },
                });
            }
        }
    }

    /// Every month a file covers between the attendant's first and last
    /// record counts toward the average, even one without an error.
    fn unusual_months(&self, rules: &Rules, person: i64, all: &[usize], errors: &[usize], out: &mut Vec<Flag>) {
        let month = |day| Period::Month.around(day);
        let mut spans: BTreeMap<&str, (NaiveDate, NaiveDate)> = BTreeMap::new();
        let mut months: BTreeMap<_, (Summary, Vec<usize>)> = BTreeMap::new();
        for r in all.iter().map(|i| &self.records[*i]) {
            let (first, last) = spans.entry(&r.site).or_insert((r.day, r.day));
            (*first, *last) = ((*first).min(r.day), (*last).max(r.day));
            months.entry(month(r.day)).or_default();
        }
        let covered = |site: &str| self.covered.get(site).into_iter().flat_map(BTreeSet::iter);
        for (site, (first, last)) in spans {
            for day in covered(site).filter(|d| (first..=last).contains(d)) {
                months.entry(month(*day)).or_default();
            }
        }
        for i in errors {
            let r = &self.records[*i];
            let (sum, behind) = months.entry(month(r.day)).or_default();
            sum.add(r.amount);
            behind.push(*i);
        }
        if months.len() < rules.month_count as usize {
            return;
        }
        let counts: Vec<_> = months.values().map(|(s, _)| s.errors() as f64).collect();
        let sizes: Vec<_> = months.values().map(|(s, _)| s.gross().0 as f64).collect();
        let (Some((count_mean, count_sd)), Some((gross_mean, gross_sd))) = (spread(&counts), spread(&sizes)) else {
            return;
        };
        let above = |value: f64, mean: f64, sd: f64| value > mean + sd * f64::from(rules.month_tenths) / 10.0 + TINY;
        let n = months.len();
        for ((from, to), (sum, records)) in months {
            let errors = above(sum.errors() as f64, count_mean, count_sd).then(|| (sum.errors(), count_mean));
            let gross = above(sum.gross().0 as f64, gross_mean, gross_sd)
                .then(|| (sum.gross(), Cents(gross_mean.round() as i64)));
            if errors.is_some() || gross.is_some() {
                out.push(Flag {
                    person,
                    reason: Reason::Month { errors, gross, months: n },
                    from,
                    to,
                    records,
                    filter: Filter { people: [person].into(), kind: Kind::Errors, ..Filter::days(from, to) },
                });
            }
        }
    }

    fn busy_weekdays(&self, rules: &Rules, person: i64, errors: &[usize], out: &mut Vec<Flag>) {
        if errors.is_empty() || errors.len() < rules.weekday_errors as usize {
            return;
        }
        let mut days: [Vec<usize>; 7] = Default::default();
        for i in errors {
            days[self.records[*i].day.weekday().num_days_from_sunday() as usize].push(*i);
        }
        for (weekday, records) in days.into_iter().enumerate() {
            let when = || records.iter().map(|i| self.records[*i].day);
            let (Some(from), Some(to)) = (when().min(), when().max()) else { continue };
            if records.len() * 100 >= errors.len() * rules.weekday_percent as usize {
                let mut weekdays = [false; 7];
                weekdays[weekday] = true;
                out.push(Flag {
                    person,
                    reason: Reason::Weekday { weekday, on_it: records.len(), errors: errors.len() },
                    from,
                    to,
                    records,
                    filter: Filter { people: [person].into(), weekdays, kind: Kind::Errors, ..Filter::default() },
                });
            }
        }
    }
}
