//! Drives scanned pages, from attaching a file to a figure that counts. The
//! pages are made up, and Windows itself reads them.

mod common;
mod driver;

use driver::*;
use eframe::egui::accesskit::Toggled;
use eframe::egui::{Modifiers, PointerButton, Pos2, Role, Theme, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::Plan;
use osd_engine::{Cents, Extras};
use osd_storage::{DocumentRow, FILE_NAME, PageState, Store};
use over_short_dashboard::scan::synthetic::{Page, make_pdf, make_tiff, spoil};
use over_short_dashboard::scan::{Language, Pages, Picture};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

fn store(dir: &Path) -> Store {
    Store::open(&dir.join(FILE_NAME), None).unwrap()
}

fn extras(dir: &Path) -> Extras {
    store(dir).extras().unwrap()
}

fn docs(dir: &Path) -> Vec<DocumentRow> {
    store(dir).documents().unwrap()
}

/// Until no job is running and no picture is being worked on.
fn wait(w: &mut Window) {
    let start = Instant::now();
    loop {
        w.step();
        if !w.state().as_ref().unwrap().is_busy() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "the work never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    w.run();
}

fn click(w: &mut Window, label: &str) {
    w.get_by_label(label).scroll_to_me();
    w.step();
    w.step();
    w.get_by_label(label).click();
    w.step();
    wait(w);
}

/// Replaces what a box says.
fn rewrite(w: &mut Window, label: &str, text: &str) {
    w.get_by_label(label).scroll_to_me();
    w.run();
    w.get_by_label(label).focus();
    w.run();
    w.key_press_modifiers(Modifiers::COMMAND, eframe::egui::Key::A);
    w.run();
    w.get_by_label(label).type_text(text);
    w.run();
}

const ROWS: [[&str; 3]; 4] = [
    ["Date", "Transactions", "Sales"],
    ["3/14/2024", "412", "1,250.75"],
    ["3/15/2024", "98", "310.00"],
    ["3/16/2024", "1,204", "8,841.20"],
];

/// A made-up page of counts, as a scanner would see it.
static COUNTS: LazyLock<Picture> = LazyLock::new(|| {
    let mut words = vec![(72.0, 80.0, 18.0, "Daily counts for the demo site")];
    for (r, row) in ROWS.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            words.push(([72.0, 220.0, 380.0][c], 130.0 + r as f32 * 26.0, 14.0, *text));
        }
    }
    let p = Pages::open("a.pdf", &make_pdf(&[Page::Text(&words)])).unwrap().page(0).unwrap();
    spoil(&p.sized(1275, 1650), 0.2, 8)
});

fn attach(w: &mut Window, files: &[(&str, Vec<u8>)]) {
    let from = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for (name, bytes) in files {
        std::fs::write(from.path().join(name), bytes).unwrap();
        paths.push(from.path().join(name));
    }
    open_page(w, "Documents");
    let ctx = w.ctx.clone();
    w.state_mut().as_mut().unwrap().attach_files(paths, None, &ctx);
    wait(w);
}

/// Draws a box on the page. The corners are fractions of the page.
fn draw(w: &mut Window, page: u32, from: (f32, f32), to: (f32, f32)) {
    let rect = w.get_by_label(&format!("Picture of page {page}")).rect();
    let at = |p: (f32, f32)| -> Pos2 { rect.min + vec2(p.0 * rect.width(), p.1 * rect.height()) };
    let press = |pos, pressed| eframe::egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    w.event(eframe::egui::Event::PointerMoved(at(from)));
    w.event(press(at(from), true));
    w.step();
    let middle = (f32::midpoint(from.0, to.0), f32::midpoint(from.1, to.1));
    for p in [middle, to] {
        w.event(eframe::egui::Event::PointerMoved(at(p)));
        w.step();
    }
    w.event(press(at(to), false));
    w.step();
    wait(w);
}

fn pick_site(w: &mut Window, now: &str, site: &str) {
    menu(w, now);
    w.get_by_role_and_label(Role::RadioButton, site).click();
    w.run();
    close_menu(w);
}

