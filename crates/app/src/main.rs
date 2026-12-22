// No console window behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use over_short_dashboard::{Dashboard, folder};

const TITLE: &str = "Overs and Shorts Data Dashboard";

fn main() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([720.0, 480.0])
            .with_icon(icon()),
        ..Default::default()
    };
    let started = eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| Ok(Box::new(Window(Dashboard::start(folder::beside_exe(), &cc.egui_ctx))))),
    );
    if let Err(e) = started {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(TITLE)
            .set_description(format!("The app window could not open.\n\n{e}"))
            .show();
    }
}

struct Window(Dashboard);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.show(ui);
    }
}

/// A green bar up and a red bar down: over and short.
fn icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = vec![0; N * N * 4];
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % N, i / N);
        let color = match (x, y) {
            (12..=27, 8..=31) => [46, 125, 50, 255],
            (36..=51, 32..=55) => [198, 40, 40, 255],
            (6..=57, 30..=33) => [120, 120, 120, 255],
            _ => continue,
        };
        *px = color;
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}
