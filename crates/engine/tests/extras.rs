//! Notes, counts and the user's own fields, checked against figures worked by hand.

use chrono::NaiveDate;
use osd_engine::{
    About, Answer, Books, Cents, Custom, Extras, Field, FieldKind, Figure, Filter, Note, Origin, Record, Rule, Scope,
    Val, Volume, When,
};
use std::collections::{BTreeSet, HashMap};

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 3, day).unwrap()
}

fn volume(site: &str, person: Option<i64>, day: u32, n: Option<i64>, cents: Option<i64>) -> Volume {
    let figure = |amount| Figure { amount, origin: Origin::default() };
    Volume {
        site: site.into(),
        person,
        attendant: person.map(|p| format!("P{p}")).unwrap_or_default(),
        day: d(day),
        transactions: n.map(figure),
        dollars: cents.map(figure),
    }
}

fn note(id: i64, about: About, places: &[&str]) -> Note {
    Note {
        id,
        about,
        attendant: String::new(),
        places: places.iter().map(|p| (*p).to_owned()).collect(),
        text: format!("note {id}"),
        made: String::new(),
        changed: None,
    }
}

/// Ann is 1 and Bo is 2 at Elm. Cy is 3 at Oak.
/// Elm: the 1st Ann 5.00, Bo (2.00); the 2nd Ann (3.00), Bo 0.00; the 3rd Ann 1.00.
/// Oak: the 1st Cy (4.00).
fn books() -> Books {
    let rows = [
        (1, "Elm", 1, 1, 500),
        (2, "Elm", 2, 1, -200),
        (3, "Elm", 1, 2, -300),
        (4, "Elm", 2, 2, 0),
        (5, "Elm", 1, 3, 100),
        (6, "Oak", 3, 1, -400),
    ];
    let records = rows.map(|(id, site, person, day, cents)| Record {
        id,
        person,
        day: d(day),
        site: site.into(),
        attendant: format!("P{person}"),
        amount: Cents(cents),
        comment: String::new(),
        note: String::new(),
        file: String::new(),
        tab: String::new(),
        cell: String::new(),
    });
    let mut b = Books { records: records.into(), ..Books::default() };
    let custom = |id, name: &str, kind, scope| Custom { id, name: name.into(), kind, scope };
    let answers: [(i64, _, Val); 5] = [
        (1, (Some(1), String::new(), None), Val::Text("Days".into())),
        (1, (Some(3), String::new(), None), Val::Text("Nights".into())),
        (2, (None, "Elm".to_owned(), Some(d(1))), Val::Yes(true)),
        (3, (Some(1), "Elm".to_owned(), Some(d(2))), Val::Number(25_000)),
        (4, (None, "Oak".to_owned(), None), Val::Date(d(9))),
    ];
    let mut held: HashMap<i64, HashMap<_, _>> = HashMap::new();
    for (field, spot, val) in answers {
        held.entry(field).or_default().insert(spot, Answer { val, origin: Origin::default() });
    }
    b.set_extras(Extras {
        notes: vec![
            note(1, About::record(1, "Elm", d(1)), &["Elm"]),
            note(2, About::person(2), &["Elm"]),
            note(3, About { when: When::Month(d(1)), ..About::site("Oak") }, &["Oak"]),
            note(4, About::default(), &[]),
        ],
        volumes: vec![
            volume("Elm", None, 1, Some(300), Some(90_000)),
            volume("Elm", Some(1), 1, Some(100), None),
            volume("Elm", Some(1), 2, Some(150), Some(50_000)),
            volume("Elm", Some(2), 2, Some(50), None),
            volume("Elm", Some(2), 9, Some(40), None),
        ],
        customs: vec![
            custom(1, "Shift", FieldKind::Text, Scope::Attendant),
            custom(2, "Sale day", FieldKind::YesNo, Scope::Day),
            custom(3, "Lanes", FieldKind::Number, Scope::Record),
            custom(4, "Opened", FieldKind::Date, Scope::Site),
        ],
        answers: held,
        ..Extras::default()
    });
    b
}

fn ids(b: &Books, f: &Filter) -> Vec<i64> {
    b.view(&[f]).records.iter().map(|i| b.records[*i].id).collect()
}

