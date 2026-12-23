//! Measures. One error = one attendant, one day, nonzero amount.

use crate::{Cents, Rates};
use chrono::{Days, NaiveDate};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub over_days: u64,
    pub short_days: u64,
    pub overs: Cents,
    /// Zero or negative.
    pub shorts: Cents,
    /// The biggest single over and short, once there is one.
    pub largest_over: Option<Cents>,
    pub largest_short: Option<Cents>,
    /// Zero unless transactions or dollar volume are known.
    pub rates: Rates,
}

impl Summary {
    pub fn of(amounts: impl IntoIterator<Item = Cents>) -> Summary {
        let mut s = Summary::default();
        for a in amounts {
            s.add(a);
        }
        s
    }
    pub fn add(&mut self, a: Cents) {
        if a.is_over() {
            self.over_days += 1;
            self.overs += a;
            self.largest_over = self.largest_over.max(Some(a));
        } else if a.is_short() {
            self.short_days += 1;
            self.shorts += a;
            self.largest_short = Some(self.largest_short.map_or(a, |b| b.min(a)));
        }
    }
    pub fn merge(&mut self, o: Summary) {
        self.over_days += o.over_days;
        self.short_days += o.short_days;
        self.overs += o.overs;
        self.shorts += o.shorts;
        self.largest_over = self.largest_over.max(o.largest_over);
        self.largest_short = [self.largest_short, o.largest_short].into_iter().flatten().min();
        self.rates.add(o.rates);
    }
    pub fn errors(&self) -> u64 {
        self.over_days + self.short_days
    }
    /// Overs and shorts cancel here, so always show it beside [`Self::gross`].
    pub fn net(&self) -> Cents {
        self.overs + self.shorts
    }
    /// The sum of absolute amounts.
    pub fn gross(&self) -> Cents {
        self.overs - self.shorts
    }
    /// Gross divided by errors.
    pub fn average_size(&self) -> Option<Cents> {
        average(self.gross(), self.errors())
    }
    pub fn average_over(&self) -> Option<Cents> {
        average(self.overs, self.over_days)
    }
    pub fn average_short(&self) -> Option<Cents> {
        average(self.shorts, self.short_days)
    }
    /// Over days for each short day. `None` without any short days.
    pub fn day_ratio(&self) -> Option<f64> {
        (self.short_days > 0).then(|| self.over_days as f64 / self.short_days as f64)
    }
    /// Over dollars for each short dollar.
    pub fn dollar_ratio(&self) -> Option<f64> {
        self.shorts.is_short().then(|| self.overs.0 as f64 / -self.shorts.0 as f64)
    }
}

/// Rounded to the nearest cent, halves away from zero.
fn average(total: Cents, n: u64) -> Option<Cents> {
    let n = i64::try_from(n).ok().filter(|n| *n > 0)?;
    let half = n / 2 * total.0.signum();
    Some(Cents((total.0 + half) / n))
}

/// A run of days in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Streak {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Streak {
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }
}

/// The longest runs, and the newest one if several are as long.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Streaks {
    pub errors: Option<Streak>,
    pub clean: Option<Streak>,
}

/// Takes days in date order, each with whether it had an error. A missing day
/// ends the run.
pub fn streaks(days: impl IntoIterator<Item = (NaiveDate, bool)>) -> Streaks {
    let mut best = Streaks::default();
    let mut run: Option<(Streak, bool)> = None;
    for (day, error) in days {
        let streak = match run {
            Some((s, e)) if e == error && s.to.checked_add_days(Days::new(1)) == Some(day) => {
                Streak { from: s.from, to: day }
            }
            _ => Streak { from: day, to: day },
        };
        run = Some((streak, error));
        let slot = if error { &mut best.errors } else { &mut best.clean };
        if slot.is_none_or(|b| streak.days() >= b.days()) {
            *slot = Some(streak);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Worked by hand: overs 5.00 + 2.50 = 7.50, shorts 7.25 + 0.25 = 7.50.
    /// Net is 0.00 while gross is 15.00, which is why both are shown.
    #[test]
    fn hand_worked_summary() {
        let s = Summary::of([500, 0, -725, 250, -25, 0].map(Cents));
        assert_eq!((s.errors(), s.over_days, s.short_days), (4, 2, 2));
        assert_eq!((s.overs, s.shorts), (Cents(750), Cents(-750)));
        assert_eq!((s.net(), s.gross()), (Cents(0), Cents(1500)));
        assert_eq!(Summary::of([]), Summary::default());
    }

    /// Overs 5.00 and 2.50 average 3.75. Shorts 7.25, 0.25 and 0.10 add up to
    /// 7.60, and a third of that is 2.5333, so 2.53. Two over days to three short
    /// days is 0.6667. 7.50 to 7.60 is 0.9868.
    #[test]
    fn hand_worked_averages_and_ratios() {
        let s = Summary::of([500, -725, 250, -25, 0, -10].map(Cents));
        assert_eq!((s.average_over(), s.average_short()), (Some(Cents(375)), Some(Cents(-253))));
        assert_eq!((s.largest_over, s.largest_short), (Some(Cents(500)), Some(Cents(-725))));
        assert!((s.day_ratio().unwrap() - 0.6667).abs() < 0.0001);
        assert!((s.dollar_ratio().unwrap() - 0.9868).abs() < 0.0001);
        assert_eq!(average(Cents(-5), 2), Some(Cents(-3)), "half a cent rounds away from zero");
        assert_eq!(average(Cents(5), 2), Some(Cents(3)));

        let overs = Summary::of([Cents(100)]);
        assert_eq!(
            (overs.average_short(), overs.largest_short, overs.day_ratio(), overs.dollar_ratio()),
            (None, None, None, None)
        );
        let mut both = Summary::of([500, 0, -725].map(Cents));
        both.merge(Summary::of([250, -25, -10].map(Cents)));
        assert_eq!(both, s, "parts add up to the whole");
        both.merge(Summary::default());
        assert_eq!(both, s);
    }

    /// Jan 1 to 3 errors, 4 and 5 clean, 6 to 8 errors, then no data for the
    /// 9th, and 10 to 12 clean.
    #[test]
    fn hand_worked_streaks() {
        let d = |d| NaiveDate::from_ymd_opt(2024, 1, d).unwrap();
        let days = [
            (1, true),
            (2, true),
            (3, true),
            (4, false),
            (5, false),
            (6, true),
            (7, true),
            (8, true),
            (10, false),
            (11, false),
            (12, false),
        ];
        let s = streaks(days.map(|(n, e)| (d(n), e)));
        assert_eq!(s.errors, Some(Streak { from: d(6), to: d(8) }), "the newest of two equal runs");
        assert_eq!(s.clean, Some(Streak { from: d(10), to: d(12) }));
        assert_eq!(s.clean.unwrap().days(), 3);
        let gap = streaks([(d(1), true), (d(3), true)]);
        assert_eq!(gap.errors.unwrap().days(), 1, "a missing day ends a run");
        assert_eq!(gap.clean, None);
        assert_eq!(streaks([]), Streaks::default());
    }
}
