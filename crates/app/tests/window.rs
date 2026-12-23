//! Drives the real window code without a visible window.
//! Set OSD_SHOTS to a folder to save pictures of each screen.

mod common;

use eframe::egui::{Key, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use osd_engine::synthetic::Plan;
use over_short_dashboard::Dashboard;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

type Window = Harness<'static, Option<Dashboard>>;

fn open(dir: &Path, theme: Theme, scale: f32) -> Window {
    open_with(dir, theme, scale, Plan::SMALL)
}

fn open_with(dir: &Path, theme: Theme, scale: f32, plan: Plan) -> Window {
    let dir = dir.to_owned();
    let mut builder =
        Harness::builder().with_size(vec2(1200.0, 760.0) / scale).with_pixels_per_point(scale).with_theme(theme);
    if std::env::var_os("OSD_SHOTS").is_some() {
        builder = builder.renderer(common::graphics());
    }
    builder.build_ui_state(
        move |ui, state: &mut Option<Dashboard>| {
            state.get_or_insert_with(|| Dashboard::start(dir.clone(), ui.ctx()).with_sample_plan(plan)).show(ui);
        },
        None,
    )
}

fn wait(w: &mut Window) {
    let start = Instant::now();
    w.step();
    while w.state().as_ref().unwrap().is_busy() {
        assert!(start.elapsed() < Duration::from_secs(60), "the job never finished");
        std::thread::sleep(Duration::from_millis(10));
        w.step();
    }
    w.run();
}

fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("OSD_SHOTS") {
        w.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn load_look_and_remove() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Nothing here yet");
    shot(&mut w, "1-empty.png");

    w.get_by_label("Load sample data").click();
    wait(&mut w);
    w.get_by_label("Total shorts");
    shot(&mut w, "2-home-light.png");

    w.get_by_label("Data table").scroll_to_me();
    w.run();
    w.get_by_label("Data table").click();
    w.run();
    w.get_by_label("Attendant");
    assert!(w.query_all_by_label_contains("Synthetic 2024.xlsx").count() > 5);
    shot(&mut w, "3-table-light.png");

    w.get_by_label("Home").scroll_to_me();
    w.run();
    w.get_by_label("Home").click();
    w.run();
    w.get_by_label("Remove sample data").click();
    wait(&mut w);
    w.get_by_label("Nothing here yet");
}

#[test]
fn data_and_theme_survive_a_restart() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Load sample data").click();
    wait(&mut w);
    w.get_by_label("Use dark theme").click();
    w.run();
    drop(w);

    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Use light theme");
    w.get_by_label("Total shorts");
    shot(&mut w, "4-home-dark.png");
}

#[test]
fn everything_fits_at_larger_scales() {
    for scale in [1.25, 1.5] {
        let dir = tempdir().unwrap();
        let mut w = open(dir.path(), Theme::Dark, scale);
        w.run();
        w.get_by_label("Load sample data").click();
        wait(&mut w);
        let screen = w.ctx.content_rect();
        for label in ["Errors", "Gross", "Total overs", "Short days", "Remove sample data", "Use light theme"] {
            // The page scrolls up and down, but nothing may run off the side.
            let r = w.get_by_label(label).rect();
            assert!(
                screen.x_range().contains(r.left()) && screen.x_range().contains(r.right()),
                "{label} at {scale}: {r:?} outside {screen:?}"
            );
        }
        shot(&mut w, &format!("5-home-{scale}.png"));
        w.get_by_label("Data table").scroll_to_me();
        w.run();
        w.get_by_label("Data table").click();
        w.run();
        let amount = w.get_by_label("Amount").rect();
        assert!(screen.x_range().contains(amount.right() + 4.0), "Amount is cut off at {scale}: {amount:?}");
        shot(&mut w, &format!("6-table-{scale}.png"));
    }
}

#[test]
fn closing_mid_job_leaves_a_sound_database() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Load sample data").click();
    w.step();
    drop(w);
    let store = osd_storage::Store::open(&dir.path().join(osd_storage::FILE_NAME), None).unwrap();
    assert!(store.is_healthy().unwrap());
    let files = store.counts().unwrap().files;
    assert!(files <= 1, "all or nothing");
}

