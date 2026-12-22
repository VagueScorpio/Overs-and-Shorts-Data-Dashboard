//! Spots names that might be the same person spelled two ways. It only ever
//! suggests. The user decides.

use osd_engine::name_key;

/// True if a person should look at these two names. Names that already match
/// (spaces and case aside) are not "similar", they are the same.
pub fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (name_key(a), name_key(b));
    if a == b {
        return false;
    }
    // "Relief 1" and "Relief 2" differ on purpose.
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    if digits(&a) != digits(&b) {
        return false;
    }
    let words = |s: &str| {
        let mut w: Vec<String> =
            s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect();
        w.sort();
        w
    };
    let (wa, wb) = (words(&a), words(&b));
    if wa.concat() == wb.concat() || same_with_initial(&a, &b) {
        return true;
    }
    let shortest = a.chars().count().min(b.chars().count());
    let allowed = match shortest {
        0..=3 => 0,
        4..=8 => 1,
        _ => 2,
    };
    distance(&a, &b) <= allowed
}

/// "J Smith" or "Jon Smith" beside "Jonathan Smith".
fn same_with_initial(a: &str, b: &str) -> bool {
    let split = |s: &str| s.rsplit_once(' ').map(|(f, l)| (f.trim_end_matches('.').to_owned(), l.to_owned()));
    let (Some((first_a, last_a)), Some((first_b, last_b))) = (split(a), split(b)) else { return false };
    let starts = |x: &str, y: &str| !x.is_empty() && y.starts_with(x);
    (last_a == last_b && (starts(&first_a, &first_b) || starts(&first_b, &first_a)))
        || (first_a == first_b
            && (starts(last_a.trim_end_matches('.'), &last_b) || starts(last_b.trim_end_matches('.'), &last_a)))
}

/// Edits needed to turn one into the other. Two swapped letters are one edit.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let swap = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + swap);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_about_likely_matches_only() {
        for (a, b) in [
            ("Aster Testwell", "Aster Testwel"),
            ("Aster Testwell", "Atser Testwell"),
            ("Testwell, Aster", "Aster Testwell"),
            ("A. Testwell", "Aster Testwell"),
            ("Aster T", "Aster Testwell"),
            ("Stubbs-Test", "Stubbs Test"),
        ] {
            assert!(similar(a, b) && similar(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("Aster Testwell", " aster  TESTWELL"),
            ("Relief 1", "Relief 2"),
            ("Ann", "Dan"),
            ("Aster Testwell", "Birch Samplefield"),
            ("Aster Testwell", "Birch Testwell"),
        ] {
            assert!(!similar(a, b), "{a} / {b}");
        }
    }
}