#[test]
fn a_scan_is_read_checked_and_found() {
    let (dir, mut w, _) = open_plan(Plan::SMALL, [1300.0, 900.0], 1.0, Theme::Light);
    let memo = [(72.0, 100.0, 14.0, "This page has text of its own")];
    let pdf = make_pdf(&[Page::Text(&memo), Page::Scan(&COUNTS.turned(1)), Page::Scan(&COUNTS)]);
    attach(&mut w, &[("counts.pdf", pdf)]);
    assert!(sees(&w, "2 pages have no text, like a scan."), "it finds the pages and offers to read them");
    assert!(sees(&w, "Scanned pages: 2 not read yet."));
    press(&mut w, "Dismiss");
    assert_eq!(docs(dir.path())[0].pages.iter().map(|p| p.number).collect::<Vec<_>>(), [2, 3]);
    shot(&mut w, "100-waiting.png");

    click(&mut w, "Read the pages");
    assert!(sees(&w, "Read 2 pages. Compare each one"));
    assert!(sees(&w, "Scanned pages: 2 read but not checked."));
    let pages = docs(dir.path())[0].pages.clone();
    assert!(pages.iter().all(|p| p.text.contains("3/16/2024 1,204 8,841.20")), "{pages:?}");
    assert!(extras(dir.path()).volumes.is_empty(), "nothing that was read counts by itself");
    press(&mut w, "Dismiss");

    type_into(&mut w, "Search names and text", "demo site");
    assert!(sees(&w, "Page 2, not checked: "), "a search says that the page is not checked");
    click(&mut w, "Check the pages…");
    assert!(sees(&w, "Page 2 of 3") && sees(&w, "Read, and not checked yet"));
    assert!(sees(&w, "Handwriting and poor scans may read badly."));
    shot(&mut w, "101-page.png");
    type_into(&mut w, "Correct the text here", " corrected");
    assert!(sees(&w, "Changed, and not saved as checked yet"));
    // Going to another page keeps the change, still not checked.
    click(&mut w, "Next page ►");
    let row = docs(dir.path())[0].pages[0].clone();
    assert!(row.text.contains("corrected") && row.state == PageState::Read);
    click(&mut w, "◄ Page before");
    click(&mut w, "I checked this text. Save it");
    assert_eq!(docs(dir.path())[0].pages[0].state, PageState::Checked);
    assert!(sees(&w, "Checked"));
    click(&mut w, "◄ Page before");
    assert!(sees(&w, "This page already has text of its own"));
    click(&mut w, "◄ Back to documents");
    assert!(sees(&w, "Scanned pages: 1 read but not checked, 1 checked."));
    press(&mut w, "Show the text");
    assert!(sees(&w, "[Page 3, not checked]"));
}

#[test]
fn a_table_on_a_scan_counts_once_it_is_confirmed() {
    let (dir, mut w, b) = open_plan(Plan::SMALL, [1300.0, 900.0], 1.0, Theme::Light);
    attach(&mut w, &[("counts.tif", make_tiff(&[&COUNTS]))]);
    press(&mut w, "Dismiss");
    click(&mut w, "Open the pages…");
    assert!(sees(&w, "Page 1 of 1") && sees(&w, "Not read yet"));
    press(&mut w, "Take a table");
    draw(&mut w, 1, (0.05, 0.13), (0.95, 0.30));
    assert!(!w.get_by_label("Remove the box").accesskit_node().is_disabled());
    click(&mut w, "2. Read the table");
    let cell = |w: &Window, name: &str| w.get_by_label(&format!("Cell {name}")).accesskit_node().value().unwrap();
    for (r, row) in ROWS.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            assert_eq!(cell(&w, &format!("{}{}", ["A", "B", "C"][c], r + 1)), *text);
        }
    }
    // Correcting a cell takes the tick away again.
    let next = "4. Say what each column holds…";
    let ready = |w: &Window| !w.get_by_label(next).accesskit_node().is_disabled();
    assert!(!ready(&w), "it has to be compared first");
    press(&mut w, "I compared every cell with the page");
    assert!(ready(&w));
    rewrite(&mut w, "Cell B3", "99");
    assert!(!ready(&w));
    shot(&mut w, "102-table.png");
    let tick = "I compared every cell with the page";
    press(&mut w, tick);
    assert_eq!(w.get_by_label(tick).accesskit_node().toggled(), Some(Toggled::True));
    assert!(extras(dir.path()).volumes.is_empty());

    click(&mut w, next);
    assert!(sees(&w, "Read figures from a table") && sees(&w, "◄ Back to the page"));
    // Two headings are exactly the names of choices, so they are filled in.
    assert!(sees(&w, "A: Date") && sees(&w, "B: Transactions"));
    menu(&mut w, "C: not used");
    w.get_by_role_and_label(Role::RadioButton, "Dollar volume").click();
    w.run();
    close_menu(&mut w);
    let site = b.records[0].site.clone();
    pick_site(&mut w, "The whole table is for: choose one", &site);
    click(&mut w, "Check the table");
    assert!(sees(&w, "6 new, 0 changed, 0 the same"));
    assert!(extras(dir.path()).volumes.is_empty(), "still nothing");
    click(&mut w, "Save 6 figures");
    let all = extras(dir.path()).volumes;
    let v = all.iter().find(|v| v.day.to_string() == "2024-03-15").unwrap();
    let (n, d) = (v.transactions.as_ref().unwrap(), v.dollars.as_ref().unwrap());
    assert_eq!((n.amount, Cents(d.amount).to_string().as_str(), v.site.as_str()), (99, "310.00", site.as_str()));
    assert_eq!((n.origin.place.as_str(), n.origin.loaded), ("Page 1 › B3", true));
    assert!(n.origin.region.contains("\"page\":1") && n.origin.region != d.origin.region);

    // From the figure back to its place on the page.
    press(&mut w, "Dismiss");
    open_page(&mut w, "Transactions");
    w.get_by_role_and_label(Role::Link, "Fri Mar 15, 2024").click();
    w.run();
    let link = "counts.tif › Page 1 › B3";
    w.get_by_role_and_label(Role::Link, link).scroll_to_me();
    w.run();
    w.get_by_role_and_label(Role::Link, link).click();
    w.step();
    wait(&mut w);
    assert!(
        sees(&w, "Page 1 of 1") && !w.get_by_label("Remove the box").accesskit_node().is_disabled(),
        "the cell is boxed on the page"
    );
    shot(&mut w, "103-back-to-the-page.png");
    press(&mut w, "Text of the page");
    click(&mut w, "Read only the box");
    let text = w.get_by_label("Correct the text here").accesskit_node().value().unwrap();
    assert_eq!(text, "98", "the box is around the right figure, as it was on the page");
}

