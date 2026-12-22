//! Measures. One error = one attendant, one day, nonzero amount.

use crate::Cents;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub over_days: u64,
    pub short_days: u64,
    pub overs: Cents,
    /// Zero or negative.
    pub shorts: Cents,
}

impl Summary {
    pub fn of(amounts: impl IntoIterator<Item = Cents>) -> Summary {
        let mut s = Summary::default();
        for a in amounts {
            if a.is_over() {
                s.over_days += 1;
                s.overs += a;
            } else if a.is_short() {
                s.short_days += 1;
                s.shorts += a;
            }
        }
        s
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
}
