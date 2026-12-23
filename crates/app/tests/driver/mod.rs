//! Opens a window on made-up data and works it the way a person would.

use crate::common;
use eframe::egui::{Key, Role, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::Books;
use osd_engine::synthetic::Plan;
use osd_storage::{BatchKind, FILE_NAME, Import, Store};
use over_short_dashboard::Dashboard;
use std::path::Path;
use tempfile::{TempDir, tempdir};

pub type Window = Harness<'static, Option<Dashboard>>;

/// A window onto made-up data, and the same data to check it against.
pub fn open_plan(plan: Plan, size: [f32; 2], scale: f32, theme: Theme) -> (TempDir, Window, Books) {
    let dir = tempdir().unwrap();
    let data = osd_engine::synthetic::generate(plan, |_| true).unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    store.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
    let books = store.books().unwrap();
    drop(store);
    let w = window(dir.path(), size, scale, theme);
    (dir, w, books)
}

pub fn window(dir: &Path, size: [f32; 2], scale: f32, theme: Theme) -> Window {
    let dir = dir.to_owned();
    let mut builder = Harness::builder()
        .with_size(vec2(size[0], size[1]) / scale)
        .with_pixels_per_point(scale)
        .with_theme(theme)
        .with_max_steps(20);
    if std::env::var_os("OSD_SHOTS").is_some() {
        builder = builder.renderer(common::graphics());
    }
    let mut w = builder.build_ui_state(
        move |ui, state: &mut Option<Dashboard>| {
            state.get_or_insert_with(|| Dashboard::start(dir.clone(), ui.ctx())).show(ui);
        },
        None,
    );
    w.run();
    w
}

pub fn open() -> (TempDir, Window, Books) {
    open_plan(Plan::SMALL, [1200.0, 760.0], 1.0, Theme::Light)
}

pub fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("OSD_SHOTS") {
        w.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

pub fn press(w: &mut Window, label: &str) {
    w.get_by_label(label).click();
    w.run();
}

/// Uses the sidebar. The page's heading can have the same name.
pub fn open_page(w: &mut Window, name: &str) {
    w.get_by_role_and_label(Role::Button, name).scroll_to_me();
    w.run();
    w.get_by_role_and_label(Role::Button, name).click();
    w.run();
}

/// Opens a filter's menu, whose button ends in an arrow.
pub fn menu(w: &mut Window, label: &str) {
    press(w, &format!("{label} ▼"));
}

pub fn close_menu(w: &mut Window) {
    w.key_press(Key::Escape);
    w.run();
}

pub fn sees(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).count() > 0
}

pub fn type_into(w: &mut Window, label: &str, text: &str) {
    let field = w.get_all_by_label(label).find(|n| n.accesskit_node().is_text_input()).unwrap();
    field.focus();
    field.type_text(text);
    w.run();
}
