//! Pivots: one measure, split by whatever the user picks for rows and columns.

use crate::books::{Books, Period, View};
use crate::{Cents, Filter, Kind, Part, Rule, Scope, Summary, Val, Volume, share};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// What to split records by.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Field {
    Site,
    Attendant,
    Year,
    Month,
    Week,
    Day,
    /// Every January together, and so on.
    MonthOfYear,
    Weekday,
    /// Days 1-10, 11-20 and 21 to the end.
    Third,
    Kind,
    /// One of the user's own, by [`crate::Custom::id`].
    Custom(i64),
}

/// One value of a field. They sort in the order to show them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Site(String),
    /// The name in lower case, to sort by, and [`crate::Record::person`].
    Person(String, i64),
    Span(NaiveDate, NaiveDate),
    MonthOfYear(u32),
    /// 0 is Sunday.
    Weekday(usize),
    /// 0, 1 or 2.
    Third(usize),
    Over,
    Short,
    Clean,
    Custom {
        field: i64,
        scope: Scope,
        /// Nothing filled in. These go last.
        blank: bool,
        val: Option<Val>,
    },
}

const THIRDS: [Part; 3] = [Part::Days(1, 10), Part::Days(11, 20), Part::Days(21, 31)];

impl Group {
    /// Lets through this group and nothing else.
    pub fn filter(&self) -> Filter {
        match self {
            Group::Site(name) => Filter::site(name),
            Group::Person(_, id) => Filter::person(*id),
            Group::Span(from, to) => Filter::days(*from, *to),
            Group::MonthOfYear(m) => Filter { month: Some(*m), ..Filter::default() },
            Group::Weekday(d) => {
                let mut weekdays = [false; 7];
                weekdays[*d] = true;
                Filter { weekdays, ..Filter::default() }
            }
            Group::Third(n) => Filter { part: Some(THIRDS[*n]), ..Filter::default() },
            Group::Over => Filter::kind(Kind::Overs),
            Group::Short => Filter::kind(Kind::Shorts),
            Group::Clean => Filter::kind(Kind::Clean),
            Group::Custom { field, scope, blank, val } => {
                let rule = Rule { among: val.iter().cloned().collect(), blank: *blank, ..Rule::new(*scope) };
                Filter { fields: [(*field, rule)].into(), ..Filter::default() }
            }
        }
    }
}

/// One row or column, and everything in it added up.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub group: Group,
    pub sum: Summary,
}

#[derive(Clone, Debug, Default)]
pub struct Pivot {
    pub rows: Vec<Line>,
    /// Empty when only rows were asked for.
    pub cols: Vec<Line>,
    cells: HashMap<(usize, usize), Summary>,
    pub whole: Summary,
}

impl Pivot {
    /// `None` when there are no records, which is not the same as no errors.
    pub fn cell(&self, row: usize, col: usize) -> Option<&Summary> {
        self.cells.get(&(row, col))
    }
}

/// The one number a pivot shows for each group.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Measure {
    Errors,
    OverDays,
    ShortDays,
    Net,
    Gross,
    Overs,
    Shorts,
    AverageSize,
    AverageOver,
    AverageShort,
    LargestOver,
    LargestShort,
    ShareOfErrors,
    ShareOfGross,
    /// Errors per 100 transactions.
    PerHundred,
    /// Gross as a share of dollar volume.
    ShareOfVolume,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Count(u64),
    /// `None` when there is nothing to average or pick from.
    Money(Option<Cents>),
    Share(Option<f64>),
    /// So many per hundred.
    Rate(Option<f64>),
}

impl Measure {
    /// `whole` is everything in view, for the shares.
    pub fn of(self, s: &Summary, whole: &Summary) -> Value {
        match self {
            Measure::Errors => Value::Count(s.errors()),
            Measure::OverDays => Value::Count(s.over_days),
            Measure::ShortDays => Value::Count(s.short_days),
            Measure::Net => Value::Money(Some(s.net())),
            Measure::Gross => Value::Money(Some(s.gross())),
            Measure::Overs => Value::Money(Some(s.overs)),
            Measure::Shorts => Value::Money(Some(s.shorts)),
            Measure::AverageSize => Value::Money(s.average_size()),
            Measure::AverageOver => Value::Money(s.average_over()),
            Measure::AverageShort => Value::Money(s.average_short()),
            Measure::LargestOver => Value::Money(s.largest_over),
            Measure::LargestShort => Value::Money(s.largest_short),
            Measure::ShareOfErrors => Value::Share(share(Cents(s.errors() as i64), Cents(whole.errors() as i64))),
            Measure::ShareOfGross => Value::Share(share(s.gross(), whole.gross())),
            Measure::PerHundred => Value::Rate(s.rates.per_hundred()),
            Measure::ShareOfVolume => Value::Share(s.rates.dollar_share()),
        }
    }

    /// How many errors the number rests on.
    pub fn sample(self, s: &Summary) -> u64 {
        match self {
            Measure::OverDays | Measure::Overs | Measure::AverageOver | Measure::LargestOver => s.over_days,
            Measure::ShortDays | Measure::Shorts | Measure::AverageShort | Measure::LargestShort => s.short_days,
            Measure::PerHundred => s.rates.errors,
            Measure::ShareOfVolume => s.rates.paid_errors,
            _ => s.errors(),
        }
    }

