//! Drives the import wizard and the Imports and Names pages.
//! Set OSD_SHOTS to a folder to save pictures of each screen.

mod common;

use eframe::egui::accesskit::Role;
use eframe::egui::{self, PointerButton, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::Dataset;
use osd_engine::synthetic::{Plan, generate};
use osd_storage::{FILE_NAME, Store};
use over_short_dashboard::Dashboard;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::tempdir;

type Window = Harness<'static, Option<Dashboard>>;

fn open(dir: &Path, theme: Theme, scale: f32) -> Window {
    let dir = dir.to_owned();
    let mut builder =
        Harness::builder().with_size(vec2(1200.0, 760.0) / scale).with_pixels_per_point(scale).with_theme(theme);
    if std::env::var_os("OSD_SHOTS").is_some() {
        builder = builder.renderer(common::graphics());
    }
    let mut w = builder.build_ui_state(
        move |ui, state: &mut Option<Dashboard>| {
            state.get_or_insert_with(|| Dashboard::start(dir.clone(), ui.ctx()).with_sample_plan(Plan::SMALL)).show(ui);
        },
        None,
    );
    w.run();
    w
}

fn wait(w: &mut Window) {
    let start = Instant::now();
    w.step();
    w.step();
    while w.state().as_ref().unwrap().is_busy() {
        assert!(start.elapsed() < Duration::from_secs(60), "the job never finished");
        std::thread::sleep(Duration::from_millis(5));
        w.step();
    }
    w.run();
}

fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("OSD_SHOTS") {
        w.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

fn press(w: &mut Window, label: &str) {
    w.get_by_label(label).click();
    wait(w);
}

fn press_button(w: &mut Window, label: &str) {
    w.get_by_role_and_label(Role::Button, label).click();
    wait(w);
}

fn sees(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).next().is_some()
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn drop_files(w: &mut Window, paths: &[PathBuf]) {
    w.input_mut().dropped_files = paths.iter().map(|p| Arc::new(Dropped(p.clone())) as _).collect();
    w.step();
    w.input_mut().dropped_files.clear();
    wait(w);
}

/// Writes made-up workbooks to disk and says what they hold.
fn workbook(dir: &Path, seed: u64) -> (Vec<PathBuf>, Dataset) {
    let data = generate(Plan { seed, ..Plan::SMALL }, |_| true).unwrap();
    let paths = data.files.iter().map(|f| {
        let path = dir.join(format!("seed {seed} {}", f.name));
        std::fs::write(&path, &f.bytes).unwrap();
        path
    });
    (paths.collect(), data)
}

fn type_into(w: &mut Window, label: &str, nth: usize, text: &str) {
    let field = w.get_all_by_role_and_label(Role::TextInput, label).nth(nth).unwrap();
    field.focus();
    w.run();
    w.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    if text.is_empty() {
        w.key_press(egui::Key::Delete);
    } else {
        w.get_all_by_role_and_label(Role::TextInput, label).nth(nth).unwrap().type_text(text);
    }
    w.run();
}

fn value_of(w: &Window, label: &str) -> String {
    w.get_by_role_and_label(Role::TextInput, label).accesskit_node().value().unwrap_or_default()
}

fn name_sites(w: &mut Window) {
    type_into(w, "means", 0, "Alder Demo");
    type_into(w, "means", 1, "Bluff Demo");
}

#[test]
fn a_workbook_goes_in_changes_and_comes_out() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (paths, want) = workbook(files.path(), 7);
    let original = std::fs::read(&paths[0]).unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    drop_files(&mut w, &paths);
    assert!(sees(&w, "Give every site its text and its name"));
    shot(&mut w, "w1-layout.png");
    name_sites(&mut w);
    press(&mut w, "Check the files");
    assert!(sees(&w, "Every cell was clear and every total adds up"));
    shot(&mut w, "w2-check.png");
    press(&mut w, "See what will change");
    shot(&mut w, "w3-new.png");
    press_button(&mut w, "Import");
    assert!(sees(&w, "You can undo it on this page"));
    shot(&mut w, "w4-imports.png");
    let stored = |dir: &Path| Store::open(&dir.join(FILE_NAME), None).unwrap().entries().unwrap();
    let first = stored(dir.path());
    assert_eq!(first.len(), want.entries.len());
    assert_eq!(std::fs::read(&paths[0]).unwrap(), original, "the original file is not touched");

    // The same file again has nothing to add.
    drop_files(&mut w, &paths);
    name_sites(&mut w);
    press(&mut w, "Check the files");
    assert!(sees(&w, "was already imported on"));
    press(&mut w, "See what will change");
    assert!(sees(&w, "there is nothing to import"));
    press(&mut w, "Close");

    // A different version of the same months.
    let (paths, want) = workbook(files.path(), 8);
    drop_files(&mut w, &paths);
    name_sites(&mut w);
    press(&mut w, "Check the files");
    press(&mut w, "See what will change");
    assert!(sees(&w, "Figures that change"));
    shot(&mut w, "w5-changes.png");
    press(&mut w, "Replace and import");
    assert_eq!(stored(dir.path()).len(), want.entries.len());
    assert!(sees(&w, "A newer import covers"));
    w.get_all_by_label("Undo this import").next().unwrap().click();
    w.run();
    shot(&mut w, "w6-undo.png");
    press(&mut w, "Yes, undo it");
    assert_eq!(stored(dir.path()), first, "the first import is back exactly");
}

#[test]
fn clicking_and_dragging_on_the_sheet_picks_places() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (paths, _) = workbook(files.path(), 7);
    let mut w = open(dir.path(), Theme::Light, 1.0);
    drop_files(&mut w, &paths);
    // The preview is painted, so find it from the line of help above it.
    let corner = w.get_by_label_contains("Click the column for").rect().left_bottom() + vec2(0.0, 6.0);
    let cell = |col: f32, row: f32| corner + vec2(46.0 + 84.0 * col + 40.0, 21.0 + 21.0 * row + 10.0);
    let drag = |w: &mut Window, from: egui::Pos2, to: egui::Pos2| {
        w.event(egui::Event::PointerMoved(from));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        w.event(button(from, true));
        w.step();
        w.event(egui::Event::PointerMoved(to));
        w.step();
        w.event(button(to, false));
        w.run();
    };
    drag(&mut w, cell(2.0, 3.0), cell(2.0, 3.0));
    assert_eq!(value_of(&w, "Date column"), "C");
    w.get_by_role_and_label(Role::Button, "Attendant columns").click();
    w.run();
    drag(&mut w, cell(4.0, 3.0), cell(1.0, 3.0));
    assert_eq!(value_of(&w, "Attendant columns"), "B-E", "dragging backwards works too");
    w.get_by_role_and_label(Role::Button, "Daily rows").click();
    w.run();
    drag(&mut w, cell(0.0, 4.0), cell(0.0, 9.0));
    assert_eq!(value_of(&w, "Daily rows"), "5-10");
    // C is now both. The app says so rather than guessing.
    name_sites(&mut w);
    assert!(sees(&w, "Column C is set as both date and attendant"));
    shot(&mut w, "w7-picked.png");
    type_into(&mut w, "Date column", 0, "A1");
    assert!(sees(&w, "Date column: type columns"));
}

