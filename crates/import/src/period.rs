//! Reads months and dates written as text. US order: month, then day.

use chrono::NaiveDate;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A month found in a name. Either part can be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub year: Option<i32>,
    pub month: Option<u32>,
}

/// Splits `NJan2025` into `NJan`, `2025`.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    let mut was_digit = false;
    for (i, c) in text.char_indices() {
        let digit = c.is_ascii_digit();
        if let Some(s) = start
            && (!c.is_alphanumeric() || digit != was_digit)
        {
            out.push(&text[s..i]);
            start = None;
        }
        if start.is_none() && c.is_alphanumeric() {
            start = Some(i);
        }
        was_digit = digit;
    }
    out.extend(start.map(|s| &text[s..]));
    out
}

/// `Jan`, `Sept` and `January` all count. Three letters are the least.
fn month_word(word: &str) -> Option<u32> {
    let word = word.to_lowercase();
    if word.len() < 3 {
        return None;
    }
    MONTHS.iter().position(|m| m.starts_with(&word)).map(|i| i as u32 + 1)
}

fn year_4(word: &str) -> Option<i32> {
    word.parse().ok().filter(|y| word.len() == 4 && (1990..2100).contains(y))
}

/// Finds a month and year in a tab or file name: `Jan 2025`, `1-25`,
/// `2025-01`. If the name could mean two things, that part is left empty.
pub fn find(text: &str) -> Found {
    let words = words(text);
    let named: Vec<u32> = words.iter().filter_map(|w| month_word(w)).collect();
    let years: Vec<i32> = words.iter().filter_map(|w| year_4(w)).collect();
    let small: Vec<(u32, usize)> =
        words.iter().filter(|w| w.len() <= 2).filter_map(|w| Some((w.parse().ok()?, w.len()))).collect();
    let one = |v: &[u32]| if let [m] = v { Some(*m) } else { None };
    let mut found = Found { year: if let [y] = years[..] { Some(y) } else { None }, month: one(&named) };
    let short_year = |(n, len): (u32, usize)| (len == 2).then_some(2000 + n as i32);
    match (named.len(), years.len(), &small[..]) {
        (1, 0, [y]) => found.year = short_year(*y),
        (0, 1, [m]) => found.month = Some(m.0),
        (0, 0, [m, y]) => (found.month, found.year) = (Some(m.0), short_year(*y)),
        _ => {}
    }
    found.month = found.month.filter(|m| (1..=12).contains(m));
    if named.is_empty() && years.is_empty() && found.month.is_none() {
        found.year = None;
    }
    found
}

/// Reads a full date: `1/5/2025`, `1/5/25`, `2025-01-05`, `5-Jan-2025`,
/// `January 5, 2025`, with or without a weekday in front.
pub fn parse_day(text: &str) -> Option<NaiveDate> {
    let words = words(text.trim());
    let words: Vec<&str> = match words.first() {
        Some(w) if is_weekday(w) => words[1..].to_vec(),
        _ => words,
    };
    let [a, b, c] = words[..] else { return None };
    let n = |w: &str| w.parse::<u32>().ok().filter(|_| w.len() <= 2);
    let year = |w: &str| year_4(w).or_else(|| (w.len() == 2).then(|| w.parse::<i32>().ok().map(|y| 2000 + y))?);
    if let Some(y) = year_4(a) {
        return NaiveDate::from_ymd_opt(y, n(b).or_else(|| month_word(b))?, n(c)?);
    }
    let (month, day) = match (month_word(a), month_word(b)) {
        (Some(m), None) => (m, n(b)?),
        (None, Some(m)) => (m, n(a)?),
        _ => (n(a)?, n(b)?),
    };
    NaiveDate::from_ymd_opt(year(c)?, month, day)
}

fn is_weekday(word: &str) -> bool {
    let word = word.to_lowercase();
    word.len() >= 3
        && ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]
            .iter()
            .any(|d| d.starts_with(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_in_names() {
        let f = |year, month| Found { year, month };
        for (text, want) in [
            ("N Jan 2025", f(Some(2025), Some(1))),
            ("Sept 24", f(Some(2024), Some(9))),
            ("K 1-25", f(Some(2025), Some(1))),
            ("A 2024-02", f(Some(2024), Some(2))),
            ("12.2023", f(Some(2023), Some(12))),
            ("January", f(None, Some(1))),
            ("Overs 2025", f(Some(2025), None)),
            ("Summary", f(None, None)),
            ("13-25", f(None, None)),
            ("Jan-Mar 2025", f(Some(2025), None)),
            ("1-2-25", f(None, None)),
        ] {
            assert_eq!(find(text), want, "{text}");
        }
    }

    #[test]
    fn dates_as_text() {
        let day = NaiveDate::from_ymd_opt(2025, 1, 5);
        for t in ["1/5/2025", "01/05/25", "2025-01-05", "5-Jan-2025", "January 5, 2025", "Sun 1/5/2025", "Jan 5 25"] {
            assert_eq!(parse_day(t), day, "{t}");
        }
        for t in ["", "Total", "2/30/2025", "13/1/2025", "1/5", "5", "Jan 2025"] {
            assert_eq!(parse_day(t), None, "{t}");
        }
    }
}
