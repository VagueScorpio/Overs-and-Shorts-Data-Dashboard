//! The window. It shows what the engine works out and does no math itself.

mod catch;
mod charts;
mod compare;
mod dashboard;
mod desk;
mod documents;
mod editing;
mod export;
mod fields;
mod filters;
mod flags;
pub mod folder;
mod grid;
mod importing;
mod job;
mod lens;
mod locks;
mod log;
mod look;
mod meanings;
mod pages;
mod pivot;
mod reports;
mod saved;
mod scans;
mod views;
mod wizard;

pub use dashboard::Dashboard;
pub use osd_scan as scan;
