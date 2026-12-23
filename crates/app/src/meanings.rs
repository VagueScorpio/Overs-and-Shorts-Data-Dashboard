//! What every figure means, how it is worked out and where it comes from, for
//! the Legend that goes with a report.

use crate::look::count;
use chrono::NaiveDate;
use osd_engine::{Books, View};
use osd_export::Meaning;
use std::collections::{BTreeMap, BTreeSet};

/// Up to this many figures, the Legend names every cell.
const FEW: usize = 12;

/// Where the figures on a page come from, in words.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub records: String,
    pub receipts: String,
    pub comments: String,
    pub counts: String,
    /// One line for each file.
    pub files: Vec<String>,
}

#[derive(Clone, Copy)]
enum From {
    Records,
    /// Receipts, and the errors set against them.
    Receipts,
    Comments,
    /// Counts the user added, and the errors set against them.
    Counts,
    /// Worked out from other figures beside it.
    Beside,
    App,
}

const NAME: &str = "Names as the spreadsheets spell them. Spellings you joined count as one person.";
const PERIOD: &str = "Days are put together by the calendar.";
const OVER: &str = "Only amounts above zero are used.";
const SHORT: &str = "Only amounts below zero are used.";
const NOT_ZERO: &str = "Counts amounts that are not 0.00.";
const SPLIT: &str = "Days are sorted into groups by their date.";

