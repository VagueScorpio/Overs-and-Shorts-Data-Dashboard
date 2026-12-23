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

/// Money without `.00`, for chart scales.
pub fn money(amount: Cents) -> String {
    amount.to_string().replace(".00", "")
}

/// Colors inside charts. Reds and blues are ones people with color blindness
/// can tell apart, and position or wording always says the same thing.
pub struct Marks {
    pub over: Color32,
    pub short: Color32,
    pub accent: Color32,
    pub grid: Color32,
    pub axis: Color32,
    pub hover: Color32,
    /// Calendar squares: no error, then small to large.
    pub zero: Color32,
    pub overs: [Color32; 4],
    pub shorts: [Color32; 4],
    pub sizes: [Color32; 4],
}

pub fn marks(ui: &Ui) -> Marks {
    let gray = Color32::from_gray;
    let hex = |list: [u32; 4]| list.map(|c| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    if ui.visuals().dark_mode {
        Marks {
            over: gray(200),
            short: Color32::from_rgb(0xeb, 0x62, 0x63),
            accent: Color32::from_rgb(0x33, 0x8c, 0xed),
            grid: gray(55),
            axis: gray(120),
            hover: gray(44),
            zero: gray(42),
            overs: [gray(88), gray(130), gray(180), gray(235)],
            shorts: hex([0x5c2628, 0x8f3537, 0xc74a4c, 0xff8a80]),
            sizes: hex([0x0e3d7e, 0x1b64be, 0x338ced, 0x9dc8f7]),
        }
    } else {
        Marks {
            over: gray(80),
            short: Color32::from_rgb(0xec, 0x46, 0x47),
            accent: Color32::from_rgb(0x25, 0x7d, 0xe0),
            grid: gray(222),
            axis: gray(130),
            hover: gray(232),
            zero: gray(232),
            overs: [gray(185), gray(140), gray(90), gray(25)],
            shorts: hex([0xf7b9b5, 0xee8480, 0xdc4a47, 0x9c1c17]),
            sizes: hex([0xb6d5f8, 0x6aabf1, 0x257de0, 0x0f4a96]),
        }
    }
}

/// A page that scrolls up and down, and follows the Tab key to things that are
/// out of sight. Pages with different names keep their own places.
pub fn scrolled<R>(ui: &mut Ui, name: impl egui::AsIdSalt, content: impl FnOnce(&mut Ui) -> R) -> R {
    let page = |ui: &mut Ui| {
        let out = content(ui);
        let focus = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id));
        if let Some(r) = focus.filter(|r| r.gained_focus() && ui.min_rect().contains_rect(r.rect)) {
            ui.scroll_to_rect(r.rect, None);
        }
        out
    };
    egui::ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, page).inner
}
