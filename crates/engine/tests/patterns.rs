//! Trends, patterns, spreads and comparisons, checked against figures worked
//! out by hand.

use chrono::{Days, NaiveDate};
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{Books, Cents, Filter, Kind, Part, Period, Record, Split, Spread, Summary, bins, change, rolling};

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, month, day).unwrap()
}

/// Files cover Jan 28 (a Sunday) to Feb 10, except Feb 6.
/// Ann (1): Jan 29 5.00, Jan 31 -2.00, Feb 1 0.00, Feb 9 -4.00.
/// Ben (2): Jan 31 1.00.
fn books() -> Books {
    let record = |id, day, person, cents| Record {
        id,
        person,
        day,
        site: "A".into(),
        attendant: format!("P{person}"),
        amount: Cents(cents),
        comment: String::new(),
        note: String::new(),
        file: String::new(),
        tab: String::new(),
        cell: String::new(),
    };
    let days = (0..14).map(|n| d(1, 28) + Days::new(n)).filter(|x| *x != d(2, 6)).collect();
    Books {
        records: vec![
            record(1, d(1, 29), 1, 500),
            record(2, d(1, 31), 1, -200),
            record(3, d(1, 31), 2, 100),
            record(4, d(2, 1), 1, 0),
            record(5, d(2, 9), 1, -400),
        ],
        covered: [("A".to_owned(), days)].into(),
        ..Books::default()
    }
}

#[test]
fn known_days() {
    let b = books();
    let known = |f: &Filter| b.view(&[f]).days.len();
    assert_eq!(known(&Filter::default()), 13);
    assert_eq!(known(&Filter::person(1)), 11, "Jan 29 to Feb 9, without Feb 6");
    assert_eq!(known(&Filter::person(2)), 1);
    let shorts = Filter { kind: Kind::Shorts, ..Filter::person(1) };
    assert_eq!(known(&shorts), 11, "days without a short are still known");
    assert_eq!(known(&Filter::days(d(2, 1), d(2, 7))), 6);
    assert_eq!(known(&Filter::site("nowhere")), 0);
}

#[test]
fn trends_skip_nothing() {
    let b = books();
    let v = b.view(&[&Filter::default()]);
    let weeks = b.trend(&v, Period::Week);
    let got: Vec<_> = weeks.iter().map(|p| (p.from, p.to, p.known, p.days(), p.sum.net().0, p.sum.gross().0)).collect();
    assert_eq!(got, [(d(1, 28), d(2, 3), 7, 7, 400, 800), (d(2, 4), d(2, 10), 6, 7, -400, 400)]);
    let months = b.trend(&v, Period::Month);
    assert_eq!(months.iter().map(|p| (p.known, p.days())).collect::<Vec<_>>(), [(4, 31), (9, 29)]);

    let days = b.trend(&v, Period::Day);
    assert_eq!(days.len(), 14, "Feb 6 is there, but not known");
    assert_eq!((days[9].from, days[9].known), (d(2, 6), 0));
    assert_eq!((days[4].known, days[4].sum), (1, Summary::default()), "a clean day is known");
    // The first seven days net 5.00 - 2.00 + 1.00 = 4.00, and 4.00 / 7 is 0.5714.
    let average = rolling(&days, |s| s.net().0);
    assert_eq!(average[..6], [None; 6]);
    assert!((average[6].unwrap() - 57.142857).abs() < 0.0001);
    // Feb 5 looks back to Jan 30: -2.00 + 1.00 = -1.00.
    assert!((average[8].unwrap() + 14.285714).abs() < 0.0001);
    assert_eq!(average[9..], [None; 5], "an unknown day leaves a gap for a week");
    assert!(b.trend(&b.view(&[&Filter::site("nowhere")]), Period::Day).is_empty());
}

#[test]
fn parts_of_the_week_and_month() {
    let b = books();
    let v = b.view(&[&Filter::default()]);
    let get = |how| b.split(&v, how).iter().map(|s| (s.days, s.sum.errors(), s.sum.net().0)).collect::<Vec<_>>();
    // Sundays Jan 28, Feb 4. Mondays Jan 29, Feb 5. Tuesday Jan 30 only.
    assert_eq!(
        get(Split::Weekdays),
        [(2, 0, 0), (2, 1, 500), (1, 0, 0), (2, 2, -100), (2, 0, 0), (2, 1, -400), (2, 0, 0)]
    );
    assert_eq!(get(Split::Thirds), [(9, 1, -400), (0, 0, 0), (4, 3, 400)]);
    // First: Feb 1. Last: Jan 31.
    assert_eq!(get(Split::Edges(1)), [(1, 0, 0), (11, 2, 100), (1, 2, -100)]);
    assert_eq!(get(Split::Edges(3)), [(3, 0, 0), (7, 1, -400), (3, 3, 400)]);
    for how in [Split::Weekdays, Split::Thirds, Split::Edges(1), Split::Edges(5)] {
        for s in b.split(&v, how) {
            assert_eq!(b.summary(&b.view(&[&s.filter])), s.sum, "the filter opens the same records");
        }
    }
}