#[test]
fn profiles_are_saved_and_offered_again() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (paths, _) = workbook(files.path(), 7);
    let mut w = open(dir.path(), Theme::Light, 1.0);
    drop_files(&mut w, &paths);
    name_sites(&mut w);
    assert!(sees(&w, "To save this layout as a profile, give it a name of its own."));
    // Other pages say that an import is waiting.
    press(&mut w, "Trends");
    assert!(sees(&w, "An import is waiting."));
    shot(&mut w, "w8-waiting.png");
    press(&mut w, "Go back to it");
    assert!(!sees(&w, "An import is waiting."));
    type_into(&mut w, "Name", 0, "My sheets");
    assert!(!sees(&w, "give it a name of its own"));
    press(&mut w, "Save profile");
    assert!(sees(&w, "Saved the profile"));
    // Share it, change it, and bring the shared copy back.
    let shared = files.path().join("shared.json");
    w.state_mut().as_mut().unwrap().export_profile(&shared);
    type_into(&mut w, "Date column", 0, "C");
    w.state_mut().as_mut().unwrap().open_profile(&shared);
    w.run();
    assert_eq!(value_of(&w, "Date column"), "A");
    std::fs::write(&shared, "not a profile").unwrap();
    w.state_mut().as_mut().unwrap().open_profile(&shared);
    w.run();
    assert!(sees(&w, "profile"));
    assert_eq!(value_of(&w, "Date column"), "A", "a bad file changes nothing");
    press(&mut w, "Check the files");
    press(&mut w, "See what will change");
    press_button(&mut w, "Import");
    let (paths, _) = workbook(files.path(), 8);
    drop_files(&mut w, &paths);
    assert_eq!(value_of(&w, "Name"), "My sheets", "the last profile is ready to use");
    press(&mut w, "Check the files");
    assert!(sees(&w, "Found"));
}

