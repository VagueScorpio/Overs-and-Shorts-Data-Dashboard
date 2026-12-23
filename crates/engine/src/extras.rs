//! What the user adds to the records: notes, facts about attendants,
//! transaction counts and fields of their own.

use crate::{Books, Cents, Field, Filter, Group, Kind, Record, Summary, View, share};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum When {
    /// Not about any one time.
    #[default]
    Always,
    /// Held as the first day of the month.
    Month(NaiveDate),
    Day(NaiveDate),
}

/// What a note or document is about. With nothing set, it is about everything.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct About {
    /// [`crate::Record::person`]
    pub person: Option<i64>,
    pub site: Option<String>,
    pub when: When,
}

impl About {
    pub fn person(id: i64) -> About {
        About { person: Some(id), ..About::default() }
    }
    pub fn site(name: &str) -> About {
        About { site: Some(name.to_owned()), ..About::default() }
    }
    /// One attendant at one site on one day.
    pub fn record(person: i64, site: &str, day: NaiveDate) -> About {
        About { person: Some(person), site: Some(site.to_owned()), when: When::Day(day) }
    }
}

/// Something with an [`About`], such as a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub about: About,
    /// The attendant's name, or empty.
    pub attendant: String,
    /// The site it is about, or every site the attendant is known at.
    pub places: BTreeSet<String>,
    pub text: String,
    /// In this PC's time.
    pub made: String,
    pub changed: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    OnLeave,
    Left,
}

/// Training, or a time spent at a site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happening {
    pub what: String,
    pub from: NaiveDate,
    /// Empty for training, and for a site they are still at.
    pub to: Option<NaiveDate>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub hired: Option<NaiveDate>,
    pub status: Option<Status>,
    /// Oldest first.
    pub training: Vec<Happening>,
    pub sites: Vec<Happening>,
}

/// Where a figure the user added came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The document's number and name. Empty when it was typed in.
    pub document: Option<(i64, String)>,
    /// The tab and cell, or the page the user named.
    pub place: String,
    /// The part of a scanned page it was read from. Only the window knows how to
    /// read this. Empty for everything else.
    pub region: String,
    /// True if it was read from the document's cells, and not typed.
    pub loaded: bool,
}

/// How much was handled on one day, by one attendant or a whole site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub site: String,
    /// Empty for the whole site.
    pub person: Option<i64>,
    pub attendant: String,
    pub day: NaiveDate,
    pub transactions: Option<Figure>,
    /// In cents.
    pub dollars: Option<Figure>,
}

/// One number the user added, with its own source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    pub amount: i64,
    pub origin: Origin,
}

/// What one answer to a field describes.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Attendant,
    Site,
    /// One day at one site.
    Day,
    /// One attendant on one day.
    Record,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Date,
    YesNo,
}

/// A field the user made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Custom {
    pub id: i64,
    pub name: String,
    pub kind: FieldKind,
    pub scope: Scope,
}

/// One answer. Numbers are held in ten-thousandths, so they compare exactly.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Val {
    Text(String),
    Number(i64),
    Date(NaiveDate),
    Yes(bool),
}

const PLACES: i64 = 10_000;

impl Val {
    /// Reads what a user typed. `None` if it does not suit the field.
    pub fn parse(kind: FieldKind, text: &str) -> Option<Val> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        match kind {
            FieldKind::Text => Some(Val::Text(t.to_owned())),
            FieldKind::Number => read_number(t).map(Val::Number),
            FieldKind::Date => read_date(t).map(Val::Date),
            FieldKind::YesNo => match t.to_lowercase().as_str() {
                "yes" | "y" | "true" => Some(Val::Yes(true)),
                "no" | "n" | "false" => Some(Val::Yes(false)),
                _ => None,
            },
        }
    }

    pub fn kind(&self) -> FieldKind {
        match self {
            Val::Text(_) => FieldKind::Text,
            Val::Number(_) => FieldKind::Number,
            Val::Date(_) => FieldKind::Date,
            Val::Yes(_) => FieldKind::YesNo,
        }
    }
}

