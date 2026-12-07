//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Canvas showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_backend_skia_desktop::{
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    ShellSkiaBackend,
};
use nativeview_canvas::Canvas;
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::create_showcase_surface;
use crate::state::ShowcaseScene;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 720;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 460;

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

/// Commits `surface` into a CPU Skia backend with [`CanvasSkiaSystem`] and returns tight RGBA8
/// pixels (`width * height * 4` bytes).
pub fn render_surface_rgba(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: width as f32,
            height: height as f32,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(frame_id, backend)
        .map_err(|err| format!("commit frame {}: {err}", frame_id.0))?;

    let mut cpu = CpuSkiaSurface::new(width, height)
        .map_err(|err| format!("create CpuSkiaSurface({width}x{height}): {err}"))?;
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(
        scene,
        1.0,
        ColorRgba::rgb(15, 23, 42),
        Some((surface.store(), registry)),
    )
    .map_err(|err| format!("render Skia scene: {err}"))?;

    let mut buf = PixelBuffer::new_transparent_rgba(width, height);
    cpu.copy_to_pixel_buffer(&mut buf)
        .map_err(|err| format!("readback PixelBuffer: {err}"))?;
    Ok(buf.to_rgba8())
}

/// Dispatches a press event to the UI node identified by `test_id`.
pub fn press_test_id(surface: &mut ReactiveSurface, test_id: &str) -> Result<(), String> {
    let node = surface
        .store()
        .get_by_test_id(test_id)
        .map_err(|err| format!("missing node with test_id `{test_id}`: {err}"))?;
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, node, TimestampUs::ZERO, 4.0, 4.0);
    surface.dispatch_events(batch.as_validated());
    Ok(())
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

/// Returns `true` when `rgba` contains at least two distinct pixel colors (proving non-blank paint).
#[must_use]
pub fn has_non_uniform_pixels(rgba: &[u8]) -> bool {
    let (pixels, _) = rgba.as_chunks::<4>();
    let Some((first, rest)) = pixels.split_first() else {
        return false;
    };
    rest.iter().any(|px| px != first)
}

/// Executes a headless CPU-Skia verification pass cycling through all 4 scenes, toggling clip/zoom,
/// and stepping ephemeral `DrawList` frames, optionally saving a screenshot via `skia-desktop`.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(ShowcaseScene::ALL.len());

    // Initial commit realizes all scene buttons before we press them.
    let initial_pixels =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&initial_pixels) {
        return Err("initial Primitives scene rendered blank/uniform pixels".to_owned());
    }
    frames.push(initial_pixels);

    for scene in ShowcaseScene::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, scene.test_id())?;
        frame_id = frame_id.next();
        let pixels = render_surface_rgba(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&pixels) {
            return Err(format!("scene `{}` rendered blank pixels", scene.label()));
        }
        frames.push(pixels);
    }

    let mut distinct = 0usize;
    for (idx, frame) in frames.iter().enumerate() {
        if !frames[..idx].iter().any(|prev| prev == frame) {
            distinct += 1;
        }
    }
    if distinct != ShowcaseScene::ALL.len() {
        return Err(format!(
            "expected {} distinct rendered scene frames, got {distinct}",
            ShowcaseScene::ALL.len()
        ));
    }

    // Verify ephemeral generation bump updates pixels.
    let gen_before = canvas_generation(&surface)?;
    press_test_id(&mut surface, "step-phase-btn")?;
    frame_id = frame_id.next();
    let after_step =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    let gen_after = canvas_generation(&surface)?;
    if gen_after <= gen_before {
        return Err(format!(
            "expected Canvas::generation to increment ({gen_before} -> {gen_after})"
        ));
    }
    if frames.last().is_some_and(|prev| prev == &after_step) {
        return Err("stepping frame did not change rasterized pixels".to_owned());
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
        scenes_verified: ShowcaseScene::ALL.len(),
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