/// Name, what it means when the page has no help for it, how, and from where.
const ALL: &[(&str, &str, &str, From)] = &[
    ("Attendant", "Who the figures are for.", NAME, From::Records),
    ("Site", "Where the figures are from.", "The site each spreadsheet tab belongs to.", From::Records),
    ("Errors", "", NOT_ZERO, From::Records),
    ("Overs", "", OVER, From::Records),
    ("Shorts", "", SHORT, From::Records),
    ("Net", "", "Total overs plus total shorts.", From::Records),
    ("Gross", "", "Total overs minus total shorts, so shorts count as positive.", From::Records),
    ("Total overs", "", OVER, From::Records),
    ("Total shorts", "", SHORT, From::Records),
    ("Over days", "", OVER, From::Records),
    ("Short days", "", SHORT, From::Records),
    ("Average size", "Gross divided by errors.", "Needs at least 5 errors.", From::Records),
    ("Average over", "", OVER, From::Records),
    ("Average short", "", SHORT, From::Records),
    ("Largest over", "", OVER, From::Records),
    ("Largest short", "", SHORT, From::Records),
    ("Error share", "", "Errors divided by all errors at the same sites.", From::Records),
    ("Dollar share", "", "Gross divided by all gross at the same sites.", From::Records),
    ("Share of site errors", "", "Errors divided by all errors at the same sites.", From::Records),
    ("Share of site dollars", "", "Gross divided by all gross at the same sites.", From::Records),
    ("Attendants", "", "Counts each person once.", From::Records),
    ("Cash", "Cash receipts.", "Added up from the cash column.", From::Receipts),
    ("Card", "Card receipts.", "Added up from the card columns.", From::Receipts),
    ("Receipts", "Cash plus card.", "Cash and card receipts added together.", From::Receipts),
    ("% of receipts", "", "Gross on days with receipts, divided by those receipts.", From::Receipts),
    ("Share of receipts", "", "Gross on days with receipts, divided by those receipts.", From::Receipts),
    ("Per 100", "", "Errors on days with a count, times 100, divided by transactions.", From::Counts),
    ("Per 100 transactions", "", "Errors on days with a count, times 100, divided by transactions.", From::Counts),
    ("Errors per 100", "", "Errors on days with a count, times 100, divided by transactions.", From::Counts),
    (
        "Errors per 100 transactions",
        "",
        "Errors on days with a count, times 100, divided by transactions.",
        From::Counts,
    ),
    ("% of volume", "", "Gross on days with a dollar volume, divided by that volume.", From::Counts),
    ("% of dollar volume", "", "Gross on days with a dollar volume, divided by that volume.", From::Counts),
    ("Share of volume", "", "Gross on days with a dollar volume, divided by that volume.", From::Counts),
    ("Transactions", "How many transactions were handled.", "Added up from the counts you gave.", From::Counts),
    ("Dollar volume", "How much money was handled.", "Added up from the volumes you gave.", From::Counts),
    ("Day", "One day.", PERIOD, From::Records),
    ("Week", "Sunday to Saturday.", PERIOD, From::Records),
    ("Month", "One calendar month.", PERIOD, From::Records),
    ("Year", "One calendar year.", PERIOD, From::Records),
    ("Days in view", "", "Counts days a file covers, with or without an error.", From::Records),
    ("Date", "The day the figure is for.", "The date the spreadsheet gives the row.", From::Records),
    ("Amount", "How far the drawer was over or short.", "Copied from the cell, not changed.", From::Records),
    ("Comment", "Comments on this figure in the spreadsheet.", "Copied from the cell comment.", From::Comments),
    ("Your notes", "Notes you added to this figure.", "What you typed in the app.", From::App),
    ("Source", "The file, tab and cell.", "Kept from the import.", From::Records),
    ("Written by", "Who wrote the comment.", "The name the spreadsheet keeps with it.", From::Comments),
    ("Type", "The kind of comment.", "Kept from the import, or set by the app.", From::Comments),
    (
        "About",
        "The day, month or person it is about.",
        "The day of the comment, or what you chose for the note.",
        From::Comments,
    ),
    ("Text", "What the comment or note says.", "Copied as it was written.", From::Comments),
    ("From", "Where the text comes from.", "Kept from the import, or from when you wrote it.", From::Comments),
    ("When", "The day, month or weekday that stands out.", "Found by the flag rules.", From::Records),
    ("Flag", "Which rule it met. A flag means worth a look.", "Found by the flag rules.", From::Records),
    (
        "What stands out",
        "What is unlike the attendant's other days, in figures and without a reason why.",
        "Set against the attendant's own whole history.",
        From::Records,
    ),
    ("Group", "Days put together by their date.", SPLIT, From::Records),
    (
        "% of errors",
        "This group's errors as a share of all errors in view.",
        "Errors in the group divided by all errors.",
        From::Records,
    ),
    ("% of gross", "", "Gross divided by the gross of everything in view.", From::Records),
    ("Days", "How many days in view are in the group.", "Counts days a file covers.", From::Records),
    (
        "% of days",
        "This group's days as a share of all days in view.",
        "Days in the group divided by all days.",
        From::Records,
    ),
    ("Longest error streak", "", "Every day between the first and last record is checked in order.", From::Records),
    ("Longest clean streak", "", "Every day between the first and last record is checked in order.", From::Records),
    ("Overs/shorts, days", "", "Over days divided by short days. Needs at least 5 errors.", From::Records),
    ("Overs/shorts, dollars", "", "Total overs divided by total shorts. Needs at least 5 errors.", From::Records),
    ("Measure", "What each row shows.", "Each row is worked out the same way for everyone compared.", From::Records),
    ("Change", "The difference from the first one.", "This figure minus the first one's figure.", From::Beside),
    (
        "% change",
        "",
        "The change in size divided by the size of the first one's figure. Needs at least 5 errors on both sides.",
        From::Beside,
    ),
    ("Total", "Everything in the row.", "Worked out from every record in the row.", From::Records),
    ("Name in the files", "One spelling at one site.", "Copied from the spreadsheet's headings.", From::Records),
    ("Records", "Figures imported for this name.", "Counts every figure, with 0.00 included.", From::Records),
    ("Joined to", "The person this spelling counts as.", "What you chose on the Names page.", From::App),
    ("Files", "The files in one import.", "Kept from the import.", From::App),
    ("Imported", "When they were imported.", "This PC's clock.", From::App),
    ("Figures", "Attendant figures in the import.", "Counted during the import.", From::App),
    ("Comments", "Comments in the import.", "Counted during the import.", From::App),
    ("First day", "The earliest day in the import.", "Found during the import.", From::App),
    ("Last day", "The latest day in the import.", "Found during the import.", From::App),
    ("Result", "What the check found.", "Every cell is checked during the import.", From::App),
    ("Place", "The file, tab and cell.", "Kept from the import.", From::App),
    ("What was found", "The check in words.", "Every cell is checked during the import.", From::App),
    ("Site average", "", "Every attendant at the site is added up, then divided by how many there are.", From::Records),
];

