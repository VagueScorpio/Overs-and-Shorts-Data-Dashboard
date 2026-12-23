//! Pivots and flags, checked against figures worked out by hand.

use chrono::NaiveDate;
use osd_engine::synthetic::{Plan, generate};
use osd_engine::{Books, Cents, Field, Filter, Group, Kind, Measure, Reason, Record, Rules, Summary, Value};
use std::collections::BTreeSet;

fn d(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn books(rows: &[(&str, i64, NaiveDate, i64)]) -> Books {
    let records = rows.iter().enumerate().map(|(i, (site, person, day, cents))| Record {
        id: i as i64,
        person: *person,
        day: *day,
        site: (*site).into(),
        attendant: format!("P{person}"),
        amount: Cents(*cents),
        comment: String::new(),
        note: String::new(),
        file: String::new(),
        tab: String::new(),
        cell: String::new(),
    });
    Books { records: records.collect(), ..Books::default() }
}

#[test]
fn a_small_pivot() {
    // Jan 7 2024 and Jan 5 2025 are Sundays.
    let b = books(&[
        ("B", 1, d(2024, 1, 7), 500),
        ("B", 1, d(2025, 1, 5), -200),
        ("A", 2, d(2024, 1, 21), -300),
        ("A", 2, d(2024, 2, 5), 0),
    ]);
    let v = b.view(&[]);
    let p = b.pivot(&v, Field::Site, Some(Field::Year));
    let names: Vec<_> = p.rows.iter().map(|l| l.group.clone()).collect();
    assert_eq!(names, [Group::Site("A".into()), Group::Site("B".into())]);
    assert_eq!(p.cols.iter().map(|l| l.sum.net().0).collect::<Vec<_>>(), [200, -200]);
    assert_eq!(p.cell(0, 0).unwrap().net(), Cents(-300));
    assert_eq!(p.cell(0, 1), None, "no records is not zero");
    assert_eq!(p.cell(1, 1).unwrap().net(), Cents(-200));
    assert_eq!(p.whole.gross(), Cents(1000));

    let rows = |f| b.pivot(&v, f, None).rows.into_iter().map(|l| (l.group, l.sum.errors())).collect::<Vec<_>>();
    assert_eq!(rows(Field::MonthOfYear), [(Group::MonthOfYear(1), 3), (Group::MonthOfYear(2), 0)]);
    assert_eq!(rows(Field::Weekday), [(Group::Weekday(0), 3), (Group::Weekday(1), 0)]);
    assert_eq!(rows(Field::Third), [(Group::Third(0), 2), (Group::Third(2), 1)]);
    assert_eq!(rows(Field::Kind), [(Group::Over, 1), (Group::Short, 2), (Group::Clean, 0)]);
    assert_eq!(rows(Field::Week).len(), 4);
}

#[test]
fn measures() {
    let whole = Summary::of([500, -200, -300].map(Cents));
    let s = Summary::of([500, -200].map(Cents));
    let of = |m: Measure| m.of(&s, &whole);
    assert_eq!(of(Measure::Errors), Value::Count(2));
    assert_eq!(of(Measure::Net), Value::Money(Some(Cents(300))));
    assert_eq!(of(Measure::AverageSize), Value::Money(Some(Cents(350))));
    assert_eq!(of(Measure::ShareOfGross), Value::Share(Some(0.7)));
    assert_eq!(Measure::AverageOver.of(&Summary::of([Cents(-5)]), &whole), Value::Money(None));
    assert_eq!(Measure::ShortDays.sample(&s), 1);
}

const FIELDS: [Field; 10] = [
    Field::Site,
    Field::Attendant,
    Field::Year,
    Field::Month,
    Field::Week,
    Field::Day,
    Field::MonthOfYear,
    Field::Weekday,
    Field::Third,
    Field::Kind,
];

/// Every pair of fields: the cells add up to the rows, columns and whole, and
/// a cell's filters open exactly the records it counts.
#[test]
fn pivots_add_up() {
    let data = generate(Plan::SMALL, |_| true).unwrap();
    let mut b = Books::default();
    for (i, e) in data.entries.iter().enumerate().take(400) {
        b.records.extend(books(&[(&e.site, e.attendant.len() as i64, e.day, e.amount.0)]).records);
        b.records[i].attendant = e.attendant.clone();
    }
    let v = b.view(&[]);
    for rows in FIELDS {
        for cols in FIELDS.into_iter().filter(|c| *c != rows) {
            let p = b.pivot(&v, rows, Some(cols));
            let mut whole = Summary::default();
            for (r, row) in p.rows.iter().enumerate() {
                let mut across = Summary::default();
                for (c, col) in p.cols.iter().enumerate() {
                    let Some(cell) = p.cell(r, c) else { continue };
                    across.merge(*cell);
                    if (r + c) % 7 == 0 {
                        let opened = b.view(&[&row.group.filter(), &col.group.filter()]);
                        assert_eq!(b.summary(&opened), *cell, "{rows:?} by {cols:?}");
                    }
                }
                assert_eq!(across, row.sum, "{rows:?} by {cols:?}");
                whole.merge(across);
            }
            assert_eq!(whole, p.whole);
        }
    }
}

/// Turns off everything but what the test is about.
fn only(days: bool, months: bool, weekdays: bool) -> Rules {
    Rules { days, months, weekdays, ..Rules::default() }
}

#[test]
fn unusual_days() {
    // Seven of 1.00 and one of 9.00: the average is 2.00, and the standard
    // deviation is the root of (7 x 1 + 49) / 7 = 8, or 2.83. 9.00 is 7.00
    // away, past twice that. A 0.00 is not an error, so it does not count.
    let mut rows: Vec<_> = (1..=7).map(|n| ("A", 1, d(2024, 1, n), 100)).collect();
    rows.push(("A", 1, d(2024, 1, 8), 900));
    rows.push(("A", 1, d(2024, 1, 9), 0));
    let b = books(&rows);
    let flags = b.flags(&only(true, false, false));
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].reason, Reason::Day { amount: Cents(900), average: Cents(200), errors: 8 });
    assert_eq!(flags[0].records, [7]);
    assert_eq!(b.view(&[&flags[0].filter]).records, [7]);
    // 7.00 is 2.47 deviations away.
    let at = |tenths| b.flags(&Rules { day_tenths: tenths, ..only(true, false, false) }).len();
    assert_eq!((at(24), at(25)), (1, 0));
    assert!(books(&rows[1..]).flags(&only(true, false, false)).is_empty(), "seven errors are too few");
    let same: Vec<_> = (1..=9).map(|n| ("A", 1, d(2024, 1, n), -110)).collect();
    assert!(books(&same).flags(&Rules::default()).is_empty(), "nothing stands out when all are equal");
}

