//! Drives the filter bar, the attendant and site views, and the data table.
//! Set OSD_SHOTS to a folder to save pictures of each screen.

mod common;

use eframe::egui::{Key, Role, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::Plan;
use osd_engine::{Books, Filter, Kind, Period, Summary};
use osd_storage::{BatchKind, FILE_NAME, Import, Store};
use over_short_dashboard::Dashboard;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

type Window = Harness<'static, Option<Dashboard>>;

/// A window onto made-up data, and the same data to check it against.
fn open_plan(plan: Plan, size: [f32; 2], scale: f32, theme: Theme) -> (TempDir, Window, Books) {
    let dir = tempdir().unwrap();
    let data = osd_engine::synthetic::generate(plan, |_| true).unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    store.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
    let books = store.books().unwrap();
    drop(store);
    let w = window(dir.path(), size, scale, theme);
    (dir, w, books)
}

fn window(dir: &Path, size: [f32; 2], scale: f32, theme: Theme) -> Window {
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

fn open() -> (TempDir, Window, Books) {
    open_plan(Plan::SMALL, [1200.0, 760.0], 1.0, Theme::Light)
}

fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("OSD_SHOTS") {
        w.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

fn press(w: &mut Window, label: &str) {
    w.get_by_label(label).click();
    w.run();
}

/// Uses the sidebar. The page's heading can have the same name.
fn open_page(w: &mut Window, name: &str) {
    w.get_by_role_and_label(Role::Button, name).click();
    w.run();
}

/// Opens a filter's menu, whose button ends in an arrow.
fn menu(w: &mut Window, label: &str) {
    press(w, &format!("{label} ▼"));
}

fn close_menu(w: &mut Window) {
    w.key_press(Key::Escape);
    w.run();
}

fn sees(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).count() > 0
}

fn type_into(w: &mut Window, label: &str, text: &str) {
    let field = w.get_all_by_label(label).find(|n| n.accesskit_node().is_text_input()).unwrap();
    field.focus();
    field.type_text(text);
    w.run();
}

/// What the data table says about its rows.
fn told(s: &Summary, n: usize) -> String {
    let n = osd_engine::Cents(n as i64 * 100).to_string();
    format!("{} records. Net {}, gross {}.", n.trim_end_matches(".00"), s.net(), s.gross())
}

fn totals(b: &Books, filters: &[&Filter]) -> String {
    let v = b.view(filters);
    told(&b.summary(&v), v.records.len())
}

#[test]
fn filters_apply_to_every_view() {
    let (_dir, mut w, b) = open();
    menu(&mut w, "All sites");
    press(&mut w, "Bluff Demo");
    shot(&mut w, "20-site-menu.png");
    close_menu(&mut w);
    menu(&mut w, "All records");
    press(&mut w, "Shorts only");
    close_menu(&mut w);
    let f = Filter { kind: Kind::Shorts, ..Filter::site("Bluff Demo") };
    let sum = b.summary(&b.view(&[&f]));
    assert!(sees(&w, &sum.shorts.to_string()), "Home follows the filter");
    shot(&mut w, "21-home-filtered.png");

    press(&mut w, "Data table");
    assert!(sees(&w, &totals(&b, &[&f])));
    press(&mut w, "Attendants");
    assert_eq!(b.people(&b.view(&[&f]), &b.view(&[&f])).len(), 3);
    assert!(!sees(&w, "Alder Demo"));
    press(&mut w, "Sites");
    assert!(sees(&w, "Bluff Demo") && !sees(&w, "Alder Demo"));

    press(&mut w, "Clear filters");
    assert!(sees(&w, "Alder Demo"));
    press(&mut w, "Data table");
    assert!(sees(&w, &totals(&b, &[])));
}

#[test]
fn dates_amounts_weekdays_and_comments() {
    let (_dir, mut w, b) = open();
    press(&mut w, "Data table");
    menu(&mut w, "Any date");
    type_into(&mut w, "From", "3/1/2024");
    type_into(&mut w, "To", "3/32/2024");
    assert!(sees(&w, "Type a date such as"), "a bad date is explained");
    shot(&mut w, "22-dates.png");
    close_menu(&mut w);
    let mut f = Filter { from: chrono::NaiveDate::from_ymd_opt(2024, 3, 1), ..Filter::default() };
    assert!(sees(&w, "From Mar 1, 2024"));
    assert!(sees(&w, &totals(&b, &[&f])));

    menu(&mut w, "Any amount");
    type_into(&mut w, "At least", "4.00");
    close_menu(&mut w);
    f.least = Some(osd_engine::Cents(400));
    assert!(sees(&w, &totals(&b, &[&f])));

    menu(&mut w, "Any weekday");
    press(&mut w, "Monday");
    press(&mut w, "Friday");
    close_menu(&mut w);
    (f.weekdays[1], f.weekdays[5]) = (true, true);
    assert!(sees(&w, "Mon, Fri"));
    assert!(sees(&w, &totals(&b, &[&f])));

    press(&mut w, "Clear filters");
    menu(&mut w, "Comments: any");
    press(&mut w, "With a comment");
    close_menu(&mut w);
    let f = Filter { commented: Some(true), ..Filter::default() };
    assert!(!b.view(&[&f]).records.is_empty());
    assert!(sees(&w, &totals(&b, &[&f])));
}

#[test]
fn no_match_is_explained_and_can_be_cleared() {
    let (_dir, mut w, b) = open();
    menu(&mut w, "Any amount");
    type_into(&mut w, "At least", "99999");
    close_menu(&mut w);
    for page in ["Home", "Attendants", "Sites", "Data table"] {
        open_page(&mut w, page);
        assert!(sees(&w, "No records match these filters."), "{page}");
    }
    press(&mut w, "Clear all filters");
    assert!(sees(&w, &totals(&b, &[])));
}

#[test]
fn an_attendant_from_list_to_records_and_back() {
    let (_dir, mut w, b) = open();
    press(&mut w, "Attendants");
    shot(&mut w, "23-attendants.png");
    let all = b.view(&[]);
    let one = &b.people(&all, &all)[0];
    press(&mut w, &one.name);
    shot(&mut w, "24-attendant.png");
    let me = Filter::person(one.person);
    for text in [one.sum.net(), one.sum.average_short().unwrap(), one.sum.largest_over.unwrap()] {
        assert!(sees(&w, &text.to_string()), "{text}");
    }
    let streaks = b.streaks(&b.view(&[&me])).unwrap();
    assert!(sees(&w, &format!("{} days", streaks.clean.unwrap().days())));

    press(&mut w, "Show records: Total shorts");
    assert!(sees(&w, &format!("{}, total shorts", one.name)));
    assert!(sees(&w, &totals(&b, &[&me, &Filter::kind(Kind::Shorts)])));
    shot(&mut w, "25-behind-shorts.png");
    press(&mut w, "◄ Back to the attendant");
    w.get_by_label("Show records: Total shorts");

    press(&mut w, "Show records: Largest short");
    assert!(sees(&w, &format!("Net {}", one.sum.largest_short.unwrap())));
    press(&mut w, "◄ Back to the attendant");

    press(&mut w, "Months");
    shot(&mut w, "26-attendant-months.png");
    press(&mut w, "March 2024");
    let march = Period::Month.around(chrono::NaiveDate::from_ymd_opt(2024, 3, 9).unwrap());
    assert!(sees(&w, &totals(&b, &[&me, &Filter::days(march.0, march.1)])));
    press(&mut w, "◄ Back to the attendant");
    w.get_by_label("March 2024");

    let remarks = b.view(&[&me]).remarks;
    press(&mut w, &format!("Comments ({})", remarks.len()));
    assert!(sees(&w, &b.remarks[remarks[0]].text));
    shot(&mut w, "27-attendant-comments.png");
    press(&mut w, "◄ All attendants");
    assert!(sees(&w, "Click an attendant to see more."));
}

#[test]
fn a_site_and_its_receipts() {
    let (_dir, mut w, b) = open();
    press(&mut w, "Sites");
    shot(&mut w, "28-sites.png");
    press(&mut w, "Alder Demo");
    shot(&mut w, "29-site.png");
    let v = b.view(&[&Filter::site("Alder Demo")]);
    let t = b.takings(&v);
    w.get_by_label("Show records: Receipts").scroll_to_me();
    w.run();
    assert!(sees(&w, &t.total().to_string()) && sees(&w, &t.cash.to_string()));
    shot(&mut w, "30-site-receipts.png");
    press(&mut w, "Show records: Cash");
    assert!(sees(&w, &format!("{} site days", v.receipts.len())));
    assert!(sees(&w, "Y35-AD35"), "card figures show their cells");
    shot(&mut w, "31-receipt-rows.png");
    press(&mut w, "◄ Back to the site");
    press(&mut w, "Days");
    shot(&mut w, "32-site-days.png");
    press(&mut w, "Tue Dec 31, 2024");
    assert!(sees(&w, "Alder Demo, Tue Dec 31, 2024"));
}

#[test]
fn table_sorts_and_remembers_its_columns() {
    let (dir, mut w, b) = open();
    press(&mut w, "Data table");
    let biggest = b.records.iter().map(|r| r.amount).max().unwrap().to_string();
    let smallest = b.records.iter().map(|r| r.amount).min().unwrap().to_string();
    press(&mut w, "Amount");
    assert!(sees(&w, &biggest) && !sees(&w, &smallest), "biggest first");
    press(&mut w, "Amount");
    assert!(sees(&w, &smallest) && !sees(&w, &biggest));
    shot(&mut w, "33-sorted.png");

    menu(&mut w, "Columns");
    press(&mut w, "Show source");
    shot(&mut w, "34-columns.png");
    close_menu(&mut w);
    assert!(!sees(&w, "Synthetic 2024.xlsx"));
    drop(w);
    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    press(&mut w, "Data table");
    assert!(!sees(&w, "Synthetic 2024.xlsx"), "the choice is kept");
}

/// Too few errors for a ratio, and a filter that would fake a streak.
#[test]
fn thin_data_is_not_dressed_up() {
    let (_dir, mut w, b) = open();
    press(&mut w, "Attendants");
    let all = b.view(&[]);
    press(&mut w, &b.people(&all, &all)[0].name);
    menu(&mut w, "Any amount");
    type_into(&mut w, "At least", "20.00");
    close_menu(&mut w);
    assert!(sees(&w, "Not enough data"));
    assert!(sees(&w, "needs every day"));
    shot(&mut w, "35-thin.png");

    // Hiding every over must not read as "no overs for each short".
    press(&mut w, "Clear filters");
    assert!(!sees(&w, "needs overs and shorts"));
    menu(&mut w, "All records");
    press(&mut w, "Shorts only");
    close_menu(&mut w);
    assert!(sees(&w, "needs overs and shorts"));
}

/// Everything must stay on the screen when it is small or scaled up.
#[test]
fn views_fit_small_and_scaled_windows() {
    for (scale, size) in [(1.0, [800.0, 480.0]), (1.25, [1200.0, 760.0]), (1.5, [1200.0, 760.0])] {
        let (_dir, mut w, b) = open_plan(Plan::SMALL, size, scale, Theme::Dark);
        let screen = w.ctx.content_rect();
        let all = b.view(&[]);
        for (page, name) in [("Attendants", b.people(&all, &all)[0].name.clone()), ("Sites", "Alder Demo".into())] {
            open_page(&mut w, page);
            shot(&mut w, &format!("36-{page}-{scale}.png"));
            press(&mut w, &name);
            for card in ["Errors", "Net", "Total shorts"] {
                let r = w.get_by_label(&format!("Show records: {card}")).rect();
                assert!(r.left() >= 0.0 && r.right() <= screen.right(), "{card} at {scale}: {r:?}");
            }
            shot(&mut w, &format!("37-{page}-open-{scale}.png"));
        }
        press(&mut w, "Data table");
        shot(&mut w, &format!("38-table-{scale}.png"));
    }
}

/// The scroll bar must stay in the window even if the table is wider than it.
#[test]
fn the_scroll_bar_works_in_a_narrow_window() {
    let (_dir, mut w, _) = open_plan(Plan::SMALL, [800.0, 480.0], 1.0, Theme::Light);
    press(&mut w, "Data table");
    assert!(sees(&w, "Dec 31, 2024"));
    let x = w.ctx.content_rect().right() - 12.0;
    w.drag_at(eframe::egui::pos2(x, 250.0));
    w.run();
    w.hover_at(eframe::egui::pos2(x, 440.0));
    w.run();
    w.drop_at(eframe::egui::pos2(x, 440.0));
    w.run();
    shot(&mut w, "39-dragged.png");
    assert!(!sees(&w, "Dec 31, 2024"), "dragging the bar scrolls the table");
}

/// Five years for fifty attendants, the size the speed target is set for.
#[test]
fn full_size_data_filters_in_under_a_second() {
    let (_dir, mut w, b) = open_plan(Plan::FULL, [1200.0, 760.0], 1.0, Theme::Light);
    press(&mut w, "Data table");
    menu(&mut w, "All records");
    let start = Instant::now();
    w.get_by_label("Shorts only").click();
    w.run();
    let took = start.elapsed();
    println!("filtered and drawn in {took:?}");
    assert!(sees(&w, &totals(&b, &[&Filter::kind(Kind::Shorts)])));
    assert!(took < Duration::from_secs(1), "{took:?}");
}