#[test]
fn bad_files_are_explained() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (mut paths, _) = workbook(files.path(), 7);
    let bad = files.path().join("broken.xlsx");
    std::fs::write(&bad, &std::fs::read(&paths[0]).unwrap()[..5000]).unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    drop_files(&mut w, std::slice::from_ref(&bad));
    assert!(sees(&w, "broken.xlsx: This file is damaged"));
    assert!(sees(&w, "Nothing has been imported yet"));
    // One bad file does not stop the good ones.
    paths.push(bad);
    paths.push(files.path().join("gone.xlsx"));
    drop_files(&mut w, &paths);
    assert!(sees(&w, "broken.xlsx: This file is damaged") && sees(&w, "gone.xlsx: The file could not be opened"));
    assert!(sees(&w, "Check the files"));
}

#[test]
fn names_are_asked_about_joined_and_separated() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let text = |b: &str| format!("Date,Aster Testwell,{b}\n1/1/2025,1.50,\n1/2/2025,,-2.00\n1/3/2025,4.00,3.00\n");
    let one = files.path().join("one.csv");
    let two = files.path().join("two.csv");
    std::fs::write(&one, text("Birch Samplefield")).unwrap();
    std::fs::write(&two, text("Birch Samplefeild").replace("2025", "2024")).unwrap();
    let mut w = open(dir.path(), Theme::Light, 1.0);
    let set_up = |w: &mut Window, path: &PathBuf| {
        drop_files(w, std::slice::from_ref(path));
        w.get_by_role_and_label(Role::ComboBox, "Site").click();
        w.run();
        w.get_by_label("I type it for each import").click();
        w.run();
        type_into(w, "Site name", 0, "Cove Demo");
        for (label, text) in [
            ("Name rows", "1"),
            ("Attendant columns", "B-C"),
            ("Daily rows", "2-4"),
            ("Net total row", ""),
            ("Shorts total row", ""),
            ("Overs total row", ""),
            ("Cash column", ""),
            ("Card columns", ""),
        ] {
            type_into(w, label, 0, text);
        }
        press(w, "Check the files");
    };
    set_up(&mut w, &one);
    press(&mut w, "See what will change");
    press_button(&mut w, "Import");
    set_up(&mut w, &two);
    assert!(sees(&w, "1 question about names to answer first"));
    assert!(!sees(&w, "total for"), "a layout without total rows has no totals to check");
    shot(&mut w, "w8-question.png");
    w.get_by_label("Different people").click();
    w.run();
    press(&mut w, "See what will change");
    press_button(&mut w, "Import");

    w.get_by_label("Names").scroll_to_me();
    w.run();
    press(&mut w, "Names");
    assert!(sees(&w, "Birch Samplefeild"));
    w.get_all_by_label("Same person as…").nth(1).unwrap().click();
    w.run();
    shot(&mut w, "w9-people.png");
    // Aster and either Birch worked the same day, so that is refused.
    w.get_all_by_label("This one").next().unwrap().click();
    w.run();
    assert!(sees(&w, "cannot be the same person"));
    w.get_all_by_label("Same person as…").nth(1).unwrap().click();
    w.run();
    w.get_all_by_label("This one").nth(1).unwrap().click();
    w.run();
    assert!(sees(&w, "Same person as Birch Samplefield (Cove Demo)"));
    press(&mut w, "Separate");
    assert!(!sees(&w, "Same person as Birch"));
}

