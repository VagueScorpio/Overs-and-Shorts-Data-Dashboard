// No console window behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::{Duration, Instant};

use eframe::egui;
use over_short_dashboard::{Dashboard, folder};

const TITLE: &str = "Overs and Shorts Data Dashboard";

fn main() {
    // DirectX 12 only. Windows has a software version of it for a PC with no
    // graphics card. Left alone, the app would also start the Vulkan and OpenGL
    // drivers, which it does not need and which can crash.
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
    }
    let options = eframe::NativeOptions {
        wgpu_options,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([800.0, 480.0])
            .with_icon(icon()),
        centered: true,
        ..Default::default()
    };
    let started = eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            Ok(Box::new(Window {
                dashboard: Dashboard::start(folder::beside_exe(), &cc.egui_ctx),
                opened: Instant::now(),
            }))
        }),
    );
    if let Err(e) = started {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(TITLE)
            .set_description(format!("The app window could not open.\n\n{e}"))
            .show();
    }
}

struct Window {
    dashboard: Dashboard,
    opened: Instant,
}

impl eframe::App for Window {
    /// Also called while the window is minimized, so the app can lock itself.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.dashboard.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Windows ignores a title bar color set before the window is showing,
        // which left white text on a white bar in the dark theme. Showing it can
        // take a while, so set it again for the first two seconds.
        if self.opened.elapsed() < Duration::from_secs(2) {
            let dark = ui.visuals().dark_mode;
            let theme = if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light };
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        self.dashboard.show(ui);
        self.dashboard.open_dialog(frame, ui.ctx());
    }

    fn on_exit(&mut self) {
        self.dashboard.close();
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
