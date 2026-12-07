//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Blur showcase.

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
use nativeview_blur_skia::BlurSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::BlurShowcaseApp;
use crate::state::{ALL_MATERIALS, BlurTint, material_test_id};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 580;

/// Minimal [`DesktopHostBridge`] registering [`BlurSkiaSystem`] on every Skia desktop surface.
pub struct BlurDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for BlurDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl BlurDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for BlurDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(BlurSkiaSystem::new());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub materials_verified: usize,
    pub distinct_material_frames: usize,
    pub tint_frames_distinct: usize,
}

/// Renders `surface` and crops straight RGBA8 output to `blur-surface-card`'s interior.
pub fn render_blur_card_interior(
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
        "blur-surface-card",
        0,
    )
}

/// Verifies all 6 [`nativeview_blur::BlurMaterial`] presets and tint overlays headlessly on CPU Skia.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, BlurShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(BlurSkiaSystem::new());

    // Render initial frame first so semantic test_id nodes exist for interaction dispatch.
    let mut frame_num = 1u64;
    let _ = render_blur_card_interior(
        &mut surface,
        &mut backend,
        FrameId(frame_num),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;

    let mut material_frames: Vec<Vec<u8>> = Vec::with_capacity(ALL_MATERIALS.len());
    for material in ALL_MATERIALS {
        press_test_id(&mut surface, material_test_id(material))?;
        frame_num += 1;
        let frame = render_blur_card_interior(
            &mut surface,
            &mut backend,
            FrameId(frame_num),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("material {:?} rendered uniform pixels", material));
        }
        material_frames.push(frame.rgba);
    }

    let mut distinct_materials = 0usize;
    for (i, a) in material_frames.iter().enumerate() {
        if !material_frames[..i].iter().any(|b| b == a) {
            distinct_materials += 1;
        }
    }
    if distinct_materials < ALL_MATERIALS.len() {
        return Err(format!(
            "expected {} distinct material frames, got {distinct_materials}",
            ALL_MATERIALS.len()
        ));
    }

    let mut tint_frames: Vec<Vec<u8>> = Vec::with_capacity(BlurTint::ALL.len());
    for tint in BlurTint::ALL {
        press_test_id(&mut surface, tint.test_id())?;
        frame_num += 1;
        let frame = render_blur_card_interior(
            &mut surface,
            &mut backend,
            FrameId(frame_num),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        tint_frames.push(frame.rgba);
    }
    let mut distinct_tints = 0usize;
    for (i, a) in tint_frames.iter().enumerate() {
        if !tint_frames[..i].iter().any(|b| b == a) {
            distinct_tints += 1;
        }
    }
    if distinct_tints < BlurTint::ALL.len() {
        return Err(format!(
            "expected {} distinct tint frames, got {distinct_tints}",
            BlurTint::ALL.len()
        ));
    }

    if let Some(path) = screenshot {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(BlurDesktopBridge::new()),
            BlurShowcaseApp::new,
        )
        .map_err(|err| format!("headless screenshot failed: {err}"))?;
    }

    Ok(SmokeReport {
        materials_verified: ALL_MATERIALS.len(),
        distinct_material_frames: distinct_materials,
        tint_frames_distinct: distinct_tints,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Blur Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Opens the interactive desktop Skia window running [`BlurShowcaseApp`].
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        default_window_options(),
        Arc::new(BlurDesktopBridge::new()),
        BlurShowcaseApp::new,
    )
}
