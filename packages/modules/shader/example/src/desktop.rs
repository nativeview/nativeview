//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Shader showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, has_non_uniform_pixels, press_test_id,
    render_node_interior, render_reactive_headless_screenshot_with_bridge,
    run_reactive_app_with_bridge,
};
use nativeview_shader_skia::ShaderSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::ShaderMode;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 680;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 460;

/// Minimal [`DesktopHostBridge`] registering [`ShaderSkiaSystem`] on every Skia desktop surface.
pub struct ShaderDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for ShaderDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for ShaderDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(ShaderSkiaSystem::new());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub modes_verified: usize,
    pub distinct_mode_frames: usize,
}

/// Renders `surface` and crops straight RGBA8 output to `showcase-shader`'s interior.
pub fn render_shader_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<HeadlessRgbaFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(11, 17, 32),
        "showcase-shader",
        0,
    )
}

/// Verifies all 6 shader modes (5 built-in presets + custom SkSL) headlessly on CPU Skia.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ShaderSkiaSystem::new());

    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(ShaderMode::ALL.len());

    for (idx, mode) in ShaderMode::ALL.into_iter().enumerate() {
        if idx > 0 {
            press_test_id(&mut surface, mode.test_id())?;
        }
        let frame = render_shader_interior(
            &mut surface,
            &mut backend,
            FrameId((idx as u64) + 1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("mode {:?} rendered uniform pixels", mode));
        }
        frames.push(frame.rgba);
    }

    let mut distinct = 0usize;
    for (i, a) in frames.iter().enumerate() {
        if !frames[..i].iter().any(|b| b == a) {
            distinct += 1;
        }
    }
    if distinct < ShaderMode::ALL.len() {
        return Err(format!(
            "expected {} distinct mode frames, got {distinct}",
            ShaderMode::ALL.len()
        ));
    }

    if let Some(path) = screenshot {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(ShaderDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("headless screenshot failed: {err}"))?;
    }

    Ok(SmokeReport {
        modes_verified: ShaderMode::ALL.len(),
        distinct_mode_frames: distinct,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Shader Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Opens the interactive desktop Skia window running [`ShowcaseApp`].
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        default_window_options(),
        Arc::new(ShaderDesktopBridge::new()),
        ShowcaseApp::new,
    )
}
