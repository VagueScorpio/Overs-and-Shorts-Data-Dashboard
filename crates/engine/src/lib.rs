//! The engine: every number the app shows is worked out here.
//! It has no screens and never touches the disk, so it can be tested on its own.

pub mod books;
pub mod filter;
pub mod measures;
pub mod model;
pub mod money;
pub mod spread;
pub mod synthetic;
pub mod trends;

pub use books::{Books, Period, PeriodLine, PersonLine, Receipt, Record, Remark, SiteLine, Takings, View, share};
pub use filter::{Filter, Kind, Part};
pub use measures::{Streak, Streaks, Summary};
pub use model::{CellRef, Comment, CommentKind, Dataset, Entry, SiteDay, name_key};
pub use money::{Cents, MoneyError};
pub use spread::{Bin, Spread, bins};
pub use trends::{Point, Slice, Split, change, rolling};