impl fmt::Display for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Val::Text(t) => f.write_str(t),
            Val::Number(n) => {
                let (whole, rest) = (n.unsigned_abs() / PLACES as u64, n.unsigned_abs() % PLACES as u64);
                let sign = if *n < 0 { "-" } else { "" };
                if rest == 0 {
                    return write!(f, "{sign}{whole}");
                }
                write!(f, "{sign}{whole}.{}", format!("{rest:04}").trim_end_matches('0'))
            }
            Val::Date(d) => write!(f, "{}", d.format("%-m/%-d/%Y")),
            Val::Yes(yes) => f.write_str(if *yes { "Yes" } else { "No" }),
        }
    }
}

/// Up to four decimal places. More are refused, not rounded.
fn read_number(t: &str) -> Option<i64> {
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let t = t.replace(',', "");
    let (whole, part) = t.split_once('.').unwrap_or((&t, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() && part.is_empty() || !digits(whole) || !digits(part) || part.len() > 4 {
        return None;
    }
    let whole: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let part: i64 = format!("{part:0<4}").parse().ok()?;
    let n = whole.checked_mul(PLACES)?.checked_add(part)?;
    Some(if negative { -n } else { n })
}

/// `3/14/2024` or `2024-03-14`. Two-digit years are refused, not guessed.
pub fn read_date(text: &str) -> Option<NaiveDate> {
    let t = text.trim();
    ["%m/%d/%Y", "%Y-%m-%d"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(t, f).ok())
        .filter(|d| (1900..=2999).contains(&d.year()))
}

/// Which answers to one field get through a filter.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub scope: Scope,
    /// Any of these.
    #[serde(default)]
    pub among: BTreeSet<Val>,
    /// Or anything from here to there. Both ends count.
    #[serde(default)]
    pub from: Option<Val>,
    #[serde(default)]
    pub to: Option<Val>,
    /// Or nothing filled in.
    #[serde(default)]
    pub blank: bool,
}

impl Rule {
    pub fn new(scope: Scope) -> Rule {
        Rule { scope, among: BTreeSet::new(), from: None, to: None, blank: false }
    }

    /// Lets everything through.
    pub fn is_empty(&self) -> bool {
        self.among.is_empty() && self.from.is_none() && self.to.is_none() && !self.blank
    }

    pub fn takes(&self, val: Option<&Val>) -> bool {
        let Some(v) = val else { return self.blank || self.is_empty() };
        let ranged = self.from.is_some() || self.to.is_some();
        self.is_empty()
            || self.among.contains(v)
            || ranged && self.from.as_ref().is_none_or(|a| v >= a) && self.to.as_ref().is_none_or(|b| v <= b)
    }
}

/// What an answer is about: person, site and day, each only if it matters.
pub type Spot = (Option<i64>, String, Option<NaiveDate>);

impl Scope {
    /// `None` when something it needs is missing.
    pub fn spot(self, person: Option<i64>, site: &str, day: Option<NaiveDate>) -> Option<Spot> {
        match self {
            Scope::Attendant => Some((Some(person?), String::new(), None)),
            Scope::Site => Some((None, site.to_owned(), None)),
            Scope::Day => Some((None, site.to_owned(), Some(day?))),
            Scope::Record => Some((Some(person?), site.to_owned(), Some(day?))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub val: Val,
    pub origin: Origin,
}

/// Everything the user added.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    /// Newest first.
    pub notes: Vec<Note>,
    pub info: BTreeMap<i64, Info>,
    /// Newest day first.
    pub volumes: Vec<Volume>,
    /// By name.
    pub customs: Vec<Custom>,
    pub answers: HashMap<i64, HashMap<Spot, Answer>>,
    /// Who has a count on which days: first transactions, then dollars. Set by
    /// [`Books::set_extras`].
    pub counted: [HashSet<Spot>; 2],
}

/// Only records on days with a transaction count, or with a dollar volume.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Counted {
    /// Only the attendant's own counts will do.
    pub own: bool,
    pub dollars: bool,
}

impl Extras {
    pub fn answer(&self, field: i64, spot: &Spot) -> Option<&Answer> {
        self.answers.get(&field)?.get(spot)
    }
    pub fn custom(&self, field: i64) -> Option<&Custom> {
        self.customs.iter().find(|c| c.id == field)
    }
}

/// One value read from a row of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    Transactions(i64),
    Dollars(Cents),
    /// A field's number, and its answer.
    Field(i64, Val),
}

/// One row of a table, matched to who and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GivenRow {
    pub site: String,
    pub attendant: Option<String>,
    pub day: Option<NaiveDate>,
    /// Each value with the tab and cell it came from.
    pub values: Vec<(Given, String)>,
}

