//! Drawing for the test windows.

use eframe::egui::mutex::RwLock;
use eframe::egui_wgpu::{RenderState, Renderer, RendererOptions, WgpuSetup};
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};
use std::sync::{Arc, OnceLock};

/// All test windows share one graphics device. Opening one each, on several
/// threads at once, crashed inside AMD's OpenGL and DirectX drivers.
pub fn graphics() -> WgpuTestRenderer {
    static SHARED: OnceLock<RenderState> = OnceLock::new();
    let options = RendererOptions::PREDICTABLE;
    let shared = SHARED.get_or_init(|| {
        let mut setup = default_wgpu_setup();
        if let WgpuSetup::CreateNew(new) = &mut setup {
            new.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
        create_render_state(setup, options)
    });
    let renderer = Renderer::new(&shared.device, shared.target_format, options);
    WgpuTestRenderer::from_render_state(RenderState { renderer: Arc::new(RwLock::new(renderer)), ..shared.clone() })
}