#[test]
fn one_figure_from_a_box() {
    let (dir, mut w, b) = open_plan(Plan::SMALL, [1300.0, 900.0], 1.0, Theme::Dark);
    attach(&mut w, &[("counts.tif", make_tiff(&[&COUNTS]))]);
    press(&mut w, "Dismiss");
    click(&mut w, "Open the pages…");
    press(&mut w, "Take one figure");
    assert!(w.get_by_label("2. Read the box").accesskit_node().is_disabled(), "it needs a box");
    draw(&mut w, 1, (0.33, 0.243), (0.50, 0.275));
    click(&mut w, "2. Read the box");
    assert!(sees(&w, "1,204"));
    let site = b.records[0].site.clone();
    pick_site(&mut w, "Where: no site", &site);
    press(&mut w, "One day");
    type_into(&mut w, "Day", "3/16/2024");
    w.get_all_by_label("Use what was read").next().unwrap().click();
    w.run();
    assert!(extras(dir.path()).volumes.is_empty());
    shot(&mut w, "104-one-figure.png");
    click(&mut w, "Save these figures");
    let v = extras(dir.path()).volumes[0].clone();
    let n = v.transactions.unwrap();
    assert_eq!((n.amount, v.day.to_string().as_str(), n.origin.place.as_str()), (1204, "2024-03-16", "Page 1"));
    assert!(n.origin.region.contains("area") && !n.origin.loaded);
}

#[test]
fn the_tools_change_the_view_and_not_the_file() {
    let (dir, mut w, _) = open_plan(Plan::SMALL, [1300.0, 900.0], 1.0, Theme::Light);
    let file = make_tiff(&[&COUNTS.turned(2).tilted(3.0)]);
    attach(&mut w, &[("upside down.tif", file.clone())]);
    press(&mut w, "Dismiss");
    click(&mut w, "Open the pages…");
    let shape = |w: &Window| {
        let r = w.get_by_label("Picture of page 1").rect();
        r.width() / r.height()
    };
    let before = shape(&w);
    click(&mut w, "Turn right");
    assert!((shape(&w) - 1.0 / before).abs() < 0.02);
    click(&mut w, "Turn left");
    click(&mut w, "Straighten");
    draw(&mut w, 1, (0.0, 0.0), (1.0, 0.5));
    click(&mut w, "Crop to the box");
    assert!(shape(&w) > before * 1.5, "only the box is left");
    shot(&mut w, "105-straight-and-cropped.png");
    click(&mut w, "Read the page");
    let text = w.get_by_label("Correct the text here").accesskit_node().value().unwrap();
    assert!(text.contains("3/16/2024 1,204 8,841.20"), "{text}");
    click(&mut w, "Zoom in");
    click(&mut w, "◄ Back to documents");
    let page = docs(dir.path())[0].pages[0].clone();
    assert!(page.recipe.contains("\"turns\":2") && page.recipe.contains("crop"), "{}", page.recipe);
    click(&mut w, "Check the pages…");
    assert!(shape(&w) > before * 1.5, "the page opens the way it was left");
    click(&mut w, "Undo these");
    assert!((shape(&w) - before).abs() < 0.02);
    let s = store(dir.path());
    assert_eq!(s.document_bytes(docs(dir.path())[0].id).unwrap(), file, "the file itself never changes");
}

