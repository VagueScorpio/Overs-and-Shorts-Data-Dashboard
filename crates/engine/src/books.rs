//! Everything in view, and the tables worked out from it.

use crate::measures::{Streaks, streaks};
use crate::{Cents, CommentKind, Extras, Filter, Summary, When};
use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// One attendant on one day, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: i64,
    /// The same for every spelling the user joined.
    pub person: i64,
    pub day: NaiveDate,
    pub site: String,
    pub attendant: String,
    pub amount: Cents,
    /// All comments on this figure, or empty.
    pub comment: String,
    /// Notes the user added to this figure, or empty.
    pub note: String,
    pub file: String,
    pub tab: String,
    pub cell: String,
}

/// One site's receipts on one day, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub day: NaiveDate,
    pub site: String,
    pub cash: Cents,
    pub card: Cents,
    pub file: String,
    pub tab: String,
    pub cash_cell: String,
    pub card_cells: String,
}

impl Receipt {
    pub fn total(&self) -> Cents {
        self.cash + self.card
    }
}

/// One comment, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remark {
    pub day: NaiveDate,
    pub site: String,
    /// Empty when it sits on a cash or card cell.
    pub person: Option<i64>,
    pub attendant: String,
    pub kind: CommentKind,
    pub author: String,
    pub text: String,
    pub file: String,
    pub tab: String,
    pub cell: String,
}

#[derive(Clone, Debug, Default)]
pub struct Books {
    pub records: Vec<Record>,
    pub receipts: Vec<Receipt>,
    pub remarks: Vec<Remark>,
    /// The days the files speak for at each site, even where cells are blank.
    pub covered: BTreeMap<String, BTreeSet<NaiveDate>>,
    /// Set by [`Books::set_extras`].
    pub extras: Extras,
}

/// What a filter lets through, as positions in [`Books`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub records: Vec<usize>,
    pub receipts: Vec<usize>,
    pub remarks: Vec<usize>,
    pub notes: Vec<usize>,
    pub volumes: Vec<usize>,
    /// Days that a file covers for whoever is in view, even without an error.
    /// Choosing by amount or comment does not change them.
    pub days: BTreeSet<NaiveDate>,
    /// A day with receipts but no records is still a day in view.
    whole_days: bool,
    /// Streaks would be wrong, because some days are hidden.
    hides_days: bool,
    /// Only some attendants are in view, so a site's own counts do not fit.
    pub by_person: bool,
}

/// Receipts, and the error dollars that can be measured against them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Takings {
    pub cash: Cents,
    pub card: Cents,
    /// Gross errors on days that have receipts. Other days have nothing to be
    /// a share of.
    pub errors: Cents,
}

impl Takings {
    pub fn total(&self) -> Cents {
        self.cash + self.card
    }
    pub fn error_share(&self) -> Option<f64> {
        share(self.errors, self.total())
    }
    pub fn cash_share(&self) -> Option<f64> {
        share(self.cash, self.total())
    }
}

