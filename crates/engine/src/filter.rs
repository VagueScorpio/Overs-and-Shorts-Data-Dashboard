//! Filters. Every page looks at the data through the same filter.

use crate::{Books, Cents, Counted, Receipt, Record, Remark, Rule, Scope};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    #[default]
    All,
    Errors,
    Overs,
    Shorts,
    /// A figure of 0.00.
    Clean,
}

/// Some of the days in every month.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Part {
    /// From this day of the month to that one. Both ends count.
    Days(u32, u32),
    /// Everything but this many days at each end.
    Between(u32),
    /// This many days at the end.
    Last(u32),
}

/// Anything left empty lets everything through.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Filter {
    pub sites: BTreeSet<String>,
    /// [`Record::person`] numbers.
    pub people: BTreeSet<i64>,
    /// Both ends count.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Sunday first. None ticked means any day.
    pub weekdays: [bool; 7],
    pub part: Option<Part>,
    /// One month of every year, 1 to 12.
    pub month: Option<u32>,
    pub kind: Kind,
    /// Limits on the size of an amount, over or short. Both ends count.
    pub least: Option<Cents>,
    pub most: Option<Cents>,
    /// A comment from the spreadsheet, or a note the user added.
    pub commented: Option<bool>,
    /// Rules for the user's own fields, by [`crate::Custom::id`].
    pub fields: BTreeMap<i64, Rule>,
    /// Set when a rate is opened.
    pub counted: Option<Counted>,
}

impl Filter {
    pub fn person(id: i64) -> Filter {
        Filter { people: [id].into(), ..Filter::default() }
    }
    pub fn site(name: &str) -> Filter {
        Filter { sites: [name.to_owned()].into(), ..Filter::default() }
    }
    pub fn kind(kind: Kind) -> Filter {
        Filter { kind, ..Filter::default() }
    }
    pub fn days(from: NaiveDate, to: NaiveDate) -> Filter {
        Filter { from: Some(from), to: Some(to), ..Filter::default() }
    }

    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }

    /// True if it can hide some records of a site's day and keep others.
    pub fn splits_days(&self) -> bool {
        self.picks_people() || self.picks_records()
    }

    fn rules(&self, scope: Scope) -> impl Iterator<Item = (&i64, &Rule)> {
        self.fields.iter().filter(move |(_, r)| r.scope == scope && !r.is_empty())
    }

    /// The same filter without any choice of attendant.
    pub fn for_everyone(&self) -> Filter {
        let mut all = Filter { people: BTreeSet::new(), ..self.clone() };
        all.fields.retain(|_, r| r.scope != Scope::Attendant);
        all
    }

    /// True if it can leave out some attendants.
    pub fn picks_people(&self) -> bool {
        !self.people.is_empty() || self.rules(Scope::Attendant).next().is_some()
    }

    /// True if it judges records one by one, such as by amount or comment.
    pub fn picks_records(&self) -> bool {
        self.kind != Kind::All
            || self.least.is_some()
            || self.most.is_some()
            || self.commented.is_some()
            || self.counted.is_some()
            || self.rules(Scope::Record).next().is_some()
    }

    /// Streaks only make sense when no day between the first and last is hidden.
    pub fn hides_days(&self) -> bool {
        self.picks_records()
            || self.weekdays.contains(&true)
            || self.part.is_some()
            || self.month.is_some()
            || self.rules(Scope::Day).next().is_some()
    }

    pub fn has_day(&self, day: NaiveDate) -> bool {
        self.from.is_none_or(|d| day >= d)
            && self.to.is_none_or(|d| day <= d)
            && (!self.weekdays.contains(&true) || self.weekdays[day.weekday().num_days_from_sunday() as usize])
            && self.part.is_none_or(|p| p.has(day))
            && self.month.is_none_or(|m| day.month() == m)
    }

    pub(crate) fn place_and_day(&self, b: &Books, site: &str, day: NaiveDate) -> bool {
        (self.sites.is_empty() || self.sites.contains(site))
            && self.has_day(day)
            && self.rules(Scope::Site).chain(self.rules(Scope::Day)).all(|r| b.answered(r, None, site, Some(day)))
    }

    pub(crate) fn has_person(&self, b: &Books, person: Option<i64>) -> bool {
        (self.people.is_empty() || person.is_some_and(|p| self.people.contains(&p)))
            && self.rules(Scope::Attendant).all(|r| b.answered(r, person, "", None))
    }

    /// Looks at the place, person and day, and not the amount.
    pub(crate) fn has_place(&self, b: &Books, r: &Record) -> bool {
        self.place_and_day(b, &r.site, r.day) && self.has_person(b, Some(r.person))
    }

    pub fn has(&self, b: &Books, r: &Record) -> bool {
        self.has_place(b, r)
            && match self.kind {
                Kind::All => true,
                Kind::Errors => r.amount != Cents::ZERO,
                Kind::Overs => r.amount.is_over(),
                Kind::Shorts => r.amount.is_short(),
                Kind::Clean => r.amount == Cents::ZERO,
            }
            && self.least.is_none_or(|c| r.amount.abs() >= c)
            && self.most.is_none_or(|c| r.amount.abs() <= c)
            && self.commented.is_none_or(|c| c != (r.comment.is_empty() && r.note.is_empty()))
            && self.rules(Scope::Record).all(|rule| b.answered(rule, Some(r.person), &r.site, Some(r.day)))
            && self.counted.is_none_or(|c| b.is_counted(c, r))
    }

    /// Receipts belong to a site, so only the site and day matter.
    pub fn has_receipt(&self, b: &Books, r: &Receipt) -> bool {
        self.place_and_day(b, &r.site, r.day)
    }

    /// Looks at the place, person and day. [`crate::Books::view`] checks the
    /// amount against the record the comment sits on.
    pub(crate) fn may_have_remark(&self, b: &Books, r: &Remark) -> bool {
        self.place_and_day(b, &r.site, r.day) && self.has_person(b, r.person)
    }
}