    /// True for averages and rates, which say little when few errors are behind them.
    pub fn needs_enough(self) -> bool {
        matches!(
            self,
            Measure::AverageSize
                | Measure::AverageOver
                | Measure::AverageShort
                | Measure::PerHundred
                | Measure::ShareOfVolume
        )
    }

    /// The records the number comes from.
    pub fn behind(self, s: &Summary) -> Filter {
        let exactly = |kind, size: Option<Cents>| {
            let size = size.map(Cents::abs);
            Filter { least: size, most: size, ..Filter::kind(kind) }
        };
        match self {
            Measure::OverDays | Measure::Overs | Measure::AverageOver => Filter::kind(Kind::Overs),
            Measure::ShortDays | Measure::Shorts | Measure::AverageShort => Filter::kind(Kind::Shorts),
            Measure::LargestOver => exactly(Kind::Overs, s.largest_over),
            Measure::LargestShort => exactly(Kind::Shorts, s.largest_short),
            Measure::PerHundred => s.rates.behind(false),
            Measure::ShareOfVolume => s.rates.behind(true),
            _ => Filter::kind(Kind::Errors),
        }
    }
}

impl Books {
    /// What one answer to a field describes. `Record` splits single records.
    pub(crate) fn scope_of(&self, field: Field) -> Option<Scope> {
        match field {
            Field::Site => Some(Scope::Site),
            Field::Attendant => Some(Scope::Attendant),
            Field::Kind => Some(Scope::Record),
            Field::Custom(id) => self.extras.custom(id).map(|c| c.scope),
            _ => Some(Scope::Day),
        }
    }

    /// `None` when the field splits single records, or needs an attendant.
    pub(crate) fn volume_group(&self, v: &Volume, field: Field) -> Option<Group> {
        if self.scope_of(field) == Some(Scope::Record) {
            return None;
        }
        match (field, v.person) {
            (Field::Attendant, Some(p)) => Some(Group::Person(v.attendant.to_lowercase(), p)),
            (Field::Attendant, None) => None,
            _ => Some(self.place_group(&v.site, v.person, v.day, field)),
        }
    }

    pub(crate) fn group_of(&self, record: usize, field: Field) -> Group {
        let r = &self.records[record];
        match field {
            Field::Attendant => Group::Person(r.attendant.to_lowercase(), r.person),
            Field::Kind if r.amount.is_over() => Group::Over,
            Field::Kind if r.amount.is_short() => Group::Short,
            _ => self.place_group(&r.site, Some(r.person), r.day, field),
        }
    }

    fn place_group(&self, site: &str, person: Option<i64>, day: NaiveDate, field: Field) -> Group {
        let span = |p: Period| {
            let (from, to) = p.around(day);
            Group::Span(from, to)
        };
        match field {
            Field::Site => Group::Site(site.to_owned()),
            Field::Year => span(Period::Year),
            Field::Month => span(Period::Month),
            Field::Week => span(Period::Week),
            Field::Day => span(Period::Day),
            Field::MonthOfYear => Group::MonthOfYear(day.month()),
            Field::Weekday => Group::Weekday(day.weekday().num_days_from_sunday() as usize),
            Field::Third => Group::Third(((day.day() - 1) / 10).min(2) as usize),
            Field::Kind | Field::Attendant => Group::Clean,
            Field::Custom(field) => {
                let scope = self.extras.custom(field).map_or(Scope::Record, |c| c.scope);
                let spot = scope.spot(person, site, Some(day));
                let val = spot.and_then(|s| self.extras.answer(field, &s)).map(|a| a.val.clone());
                Group::Custom { field, scope, blank: val.is_none(), val }
            }
        }
    }

    /// Groups in order, and which one each record in view belongs to.
    fn lines(&self, view: &View, field: Field) -> (Vec<Line>, Vec<usize>) {
        let of: Vec<Group> = view.records.iter().map(|i| self.group_of(*i, field)).collect();
        let mut sums: BTreeMap<&Group, (usize, Summary)> = BTreeMap::new();
        for (group, i) in of.iter().zip(&view.records) {
            sums.entry(group).or_default().1.add(self.records[*i].amount);
        }
        for (place, (at, _)) in sums.values_mut().enumerate() {
            *at = place;
        }
        let places = of.iter().map(|g| sums[g].0).collect();
        (sums.into_iter().map(|(g, (_, sum))| Line { group: g.clone(), sum }).collect(), places)
    }

    pub fn pivot(&self, view: &View, rows: Field, cols: Option<Field>) -> Pivot {
        let row_field = rows;
        let (mut rows, row_of) = self.lines(view, rows);
        self.fill_rates(view, &[row_field], rows.iter_mut().map(|l| (vec![&l.group], &mut l.sum)));
        let mut out = Pivot { rows, whole: self.summary(view), ..Pivot::default() };
        if let Some(col_field) = cols {
            let (mut cols, col_of) = self.lines(view, col_field);
            self.fill_rates(view, &[col_field], cols.iter_mut().map(|l| (vec![&l.group], &mut l.sum)));
            for ((i, row), col) in view.records.iter().zip(row_of).zip(col_of) {
                out.cells.entry((row, col)).or_default().add(self.records[*i].amount);
            }
            let cells = out.cells.iter_mut().map(|((r, c), sum)| (vec![&out.rows[*r].group, &cols[*c].group], sum));
            self.fill_rates(view, &[row_field, col_field], cells);
            out.cols = cols;
        }
        out
    }
}
