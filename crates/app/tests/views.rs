//! Drives the filter bar, the attendant and site views, and the data table.
//! Set OSD_SHOTS to a folder to save pictures of each screen.

mod common;

use eframe::egui::{Key, Role, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::Plan;
use osd_engine::{Books, Field, Filter, Group, Kind, Period, Reason, Rules, Summary};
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
    w.get_by_role_and_label(Role::Button, name).scroll_to_me();
    w.run();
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
    let word = if n == 1 { "record" } else { "records" };
    let n = osd_engine::Cents(n as i64 * 100).to_string();
    format!("{} {word}. Net {}, gross {}.", n.trim_end_matches(".00"), s.net(), s.gross())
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
    open_page(&mut w, "Data table");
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

/// Focuses a chart, presses these keys, and returns what it then says.
fn read_chart(w: &mut Window, name: &str, keys: &[Key]) -> String {
    let start = format!("{name}: ");
    w.get_by_label_contains(&start).focus();
    w.run();
    for key in keys {
        w.key_press(*key);
        w.run();
    }
    w.get_by_label_contains(&start).accesskit_node().label().unwrap()
}

fn click_at(w: &mut Window, at: eframe::egui::Pos2) {
    // Real mice move, press and let go in separate frames.
    w.hover_at(at);
    w.run();
    for pressed in [true, false] {
        w.event(eframe::egui::Event::PointerButton {
            pos: at,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        w.run();
    }
}

/// How the charts describe some records.
fn described(s: &Summary) -> String {
    let n = s.errors();
    format!("{n} {}, net {}, gross {}", if n == 1 { "error" } else { "errors" }, s.net(), s.gross())
}

fn errors_in(b: &Books, f: Filter) -> String {
    totals(b, &[&Filter { kind: Kind::Errors, ..f }])
}

#[test]
fn trends_open_their_records() {
    let (_dir, mut w, b) = open();
    open_page(&mut w, "Trends");
    let months = b.trend(&b.view(&[]), Period::Month);
    let name = "Overs and shorts by month";
    let last = months.last().unwrap();
    let said = read_chart(&mut w, name, &[Key::ArrowLeft]);
    assert!(said.contains(&described(&last.sum)), "{said}");
    let said = read_chart(&mut w, name, &[Key::ArrowLeft]);
    let before = &months[months.len() - 2];
    assert!(said.contains(&before.from.format("%B %Y").to_string()), "{said}");
    shot(&mut w, "40-trends-month.png");
    w.key_press(Key::Enter);
    w.run();
    assert!(sees(&w, &errors_in(&b, Filter::days(before.from, before.to))));
    press(&mut w, "◄ Back to Trends");

    // The mouse opens the same thing. Months share the width evenly.
    let rect = w.get_by_label_contains("by month: ").rect();
    let x = rect.min.x + rect.width() * (2.5 / months.len() as f32);
    click_at(&mut w, eframe::egui::pos2(x, rect.center().y));
    assert!(sees(&w, &errors_in(&b, Filter::days(months[2].from, months[2].to))));
    press(&mut w, "◄ Back to Trends");

    for (step, picture) in
        [("Day", "41-trends-day.png"), ("Week", "42-trends-week.png"), ("Year", "43-trends-year.png")]
    {
        press(&mut w, step);
        shot(&mut w, picture);
    }
    // The table under the chart has a heading of the same name.
    w.get_all_by_label("Day").next().unwrap().click();
    w.run();
    w.get_all_by_label("Gross").next().unwrap().click();
    w.run();
    shot(&mut w, "44-trends-day-gross.png");
    let days = b.trend(&b.view(&[]), Period::Day);
    let average = osd_engine::rolling(&days, |s| s.gross().0);
    let end = average.iter().rposition(Option::is_some).unwrap();
    let keys = vec![Key::ArrowLeft; days.len() - end];
    let said = read_chart(&mut w, "Gross by day", &keys);
    let want = osd_engine::Cents(average[end].unwrap().round() as i64);
    assert!(said.contains(&format!("7-day average gross: {want}")), "{said}");
}

#[test]
fn the_calendar_opens_a_day() {
    let (_dir, mut w, b) = open();
    open_page(&mut w, "Calendar");
    let year = b.trend(&b.view(&[]), Period::Year)[0].from;
    let name = format!("Calendar {}", year.format("%Y"));
    // The first arrow key goes to the last day of the year.
    let said = read_chart(&mut w, &name, &[Key::ArrowUp, Key::ArrowLeft, Key::ArrowUp]);
    assert!(said.contains("December 23"), "{said}");
    let day = chrono::NaiveDate::from_ymd_opt(chrono::Datelike::year(&year), 12, 23);
    let f = Filter::days(day.unwrap(), day.unwrap());
    assert!(said.contains(&described(&b.summary(&b.view(&[&f])))), "{said}");
    shot(&mut w, "45-calendar.png");
    w.key_press(Key::Enter);
    w.run();
    assert!(sees(&w, &errors_in(&b, f)));
    press(&mut w, "◄ Back to Calendar");
    press(&mut w, "Gross");
    shot(&mut w, "46-calendar-gross.png");
}

#[test]
fn patterns_and_distribution() {
    let (_dir, mut w, b) = open();
    let v = b.view(&[]);
    open_page(&mut w, "Patterns");
    shot(&mut w, "47-patterns.png");
    let slices = b.split(&v, osd_engine::Split::Weekdays);
    press(&mut w, "Tuesday");
    assert!(sees(&w, &errors_in(&b, slices[2].filter.clone())));
    press(&mut w, "◄ Back to Patterns");
    let said = read_chart(&mut w, "Part of the month", &[Key::ArrowLeft]);
    let end = &b.split(&v, osd_engine::Split::Thirds)[2];
    assert!(said.contains("Day 21 to the end") && said.contains(&described(&end.sum)), "{said}");
    w.get_by_label("5").scroll_to_me();
    w.run();
    press(&mut w, "5");
    shot(&mut w, "48-patterns-ends.png");
    // The Tab key brings things below the window into view.
    assert!(w.get_by_label("Last 5 days").rect().max.y > 760.0);
    w.get_by_label("Last 5 days").focus();
    w.run();
    assert!(w.get_by_label("Last 5 days").rect().max.y < 760.0);
    press(&mut w, "Last 5 days");
    assert!(sees(&w, &errors_in(&b, b.split(&v, osd_engine::Split::Edges(5))[2].filter.clone())));

    open_page(&mut w, "Distribution");
    shot(&mut w, "49-distribution.png");
    let bars = osd_engine::bins(b.records.iter().map(|r| r.amount));
    let said = read_chart(&mut w, "Errors by size", &[Key::ArrowLeft]);
    let last = bars.last().unwrap();
    assert!(said.contains(&format!("{} or more", last.least)), "{said}");
    w.key_press(Key::Enter);
    w.run();
    assert!(sees(&w, &format!("{} record", last.count)));
    press(&mut w, "◄ Back to Distribution");
    press(&mut w, "attendant");
    w.get_by_label_contains("Spread of errors: ").scroll_to_me();
    w.run();
    shot(&mut w, "50-boxes.png");
    let said = read_chart(&mut w, "Spread of errors", &[Key::ArrowDown]);
    assert!(said.contains("Half fall between"), "{said}");
}

#[test]
fn compare_attendants_sites_and_periods() {
    let (_dir, mut w, b) = open();
    open_page(&mut w, "Compare");
    assert!(sees(&w, "Choose two or more to compare."));
    menu(&mut w, "Choose attendants");
    let people = b.people(&b.view(&[]), &b.view(&[]));
    for p in &people[..2] {
        press(&mut w, &p.name);
    }
    close_menu(&mut w);
    let (by, _) = osd_engine::change(people[0].sum.shorts.0, people[1].sum.shorts.0);
    assert!(sees(&w, &osd_engine::Cents(by).to_string()));
    shot(&mut w, "51-compare-attendants.png");
    press(&mut w, &format!("Show records: {}, Total shorts", people[1].name));
    let f = Filter { kind: Kind::Shorts, ..Filter::person(people[1].person) };
    assert!(sees(&w, &totals(&b, &[&f])));
    press(&mut w, "◄ Back to Compare");
    assert!(sees(&w, "Total shorts"), "the picks are kept");

    press(&mut w, "By site");
    menu(&mut w, "Choose sites");
    press(&mut w, "Bluff Demo");
    press(&mut w, "Alder Demo");
    close_menu(&mut w);
    assert!(sees(&w, "% of receipts"));
    shot(&mut w, "52-compare-sites.png");
    let columns = |w: &Window| {
        w.get_by_label("Show records: Bluff Demo, Errors").rect().min.x
            < w.get_by_label("Show records: Alder Demo, Errors").rect().min.x
    };
    assert!(columns(&w), "in the order picked");
    menu(&mut w, "Baseline");
    w.get_by_role_and_label(Role::RadioButton, "Alder Demo").click();
    w.run();
    close_menu(&mut w);
    assert!(!columns(&w));

    press(&mut w, "By period");
    menu(&mut w, "Quick picks");
    press(&mut w, "Newest year and the year before");
    // The small sample holds a single year.
    assert!(sees(&w, "No comparison data available for "));
    shot(&mut w, "53-compare-no-data.png");
    menu(&mut w, "Quick picks");
    press(&mut w, "Newest month and the month before");
    assert!(!sees(&w, "No comparison data available"));
    shot(&mut w, "54-compare-months.png");
}

#[test]
fn charts_follow_the_filter_and_say_when_data_is_thin() {
    let (_dir, mut w, b) = open();
    let (first, _) = b.people(&b.view(&[]), &b.view(&[])).first().map(|p| (p.person, p.name.clone())).unwrap();
    let day = b.records.iter().find(|r| r.person == first).unwrap().day;
    menu(&mut w, "Any date");
    type_into(&mut w, "From", &day.format("%-m/%-d/%Y").to_string());
    type_into(&mut w, "To", &day.format("%-m/%-d/%Y").to_string());
    close_menu(&mut w);
    menu(&mut w, "All sites");
    press(&mut w, "Alder Demo");
    close_menu(&mut w);
    for page in ["Patterns", "Distribution"] {
        open_page(&mut w, page);
        assert!(sees(&w, "Not enough data"), "{page}");
    }
    open_page(&mut w, "Trends");
    press(&mut w, "Day");
    assert!(sees(&w, "Not enough data."));
    press(&mut w, "Clear filters");
    assert!(!sees(&w, "Not enough data."));
}

/// Every chart page, on its own and inside an attendant, in windows that are
/// small, scaled and dark.
#[test]
fn charts_fit_small_and_scaled_windows() {
    for (size, scale, theme, name) in
        [([1200.0, 760.0], 1.5, Theme::Dark, "dark-150"), ([800.0, 600.0], 1.0, Theme::Light, "small")]
    {
        let (_dir, mut w, _) = open_plan(Plan::SMALL, size, scale, theme);
        for page in ["Trends", "Calendar", "Patterns", "Distribution"] {
            open_page(&mut w, page);
            shot(&mut w, &format!("60-{name}-{}.png", page.to_lowercase()));
        }
        open_page(&mut w, "Compare");
        press(&mut w, "By site");
        menu(&mut w, "Choose sites");
        press(&mut w, "Alder Demo");
        press(&mut w, "Bluff Demo");
        close_menu(&mut w);
        shot(&mut w, &format!("60-{name}-compare.png"));
        open_page(&mut w, "Attendants");
        w.get_all_by_role(Role::Link).next().unwrap().click();
        w.run();
        for tab in ["Trends", "Calendar", "Patterns", "Distribution"] {
            // The sidebar comes first, then the tab.
            w.get_all_by_label(tab).last().unwrap().click();
            w.run();
            assert!(sees(&w, "◄ All attendants"));
            shot(&mut w, &format!("61-{name}-attendant-{}.png", tab.to_lowercase()));
        }
    }
}

#[test]
fn full_size_charts_draw_in_under_a_second() {
    let (_dir, mut w, _) = open_plan(Plan::FULL, [1200.0, 760.0], 1.0, Theme::Light);
    let time = |w: &mut Window, what: &str, act: &dyn Fn(&mut Window)| {
        let start = Instant::now();
        act(w);
        let took = start.elapsed();
        println!("{what}: {took:?}");
        assert!(took < Duration::from_secs(1), "{what} took {took:?}");
    };
    for page in ["Trends", "Calendar", "Patterns", "Distribution"] {
        time(&mut w, page, &|w| open_page(w, page));
        shot(&mut w, &format!("70-full-{}.png", page.to_lowercase()));
    }
    open_page(&mut w, "Trends");
    time(&mut w, "Day", &|w| press(w, "Day"));
    shot(&mut w, "71-full-trends-day.png");
    menu(&mut w, "All records");
    time(&mut w, "Shorts only", &|w| press(w, "Shorts only"));
}

#[test]
fn every_page_keeps_its_own_place() {
    let (_dir, mut w, _) = open();
    open_page(&mut w, "Patterns");
    let top = w.get_by_label("Sunday").rect().min.y;
    w.get_by_label("Last day").focus();
    w.run();
    assert!(w.get_by_label("Sunday").rect().min.y < top - 100.0);
    open_page(&mut w, "Distribution");
    assert!(w.get_by_label_contains("Figures of 0.00 are left out.").rect().min.y > 90.0, "starts at the top");
    open_page(&mut w, "Patterns");
    assert!(w.get_by_label("Sunday").rect().min.y < top - 100.0, "stays where it was");
}

/// Every filter on top of the others, and only errors.
fn errors_through(b: &Books, filters: &[&Filter]) -> String {
    totals(b, &[filters, &[&Filter::kind(Kind::Errors)]].concat())
}

#[test]
fn the_pivot_builder_opens_what_it_counts() {
    let (_dir, mut w, b) = open();
    let v = b.view(&[]);
    open_page(&mut w, "Pivot builder");
    shot(&mut w, "80-pivot.png");
    menu(&mut w, "Rows: Attendant");
    press(&mut w, "Site");
    close_menu(&mut w);
    menu(&mut w, "Columns: Year");
    press(&mut w, "Weekday");
    close_menu(&mut w);
    let p = b.pivot(&v, Field::Site, Some(Field::Weekday));
    let bluff = p.rows.iter().position(|l| l.group == Group::Site("Bluff Demo".into())).unwrap();
    let cell = p.cell(bluff, 2).unwrap();
    press(&mut w, &format!("Bluff Demo, Tuesday: Errors {}", cell.errors()));
    let tuesdays = Group::Weekday(2).filter();
    assert!(sees(&w, &errors_through(&b, &[&Filter::site("Bluff Demo"), &tuesdays])));
    assert!(sees(&w, "Bluff Demo, Tuesday, errors"));
    press(&mut w, "◄ Back to the pivot builder");
    // The totals open too.
    press(&mut w, &format!("Tuesday: Errors {}", p.cols[2].sum.errors()));
    assert!(sees(&w, &errors_through(&b, &[&tuesdays])));
    press(&mut w, "◄ Back to the pivot builder");

    menu(&mut w, "Measure: Errors");
    press(&mut w, "Largest short");
    close_menu(&mut w);
    let short = cell.largest_short.unwrap();
    press(&mut w, &format!("Bluff Demo, Tuesday: Largest short {short}"));
    let size = Some(short.abs());
    let exactly = Filter { least: size, most: size, ..Filter::kind(Kind::Shorts) };
    assert!(sees(&w, &totals(&b, &[&Filter::site("Bluff Demo"), &tuesdays, &exactly])));
    press(&mut w, "◄ Back to the pivot builder");

    // Picking what the columns show swaps the two.
    menu(&mut w, "Rows: Site");
    w.get_by_role_and_label(Role::RadioButton, "Weekday").click();
    w.run();
    close_menu(&mut w);
    assert!(sees(&w, "Columns: Site ▼"));
    menu(&mut w, "Measure: Largest short");
    press(&mut w, "Net");
    close_menu(&mut w);
    press(&mut w, "Shaded table");
    shot(&mut w, "81-pivot-shaded.png");
    press(&mut w, "Bars");
    shot(&mut w, "82-pivot-bars.png");
    let said = read_chart(&mut w, "Bluff Demo: net", &[Key::ArrowLeft, Key::ArrowLeft]);
    let friday = p.cell(bluff, 5).unwrap();
    assert!(said.contains("Friday") && said.contains(&described(friday)), "{said}");
    w.key_press(Key::Enter);
    w.run();
    assert!(sees(&w, &errors_through(&b, &[&Filter::site("Bluff Demo"), &Group::Weekday(5).filter()])));
    press(&mut w, "◄ Back to the pivot builder");
    press(&mut w, "Lines");
    menu(&mut w, "Rows: Weekday");
    w.get_by_role_and_label(Role::RadioButton, "Week").click();
    w.run();
    close_menu(&mut w);
    shot(&mut w, "83-pivot-lines.png");
}

#[test]
fn pivot_tables_sort_and_say_when_data_is_thin() {
    let (_dir, mut w, b) = open();
    let p = b.pivot(&b.view(&[]), Field::Attendant, Some(Field::Year));
    open_page(&mut w, "Pivot builder");
    let name = |i: usize| b.records.iter().find(|r| Filter::has(&p.rows[i].group.filter(), r)).unwrap();
    let place = |w: &Window, i: usize| {
        let label = format!("{}: Errors {}", name(i).attendant, p.rows[i].sum.errors());
        w.get_by_label(&label).rect().min.y
    };
    let most = (0..p.rows.len()).max_by_key(|i| p.rows[*i].sum.errors()).unwrap();
    let least = (0..p.rows.len()).min_by_key(|i| p.rows[*i].sum.errors()).unwrap();
    press(&mut w, "Sort by Total");
    assert!(place(&w, most) < place(&w, least));
    press(&mut w, "Sort by Total");
    assert!(place(&w, most) > place(&w, least));

    menu(&mut w, "Measure: Errors");
    press(&mut w, "Average size");
    close_menu(&mut w);
    menu(&mut w, "Columns: Year");
    w.get_by_role_and_label(Role::RadioButton, "Day").click();
    w.run();
    close_menu(&mut w);
    // One day cannot hold five errors for one person, so no cell is a number.
    let first = &p.rows[0].group;
    assert!(matches!(first, Group::Person(..)));
    assert_eq!(w.query_all_by_label_contains(", 20").count(), 0);
    shot(&mut w, "84-pivot-thin.png");
}

#[test]
fn flags_open_their_records_and_follow_their_rules() {
    let (dir, mut w, b) = open();
    let all = b.flags(&Rules::default());
    assert!(!all.is_empty());
    assert!(sees(&w, &format!("See all {} flags", all.len())), "Home shows them");
    shot(&mut w, "85-home-flags.png");
    press(&mut w, &format!("See all {} flags", all.len()));
    assert!(sees(&w, &format!("All flags ({})", all.len())));
    shot(&mut w, "86-flags.png");
    let days = all.iter().filter(|f| matches!(f.reason, Reason::Day { .. })).collect::<Vec<_>>();
    press(&mut w, &format!("Unusual days ({})", days.len()));
    w.get_all_by_role(Role::Link).next().unwrap().click();
    w.run();
    assert!(sees(&w, &totals(&b, &[&days[0].filter])));
    press(&mut w, "◄ Back to Flags");

    // The filter picks which flags show, and changes nothing about them.
    menu(&mut w, "All sites");
    w.get_by_role_and_label(Role::CheckBox, "Bluff Demo").click();
    w.run();
    close_menu(&mut w);
    let at_bluff = all.iter().filter(|f| f.records.iter().any(|i| b.records[*i].site == "Bluff Demo")).count();
    assert!(at_bluff < all.len());
    assert!(sees(&w, &format!("All flags ({at_bluff})")));
    press(&mut w, "Clear filters");

    menu(&mut w, "Rules");
    shot(&mut w, "87-flag-rules.png");
    press(&mut w, "Unusual months, by errors or gross");
    close_menu(&mut w);
    let fewer = b.flags(&Rules { months: false, ..Rules::default() }).len();
    assert!(sees(&w, &format!("All flags ({fewer})")));

    // An attendant has their own.
    let person = days[0].person;
    let name = &b.records.iter().find(|r| r.person == person).unwrap().attendant;
    open_page(&mut w, "Attendants");
    press(&mut w, name);
    let own = b.flags(&Rules { months: false, ..Rules::default() });
    let own = own.iter().filter(|f| f.person == person).count();
    press(&mut w, &format!("Flags ({own})"));
    shot(&mut w, "88-attendant-flags.png");
    w.run();
    drop(w);

    // The rules are kept for next time.
    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    assert!(sees(&w, &format!("See all {fewer} flags")));
    open_page(&mut w, "Flags");
    menu(&mut w, "Rules");
    press(&mut w, "Use the standard rules");
    close_menu(&mut w);
    assert!(sees(&w, &format!("All flags ({})", all.len())));
}

fn save_as(w: &mut Window, name: &str) {
    menu(w, "Saved views");
    type_into(w, "Name", name);
    let replace = sees(w, "is already saved.");
    press(w, if replace { "Replace it with what is on screen" } else { "Save what is on screen" });
}

#[test]
fn saved_views_come_back_as_they_were() {
    let (dir, mut w, b) = open();
    let shorts = Filter { kind: Kind::Shorts, ..Filter::site("Bluff Demo") };
    menu(&mut w, "All sites");
    press(&mut w, "Bluff Demo");
    close_menu(&mut w);
    menu(&mut w, "All records");
    press(&mut w, "Shorts only");
    close_menu(&mut w);
    open_page(&mut w, "Trends");
    w.get_all_by_label("Gross").next().unwrap().click();
    w.run();
    save_as(&mut w, "Bluff shorts");
    press(&mut w, "Clear filters");

    // Records opened from an attendant, by way of a pivot.
    open_page(&mut w, "Pivot builder");
    let p = b.pivot(&b.view(&[]), Field::Attendant, Some(Field::Year));
    let person = p.rows[0].group.filter();
    let name = b.records.iter().find(|r| person.has(r)).unwrap().attendant.clone();
    let year = &p.cols[0].group;
    let Group::Span(from, _) = year else { panic!() };
    press(&mut w, &format!("{name}, {}: Errors {}", from.format("%Y"), p.cell(0, 0).unwrap().errors()));
    save_as(&mut w, "One year");
    w.run();
    drop(w);

    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    menu(&mut w, "Saved views");
    shot(&mut w, "89-saved-views.png");
    press(&mut w, "Bluff shorts");
    assert!(sees(&w, "Gross by month: "), "the page and measure");
    assert!(sees(&w, "Bluff Demo ▼") && sees(&w, "Shorts only ▼"), "the filters");
    menu(&mut w, "Saved views");
    press(&mut w, "One year");
    assert!(sees(&w, "All sites ▼"));
    assert!(sees(&w, &errors_through(&b, &[&person, &year.filter()])));
    press(&mut w, "◄ Back to the pivot builder");

    // Compare them. The first filter here is the bar's own.
    open_page(&mut w, "Compare");
    press(&mut w, "By saved view");
    menu(&mut w, "Choose saved views");
    for name in ["Bluff shorts", "One year"] {
        w.get_by_role_and_label(Role::CheckBox, name).click();
        w.run();
    }
    close_menu(&mut w);
    shot(&mut w, "90-compare-saved.png");
    press(&mut w, "Show records: Bluff shorts, Total shorts");
    assert!(sees(&w, &totals(&b, &[&shorts])));
    press(&mut w, "◄ Back to Compare");

    // The same name replaces, and deleting asks first.
    save_as(&mut w, "bluff SHORTS");
    menu(&mut w, "Saved views");
    assert!(w.query_by_label("Bluff shorts").is_none() && sees(&w, "bluff SHORTS"));
    press(&mut w, "Delete bluff SHORTS");
    press(&mut w, "Keep it");
    press(&mut w, "Delete bluff SHORTS");
    press(&mut w, "Yes, delete it");
    assert!(!sees(&w, "bluff SHORTS") && sees(&w, "One year"));
}

/// A view must never quietly turn into everyone because its people are gone.
#[test]
fn saved_views_survive_a_change_of_data() {
    let (dir, mut w, b) = open();
    let two: Vec<_> = b.people(&b.view(&[]), &b.view(&[])).into_iter().take(2).collect();
    menu(&mut w, "All attendants");
    for p in &two {
        press(&mut w, &p.name);
    }
    close_menu(&mut w);
    save_as(&mut w, "Two people");
    w.run();
    drop(w);

    // Take the data out, and put back a version without the first of them. The
    // rows in the database get new numbers.
    let mut data = osd_engine::synthetic::generate(Plan::SMALL, |_| true).unwrap();
    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    let batch = store.batches(BatchKind::Sample).unwrap()[0];
    store.roll_back(batch).unwrap();
    data.entries.reverse();
    data.entries.retain(|e| e.attendant != two[0].name);
    data.comments.clear();
    let batch = store.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
    let now = store.books().unwrap();
    drop(store);
    let id = now.records.iter().find(|r| r.attendant == two[1].name).unwrap().person;

    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    menu(&mut w, "Saved views");
    press(&mut w, "Two people");
    assert!(sees(&w, "1 of the attendants or sites this view was saved with"));
    open_page(&mut w, "Data table");
    assert!(sees(&w, &totals(&now, &[&Filter::person(id)])));
    drop(w);

    let mut store = Store::open(&dir.path().join(FILE_NAME), None).unwrap();
    store.roll_back(batch).unwrap();
    data.entries.retain(|e| e.attendant != two[1].name);
    store.add(Import::new(BatchKind::Sample, &data), |_| true).unwrap();
    store.save_view("Broken", "{\"page\":\"Later\"}").unwrap();
    drop(store);
    let mut w = window(dir.path(), [1200.0, 760.0], 1.0, Theme::Light);
    menu(&mut w, "Saved views");
    for name in ["Two people", "Broken"] {
        assert!(w.get_by_label(name).accesskit_node().is_disabled(), "{name} cannot be opened");
    }
}

#[test]
fn new_pages_fit_small_and_scaled_windows() {
    for (size, scale, theme, name) in
        [([1200.0, 760.0], 1.5, Theme::Dark, "dark-150"), ([800.0, 600.0], 1.0, Theme::Light, "small")]
    {
        let (_dir, mut w, _) = open_plan(Plan::SMALL, size, scale, theme);
        shot(&mut w, &format!("91-{name}-home.png"));
        open_page(&mut w, "Flags");
        shot(&mut w, &format!("91-{name}-flags.png"));
        open_page(&mut w, "Pivot builder");
        press(&mut w, "Shaded table");
        shot(&mut w, &format!("91-{name}-pivot.png"));
        // The Tab key reaches cells that are out of sight.
        {
            let cells: Vec<_> = w
                .get_all_by_role(Role::Button)
                .filter(|n| n.accesskit_node().label().is_some_and(|l| l.contains(": Errors ")))
                .collect();
            cells[cells.len() - 1].focus();
        }
        w.run();
        press(&mut w, "Bars");
        shot(&mut w, &format!("91-{name}-pivot-bars.png"));
    }
}

#[test]
fn full_size_pivots_and_flags_are_quick() {
    let (_dir, mut w, _) = open_plan(Plan::FULL, [1200.0, 760.0], 1.0, Theme::Light);
    let time = |w: &mut Window, what: &str, act: &dyn Fn(&mut Window)| {
        let start = Instant::now();
        act(w);
        let took = start.elapsed();
        println!("{what}: {took:?}");
        assert!(took < Duration::from_secs(1), "{what} took {took:?}");
    };
    shot(&mut w, "92-full-home.png");
    time(&mut w, "Flags", &|w| open_page(w, "Flags"));
    shot(&mut w, "92-full-flags.png");
    menu(&mut w, "Rules");
    time(&mut w, "New rules", &|w| press(w, "Many errors on one weekday"));
    close_menu(&mut w);
    time(&mut w, "Pivot", &|w| open_page(w, "Pivot builder"));
    shot(&mut w, "92-full-pivot.png");
    press(&mut w, "Shaded table");
    menu(&mut w, "Rows: Attendant");
    time(&mut w, "By day", &|w| {
        w.get_by_role_and_label(Role::RadioButton, "Day").click();
        w.run();
    });
    close_menu(&mut w);
    menu(&mut w, "Columns: Year");
    time(&mut w, "Day by attendant", &|w| press(w, "Attendant"));
    close_menu(&mut w);
    shot(&mut w, "92-full-pivot-day.png");
    time(&mut w, "Lines", &|w| press(w, "Lines"));
    shot(&mut w, "92-full-pivot-lines.png");
}

/// No page may hide behind the buttons under the list.
#[test]
fn the_sidebar_reaches_every_page_in_a_short_window() {
    let (_dir, mut w, _) = open_plan(Plan::SMALL, [1200.0, 760.0], 1.5, Theme::Light);
    w.get_by_role_and_label(Role::Button, "Names").focus();
    w.run();
    let names = w.get_by_role_and_label(Role::Button, "Names").rect();
    let theme = w.get_by_label("Use dark theme").rect();
    assert!(names.max.y <= theme.min.y, "{names:?} {theme:?}");
    shot(&mut w, "93-sidebar.png");
    open_page(&mut w, "Names");
    assert!(!sees(&w, "All sites ▼"));
}