/// Errors against how much was handled. Each part counts only the days whose
/// volume is known, because the rest have nothing to be measured against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rates {
    pub transactions: i64,
    /// Errors on the days that have a transaction count.
    pub errors: u64,
    pub dollars: Cents,
    /// Gross on the days that have a dollar volume.
    pub gross: Cents,
    /// How many errors that gross comes from.
    pub paid_errors: u64,
    /// Attendants' errors are set against their own counts, not the site's.
    pub own: bool,
}

impl Rates {
    pub(crate) fn add(&mut self, o: Rates) {
        self.transactions += o.transactions;
        self.errors += o.errors;
        self.dollars += o.dollars;
        self.gross += o.gross;
        self.paid_errors += o.paid_errors;
        self.own |= o.own;
    }
    pub fn per_hundred(&self) -> Option<f64> {
        (self.transactions > 0).then(|| self.errors as f64 * 100.0 / self.transactions as f64)
    }
    pub fn dollar_share(&self) -> Option<f64> {
        share(self.gross, self.dollars)
    }
    /// The errors behind the rate, or behind the share of dollar volume.
    pub fn behind(&self, dollars: bool) -> Filter {
        Filter { counted: Some(Counted { own: self.own, dollars }), ..Filter::kind(Kind::Errors) }
    }
}

impl Books {
    /// Swaps in what the user added.
    pub fn set_extras(&mut self, mut extras: Extras) {
        let days = |has: fn(&Volume) -> bool| -> HashSet<Spot> {
            extras.volumes.iter().filter(|v| has(v)).map(|v| (v.person, v.site.clone(), Some(v.day))).collect()
        };
        extras.counted = [days(|v| v.transactions.is_some()), days(|v| v.dollars.is_some())];
        let mut texts: HashMap<(i64, &str, NaiveDate), Vec<&str>> = HashMap::new();
        for n in &extras.notes {
            if let (Some(p), Some(site), When::Day(day)) = (n.about.person, &n.about.site, n.about.when) {
                texts.entry((p, site, day)).or_default().push(&n.text);
            }
        }
        for r in &mut self.records {
            r.note = texts.get(&(r.person, r.site.as_str(), r.day)).map(|t| t.join(" | ")).unwrap_or_default();
        }
        self.extras = extras;
    }

    pub(crate) fn is_counted(&self, c: Counted, r: &Record) -> bool {
        let has = &self.extras.counted[usize::from(c.dollars)];
        has.contains(&(Some(r.person), r.site.clone(), Some(r.day)))
            || !c.own && has.contains(&(None, r.site.clone(), Some(r.day)))
    }

    pub(crate) fn answered(
        &self,
        rule: (&i64, &Rule),
        person: Option<i64>,
        site: &str,
        day: Option<NaiveDate>,
    ) -> bool {
        let (field, rule) = rule;
        match rule.scope.spot(person, site, day) {
            Some(spot) => rule.takes(self.extras.answer(*field, &spot).map(|a| &a.val)),
            None => rule.is_empty(),
        }
    }