fn notes(b: &Books, f: &Filter) -> Vec<i64> {
    b.view(&[f]).notes.iter().map(|i| b.extras.notes[*i].id).collect()
}

fn asks(field: i64, rule: Rule) -> Filter {
    Filter { fields: [(field, rule)].into(), ..Filter::default() }
}

/// Everyone: the 1st uses Elm's own 300, not Ann's 100, with 2 errors. The 2nd
/// has no site count, so 150 + 50 with Ann's 1 error. The 9th adds 40 with
/// none. That is 540 and 3 errors: 0.5556 per hundred. The 3rd has no count, so
/// its error is left out.
#[test]
fn rates_use_only_days_that_have_counts() {
    let b = books();
    let all = b.summary(&b.view(&[&Filter::default()])).rates;
    assert_eq!((all.transactions, all.errors), (540, 3));
    assert!((all.per_hundred().unwrap() - 0.5556).abs() < 0.0001);
    // Dollars: 900.00 on the 1st with 7.00 in errors, 500.00 on the 2nd with 3.00.
    assert_eq!((all.dollars, all.gross), (Cents(140_000), Cents(1000)));
    assert!((all.dollar_share().unwrap() - 10.0 / 1400.0).abs() < 1e-9);

    // Ann alone: 100 + 150 of her own, and her 2 errors on those days.
    let ann = b.summary(&b.view(&[&Filter::person(1)])).rates;
    assert_eq!((ann.transactions, ann.errors, ann.dollars, ann.gross), (250, 2, Cents(50_000), Cents(300)));
    // Shorts only, against the same counts.
    let shorts = b.summary(&b.view(&[&Filter::person(1), &Filter::kind(osd_engine::Kind::Shorts)])).rates;
    assert_eq!((shorts.transactions, shorts.errors), (250, 1));

    let v = b.view(&[&Filter::default()]);
    let each = b.rates(&v, true, |v| v.person, |r| Some(r.person));
    assert_eq!(each.len(), 2);
    assert_eq!((each[&Some(2)].transactions, each[&Some(2)].errors), (90, 0));
    let oak = b.summary(&b.view(&[&Filter::site("Oak")])).rates;
    assert_eq!((oak.per_hundred(), oak.dollar_share()), (None, None), "never estimated");
}

#[test]
fn notes_follow_the_filter() {
    let b = books();
    assert_eq!(notes(&b, &Filter::default()), [1, 2, 3, 4]);
    assert_eq!(notes(&b, &Filter::person(1)), [1]);
    assert_eq!(notes(&b, &Filter::site("Elm")), [1, 2, 4], "a note about everything stays");
    assert_eq!(notes(&b, &Filter::days(d(2), d(3))), [2, 3, 4]);
    let april = NaiveDate::from_ymd_opt(2024, 4, 1).unwrap();
    assert_eq!(notes(&b, &Filter { from: Some(april), ..Filter::default() }), [2, 4]);
    assert_eq!(notes(&b, &Filter::kind(osd_engine::Kind::Overs)), [1], "only notes on the records that are left");
    assert_eq!(notes(&b, &Filter::kind(osd_engine::Kind::Shorts)), Vec::<i64>::new());
    assert_eq!(b.records[0].note, "note 1");
    assert_eq!(ids(&b, &Filter { commented: Some(true), ..Filter::default() }), [1]);
}

#[test]
fn own_fields_filter_records() {
    let b = books();
    let among = |scope, v: Val| Rule { among: BTreeSet::from([v]), ..Rule::new(scope) };
    let days = asks(1, among(Scope::Attendant, Val::Text("Days".into())));
    assert_eq!(ids(&b, &days), [1, 3, 5]);
    assert!(days.splits_days() && !days.hides_days());
    assert_eq!(b.summary(&b.view(&[&days])).rates.transactions, 250, "measured against their own counts");
    let unset = asks(1, Rule { blank: true, ..Rule::new(Scope::Attendant) });
    assert_eq!(ids(&b, &unset), [2, 4], "nothing filled in");
    let sale = asks(2, among(Scope::Day, Val::Yes(true)));
    assert_eq!(ids(&b, &sale), [1, 2]);
    assert!(sale.hides_days() && !sale.splits_days());
    let lanes = |from, to| {
        asks(3, Rule { from: Some(Val::Number(from)), to: Some(Val::Number(to)), ..Rule::new(Scope::Record) })
    };
    assert_eq!(ids(&b, &lanes(20_000, 25_000)), [3], "both ends count");
    assert!(ids(&b, &lanes(25_001, 90_000)).is_empty());
    let opened = asks(4, Rule { from: Some(Val::Date(d(1))), ..Rule::new(Scope::Site) });
    assert_eq!(ids(&b, &opened), [6]);
    assert_eq!(ids(&b, &asks(1, Rule::new(Scope::Attendant))).len(), 6, "an empty rule hides nothing");
}