/// `None` when there is nothing to be a share of.
pub fn share(part: Cents, whole: Cents) -> Option<f64> {
    (whole.0 > 0).then(|| part.0 as f64 / whole.0 as f64)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PersonLine {
    pub person: i64,
    pub name: String,
    pub sites: BTreeSet<String>,
    pub sum: Summary,
    /// Everyone at the same sites, through the same filter.
    pub everyone: Summary,
}

impl PersonLine {
    pub fn error_share(&self) -> Option<f64> {
        share(Cents(self.sum.errors() as i64), Cents(self.everyone.errors() as i64))
    }
    pub fn dollar_share(&self) -> Option<f64> {
        share(self.sum.gross(), self.everyone.gross())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SiteLine {
    pub site: String,
    pub people: usize,
    pub sum: Summary,
    pub takings: Takings,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Period {
    Day,
    /// Sunday to Saturday.
    Week,
    Month,
    Year,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeriodLine {
    /// Both ends of the calendar period.
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sum: Summary,
    pub takings: Takings,
}

impl Period {
    /// The first and last day of the period this day is in.
    pub fn around(self, day: NaiveDate) -> (NaiveDate, NaiveDate) {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap_or(day);
        match self {
            Period::Day => (day, day),
            Period::Week => {
                let since = u64::from(day.weekday().num_days_from_sunday());
                let from = day.checked_sub_days(Days::new(since)).unwrap_or(day);
                (from, from.checked_add_days(Days::new(6)).unwrap_or(day))
            }
            Period::Month => {
                (date(day.year(), day.month(), 1), date(day.year(), day.month(), day.num_days_in_month().into()))
            }
            Period::Year => (date(day.year(), 1, 1), date(day.year(), 12, 31)),
        }
    }
}

impl Books {
    /// A record must get through every filter given.
    pub fn view(&self, filters: &[&Filter]) -> View {
        let pick = |n: usize, ok: &dyn Fn(usize) -> bool| (0..n).filter(|i| ok(*i)).collect::<Vec<_>>();
        let records = pick(self.records.len(), &|i| filters.iter().all(|f| f.has(self, &self.records[i])));
        let judged = filters.iter().any(|f| f.picks_records());
        let kept: HashSet<_> = if judged {
            records.iter().map(|i| &self.records[*i]).map(|r| (r.person, r.site.as_str(), r.day)).collect()
        } else {
            HashSet::new()
        };
        View {
            receipts: pick(self.receipts.len(), &|i| filters.iter().all(|f| f.has_receipt(self, &self.receipts[i]))),
            remarks: pick(self.remarks.len(), &|i| {
                let r = &self.remarks[i];
                filters.iter().all(|f| f.may_have_remark(self, r))
                    && (!judged || r.person.is_some_and(|p| kept.contains(&(p, r.site.as_str(), r.day))))
            }),
            notes: pick(self.extras.notes.len(), &|i| {
                let n = &self.extras.notes[i];
                let on_kept = || match (n.about.person, &n.about.site, n.about.when) {
                    (Some(p), Some(site), When::Day(d)) => kept.contains(&(p, site.as_str(), d)),
                    _ => false,
                };
                filters.iter().all(|f| f.takes_note(self, n)) && (!judged || on_kept())
            }),
            volumes: pick(self.extras.volumes.len(), &|i| {
                let v = &self.extras.volumes[i];
                filters.iter().all(|f| {
                    f.place_and_day(self, &v.site, v.day) && (v.person.is_none() || f.has_person(self, v.person))
                })
            }),
            by_person: filters.iter().any(|f| f.picks_people()),
            whole_days: !filters.iter().any(|f| f.splits_days()),
            hides_days: filters.iter().any(|f| f.hides_days()),
            days: self.known_days(filters),
            records,
        }
    }

    /// For chosen people, days run from their first figure at a site to their last.
    fn known_days(&self, filters: &[&Filter]) -> BTreeSet<NaiveDate> {
        let chosen = filters.iter().any(|f| f.picks_people());
        let mut spans: BTreeMap<&str, (NaiveDate, NaiveDate)> = BTreeMap::new();
        let mut days = BTreeSet::new();
        for r in self.records.iter().filter(|r| filters.iter().all(|f| f.has_place(self, r))) {
            let (first, last) = spans.entry(&r.site).or_insert((r.day, r.day));
            (*first, *last) = ((*first).min(r.day), (*last).max(r.day));
            days.insert(r.day);
        }
        for (site, covered) in &self.covered {
            let span = spans.get(site.as_str());
            days.extend(covered.iter().filter(|d| {
                filters.iter().all(|f| f.place_and_day(self, site, **d))
                    && (!chosen || span.is_some_and(|(first, last)| (first..=last).contains(d)))
            }));
        }
        days
    }

    fn rows<'a>(&'a self, view: &'a View) -> impl Iterator<Item = &'a Record> {
        view.records.iter().map(|i| &self.records[*i])
    }
    fn takings_rows<'a>(&'a self, view: &'a View) -> impl Iterator<Item = &'a Receipt> {
        view.receipts.iter().map(|i| &self.receipts[*i])
    }

    pub fn summary(&self, view: &View) -> Summary {
        let mut sum = Summary::of(self.rows(view).map(|r| r.amount));
        sum.rates = self.rates(view, view.by_person, |_| (), |_| ()).remove(&()).unwrap_or_default();
        sum
    }

    /// Adds up records and receipts under a key, such as the site or month.
    fn group<K: Ord + Clone>(
        &self,
        view: &View,
        key: impl Fn(&str, NaiveDate) -> K,
    ) -> BTreeMap<K, (Summary, Takings)> {
        let mut out: BTreeMap<K, (Summary, Takings)> = BTreeMap::new();
        let mut paid = HashSet::new();
        for r in self.takings_rows(view) {
            if r.total().is_over() {
                paid.insert((r.site.as_str(), r.day));
            }
        }
        for r in self.rows(view) {
            let (sum, takings) = out.entry(key(&r.site, r.day)).or_default();
            sum.add(r.amount);
            if paid.contains(&(r.site.as_str(), r.day)) {
                takings.errors += r.amount.abs();
            }
        }
        for r in self.takings_rows(view) {
            let k = key(&r.site, r.day);
            if view.whole_days || out.contains_key(&k) {
                let (_, takings) = out.entry(k).or_default();
                takings.cash += r.cash;
                takings.card += r.card;
            }
        }
        out
    }

    pub fn takings(&self, view: &View) -> Takings {
        self.group(view, |_, _| ()).remove(&()).unwrap_or_default().1
    }

    /// Oldest first.
    pub fn periods(&self, view: &View, period: Period) -> Vec<PeriodLine> {
        let rates = self.rates(view, view.by_person, |v| period.around(v.day), |r| period.around(r.day));
        self.group(view, |_, day| period.around(day))
            .into_iter()
            .map(|((from, to), (mut sum, takings))| {
                sum.rates = rates.get(&(from, to)).copied().unwrap_or_default();
                PeriodLine { from, to, sum, takings }
            })
            .collect()
    }

    pub fn sites(&self, view: &View) -> Vec<SiteLine> {
        let mut people: BTreeMap<&str, HashSet<i64>> = BTreeMap::new();
        for r in self.rows(view) {
            people.entry(&r.site).or_default().insert(r.person);
        }
        let rates = self.rates(view, view.by_person, |v| v.site.clone(), |r| r.site.clone());
        self.group(view, |site, _| site.to_owned())
            .into_iter()
            .map(|(site, (mut sum, takings))| {
                sum.rates = rates.get(&site).copied().unwrap_or_default();
                SiteLine { people: people.get(site.as_str()).map_or(0, HashSet::len), site, sum, takings }
            })
            .collect()
    }

    /// `everyone` is the same view without any choice of person.
    pub fn people(&self, view: &View, everyone: &View) -> Vec<PersonLine> {
        let mut totals: BTreeMap<&str, Summary> = BTreeMap::new();
        for r in self.rows(everyone) {
            totals.entry(&r.site).or_default().add(r.amount);
        }
        let mut lines: BTreeMap<i64, PersonLine> = BTreeMap::new();
        for r in self.rows(view) {
            let line = lines.entry(r.person).or_insert_with(|| PersonLine {
                person: r.person,
                name: r.attendant.clone(),
                sites: BTreeSet::new(),
                sum: Summary::default(),
                everyone: Summary::default(),
            });
            if !line.sites.contains(&r.site) {
                line.sites.insert(r.site.clone());
            }
            line.sum.add(r.amount);
        }
        let rates = self.rates(view, true, |v| v.person, |r| Some(r.person));
        let mut lines: Vec<_> = lines.into_values().collect();
        for line in &mut lines {
            line.sum.rates = rates.get(&Some(line.person)).copied().unwrap_or_default();
            for site in &line.sites {
                line.everyone.merge(totals.get(site.as_str()).copied().unwrap_or_default());
            }
        }
        lines.sort_by_cached_key(|l| (l.name.to_lowercase(), l.person));
        lines
    }

    /// Streaks of days for whoever is in view, from their first figure to their
    /// last. Days that no file covers end a streak, because nothing is known
    /// about them. `None` when the filter hides days.
    pub fn streaks(&self, view: &View) -> Option<Streaks> {
        if view.hides_days {
            return None;
        }
        let mut errors: BTreeMap<NaiveDate, bool> = BTreeMap::new();
        let mut sites = BTreeSet::new();
        for r in self.rows(view) {
            *errors.entry(r.day).or_default() |= r.amount != Cents::ZERO;
            sites.insert(r.site.as_str());
        }
        let (first, last) = (*errors.first_key_value()?.0, *errors.last_key_value()?.0);
        for site in sites {
            for day in self.covered.get(site).into_iter().flat_map(|days| days.range(first..=last)) {
                errors.entry(*day).or_default();
            }
        }
        Some(streaks(errors))
    }
}
