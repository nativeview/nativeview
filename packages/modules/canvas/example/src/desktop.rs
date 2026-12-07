//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Canvas showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    render_node_interior, render_reactive_headless_screenshot_with_bridge,
    run_reactive_app_with_bridge, CoreHostServices, DesktopHostBridge, DesktopHostError,
    DesktopPreviewOptions, HeadlessRgbaFrame, ShellSkiaBackend,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_canvas::parity::verify_canonical_parity_96x96;
use nativeview_canvas::Canvas;
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::CanvasScene;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 720;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 460;

/// Cropped straight RGBA8 pixel buffer for the laid-out `<Canvas>` node interior.
pub type CanvasFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`CanvasSkiaSystem`] on every Skia desktop surface.
pub struct CanvasDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for CanvasDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for CanvasDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(CanvasSkiaSystem::new());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub scenes_verified: usize,
    pub distinct_scene_frames: usize,
    pub final_generation: u32,
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-canvas`'s laid-out interior.
pub fn render_canvas_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<CanvasFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
        "showcase-canvas",
        0,
    )
}

/// Reads the live [`Canvas::generation`] value from the showcase canvas node.
pub fn canvas_generation(surface: &ReactiveSurface) -> Result<u32, String> {
    let node = surface
        .store()
        .get_by_test_id("showcase-canvas")
        .map_err(|err| format!("missing `showcase-canvas` node: {err}"))?;
    surface
        .store()
        .try_row::<Canvas>(node)
        .map(|row| row.generation())
        .ok_or_else(|| "missing `Canvas` table row on `showcase-canvas`".to_owned())
}

/// Executes a headless CPU-Skia verification pass cycling through all 4 scenes, validating the
/// cropped `<Canvas>` interior pixels (including canonical 96x96 parity probes), and stepping
/// ephemeral `DrawList` frames.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let mut frames: Vec<CanvasFrame> = Vec::with_capacity(CanvasScene::ALL.len());

    // Initial commit realizes all scene buttons before we press them.
    let initial =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial Primitives canvas interior rendered blank/uniform pixels".to_owned());
    }
    frames.push(initial);

    for scene in CanvasScene::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, scene.test_id())?;
        frame_id = frame_id.next();
        let canvas_frame = render_canvas_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&canvas_frame.rgba) {
            return Err(format!(
                "scene `{}` canvas interior rendered blank pixels",
                scene.label()
            ));
        }
        if scene == CanvasScene::Parity96 {
            verify_canonical_parity_96x96(|x, y| canvas_frame.pixel(x, y), 0)
                .map_err(|err| format!("Parity96 canvas interior probe failed: {err}"))?;
        }
        frames.push(canvas_frame);
    }

    let mut distinct = 0usize;
    for (idx, frame) in frames.iter().enumerate() {
        if !frames[..idx].iter().any(|prev| prev.rgba == frame.rgba) {
            distinct += 1;
        }
    }
    if distinct != CanvasScene::ALL.len() {
        return Err(format!(
            "expected {} distinct rendered canvas interior frames, got {distinct}",
            CanvasScene::ALL.len()
        ));
    }

    // Verify ephemeral generation bump updates the canvas interior pixels directly.
    let gen_before = canvas_generation(&surface)?;
    press_test_id(&mut surface, "step-phase-btn")?;
    frame_id = frame_id.next();
    let after_step =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    let gen_after = canvas_generation(&surface)?;
    if gen_after <= gen_before {
        return Err(format!(
            "expected Canvas::generation to increment ({gen_before} -> {gen_after})"
        ));
    }
    if frames.last().is_some_and(|prev| prev.rgba == after_step.rgba) {
        return Err("stepping frame did not change canvas interior pixels".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(CanvasDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        scenes_verified: CanvasScene::ALL.len(),
        distinct_scene_frames: distinct,
        final_generation: gen_after,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Canvas Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window.
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        default_window_options(),
        Arc::new(CanvasDesktopBridge::new()),
        ShowcaseApp::new,
    )
}
