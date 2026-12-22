//! Turns spreadsheets into records.
//!
//! [`Book`] reads a file, [`Profile`] says how it is laid out, and [`read`]
//! applies one to the other. Anything unclear is reported, never guessed.

pub mod book;
mod marks;
pub mod names;
pub mod period;
pub mod profile;
mod reading;

pub use book::{Book, Cell, CellComment, ReadError, Tab, Value};
pub use profile::{Cols, MonthRule, Profile, Rows, SiteName, SiteRule};
pub use reading::{Choices, Issue, Level, Reading, TabReport, issues_from_json, issues_to_json, read, show};