    /// Hands over each count that is used, and each error set against one.
    /// `by_person` sets attendants' errors against their own counts. Otherwise a
    /// site's own count is used, and attendants' counts fill the days without one.
    fn each_rated(
        &self,
        view: &View,
        by_person: bool,
        mut count: impl FnMut(&Volume, Rates),
        mut error: impl FnMut(usize, Rates),
    ) {
        if view.volumes.is_empty() {
            return;
        }
        type Place<'a> = (&'a str, NaiveDate);
        // Who has a count and who has dollars, on which days. `None` is the site.
        let mut has: [HashMap<Place<'_>, BTreeSet<Option<i64>>>; 2] = Default::default();
        let volumes =
            || view.volumes.iter().map(|i| &self.extras.volumes[*i]).filter(|v| !by_person || v.person.is_some());
        for v in volumes() {
            for (has, figure) in has.iter_mut().zip([&v.transactions, &v.dollars]) {
                if figure.is_some() {
                    has.entry((&v.site, v.day)).or_default().insert(v.person);
                }
            }
        }
        for v in volumes() {
            let mut r = Rates { own: by_person, ..Rates::default() };
            let used = |has: &HashMap<Place<'_>, BTreeSet<_>>| {
                v.person.is_none() || !has.get(&(v.site.as_str(), v.day)).is_some_and(|who| who.contains(&None))
            };
            if let Some(n) = v.transactions.as_ref().filter(|_| used(&has[0])) {
                r.transactions = n.amount;
            }
            if let Some(d) = v.dollars.as_ref().filter(|_| used(&has[1])) {
                r.dollars = Cents(d.amount);
            }
            count(v, r);
        }
        for i in &view.records {
            let rec = &self.records[*i];
            if rec.amount == Cents::ZERO {
                continue;
            }
            let known = |has: &HashMap<Place<'_>, BTreeSet<_>>| {
                has.get(&(rec.site.as_str(), rec.day))
                    .is_some_and(|who| who.contains(&None) || who.contains(&Some(rec.person)))
            };
            let (counted, paid) = (known(&has[0]), known(&has[1]));
            if counted || paid {
                let gross = if paid { rec.amount.abs() } else { Cents::ZERO };
                let paid_errors = paid.into();
                error(*i, Rates { errors: counted.into(), gross, paid_errors, own: by_person, ..Rates::default() });
            }
        }
    }

    /// Rates split by a key that both counts and records have.
    pub fn rates<K: Ord>(
        &self,
        view: &View,
        by_person: bool,
        of_volume: impl Fn(&Volume) -> K,
        of_record: impl Fn(&Record) -> K,
    ) -> BTreeMap<K, Rates> {
        let out: RefCell<BTreeMap<K, Rates>> = RefCell::default();
        self.each_rated(
            view,
            by_person,
            |v, r| out.borrow_mut().entry(of_volume(v)).or_default().add(r),
            |i, r| out.borrow_mut().entry(of_record(&self.records[i])).or_default().add(r),
        );
        out.into_inner()
    }

    /// Fills in the rates of pivot cells, each given with one group per field.
    pub(crate) fn fill_rates<'a>(
        &self,
        view: &View,
        fields: &[Field],
        cells: impl Iterator<Item = (Vec<&'a Group>, &'a mut Summary)>,
    ) {
        if view.volumes.is_empty() {
            return;
        }
        let personal = |f: &Field| self.scope_of(*f) == Some(Scope::Attendant);
        let by_person = view.by_person || fields.iter().any(personal);
        let mut counts: HashMap<Vec<Option<Group>>, Rates> = HashMap::new();
        let mut errors: HashMap<Vec<Group>, Rates> = HashMap::new();
        self.each_rated(
            view,
            by_person,
            |v, r| counts.entry(fields.iter().map(|f| self.volume_group(v, *f)).collect()).or_default().add(r),
            |i, r| errors.entry(fields.iter().map(|f| self.group_of(i, *f)).collect()).or_default().add(r),
        );
        for (groups, sum) in cells {
            // A field about single records splits the errors, not the counts.
            let split = |(g, f): (&&Group, &Field)| (self.scope_of(*f) != Some(Scope::Record)).then(|| (*g).clone());
            let key: Vec<_> = groups.iter().zip(fields).map(split).collect();
            sum.rates = counts.get(&key).copied().unwrap_or_default();
            let own: Vec<Group> = groups.into_iter().cloned().collect();
            sum.rates.add(errors.get(&own).copied().unwrap_or_default());
        }
    }
}

impl Filter {
    /// `kept` says whether the record a note is on got through.
    pub(crate) fn takes_note(&self, b: &Books, n: &Note) -> bool {
        let a = &n.about;
        let rules = |scope| self.fields.iter().filter(move |(_, r)| r.scope == scope && !r.is_empty());
        let place = |site: &String| {
            (self.sites.is_empty() || self.sites.contains(site))
                && rules(Scope::Site).all(|r| b.answered(r, None, site, None))
        };
        let everywhere = n.places.is_empty() && rules(Scope::Site).next().is_none();
        (everywhere || n.places.iter().any(place))
            && (self.people.is_empty() || a.person.is_some_and(|p| self.people.contains(&p)))
            && rules(Scope::Attendant).all(|r| b.answered(r, a.person, "", None))
            && match a.when {
                When::Always => rules(Scope::Day).next().is_none(),
                When::Day(d) => {
                    self.has_day(d)
                        && rules(Scope::Day).all(|r| n.places.iter().any(|s| b.answered(r, None, s, Some(d))))
                }
                When::Month(m) => {
                    rules(Scope::Day).next().is_none()
                        && m.iter_days().take_while(|d| d.month() == m.month()).any(|d| self.has_day(d))
                }
            }
    }
}
