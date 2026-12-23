//! Money as whole cents. Positive is over, negative is short.

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Cents(pub i64);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MoneyError {
    #[error("\"{0}\" is not a dollar amount")]
    NotMoney(String),
    #[error("the amount is too large to be a real dollar figure")]
    TooLarge,
    #[error("\"{0}\" has more than two decimal places")]
    FractionOfCent(String),
}

/// Ten trillion dollars. Doubles still hold exact cents well below this.
const LIMIT: i64 = 1_000_000_000_000_000;

impl Cents {
    pub const ZERO: Cents = Cents(0);

    /// Spreadsheets hold amounts as doubles, so 12.35 arrives as 12.3499999...
    /// Rounding to the nearest cent restores the figure that was typed.
    pub fn from_dollars(value: f64) -> Result<Cents, MoneyError> {
        let cents = (value * 100.0).round();
        if !cents.is_finite() || cents.abs() > LIMIT as f64 {
            return Err(MoneyError::TooLarge);
        }
        Ok(Cents(cents as i64))
    }

    /// Reads typed amounts: `12.5`, `$1,234.56`, `-3.00`, `(3.00)`.
    /// It refuses anything unclear and never guesses.
    pub fn parse(text: &str) -> Result<Cents, MoneyError> {
        let bad = || MoneyError::NotMoney(text.trim().to_owned());
        let mut s = text.trim();
        let mut negative = false;
        if let Some(inner) = s.strip_prefix('(') {
            s = inner.strip_suffix(')').ok_or_else(bad)?.trim();
            negative = true;
        }
        for _ in 0..2 {
            if let Some(rest) = s.strip_prefix(['-', '\u{2212}']) {
                if negative {
                    return Err(bad());
                }
                negative = true;
                s = rest.trim_start();
            }
            s = s.strip_prefix('$').unwrap_or(s).trim_start();
        }
        let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
        if whole.is_empty() && fraction.is_empty() {
            return Err(bad());
        }
        if whole.contains(',') {
            let mut groups = whole.split(',');
            let first = groups.next().unwrap_or("");
            if first.is_empty() || first.len() > 3 || groups.any(|g| g.len() != 3) {
                return Err(bad());
            }
        }
        let digits = whole.replace(',', "");
        let all_digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if !all_digits(&digits) || !all_digits(fraction) {
            return Err(bad());
        }
        let kept = fraction.trim_end_matches('0');
        if kept.len() > 2 {
            return Err(MoneyError::FractionOfCent(text.trim().to_owned()));
        }
        let dollars: i64 = if digits.is_empty() { 0 } else { digits.parse().map_err(|_| MoneyError::TooLarge)? };
        let part: i64 = format!("{kept:0<2}").parse().map_err(|_| bad())?;
        let cents = dollars
            .checked_mul(100)
            .and_then(|c| c.checked_add(part))
            .filter(|c| *c <= LIMIT)
            .ok_or(MoneyError::TooLarge)?;
        Ok(Cents(if negative { -cents } else { cents }))
    }

    pub fn dollars(self) -> f64 {
        self.0 as f64 / 100.0
    }
    pub fn abs(self) -> Cents {
        Cents(self.0.abs())
    }
    pub fn is_over(self) -> bool {
        self.0 > 0
    }
    pub fn is_short(self) -> bool {
        self.0 < 0
    }
}

/// `1,234.56` for overs and `(1,234.56)` for shorts.
impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.0.unsigned_abs();
        let digits = (n / 100).to_string();
        let mut whole = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                whole.push(',');
            }
            whole.push(c);
        }
        let text = format!("{whole}.{:02}", n % 100);
        f.pad(&if self.is_short() { format!("({text})") } else { text })
    }
}

impl Add for Cents {
    type Output = Cents;
    fn add(self, o: Cents) -> Cents {
        Cents(self.0 + o.0)
    }
}
impl Sub for Cents {
    type Output = Cents;
    fn sub(self, o: Cents) -> Cents {
        Cents(self.0 - o.0)
    }
}
impl Neg for Cents {
    type Output = Cents;
    fn neg(self) -> Cents {
        Cents(-self.0)
    }
}
impl AddAssign for Cents {
    fn add_assign(&mut self, o: Cents) {
        self.0 += o.0;
    }
}
impl Sum for Cents {
    fn sum<I: Iterator<Item = Cents>>(iter: I) -> Cents {
        iter.fold(Cents::ZERO, Add::add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_become_exact_cents() {
        for (d, c) in [(12.35, 1235), (-0.07, -7), (1.005, 100), (0.1 + 0.2, 30), (-1234.56, -123456), (0.0, 0)] {
            assert_eq!(Cents::from_dollars(d), Ok(Cents(c)), "{d}");
        }
        assert!(Cents::from_dollars(f64::NAN).is_err());
        assert!(Cents::from_dollars(f64::INFINITY).is_err());
        assert!(Cents::from_dollars(1e300).is_err());
    }

    #[test]
    fn typed_amounts() {
        for (t, c) in [
            ("12.5", 1250),
            ("$1,234.56", 123456),
            ("-3.00", -300),
            ("(3.00)", -300),
            ("($3)", -300),
            ("-$3", -300),
            ("$-3", -300),
            (" .07 ", 7),
            ("5.", 500),
            ("0.00", 0),
            ("1.2300", 123),
        ] {
            assert_eq!(Cents::parse(t), Ok(Cents(c)), "{t}");
        }
        for t in ["", ".", "abc", "(3.00", "3.00)", "(-3)", "--3", "1,23", "1,2345", ",123", "1.2.3", "1e5", "3 4", "$"]
        {
            assert!(Cents::parse(t).is_err(), "{t:?} should be refused");
        }
        assert!(matches!(Cents::parse("1.234"), Err(MoneyError::FractionOfCent(_))));
        assert_eq!(Cents::parse("99999999999999999999"), Err(MoneyError::TooLarge));
    }

    #[test]
    fn display_uses_parentheses_for_shorts() {
        for (c, t) in
            [(123456, "1,234.56"), (-123456, "(1,234.56)"), (0, "0.00"), (-5, "(0.05)"), (100_000_000, "1,000,000.00")]
        {
            assert_eq!(Cents(c).to_string(), t);
            assert_eq!(Cents::parse(t), Ok(Cents(c)));
        }
    }
}
