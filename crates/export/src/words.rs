//! How numbers are written, on screen and in files alike.

use osd_engine::Cents;

pub fn count(n: u64) -> String {
    // Money already has thousands separators, so borrow them.
    let text = Cents(n as i64 * 100).to_string();
    text.trim_end_matches(".00").to_owned()
}

/// `12.3%`, with more places for small shares so they do not all read 0.0%.
pub fn percent(share: Option<f64>) -> String {
    match share {
        None => "—".to_owned(),
        Some(s) if is_small(s) => format!("{:.3}%", s * 100.0),
        Some(s) => format!("{:.1}%", s * 100.0),
    }
}

pub(crate) fn is_small(share: f64) -> bool {
    share != 0.0 && share.abs() < 0.01
}

/// Money without `.00`, for chart scales.
pub fn money(amount: Cents) -> String {
    amount.to_string().replace(".00", "")
}

/// `0.56`, or a dash when there is no rate.
pub fn rate_text(r: Option<f64>) -> String {
    r.map_or("—".to_owned(), |r| format!("{r:.2}"))
}
