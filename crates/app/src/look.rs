//! Shared looks: colors, counts and the text style.

use eframe::egui::{self, Color32, Ui};
use osd_engine::Cents;

pub fn set_look(ctx: &egui::Context) {
    add_windows_font(ctx);
    ctx.all_styles_mut(|s| {
        for (style, size) in [
            (egui::TextStyle::Body, 15.0),
            (egui::TextStyle::Button, 15.0),
            (egui::TextStyle::Heading, 24.0),
            (egui::TextStyle::Small, 12.0),
        ] {
            s.text_styles.insert(style, egui::FontId::proportional(size));
        }
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.visuals.override_text_color =
            Some(if s.visuals.dark_mode { Color32::from_gray(230) } else { Color32::BLACK });
    });
}

/// The built-in font covers Western European letters. Names can need more, so
/// fall back to the fonts Windows itself uses, and comments can hold symbols and
/// emoji. Without them, those show as boxes and nothing else changes.
fn add_windows_font(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let windows = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_default();
    for (name, file) in [("Segoe UI", "segoeui.ttf"), ("Segoe UI Symbol", "seguisym.ttf")] {
        if let Ok(bytes) = std::fs::read(windows.join("Fonts").join(file)) {
            let family = InsertFontFamily { family: egui::FontFamily::Proportional, priority: FontPriority::Lowest };
            ctx.add_font(FontInsert::new(name, egui::FontData::from_owned(bytes), vec![family]));
        }
    }
}

/// Overs in the normal text color, shorts in red.
pub fn amount_color(ui: &Ui, amount: Cents) -> Color32 {
    match (amount.is_short(), ui.visuals().dark_mode) {
        (false, _) => ui.visuals().text_color(),
        (true, true) => Color32::from_rgb(255, 138, 128),
        (true, false) => Color32::from_rgb(179, 38, 30),
    }
}

pub fn count(n: u64) -> String {
    // Money already has thousands separators, so borrow them.
    let text = Cents(n as i64 * 100).to_string();
    text.trim_end_matches(".00").to_owned()
}

/// `12.3%`, with more places for small shares so they do not all read 0.0%.
pub fn percent(share: Option<f64>) -> String {
    match share {
        None => "—".to_owned(),
        Some(s) if s != 0.0 && s.abs() < 0.01 => format!("{:.3}%", s * 100.0),
        Some(s) => format!("{:.1}%", s * 100.0),
    }
}
