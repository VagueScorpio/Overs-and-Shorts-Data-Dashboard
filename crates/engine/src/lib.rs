//! The engine: every number the app shows is worked out here.
//! It has no screens and never touches the disk, so it can be tested on its own.

pub mod measures;
pub mod model;
pub mod money;
pub mod synthetic;

pub use measures::Summary;
pub use model::{CellRef, Comment, CommentKind, Dataset, Entry, SiteDay, name_key};
pub use money::{Cents, MoneyError};
