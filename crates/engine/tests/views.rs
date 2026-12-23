//! Filters and views, checked against figures worked out by hand.
//!
//! | Day          | Site | Person        | Amount | Receipts (cash + card) |
//! |--------------|------|---------------|--------|------------------------|
//! | Tue Jan 30   | A    | 1 Ann         |   5.00 | 100.00 + 100.00        |
//! | Wed Jan 31   | A    | 1 Ann         |  -2.00 | 0.00 + 0.00            |
//! | Wed Jan 31   | A    | 2 Ben         |   0.00 |                        |
//! | Thu Feb 1    | A    | 1 Ann         |   0.00 | 50.00 + 250.00         |
//! | Thu Feb 1    | A    | 2 Ben         |  -3.00 |                        |
//! | Thu Feb 1    | B    | 2 Ben         |   1.00 | none                   |
//! | Fri Feb 2    | B    | 3 another Ann |  -4.00 | 400.00 + 0.00          |
//! | Fri Feb 2    | A    | nobody        |        | 10.00 + 0.00           |

use chrono::NaiveDate;
use osd_engine::{Books, Cents, CommentKind, Filter, Kind, Period, Receipt, Record, Remark, Streak, Summary};

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, month, day).unwrap()
}

fn books() -> Books {
    let record = |id, day, site: &str, person, attendant: &str, cents, comment: &str| Record {
        id,
        person,
        day,
        site: site.into(),
        attendant: attendant.into(),
        amount: Cents(cents),
        comment: comment.into(),
        note: String::new(),
        file: "f.xlsx".into(),
        tab: "T".into(),
        cell: format!("B{id}"),
    };
    let receipt = |day, site: &str, cash, card| Receipt {
        day,
        site: site.into(),
        cash: Cents(cash),
        card: Cents(card),
        file: "f.xlsx".into(),
        tab: "T".into(),
        cash_cell: "X5".into(),
        card_cells: "Y5-AD5".into(),
    };
    let remark = |day, site: &str, person, text: &str| Remark {
        day,
        site: site.into(),
        person,
        attendant: String::new(),
        kind: CommentKind::Note,
        author: String::new(),
        text: text.into(),
        file: "f.xlsx".into(),
        tab: "T".into(),
        cell: "B1".into(),
    };
    Books {
        records: vec![
            record(1, d(1, 30), "A", 1, "Ann", 500, "recounted"),
            record(2, d(1, 31), "A", 1, "Ann", -200, ""),
            record(3, d(1, 31), "A", 2, "Ben", 0, ""),
            record(4, d(2, 1), "A", 1, "Ann", 0, ""),
            record(5, d(2, 1), "A", 2, "Ben", -300, ""),
            record(6, d(2, 1), "B", 2, "Ben", 100, ""),
            record(7, d(2, 2), "B", 3, "Ann", -400, "till swapped"),
        ],
        receipts: vec![
            receipt(d(1, 30), "A", 10_000, 10_000),
            receipt(d(1, 31), "A", 0, 0),
            receipt(d(2, 1), "A", 5_000, 25_000),
            receipt(d(2, 2), "A", 1_000, 0),
            receipt(d(2, 2), "B", 40_000, 0),
        ],
        remarks: vec![
            remark(d(1, 30), "A", Some(1), "recounted"),
            remark(d(2, 1), "A", None, "card machine down"),
            remark(d(2, 2), "A", Some(1), "on a blank cell"),
            remark(d(2, 2), "B", Some(3), "till swapped"),
        ],
        covered: [
            ("A".to_owned(), [d(1, 30), d(1, 31), d(2, 1), d(2, 2)].into()),
            ("B".to_owned(), [d(2, 1), d(2, 2)].into()),
        ]
        .into(),
        ..Books::default()
    }
}

/// Ids of the records a filter lets through.
fn ids(f: &Filter) -> Vec<i64> {
    let b = books();
    b.view(&[f]).records.iter().map(|i| b.records[*i].id).collect()
}

