//! Turns tables, charts and reports into files.
//!
//! The app hands over the same figures it shows on screen. Nothing is worked
//! out again here, and nothing touches the disk, so no half-made or readable
//! copy can be left behind.

mod chart;
mod columns;
mod docx;
mod fonts;
mod legend;
mod markdown;
mod model;
mod pdf;
mod picture;
mod sheets;
pub mod words;

pub use chart::{Bar, Bars, Boxes, Calendar, Chart, Day, Drawing, Ink, Shade, Unit, axis, round_step};
pub use docx::docx;
pub use fonts::Fonts;
pub use legend::{legend, mark};
pub use markdown::markdown;
pub use model::{Col, Figure, MOST_ROWS, Meaning, Part, Report, Table, Value};
pub use pdf::pdf;
pub use sheets::{csv, xlsx};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("Cancelled. Nothing was saved.")]
    Cancelled,
    #[error("The file could not be made. ({0})")]
    Failed(String),
}

type Result<T> = std::result::Result<T, ExportError>;

fn failed(e: impl std::fmt::Display) -> ExportError {
    ExportError::Failed(e.to_string())
}

/// Told how far along the work is, from 0 to 1. False means stop.
pub type Progress<'a> = &'a mut dyn FnMut(f32) -> bool;

fn report(progress: &mut dyn FnMut(f32) -> bool, done: usize, all: usize) -> Result<()> {
    if progress(done as f32 / all.max(1) as f32) { Ok(()) } else { Err(ExportError::Cancelled) }
}
