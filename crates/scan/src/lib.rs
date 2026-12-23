//! Scanned pages. `picture` straightens and cleans them, `reader` asks Windows
//! for their text, and `grid` turns that text into a table. Everything stays in
//! memory, so no page is ever written to disk.

mod grid;
mod picture;
mod reader;
pub mod synthetic;

pub use grid::{Grid, GridCell};
pub use picture::{Area, Picture, Recipe};
pub use reader::{Language, Pages, Word, languages, lines, read, tidy_and_read, upright};
