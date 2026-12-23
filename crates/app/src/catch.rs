//! Collects what a page shows, so a file holds exactly what is on screen.
//!
//! Every table, chart and number passes through here on its way to the screen,
//! like goods past a scale. Most of the time it only counts them. When the user
//! exports, it also keeps them, off-screen rows included.

use crate::meanings::{Facts, meaning};
use eframe::egui::Ui;
use osd_export::{Chart, Col, Drawing, Figure, Meaning, Part, Table, Value};
use std::cell::RefCell;

/// How much there is to export on a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub parts: usize,
    pub tables: usize,
    pub charts: usize,
}

#[derive(Default)]
struct Catch {
    /// Set while exporting.
    facts: Option<Facts>,
    title: String,
    parts: Vec<Part>,
    seen: Seen,
}

thread_local! {
    // The window draws on one thread, from top to bottom.
    static NOW: RefCell<Catch> = RefCell::default();
}

fn with<T>(f: impl FnOnce(&mut Catch) -> T) -> T {
    NOW.with(|c| f(&mut c.borrow_mut()))
}

/// Call before a page is drawn. With `facts`, everything on it is kept.
pub fn begin(title: String, facts: Option<Facts>) {
    with(|c| *c = Catch { facts, title, ..Catch::default() });
}

/// Call after. Nothing stays behind.
pub fn end() -> (Vec<Part>, Seen) {
    let c = with(std::mem::take);
    (c.parts, c.seen)
}

pub fn is_on() -> bool {
    with(|c| c.facts.is_some())
}

/// Names the next table. Without this it has the name of the page.
pub fn name(title: impl Into<String>) {
    with(|c| c.title = title.into());
}

fn facts() -> Facts {
    with(|c| c.facts.clone()).unwrap_or_default()
}

pub fn said(text: impl Into<String>) {
    with(|c| {
        if c.facts.is_some() {
            c.parts.push(Part::Text(text.into()));
        }
    });
}

/// A line of text that belongs in the file too.
pub fn label(ui: &mut Ui, text: impl Into<String>) {
    let text = text.into();
    said(&text);
    ui.label(text);
}

pub fn col(name: &str, number: bool, help: &str) -> Col {
    Col::new(name, number, meaning(name, help, &facts()))
}

/// A column named after something in the data, such as a site.
pub fn col_of(name: &str, number: bool, what: String, how: &str) -> Col {
    Col::new(name, number, Meaning { what, how: how.to_owned(), source: facts().records })
}

pub fn table(make: impl FnOnce() -> (Vec<Col>, Vec<Vec<Value>>)) {
    with(|c| {
        c.seen.tables += 1;
        c.seen.parts += 1;
    });
    if is_on() {
        let (cols, rows) = make();
        with(|c| {
            let title = c.title.clone();
            c.parts.push(Part::Table(Table { title, cols, rows }));
        });
    }
}

pub fn figures(title: &str, make: impl FnOnce(&Facts) -> Vec<Figure>) {
    with(|c| c.seen.parts += 1);
    if is_on() {
        let list = make(&facts());
        with(|c| c.parts.push(Part::Figures(title.to_owned(), list)));
    }
}

/// `listed` means a table on the same page has the same figures.
pub fn chart(title: &str, listed: bool, what: &str, make: impl FnOnce() -> Drawing) {
    with(|c| {
        c.seen.charts += 1;
        c.seen.parts += 1;
    });
    if is_on() {
        let drawing = make();
        with(|c| {
            let facts = c.facts.clone().unwrap_or_default();
            c.parts.push(Part::Chart(chart_of(title, listed, what, drawing, &facts)));
        });
    }
}

pub fn chart_of(title: &str, listed: bool, what: &str, drawing: Drawing, facts: &Facts) -> Chart {
    let how = if listed { "Drawn from the figures in the table with it." } else { "Drawn from the records in view." };
    let meaning = Meaning { what: what.to_owned(), how: how.to_owned(), source: facts.records.clone() };
    Chart { title: title.to_owned(), drawing, listed, meaning, mark: String::new() }
}
