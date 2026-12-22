//! A profile says how a spreadsheet is laid out. It saves as readable JSON,
//! with columns as letters and rows as numbers, just as Excel shows them.

use crate::marks::parse_col;
use osd_engine::model::cell_name;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Columns such as `B-W` or `A, C-E`. Counted from 0 inside, `A` is 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cols(pub BTreeSet<u16>);

/// Rows such as `5-35` or `3, 4`. Counted from 0 inside, row 1 is 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rows(pub BTreeSet<u32>);

const MAX_ROW: u32 = 1_048_576;
/// Longest list of rows worth accepting. A month needs 31.
const MAX_LIST: usize = 5_000;

fn parse_spans(text: &str, one: impl Fn(&str) -> Option<u32>) -> Option<BTreeSet<u32>> {
    let mut all = BTreeSet::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (from, to) = part.split_once(['-', ':']).unwrap_or((part, part));
        let (from, to) = (one(from.trim())?, one(to.trim())?);
        let (from, to) = (from.min(to), from.max(to));
        if (to - from) as usize >= MAX_LIST {
            return None;
        }
        all.extend(from..=to);
    }
    Some(all)
}

fn show_spans(all: impl Iterator<Item = u32>, name: impl Fn(u32) -> String) -> String {
    let mut spans: Vec<(u32, u32)> = Vec::new();
    for n in all {
        match spans.last_mut() {
            Some((_, end)) if *end + 1 == n => *end = n,
            _ => spans.push((n, n)),
        }
    }
    let show = |(a, b): &(u32, u32)| if a == b { name(*a) } else { format!("{}-{}", name(*a), name(*b)) };
    spans.iter().map(show).collect::<Vec<_>>().join(", ")
}

pub fn col_name(col: u16) -> String {
    cell_name(0, col).trim_end_matches('1').to_owned()
}

impl Cols {
    pub fn parse(text: &str) -> Option<Cols> {
        let cols = parse_spans(text, |t| parse_col(t).map(u32::from))?;
        Some(Cols(cols.into_iter().map(|c| c as u16).collect()))
    }
    pub fn first(&self) -> Option<u16> {
        self.0.first().copied()
    }
}

impl Rows {
    pub fn parse(text: &str) -> Option<Rows> {
        parse_spans(text, |t| t.parse::<u32>().ok().filter(|r| *r <= MAX_ROW)?.checked_sub(1)).map(Rows)
    }
    pub fn first(&self) -> Option<u32> {
        self.0.first().copied()
    }
}

impl std::fmt::Display for Cols {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&show_spans(self.0.iter().map(|c| u32::from(*c)), |c| col_name(c as u16)))
    }
}
impl std::fmt::Display for Rows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&show_spans(self.0.iter().copied(), |r| (r + 1).to_string()))
    }
}
impl TryFrom<String> for Cols {
    type Error = String;
    fn try_from(t: String) -> Result<Cols, String> {
        Cols::parse(&t).ok_or_else(|| format!("\"{t}\" is not a list of columns"))
    }
}
impl TryFrom<String> for Rows {
    type Error = String;
    fn try_from(t: String) -> Result<Rows, String> {
        Rows::parse(&t).ok_or_else(|| format!("\"{t}\" is not a list of rows"))
    }
}
impl From<Cols> for String {
    fn from(c: Cols) -> String {
        c.to_string()
    }
}
impl From<Rows> for String {
    fn from(r: Rows) -> String {
        r.to_string()
    }
}