#[test]
fn a_batch_of_files_is_read_together() {
    let (dir, mut w, _) = open();
    let blank = Picture::white(600, 800);
    attach(
        &mut w,
        &[
            ("one.tif", make_tiff(&[&COUNTS, &blank])),
            ("two.pdf", make_pdf(&[Page::Scan(&COUNTS)])),
            ("broken.jpg", b"\xff\xd8\xff nothing".to_vec()),
        ],
    );
    assert!(sees(&w, "Attached 3 files.") && sees(&w, "3 pages have no text"));
    assert!(sees(&w, "Windows could not open this picture. It may be damaged."));
    assert!(sees(&w, "2 files have pages the PC has not read yet."));
    press(&mut w, "Dismiss");
    click(&mut w, "Read them all");
    assert!(sees(&w, "Read 3 pages.") && sees(&w, "Nothing could be read on 1 page."));
    assert!(!sees(&w, "has not read yet"));
    let read = docs(dir.path()).iter().flat_map(|d| d.pages.clone()).filter(|p| p.text.contains("Daily")).count();
    assert_eq!(read, 2);
}

#[test]
fn no_reading_language_is_explained() {
    let (dir, mut w, _) = open();
    let d = w.state_mut().take().unwrap().with_languages(Vec::new());
    *w.state_mut() = Some(d);
    attach(&mut w, &[("counts.tif", make_tiff(&[&COUNTS]))]);
    press(&mut w, "Dismiss");
    click(&mut w, "Read the pages");
    assert!(sees(&w, "Windows has no language for reading pages on this PC."));
    click(&mut w, "Open the pages…");
    assert!(sees(&w, "1. Open Windows Settings") && sees(&w, "Add a language"));
    assert!(w.get_by_label("Read the page").accesskit_node().is_disabled());
    shot(&mut w, "106-no-language.png");
    // The text can still be typed in by hand.
    type_into(&mut w, "Correct the text here", "Typed by hand");
    click(&mut w, "I checked this text. Save it");
    assert_eq!(docs(dir.path())[0].pages[0].text, "Typed by hand");
    let d = w.state_mut().take().unwrap().with_languages(vec![
        Language { tag: "en-US".into(), name: "English".into() },
        Language { tag: "xx".into(), name: "Made up".into() },
    ]);
    *w.state_mut() = Some(d);
    click(&mut w, "Look again");
    assert!(!sees(&w, "1. Open Windows Settings"));
    menu(&mut w, "Language: English");
    press(&mut w, "Made up");
    close_menu(&mut w);
    wait(&mut w);
    assert_eq!(store(dir.path()).setting("scan_language").unwrap().as_deref(), Some("xx"));
    click(&mut w, "Read the page");
    assert!(sees(&w, "Windows could not read this page."), "a problem is said, and nothing breaks");
}

#[test]
fn the_page_fits_small_and_scaled_windows() {
    for (size, scale, theme, name) in
        [([1200.0, 760.0], 1.5, Theme::Dark, "dark-150"), ([800.0, 600.0], 1.0, Theme::Light, "small")]
    {
        let (_dir, mut w, _) = open_plan(Plan::SMALL, size, scale, theme);
        attach(&mut w, &[("a long file name for the monthly report.tif", make_tiff(&[&COUNTS, &COUNTS]))]);
        press(&mut w, "Dismiss");
        click(&mut w, "Open the pages…");
        let r = w.get_by_label("Picture of page 1").rect();
        assert!(r.width() > 120.0 && r.height() > 150.0, "{name}: the page is {r:?}");
        shot(&mut w, &format!("107-{name}-text.png"));
        press(&mut w, "Take a table");
        click(&mut w, "2. Read the table");
        shot(&mut w, &format!("107-{name}-table.png"));
    }
}

#[test]
fn a_faint_page_is_cleared_and_said_to_be_faint() {
    let (dir, mut w, _) = open_plan(Plan::SMALL, [1300.0, 900.0], 1.0, Theme::Light);
    let warning = "This page is faint, so figures may be missed.";
    attach(&mut w, &[("faint.tif", make_tiff(&[&spoil(&COUNTS, 0.8, 8)]))]);
    press(&mut w, "Dismiss");
    click(&mut w, "Open the pages…");
    assert!(sees(&w, warning));
    shot(&mut w, "108-faint.png");
    click(&mut w, "Read the page");
    let text = w.get_by_label("Correct the text here").accesskit_node().value().unwrap();
    assert!(text.contains("3/16/2024 1,204 8,841.20"), "{text}");
    assert!(!sees(&w, warning), "the contrast was raised");
    // Closing the app keeps what was read, still marked as not checked.
    w.state_mut().as_mut().unwrap().close();
    let page = docs(dir.path())[0].pages[0].clone();
    assert_eq!((page.state, page.text), (PageState::Read, text));
}
