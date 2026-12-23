//! A table that sorts, scrolls and stays quick at any length.

use crate::catch;
use crate::look::amount_color;
use chrono::{Datelike, NaiveDate};
use eframe::egui::{self, Align, Color32, Key, Layout, Sense, Ui, UiBuilder};
use egui_extras::{Column, TableBuilder};
use osd_engine::Cents;
use osd_export::Value;
use std::borrow::Cow;
use std::cmp::Ordering;

pub enum Cell<'a> {
    Text(Cow<'a, str>),
    Day(NaiveDate),
    /// Shown as text, sorted by the day it starts.
    Dated(NaiveDate, String),
    Money(Cents),
    Count(u64),
    Share(Option<f64>),
    /// So many per hundred.
    Rate(Option<f64>),
    /// Too few errors to say.
    Few,
}

/// What a cell sorts by. Empty ones go last either way.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Empty,
    Number(i64),
    Text(String),
}

impl Cell<'_> {
    /// The same value for a file.
    pub fn value(&self) -> Value {
        match self {
            Cell::Text(t) => Value::Text(t.to_string()),
            Cell::Day(d) => Value::Day(*d),
            // A whole day is a date in Excel too. A month is words.
            Cell::Dated(d, t) if Value::Day(*d).text() == *t => Value::Day(*d),
            Cell::Dated(_, t) => Value::Text(t.clone()),
            Cell::Money(c) => Value::Money(*c),
            Cell::Count(n) => Value::Count(*n),
            Cell::Share(s) => Value::Share(*s),
            Cell::Rate(r) => Value::Rate(*r),
            Cell::Few => Value::Few,
        }
    }

    fn key(&self) -> SortKey {
        match self {
            Cell::Text(t) if t.is_empty() => SortKey::Empty,
            Cell::Text(t) => SortKey::Text(t.to_lowercase()),
            Cell::Day(d) | Cell::Dated(d, _) => SortKey::Number(d.num_days_from_ce().into()),
            Cell::Money(c) => SortKey::Number(c.0),
            Cell::Count(n) => SortKey::Number(*n as i64),
            Cell::Share(None) | Cell::Rate(None) | Cell::Few => SortKey::Empty,
            Cell::Share(Some(s)) | Cell::Rate(Some(s)) => SortKey::Number((s * 1e9) as i64),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Col {
    pub name: &'static str,
    pub help: &'static str,
    pub width: f32,
    /// Numbers sit on the right, and sort biggest first.
    pub number: bool,
}

impl Col {
    pub const fn text(name: &'static str, width: f32, help: &'static str) -> Col {
        Col { name, help, width, number: false }
    }
    pub const fn number(name: &'static str, width: f32, help: &'static str) -> Col {
        Col { name, help, width, number: true }
    }
}

const ROW_HEIGHT: f32 = 24.0;
const HEADER_HEIGHT: f32 = 26.0;

/// How one table is sorted and where it is scrolled to.
#[derive(Default)]
pub struct Grid {
    /// Column name, and whether the biggest or latest comes first.
    sort: Option<(String, bool)>,
    order: Vec<usize>,
    /// What `order` was worked out for.
    made_for: Option<(u64, usize)>,
    top: f32,
    page: f32,
    max: f32,
    /// Where the scroll bar was dragged to.
    dragged: Option<f32>,
}

impl Grid {
    pub fn jump_to_top(&mut self) {
        self.dragged = Some(0.0);
    }

    pub fn sort(&self) -> Option<(String, bool)> {
        self.sort.clone()
    }

    pub fn sort_by(&mut self, sort: Option<(String, bool)>) {
        self.sort = sort;
        self.made_for = None;
        self.jump_to_top();
    }

    /// Where the keyboard or scroll bar asks to go, if anywhere.
    fn target(&mut self, ui: &Ui) -> Option<f32> {
        let dragged = self.dragged.take();
        // Typing in a box must not move the table behind it.
        if ui.ctx().text_edit_focused() {
            return dragged;
        }
        // The arrows move between buttons while one of them has the focus.
        let free = ui.memory(|m| m.focused().is_none());
        let keyed = ui.input(|i| {
            if i.key_pressed(Key::Home) {
                Some(0.0)
            } else if i.key_pressed(Key::End) {
                Some(self.max)
            } else if i.key_pressed(Key::PageUp) {
                Some(self.top - self.page)
            } else if i.key_pressed(Key::PageDown) {
                Some(self.top + self.page)
            } else if free && i.key_pressed(Key::ArrowUp) {
                Some(self.top - ROW_HEIGHT)
            } else if free && i.key_pressed(Key::ArrowDown) {
                Some(self.top + ROW_HEIGHT)
            } else {
                None
            }
        });
        keyed.map(|to| to.clamp(0.0, self.max)).or(dragged)
    }

    fn sort_rows<'a>(&mut self, version: u64, cols: &[Col], rows: usize, cell: &impl Fn(usize, &str) -> Cell<'a>) {
        if self.made_for == Some((version, rows)) {
            return;
        }
        self.made_for = Some((version, rows));
        self.order = (0..rows).collect();
        // A sort by a column that is now hidden is dropped.
        self.sort = self.sort.take().filter(|(name, _)| cols.iter().any(|c| c.name == name));
        if let Some((name, down)) = &self.sort {
            let keys: Vec<_> = (0..rows).map(|r| cell(r, name).key()).collect();
            self.order.sort_by(|a, b| {
                let (a, b) = (&keys[*a], &keys[*b]);
                match (a == &SortKey::Empty, b == &SortKey::Empty) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    _ if *down => b.cmp(a),
                    _ => a.cmp(b),
                }
            });
        }
    }

    /// Shows the rows, and returns the one clicked. `version` changes when the
    /// rows do. `open` says what a click on a row does, if anything.
    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        version: u64,
        cols: &[Col],
        rows: usize,
        open: Option<&str>,
        cell: impl Fn(usize, &str) -> Cell<'a>,
    ) -> Option<usize> {
        self.sort_rows(version, cols, rows, &cell);
        catch::table(|| {
            let line = |r: &usize| cols.iter().map(|c| cell(*r, c.name).value()).collect();
            (cols.iter().map(|c| catch::col(c.name, c.number, c.help)).collect(), self.order.iter().map(line).collect())
        });
        let target = self.target(ui);
        // Shorts end in a parenthesis. Leave other numbers the same room, so the
        // decimal points line up.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let bracket = ui.painter().layout_no_wrap(")".to_owned(), font, Color32::BLACK).size().x;
        let mut clicked = None;
        let mut sort_by = None;

        // The scroll bar stands apart from the table. Inside it, a table wider
        // than the window would carry the bar off the screen.
        let whole = ui.available_rect_before_wrap();
        let bar = ui.spacing().scroll.bar_width + 6.0;
        let (left, right) = whole.split_left_right_at_x(whole.right() - bar);
        let shown = ui
            .scope_builder(UiBuilder::new().max_rect(left), |ui| {
                egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
                    if open.is_some() {
                        ui.style_mut().interaction.selectable_labels = false;
                    }
                    let mut table = TableBuilder::new(ui)
                        .striped(true)
                        .auto_shrink(false)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .cell_layout(Layout::left_to_right(Align::Center));
                    if open.is_some() {
                        table = table.sense(Sense::click());
                    }
                    if let Some(to) = target {
                        table = table.vertical_scroll_offset(to);
                    }
                    for (i, c) in cols.iter().enumerate() {
                        table = table.column(if i + 1 == cols.len() {
                            Column::remainder().at_least(c.width).clip(true)
                        } else {
                            Column::initial(c.width).at_least(40.0).resizable(true).clip(true)
                        });
                    }
                    table
                        .header(HEADER_HEIGHT, |mut h| {
                            for c in cols {
                                let down = self.sort.as_ref().filter(|(name, _)| name == c.name).map(|(_, down)| *down);
                                h.col(|ui| {
                                    let layout = if c.number {
                                        Layout::right_to_left(Align::Center)
                                    } else {
                                        Layout::left_to_right(Align::Center)
                                    };
                                    ui.with_layout(layout, |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        ui.spacing_mut().button_padding.x = 0.0;
                                        let name = egui::RichText::new(c.name).strong();
                                        let help = format!("{}\nClick to sort.", c.help);
                                        let button = egui::Button::new(name).frame(false);
                                        if ui.add(button).on_hover_text(help.trim_start()).clicked() {
                                            sort_by = Some((c.name.to_owned(), down.map_or(c.number, |d| !d)));
                                        }
                                        if let Some(down) = down {
                                            ui.label(if down { "▼" } else { "▲" });
                                        }
                                    });
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(ROW_HEIGHT, rows, |mut row| {
                                let r = self.order[row.index()];
                                for (i, c) in cols.iter().enumerate() {
                                    row.col(|ui| {
                                        let value = cell(r, c.name);
                                        if i == 0
                                            && let Some(help) = open
                                        {
                                            // A real button, so the keyboard can reach it too.
                                            if ui.link(value.value().text()).on_hover_text(help).clicked() {
                                                clicked = Some(r);
                                            }
                                        } else {
                                            show_cell(ui, &value, c.number, bracket);
                                        }
                                    });
                                }
                                if open.is_some() && row.response().clicked() {
                                    clicked = Some(r);
                                }
                            });
                        })
                })
            })
            .inner
            .inner;
        self.top = shown.state.clamped_offset().y;
        self.page = shown.inner_rect.height();
        self.max = (shown.content_size.y - self.page).max(0.0);
        self.top = self.top.clamp(0.0, self.max);
        if self.max > 0.0 {
            let strip = egui::Rect::from_x_y_ranges(right.x_range(), shown.inner_rect.y_range());
            let bar = ui.scope_builder(UiBuilder::new().max_rect(strip), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("bar")
                    .auto_shrink(false)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .vertical_scroll_offset(self.top)
                    .show(ui, |ui| ui.allocate_space(egui::vec2(1.0, shown.content_size.y)))
            });
            let to = bar.inner.state.clamped_offset().y;
            if (to - self.top).abs() > 0.5 {
                self.dragged = Some(to.clamp(0.0, self.max));
                ui.ctx().request_repaint();
            }
        }
        if let Some(sort) = sort_by {
            self.sort_by(Some(sort));
            ui.ctx().request_repaint();
        }
        clicked
    }
}

fn show_cell(ui: &mut Ui, cell: &Cell<'_>, number: bool, bracket: f32) {
    let text = cell.value().text();
    if !number {
        let long = matches!(cell, Cell::Text(_));
        let label = ui.add(egui::Label::new(&text).truncate());
        if long {
            label.on_hover_text(text);
        }
        return;
    }
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let color = match cell {
            Cell::Money(c) => {
                if !c.is_short() {
                    ui.add_space(bracket);
                }
                amount_color(ui, *c)
            }
            _ => ui.visuals().text_color(),
        };
        ui.colored_label(color, text);
    });
}