/// Text to look for, and the site it stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteName {
    pub text: String,
    pub site: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteRule {
    /// The tab name starts with one of these.
    TabPrefix(Vec<SiteName>),
    /// The file name holds one of these as a whole word.
    FileName(Vec<SiteName>),
    /// The user picks the site for each import.
    Chosen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonthRule {
    /// The date column holds full dates.
    Dates,
    /// The tab name gives the month, and the file name fills in what the tab
    /// leaves out. The date column only needs day numbers.
    Names,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub format: u32,
    pub name: String,
    pub sites: SiteRule,
    pub month: MonthRule,
    pub date_column: Cols,
    pub name_rows: Rows,
    pub attendant_columns: Cols,
    pub day_rows: Rows,
    pub net_row: Rows,
    pub shorts_row: Rows,
    pub overs_row: Rows,
    pub cash_column: Cols,
    pub card_columns: Cols,
    pub blank_means_no_error: bool,
    pub zero_means_no_error: bool,
}

const FORMAT: u32 = 1;

impl Profile {
    pub fn blank() -> Profile {
        Profile {
            format: FORMAT,
            name: String::new(),
            sites: SiteRule::Chosen,
            month: MonthRule::Dates,
            date_column: Cols::default(),
            name_rows: Rows::default(),
            attendant_columns: Cols::default(),
            day_rows: Rows::default(),
            net_row: Rows::default(),
            shorts_row: Rows::default(),
            overs_row: Rows::default(),
            cash_column: Cols::default(),
            card_columns: Cols::default(),
            blank_means_no_error: true,
            zero_means_no_error: true,
        }
    }

    /// The generic layout that ships with the app.
    pub fn example() -> Profile {
        let cols = |t| Cols::parse(t).unwrap_or_default();
        let rows = |t| Rows::parse(t).unwrap_or_default();
        Profile {
            name: "Example layout".to_owned(),
            sites: SiteRule::TabPrefix(Vec::new()),
            date_column: cols("A"),
            name_rows: rows("3-4"),
            attendant_columns: cols("B-W"),
            day_rows: rows("5-35"),
            net_row: rows("36"),
            shorts_row: rows("37"),
            overs_row: rows("38"),
            cash_column: cols("X"),
            card_columns: cols("Y-AD"),
            ..Profile::blank()
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Profile, String> {
        let p: Profile =
            serde_json::from_str(text).map_err(|e| format!("This is not a layout profile the app can read. ({e})"))?;
        if p.format > FORMAT {
            return Err("This profile was made by a newer version of the app.".to_owned());
        }
        Ok(p)
    }

    /// Everything that must be fixed before this profile can be used.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut need = |ok: bool, text: &str| {
            if !ok {
                out.push(text.to_owned());
            }
        };
        need(self.date_column.0.len() == 1, "Choose one date column.");
        need(!self.name_rows.0.is_empty(), "Choose the row or rows that hold attendant names.");
        need(!self.attendant_columns.0.is_empty(), "Choose the attendant columns.");
        need(!self.day_rows.0.is_empty(), "Choose the daily rows.");
        need(self.cash_column.0.len() <= 1, "Choose only one cash column.");
        for (rows, name) in [(&self.net_row, "net"), (&self.shorts_row, "shorts"), (&self.overs_row, "overs")] {
            need(rows.0.len() <= 1, &format!("Choose only one {name} row."));
        }
        if let SiteRule::TabPrefix(names) | SiteRule::FileName(names) = &self.sites {
            let filled = |n: &SiteName| !n.text.trim().is_empty() && !n.site.trim().is_empty();
            need(!names.is_empty() && names.iter().all(filled), "Give every site its text and its name.");
        }
        let cols = [
            (&self.date_column, "date"),
            (&self.attendant_columns, "attendant"),
            (&self.cash_column, "cash"),
            (&self.card_columns, "card"),
        ];
        for (i, (a, name_a)) in cols.iter().enumerate() {
            for (b, name_b) in &cols[i + 1..] {
                if let Some(c) = a.0.intersection(&b.0).next() {
                    out.push(format!("Column {} is set as both {name_a} and {name_b}.", col_name(*c)));
                }
            }
        }
        let rows = [
            (&self.name_rows, "name"),
            (&self.day_rows, "daily"),
            (&self.net_row, "net"),
            (&self.shorts_row, "shorts"),
            (&self.overs_row, "overs"),
        ];
        for (i, (a, name_a)) in rows.iter().enumerate() {
            for (b, name_b) in &rows[i + 1..] {
                if let Some(r) = a.0.intersection(&b.0).next() {
                    out.push(format!("Row {} is set as both {name_a} and {name_b}.", r + 1));
                }
            }
        }
        out
    }
}

/// The start of a tab name, up to its first space, digit or mark: likely the
/// part that names the site.
pub fn tab_prefix(tab: &str) -> &str {
    let tab = tab.trim();
    let end = tab.find(|c: char| !c.is_alphabetic()).unwrap_or(tab.len());
    &tab[..end]
}

/// Which site a name belongs to. A longer match wins over a shorter one.
pub(crate) fn match_site<'a>(names: &'a [SiteName], text: &str, at_start: bool) -> Option<&'a SiteName> {
    let text = text.trim().to_lowercase();
    let ends_word = |rest: &str| !rest.starts_with(char::is_alphabetic);
    let score = |n: &SiteName| {
        let key = n.text.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        let whole = if at_start {
            text.strip_prefix(&key).map(ends_word)
        } else {
            let whole_word = |(i, m): (usize, &str)| {
                !text[..i].ends_with(char::is_alphanumeric) && !text[i + m.len()..].starts_with(char::is_alphanumeric)
            };
            text.match_indices(&key).any(whole_word).then_some(true)
        }?;
        // A prefix that ends in the middle of a word ("NJan") is a weaker
        // match than a whole one.
        Some((whole, key.len()))
    };
    let best = names.iter().filter_map(|n| Some((score(n)?, n))).max_by_key(|(s, _)| *s)?;
    Some(best.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_and_show() {
        for (typed, shown) in [("b:w", "B-W"), ("A, C-E, D", "A, C-E"), (" aa ", "AA"), ("", ""), ("W-B", "B-W")] {
            assert_eq!(Cols::parse(typed).unwrap().to_string(), shown);
        }
        assert_eq!(Rows::parse("3,4,36-38").unwrap().to_string(), "3-4, 36-38");
        for bad in ["5", "B-", "B W", "A1", "XFE"] {
            assert!(Cols::parse(bad).is_none(), "{bad}");
        }
        for bad in ["0", "A", "1-", "1-999999", "2000000"] {
            assert!(Rows::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn profile_survives_saving() {
        let mut p = Profile::example();
        p.sites = SiteRule::TabPrefix(vec![SiteName { text: "A".into(), site: "Alder Demo".into() }]);
        let json = p.to_json();
        assert!(json.contains("\"B-W\"") && json.contains("\"5-35\""), "people can read it: {json}");
        assert_eq!(Profile::from_json(&json), Ok(p));
        assert!(Profile::from_json("{}").is_err());
        assert!(Profile::from_json(&json.replace("\"format\": 1", "\"format\": 9")).unwrap_err().contains("newer"));
    }

    #[test]
    fn problems_are_listed() {
        assert_eq!(Profile::blank().problems().len(), 4);
        let mut p = Profile { sites: SiteRule::Chosen, ..Profile::example() };
        assert_eq!(p.problems(), Vec::<String>::new());
        p.cash_column = Cols::parse("W").unwrap();
        p.net_row = Rows::parse("35").unwrap();
        assert_eq!(p.problems().len(), 2, "{:?}", p.problems());
    }

    #[test]
    fn sites_match_whole_words_first() {
        let names = ["N", "NW", "K"].map(|t| SiteName { text: t.into(), site: format!("Site {t}") });
        let tab = |t| match_site(&names, t, true).map(|n| n.text.as_str());
        assert_eq!(tab("N Jan 2025"), Some("N"));
        assert_eq!(tab("nw 1-25"), Some("NW"));
        assert_eq!(tab("NJan"), Some("N"));
        assert_eq!(tab("Summary"), None);
        let file = |t| match_site(&names, t, false).map(|n| n.text.as_str());
        assert_eq!(file("2025 K overs"), Some("K"));
        assert_eq!(file("Kept 2025"), None);
        assert_eq!((tab_prefix("N Jan"), tab_prefix("K1-25")), ("N", "K"));
    }
}