#[test]
fn unusual_months() {
    // Errors by month: 1, 0, 1, 0, 4. The average is 1.2 and the deviation is
    // the root of (0.04 + 1.44 + 0.04 + 1.44 + 7.84) / 4 = 2.7, or 1.64. The
    // limit is 1.2 + 2.46 = 3.66, so 4 is over it.
    let mut rows = vec![("A", 1, d(2024, 1, 3), 100), ("A", 1, d(2024, 3, 3), 100)];
    rows.extend((1..=4).map(|n| ("A", 1, d(2024, 5, n), 100)));
    let mut b = books(&rows);
    b.covered.insert("A".into(), [d(2024, 2, 1), d(2024, 4, 1), d(2024, 9, 1)].into());
    let flags = b.flags(&only(false, true, false));
    assert_eq!(flags.len(), 1);
    assert_eq!((flags[0].from, flags[0].to), (d(2024, 5, 1), d(2024, 5, 31)));
    let Reason::Month { errors: Some((4, average)), gross: Some((Cents(400), Cents(120))), months: 5 } =
        flags[0].reason
    else {
        panic!("{:?}", flags[0].reason)
    };
    assert!((average - 1.2).abs() < 1e-9);
    assert_eq!(b.view(&[&flags[0].filter]).records, flags[0].records);
    // Without files for February and April, only three months are known.
    b.covered = [("A".to_owned(), BTreeSet::new())].into();
    assert!(b.flags(&only(false, true, false)).is_empty(), "three months are too few");
}

#[test]
fn busy_weekdays() {
    // 2 of 5 errors on a Sunday is exactly 40%.
    let days = [7, 14, 8, 9, 10].map(|n| ("A", 1, d(2024, 1, n), -100));
    let b = books(&days);
    let flags = b.flags(&only(false, false, true));
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].reason, Reason::Weekday { weekday: 0, on_it: 2, errors: 5 });
    assert_eq!((flags[0].from, flags[0].to), (d(2024, 1, 7), d(2024, 1, 14)));
    assert_eq!(b.view(&[&flags[0].filter]).records, flags[0].records);
    assert!(b.flags(&Rules { weekday_percent: 41, ..only(false, false, true) }).is_empty());
    assert!(books(&days[..4]).flags(&only(false, false, true)).is_empty(), "four errors are too few");
    assert!(b.flags(&only(false, false, false)).is_empty());
}

#[test]
fn a_month_of_the_year() {
    let b = books(&[("A", 1, d(2023, 3, 1), 1), ("A", 1, d(2024, 3, 9), 0), ("A", 1, d(2024, 4, 1), 1)]);
    let march = Filter { month: Some(3), ..Filter::default() };
    assert_eq!(b.view(&[&march]).records, [0, 1]);
    assert!(march.hides_days() && !march.splits_days());
    assert_eq!(b.view(&[&march, &Filter::kind(Kind::Errors)]).records, [0]);
}