#[test]
fn blocked_folder_and_damaged_database_are_explained() {
    let dir = tempdir().unwrap();
    let blocked = dir.path().join("data");
    std::fs::write(&blocked, "in the way").unwrap();
    let mut w = open(&blocked, Theme::Light, 1.0);
    w.run();
    w.get_by_label("This folder is read-only");
    w.get_by_label("Choose a folder…");
    shot(&mut w, "7-blocked.png");

    let file = dir.path().join(osd_storage::FILE_NAME);
    std::fs::write(&file, [7u8; 8192]).unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("The database did not open");
    assert_eq!(std::fs::read(&file).unwrap(), [7u8; 8192], "the damaged file is left alone");
}

#[test]
fn cancel_says_nothing_was_loaded() {
    let dir = tempdir().unwrap();
    let mut w = open_with(dir.path(), Theme::Light, 1.0, Plan::FULL);
    w.run();
    w.get_by_label("Load sample data").click();
    w.step();
    w.step();
    w.get_by_label("Cancel").click();
    wait(&mut w);
    w.get_by_label("Cancelled. Nothing was loaded.");
    w.get_by_label("Nothing here yet");
    w.get_by_label("Dismiss").click();
    w.run();
    assert!(w.query_by_label("Cancelled. Nothing was loaded.").is_none());
}

#[test]
fn second_copy_is_turned_away() {
    let dir = tempdir().unwrap();
    let mut first = open(dir.path(), Theme::Light, 1.0);
    first.run();
    let mut second = open(dir.path(), Theme::Light, 1.0);
    second.run();
    second.get_by_label("The app is already open");
    drop(second);
    drop(first);
    let mut third = open(dir.path(), Theme::Light, 1.0);
    third.run();
    third.get_by_label("Nothing here yet");
}

#[test]
fn theme_picked_during_a_job_is_kept_on_close() {
    let dir = tempdir().unwrap();
    let mut w = open_with(dir.path(), Theme::Light, 1.0, Plan::FULL);
    w.run();
    w.get_by_label("Load sample data").click();
    w.step();
    w.step();
    w.get_by_label("Use dark theme").click();
    w.step();
    assert!(w.state().as_ref().unwrap().is_busy(), "the job must still be running");
    w.state_mut().as_mut().unwrap().close();
    drop(w);
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Use light theme");
}

#[test]
fn keys_scroll_the_data_table() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.run();
    w.get_by_label("Load sample data").click();
    wait(&mut w);
    w.get_by_label("Data table").scroll_to_me();
    w.run();
    w.get_by_label("Data table").click();
    w.run();
    let sees = |w: &Window, day: &str| w.query_all_by_label_contains(day).count() > 0;
    assert!(sees(&w, "Dec 31, 2024"));
    w.key_press(Key::End);
    w.run();
    assert!(sees(&w, "Jan 1, 2024") && !sees(&w, "Dec 31, 2024"));
    w.key_press(Key::PageUp);
    w.run();
    assert!(!sees(&w, "Jan 1, 2024"));
    w.key_press(Key::Home);
    w.run();
    assert!(sees(&w, "Dec 31, 2024"));
    w.key_press(Key::PageDown);
    w.run();
    assert!(!sees(&w, "Dec 31, 2024"));
    shot(&mut w, "8-table-keys.png");
}

/// The smallest size the window allows.
#[test]
fn amounts_show_in_the_smallest_window() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    w.set_size(vec2(800.0, 480.0));
    w.run();
    w.get_by_label("Load sample data").click();
    wait(&mut w);
    w.get_by_label("Data table").scroll_to_me();
    w.run();
    w.get_by_label("Data table").click();
    w.run();
    let amount = w.get_by_label("Amount").rect();
    assert!(w.ctx.content_rect().x_range().contains(amount.right() + 16.0), "{amount:?}");
    shot(&mut w, "9-table-smallest.png");
}