#[test]
fn every_filter() {
    let f = Filter::default;
    assert_eq!(ids(&f()), [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(ids(&Filter::site("B")), [6, 7]);
    assert_eq!(ids(&Filter { sites: ["A".into(), "B".into()].into(), ..f() }).len(), 7);
    assert_eq!(ids(&Filter::person(2)), [3, 5, 6], "one person at two sites");
    assert_eq!(ids(&Filter::person(1)), [1, 2, 4], "the other Ann is someone else");
    assert_eq!(ids(&Filter::days(d(1, 31), d(2, 1))), [2, 3, 4, 5, 6], "both ends count");
    assert_eq!(ids(&Filter { from: Some(d(2, 2)), ..f() }), [7]);
    assert_eq!(ids(&Filter { to: Some(d(1, 30)), ..f() }), [1]);
    assert_eq!(ids(&Filter::days(d(2, 2), d(1, 30))), [0; 0], "backwards dates match nothing");
    let mut weekdays = [false; 7];
    weekdays[2] = true; // Tuesday
    weekdays[5] = true; // Friday
    assert_eq!(ids(&Filter { weekdays, ..f() }), [1, 7]);
    for (kind, want) in [
        (Kind::Errors, vec![1, 2, 5, 6, 7]),
        (Kind::Overs, vec![1, 6]),
        (Kind::Shorts, vec![2, 5, 7]),
        (Kind::Clean, vec![3, 4]),
    ] {
        assert_eq!(ids(&Filter::kind(kind)), want);
    }
    assert_eq!(ids(&Filter { least: Some(Cents(300)), ..f() }), [1, 5, 7], "size counts, over or short");
    assert_eq!(ids(&Filter { least: Some(Cents(200)), most: Some(Cents(400)), ..f() }), [2, 5, 7]);
    assert_eq!(ids(&Filter { commented: Some(true), ..f() }), [1, 7]);
    assert_eq!(ids(&Filter { commented: Some(false), ..f() }), [2, 3, 4, 5, 6]);
}

#[test]
fn filters_add_up() {
    let b = books();
    let v = b.view(&[&Filter::person(1), &Filter::kind(Kind::Shorts)]);
    assert_eq!(v.records, [1]);
    assert_eq!(b.view(&[]).records.len(), 7);
}

#[test]
fn comments_follow_the_filter() {
    let b = books();
    let texts = |f: &[&Filter]| -> Vec<_> { b.view(f).remarks.iter().map(|i| b.remarks[*i].text.as_str()).collect() };
    assert_eq!(texts(&[]).len(), 4);
    assert_eq!(texts(&[&Filter::person(1)]), ["recounted", "on a blank cell"]);
    assert_eq!(texts(&[&Filter::kind(Kind::Shorts)]), ["till swapped"], "the comment on a 5.00 over is left out");
    assert_eq!(texts(&[&Filter::site("A"), &Filter::days(d(2, 1), d(2, 2))]), ["card machine down", "on a blank cell"]);
}

#[test]
fn hand_worked_sites() {
    let b = books();
    let v = b.view(&[]);
    let [a, bb] = &b.sites(&v)[..] else { panic!("two sites") };
    assert_eq!((a.site.as_str(), a.people, a.sum.errors()), ("A", 2, 3));
    assert_eq!((a.sum.net(), a.sum.gross()), (Cents(0), Cents(1000)));
    assert_eq!((a.takings.cash, a.takings.card, a.takings.total()), (Cents(16_000), Cents(35_000), Cents(51_000)));
    // The 2.00 short fell on a day without receipts, so only 5.00 + 3.00 count.
    assert_eq!(a.takings.errors, Cents(800));
    assert!((a.takings.error_share().unwrap() - 0.015686).abs() < 0.000001);
    assert_eq!((bb.sum.net(), bb.sum.gross(), bb.takings.error_share()), (Cents(-300), Cents(500), Some(0.01)));
    assert_eq!(bb.takings.cash_share(), Some(1.0));
}

#[test]
fn hand_worked_people() {
    let b = books();
    let all = b.view(&[]);
    let people = b.people(&all, &all);
    let line = |id| people.iter().find(|p| p.person == id).unwrap();
    assert_eq!(people.iter().map(|p| p.person).collect::<Vec<_>>(), [1, 3, 2], "by name");
    assert_eq!((line(1).sum.errors(), line(1).everyone.errors()), (2, 3));
    assert_eq!(line(1).dollar_share(), Some(0.7));
    // Ben worked at both sites, so all five errors and 15.00 are the whole.
    assert_eq!((line(2).error_share(), line(2).sites.len()), (Some(0.4), 2));
    assert!((line(2).dollar_share().unwrap() - 4.0 / 15.0).abs() < 1e-9);
    // Choosing one person must not make their share 100%.
    let one = b.view(&[&Filter::person(1)]);
    assert_eq!(b.people(&one, &all)[0].dollar_share(), Some(0.7));
}

#[test]
fn hand_worked_periods() {
    let b = books();
    let months = b.periods(&b.view(&[]), Period::Month);
    let got: Vec<_> =
        months.iter().map(|m| (m.from, m.to, m.sum.gross().0, m.takings.total().0, m.takings.errors.0)).collect();
    assert_eq!(got, [(d(1, 1), d(1, 31), 700, 20_000, 500), (d(2, 1), d(2, 29), 800, 71_000, 700)]);

    let site = Filter::site("A");
    let days = b.periods(&b.view(&[&site]), Period::Day);
    assert_eq!(days.len(), 4, "Feb 2 has receipts but no records, and still shows");
    let shorts = b.periods(&b.view(&[&site, &Filter::kind(Kind::Shorts)]), Period::Day);
    assert_eq!(shorts.len(), 2, "only days with a short");
    assert_eq!(b.periods(&b.view(&[]), Period::Year).len(), 1);
}

#[test]
fn hand_worked_streaks() {
    let b = books();
    let run = |from, to| Some(Streak { from, to });
    let ann = b.streaks(&b.view(&[&Filter::person(1)])).unwrap();
    assert_eq!((ann.errors, ann.clean), (run(d(1, 30), d(1, 31)), run(d(2, 1), d(2, 1))));
    let everyone = b.streaks(&b.view(&[])).unwrap();
    assert_eq!((everyone.errors, everyone.clean), (run(d(1, 30), d(2, 2)), None));
    assert!(b.streaks(&b.view(&[&Filter::kind(Kind::Errors)])).is_none(), "hidden days would fake a streak");
    assert!(b.streaks(&b.view(&[&Filter::person(99)])).is_none());
}

/// A blank cell means no error, so it ends an error streak.
#[test]
fn blank_days_count_as_clean() {
    let mut b = books();
    b.records.retain(|r| r.id != 2);
    let ann = b.streaks(&b.view(&[&Filter::person(1)])).unwrap();
    assert_eq!(ann.errors, Some(Streak { from: d(1, 30), to: d(1, 30) }));
    assert_eq!(ann.clean, Some(Streak { from: d(1, 31), to: d(2, 1) }));
}

#[test]
fn parts_add_up_to_the_whole() {
    let b = books();
    for f in [Filter::default(), Filter::kind(Kind::Errors), Filter::site("A"), Filter::person(2)] {
        let v = b.view(&[&f]);
        let whole = b.summary(&v);
        let add = |parts: Vec<Summary>| {
            parts.into_iter().fold(Summary::default(), |mut a, p| {
                a.merge(p);
                a
            })
        };
        assert_eq!(add(b.people(&v, &v).into_iter().map(|p| p.sum).collect()), whole);
        assert_eq!(add(b.sites(&v).into_iter().map(|p| p.sum).collect()), whole);
        for period in [Period::Day, Period::Month, Period::Year] {
            assert_eq!(add(b.periods(&v, period).into_iter().map(|p| p.sum).collect()), whole);
        }
    }
}