#[test]
fn problems_are_listed_and_sample_data_can_go() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (paths, _) = workbook(files.path(), 9);
    let mut w = open(dir.path(), Theme::Dark, 1.25);
    press(&mut w, "Load sample data");
    drop_files(&mut w, &paths);
    name_sites(&mut w);
    // A layout that is one row off, so the totals stop adding up.
    type_into(&mut w, "Daily rows", 0, "6-35");
    shot(&mut w, "w10-layout-dark.png");
    press(&mut w, "Check the files");
    assert!(sees(&w, "not in the daily rows, so they were not imported: 5."), "the cause comes first");
    w.get_by_label_contains("Worth a look (").click();
    w.run();
    assert!(sees(&w, "but the days add up to"));
    shot(&mut w, "w11-issues-dark.png");
    press(&mut w, "See what will change");
    assert!(sees(&w, "Remove the made-up sample data"));
    shot(&mut w, "w12-confirm-dark.png");
    press_button(&mut w, "Replace and import");
    let store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    assert_eq!(store.imports().unwrap().len(), 1, "only the real import is left");
    w.get_by_label("Show the checks").click();
    w.run();
    assert!(sees(&w, "not in the daily rows"), "the checks are kept with the import");
    shot(&mut w, "w13-kept-checks.png");
}

#[test]
fn the_wizard_fits_at_every_size() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    let (paths, _) = workbook(files.path(), 7);
    for (scale, size) in [(1.5, vec2(800.0, 506.0)), (1.0, vec2(800.0, 480.0))] {
        let mut w = open(dir.path(), Theme::Light, scale);
        w.set_size(size);
        w.run();
        drop_files(&mut w, &paths);
        let screen = w.ctx.content_rect();
        for label in ["Check the files", "Close", "Date column", "Preview"] {
            let r = w.get_all_by_label(label).next().unwrap().rect();
            assert!(screen.contains_rect(r), "{label} at {scale}: {r:?} outside {screen:?}");
        }
        shot(&mut w, &format!("w14-small-{scale}.png"));
        press(&mut w, "Close");
    }
}

#[test]
fn cancelling_or_dropping_midway_loses_nothing() {
    let (dir, files) = (tempdir().unwrap(), tempdir().unwrap());
    // Five years, so there is time to press Cancel.
    let data = generate(Plan::FULL, |_| true).unwrap();
    let paths: Vec<PathBuf> = data.files.iter().map(|f| files.path().join(&f.name)).collect();
    for (path, file) in paths.iter().zip(&data.files) {
        std::fs::write(path, &file.bytes).unwrap();
    }
    let mut w = open(dir.path(), Theme::Light, 1.0);
    drop_files(&mut w, &paths);
    for (i, site) in ["Alder Demo", "Bluff Demo", "Cove Demo", "Dell Demo"].into_iter().enumerate() {
        type_into(&mut w, "means", i, site);
    }
    // Files dropped on an open import do not throw away the work in it.
    drop_files(&mut w, &paths);
    assert!(sees(&w, "Finish or close this import first"));
    press(&mut w, "Check the files");
    press(&mut w, "See what will change");
    w.get_by_role_and_label(Role::Button, "Import").click();
    let start = Instant::now();
    while w.query_by_label("Cancel").is_none() {
        assert!(start.elapsed() < Duration::from_secs(10), "Cancel never showed");
        w.step();
    }
    w.get_by_label("Cancel").click();
    wait(&mut w);
    assert!(sees(&w, "Cancelled. Nothing was imported."));
    let store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    assert!(store.imports().unwrap().is_empty() && store.entries().unwrap().is_empty());
    // The wizard is still open, so it can go ahead after all.
    press_button(&mut w, "Import");
    assert_eq!(store.imports().unwrap().len(), 1);
    assert_eq!(store.entries().unwrap().len(), data.entries.len());
}