/// What to say about a figure. `help` is what the page says when you point at it.
pub fn meaning(name: &str, help: &str, facts: &Facts) -> Meaning {
    let Some((_, what, how, from)) = ALL.iter().find(|(n, ..)| *n == name) else {
        return Meaning { what: help.to_owned(), how: String::new(), source: facts.records.clone() };
    };
    let both = |a: &str, b: &str| [a, b].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    Meaning {
        what: if help.is_empty() { *what } else { help }.to_owned(),
        how: (*how).to_owned(),
        source: match from {
            From::Records => facts.records.clone(),
            From::Receipts => both(&facts.receipts, &facts.records),
            From::Comments => facts.comments.clone(),
            From::Counts => both(&facts.counts, &facts.records),
            From::Beside => "The figures beside it.".to_owned(),
            From::App => "Kept by the app.".to_owned(),
        },
    }
}

fn many(n: usize, one: &str) -> String {
    format!("{} {one}{}", count(n as u64), if n == 1 { "" } else { "s" })
}

fn dates(first: NaiveDate, last: NaiveDate) -> String {
    let text = |d: NaiveDate| d.format("%b %-d, %Y").to_string();
    if first == last { text(first) } else { format!("{} to {}", text(first), text(last)) }
}

/// Such as "3 daily figures: Cash.xlsx › May › C4, ...".
pub fn records_text(books: &Books, records: &[usize]) -> String {
    let rows = || records.iter().map(|i| &books.records[*i]);
    let n = many(records.len(), "daily figure");
    if records.is_empty() {
        return "No daily figures match.".to_owned();
    }
    if records.len() <= FEW {
        let cells: Vec<_> = rows().map(|r| format!("{} › {} › {}", r.file, r.tab, r.cell)).collect();
        return format!("{n}: {}.", cells.join(", "));
    }
    let files = rows().map(|r| &r.file).collect::<BTreeSet<_>>().len();
    let tabs = rows().map(|r| (&r.file, &r.tab)).collect::<BTreeSet<_>>().len();
    let (first, last) = rows().fold((NaiveDate::MAX, NaiveDate::MIN), |(a, b), r| (a.min(r.day), b.max(r.day)));
    format!(
        "{n} from {} and {}, {}. The Data table page gives the cell of each one.",
        many(files, "file"),
        many(tabs, "tab"),
        dates(first, last)
    )
}

impl Facts {
    pub fn of(books: &Books, view: &View) -> Facts {
        struct File<'a> {
            tabs: BTreeSet<&'a str>,
            figures: usize,
            receipts: usize,
            first: NaiveDate,
            last: NaiveDate,
        }
        let mut files: BTreeMap<&str, File<'_>> = BTreeMap::new();
        let records = view.records.iter().map(|i| &books.records[*i]).map(|r| (&r.file, &r.tab, r.day, true));
        let receipts = view.receipts.iter().map(|i| &books.receipts[*i]).map(|r| (&r.file, &r.tab, r.day, false));
        for (file, tab, day, is_figure) in records.chain(receipts) {
            let f = files.entry(file).or_insert_with(|| File {
                tabs: BTreeSet::new(),
                figures: 0,
                receipts: 0,
                first: day,
                last: day,
            });
            f.tabs.insert(tab);
            *(if is_figure { &mut f.figures } else { &mut f.receipts }) += 1;
            (f.first, f.last) = (f.first.min(day), f.last.max(day));
        }
        let files = files.iter().map(|(name, f)| {
            let holds = match (f.figures, f.receipts) {
                (n, 0) => many(n, "daily figure"),
                (0, n) => many(n, "day") + " of receipts",
                (a, b) => format!("{} and {} of receipts", many(a, "daily figure"), many(b, "day")),
            };
            format!("{name}: {holds} from {}, {}.", many(f.tabs.len(), "tab"), dates(f.first, f.last))
        });
        let (comments, notes) = (view.remarks.len(), view.notes.len());
        Facts {
            records: records_text(books, &view.records),
            receipts: format!("Receipts for {}.", many(view.receipts.len(), "site day")),
            comments: format!(
                "{} in the files, and {} added in the app.",
                many(comments, "comment"),
                many(notes, "note")
            ),
            counts: format!("Counts you added for {}.", many(view.volumes.len(), "day")),
            files: files.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_is_explained_once() {
        let names: BTreeSet<_> = ALL.iter().map(|(n, ..)| n).collect();
        assert_eq!(names.len(), ALL.len());
        assert!(ALL.iter().all(|(_, _, how, _)| how.ends_with('.')));
    }
}
