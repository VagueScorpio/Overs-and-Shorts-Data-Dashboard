//! The records everything else is built from.

use crate::Cents;
use chrono::NaiveDate;

/// Where a number came from, so it can always be traced back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellRef {
    /// Position in [`Dataset::files`].
    pub file: usize,
    pub tab: String,
    pub cell: String,
}

/// One attendant on one day. A zero is kept so its cell stays traceable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub site: String,
    pub attendant: String,
    pub day: NaiveDate,
    pub amount: Cents,
    pub source: CellRef,
}

/// One site's receipts on one day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteDay {
    pub site: String,
    pub day: NaiveDate,
    pub cash: Cents,
    pub card: Cents,
    pub source: CellRef,
    /// The card cells added up, such as `Y5-AD5`. Empty if there are none.
    pub card_cells: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    Note,
    Threaded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub site: String,
    /// Empty when the comment sits on a cash or card cell.
    pub attendant: Option<String>,
    pub day: NaiveDate,
    pub kind: CommentKind,
    pub author: String,
    pub text: String,
    pub source: CellRef,
}

/// A file as it was received, byte for byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Everything one import brings in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dataset {
    pub files: Vec<SourceFile>,
    pub entries: Vec<Entry>,
    pub site_days: Vec<SiteDay>,
    pub comments: Vec<Comment>,
    /// Every site and day the files speak for, even where all cells are blank.
    /// A newer import replaces older figures for exactly these.
    pub covered: Vec<(String, NaiveDate)>,
}

/// Names match only after trimming spaces and ignoring case. Runs of spaces
/// inside a name count as one, because names are joined from several rows.
pub fn name_key(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// `(0, 0)` is `A1`.
pub fn cell_name(row: u32, col: u16) -> String {
    let mut letters = Vec::new();
    let mut n = u32::from(col) + 1;
    while n > 0 {
        n -= 1;
        letters.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    letters.iter().rev().collect::<String>() + &(row + 1).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_on_spaces_and_case_only() {
        assert_eq!(name_key("  Ann   LEE "), name_key("ann lee"));
        assert_ne!(name_key("Ann Lee"), name_key("Anne Lee"));
        assert_ne!(name_key("Ann Lee"), name_key("AnnLee"));
    }

    #[test]
    fn cell_names() {
        for (r, c, t) in
            [(0, 0, "A1"), (4, 23, "X5"), (2, 25, "Z3"), (2, 26, "AA3"), (37, 29, "AD38"), (0, 702, "AAA1")]
        {
            assert_eq!(cell_name(r, c), t);
        }
    }
}