#[test]
fn ends_of_short_and_long_months() {
    let y = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).unwrap();
    assert!(Part::Last(1).has(y(2024, 2, 29)) && !Part::Last(1).has(y(2024, 2, 28)));
    assert!(Part::Last(1).has(y(2023, 2, 28)) && Part::Last(3).has(y(2024, 4, 28)));
    assert!(!Part::Last(3).has(y(2024, 5, 28)));
    assert!(Part::Days(21, 31).has(y(2024, 1, 31)) && !Part::Days(21, 31).has(y(2024, 1, 20)));
    let (from, to) = Period::Week.around(y(2025, 1, 1));
    assert_eq!((from, to), (y(2024, 12, 29), y(2025, 1, 4)), "weeks run across new year");
    assert_eq!(Period::Week.around(from).0, from, "Sunday starts its own week");
    assert_eq!(Period::Week.around(to).1, to);
}

/// Sizes -8, 1, 2, 3, 4, 100. The quarter points are 1.25 and 3.75 steps in:
/// 1 + 0.25 = 1.25 and 3 + 0.75 = 3.75. The middle is 2.50. The box is 2.50
/// long, so its reach is 3.75: from -2.50 to 7.50.
#[test]
fn box_plot() {
    let s = Spread::of([400, 100, 0, -800, 200, 10_000, 300].map(Cents)).unwrap();
    assert_eq!((s.count, s.low_quarter, s.middle, s.high_quarter), (6, Cents(125), Cents(250), Cents(375)));
    assert_eq!((s.low, s.high), (Cents(100), Cents(400)));
    assert_eq!(s.outside, [Cents(-800), Cents(10_000)]);
    assert_eq!(Spread::of([Cents(0)]), None);
    let one = Spread::of([Cents(-7)]).unwrap();
    assert_eq!((one.low, one.middle, one.high, one.outside.len()), (Cents(-7), Cents(-7), Cents(-7), 0));
}

#[test]
fn histogram() {
    // The biggest size is 9.50, so bars are 1.00 wide.
    let amounts = [950, 100, 199, 200, -1, -99, 0].map(Cents);
    let b = bins(amounts);
    assert_eq!(b.len(), 20);
    let full = b.iter().filter(|b| b.count > 0).map(|b| (b.short, b.least.0, b.most.map(|m| m.0), b.count));
    assert_eq!(
        full.collect::<Vec<_>>(),
        [(true, 1, Some(99), 2), (false, 100, Some(199), 2), (false, 200, Some(299), 1), (false, 900, None, 1)]
    );
    // One huge amount among 200 small ones does not stretch the bars.
    let mut many: Vec<_> = (1..=200).map(|n| Cents(n * 5)).collect();
    many.push(Cents(1_000_000));
    let b = bins(many);
    assert!(b.iter().all(|b| !b.short), "no empty side");
    assert!(b.len() <= 11 && b.last().unwrap().most.is_none());
    assert_eq!(b.iter().map(|b| b.count).sum::<u64>(), 201);
    assert!(bins([Cents::ZERO]).is_empty());
}

#[test]
fn changes() {
    assert_eq!(change(200, 300), (100, Some(0.5)));
    assert_eq!(change(-200, -300), (-100, Some(0.5)), "more shorts is an increase");
    assert_eq!(change(-200, -100), (100, Some(-0.5)));
    assert_eq!(change(200, 0), (-200, Some(-1.0)));
    assert_eq!(change(0, 300), (300, None), "nothing can be a share of zero");
    assert_eq!(change(100, -100), (-200, None), "over to short has no sensible share");
}

/// However the made-up data is cut, the pieces add up to the whole.
#[test]
fn pieces_add_up() {
    let data = generate(Plan::SMALL, |_| true).unwrap();
    let mut b = Books::default();
    for (i, e) in data.entries.iter().enumerate() {
        b.records.push(Record {
            id: i as i64,
            person: 0,
            day: e.day,
            site: e.site.clone(),
            attendant: e.attendant.clone(),
            amount: e.amount,
            comment: String::new(),
            note: String::new(),
            file: String::new(),
            tab: String::new(),
            cell: String::new(),
        });
    }
    let v = b.view(&[]);
    let whole = b.summary(&v);
    let add = |parts: Vec<Summary>| parts.into_iter().fold(Summary::default(), |mut a, s| (a.merge(s), a).1);
    for p in [Period::Day, Period::Week, Period::Month, Period::Year] {
        assert_eq!(add(b.trend(&v, p).iter().map(|p| p.sum).collect()), whole);
    }
    for how in [Split::Weekdays, Split::Thirds, Split::Edges(3)] {
        assert_eq!(add(b.split(&v, how).iter().map(|s| s.sum).collect()), whole);
    }
    let bars = bins(b.records.iter().map(|r| r.amount));
    assert_eq!(bars.iter().map(|b| b.count).sum::<u64>(), whole.errors());
    for bar in bars {
        assert_eq!(b.view(&[&bar.filter()]).records.len() as u64, bar.count, "{bar:?}");
    }
}