#[test]
fn own_fields_group_a_pivot() {
    let b = books();
    let v = b.view(&[&Filter::default()]);
    for (field, sizes) in [(1, vec![3, 1, 1]), (2, vec![2, 3]), (3, vec![1, 4]), (4, vec![1, 4])] {
        let p = b.pivot(&v, Field::Custom(field), Some(Field::Kind));
        let got: Vec<_> = p.rows.iter().map(|r| r.sum.errors()).collect();
        assert_eq!(got, sizes, "field {field}, blanks last");
        let mut total = 0;
        for r in &p.rows {
            let seen = b.view(&[&r.group.filter()]);
            assert_eq!(b.summary(&seen), r.sum, "a click opens exactly those records");
            total += seen.records.len();
        }
        assert_eq!(total, b.records.len());
    }
    // Whatever is picked, a cell's rates are those of the records it opens.
    use Field::*;
    let fields = [Site, Attendant, Month, Day, Weekday, Kind, Custom(1), Custom(2), Custom(3), Custom(4)];
    for (r, c) in fields.iter().flat_map(|r| fields.iter().map(move |c| (*r, *c))) {
        let p = b.pivot(&v, r, Some(c));
        for (i, row) in p.rows.iter().enumerate() {
            assert_eq!(b.summary(&b.view(&[&row.group.filter()])), row.sum, "{r:?}");
            for (j, col) in p.cols.iter().enumerate() {
                let seen = b.view(&[&row.group.filter(), &col.group.filter()]);
                assert_eq!(b.summary(&seen), p.cell(i, j).copied().unwrap_or(b.summary(&seen)), "{r:?} by {c:?}");
                let rates = b.summary(&seen).rates;
                for (dollars, n) in [(false, rates.errors), (true, rates.paid_errors)] {
                    let behind = b.view(&[&row.group.filter(), &col.group.filter(), &rates.behind(dollars)]);
                    assert!(n == behind.records.len() as u64 || rates == Default::default(), "{r:?} by {c:?}");
                }
            }
        }
    }
    let kinds = b.pivot(&v, Kind, None);
    assert_eq!(kinds.rows[1].sum.rates.transactions, 540, "shorts are set against every transaction");
}

#[test]
fn typed_values() {
    let n = |t| Val::parse(FieldKind::Number, t);
    for (text, want) in [("2", "2"), ("-1.50", "-1.5"), ("1,250.0625", "1250.0625"), (".5", "0.5"), ("0", "0")] {
        assert_eq!(n(text).unwrap().to_string(), want);
    }
    for bad in ["", "abc", "1.23456", "1.2.3", "--1", ".", "99999999999999999999"] {
        assert_eq!(n(bad), None, "{bad}");
    }
    assert_eq!(Val::parse(FieldKind::YesNo, " YES "), Some(Val::Yes(true)));
    assert_eq!(Val::parse(FieldKind::YesNo, "maybe"), None);
    assert_eq!(Val::parse(FieldKind::Date, "3/9/2024"), Some(Val::Date(d(9))));
    assert_eq!(Val::parse(FieldKind::Date, "3/9/24"), None);
}

#[test]
fn typed_dates() {
    let day = NaiveDate::from_ymd_opt(2024, 3, 4);
    for t in ["3/4/2024", " 03/04/2024 ", "2024-03-04", "2024-3-4"] {
        assert_eq!(osd_engine::read_date(t), day, "{t}");
    }
    for t in ["", "3/4/24", "3/4", "13/1/2024", "2/30/2024", "March 4", "2024"] {
        assert_eq!(osd_engine::read_date(t), None, "{t}");
    }
}
