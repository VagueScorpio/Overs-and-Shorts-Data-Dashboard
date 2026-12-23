//! What a file is made from.

use crate::chart::Chart;
use crate::words::{count, percent, rate_text};
use chrono::NaiveDate;
use osd_engine::Cents;

/// Longer tables are cut in PDF, Word and Markdown, and say so. Excel and CSV
/// always hold every row.
pub const MOST_ROWS: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Day(NaiveDate),
    Money(Cents),
    Count(u64),
    Share(Option<f64>),
    /// So many per hundred.
    Rate(Option<f64>),
    /// Too few errors to say.
    Few,
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Text(t) => t.clone(),
            Value::Day(d) => d.format("%a %b %-d, %Y").to_string(),
            Value::Money(c) => c.to_string(),
            Value::Count(n) => count(*n),
            Value::Share(s) => percent(*s),
            Value::Rate(r) => rate_text(*r),
            Value::Few => "Not enough data".to_owned(),
        }
    }

    pub fn is_short(&self) -> bool {
        matches!(self, Value::Money(c) if c.is_short())
    }
}

impl From<&str> for Value {
    fn from(t: &str) -> Value {
        Value::Text(t.to_owned())
    }
}

/// What the Legend says about a figure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meaning {
    pub what: String,
    pub how: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Col {
    pub name: String,
    pub number: bool,
    pub meaning: Meaning,
    /// Such as `B2`. Empty until [`crate::mark`] fills it in.
    pub mark: String,
}

impl Col {
    pub fn new(name: impl Into<String>, number: bool, meaning: Meaning) -> Col {
        Col { name: name.into(), number, meaning, mark: String::new() }
    }

    pub(crate) fn title(&self) -> String {
        marked(&self.name, &self.mark)
    }
}

pub(crate) fn marked(name: &str, mark: &str) -> String {
    if mark.is_empty() { name.to_owned() } else { format!("{name} [{mark}]") }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub title: String,
    pub cols: Vec<Col>,
    pub rows: Vec<Vec<Value>>,
}

/// One number with a name, such as a card on Home.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub name: String,
    pub value: Value,
    /// Such as how many errors it comes from.
    pub note: String,
    pub meaning: Meaning,
    pub mark: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Heading(String),
    Text(String),
    /// A title, and the numbers under it.
    Figures(String, Vec<Figure>),
    Table(Table),
    Chart(Chart),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub title: String,
    /// What is in it, such as the dates and filters.
    pub about: Vec<String>,
    pub parts: Vec<Part>,
    /// Where the figures were imported from. Only the Legend shows these.
    pub sources: Vec<String>,
    /// The name of the Legend that belongs to it.
    pub legend: String,
}

impl Report {
    pub fn tables(&self) -> impl Iterator<Item = &Table> {
        self.parts.iter().filter_map(|p| if let Part::Table(t) = p { Some(t) } else { None })
    }

    pub fn charts(&self) -> impl Iterator<Item = &Chart> {
        self.parts.iter().filter_map(|p| if let Part::Chart(c) = p { Some(c) } else { None })
    }

    /// Lines under the title, with the one that says where the Legend is.
    pub(crate) fn opening(&self) -> Vec<String> {
        let mut lines = self.about.clone();
        if !self.legend.is_empty() {
            lines.push(format!(
                "Markers such as [A1] are explained in the Legend, saved beside this file as “{}”.",
                self.legend
            ));
        }
        lines
    }
}

/// Figures as rows, for files. Each keeps its marker.
pub(crate) fn as_table(title: &str, figures: &[Figure]) -> Table {
    let notes = figures.iter().any(|f| !f.note.is_empty());
    let col = |name: &str, number| Col::new(name, number, Meaning::default());
    let mut cols = vec![col("Measure", false), col("Figure", true)];
    if notes {
        cols.push(col("From", false));
    }
    let rows = figures.iter().map(|f| {
        let mut row = vec![Value::Text(marked(&f.name, &f.mark)), f.value.clone()];
        if notes {
            row.push(Value::Text(f.note.clone()));
        }
        row
    });
    Table { title: title.to_owned(), cols, rows: rows.collect() }
}

/// The rows a report shows, and a line that says so if some are left out.
pub(crate) fn some_rows(t: &Table) -> (&[Vec<Value>], Option<String>) {
    if t.rows.len() <= MOST_ROWS {
        return (&t.rows, None);
    }
    let (most, all) = (count(MOST_ROWS as u64), count(t.rows.len() as u64));
    (
        &t.rows[..MOST_ROWS],
        Some(format!(
            "Only the first {most} of {all} rows are here. Export the table to Excel or CSV for all of them."
        )),
    )
}
