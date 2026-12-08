//! Desktop Skia window runner and headless CPU-Skia verifier for the charts showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_charts::ChartKind;
use nativeview_charts_skia::ChartSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{ALL_CHART_KINDS, PalettePreset, kind_label, kind_test_id};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 492;

/// Cropped straight RGBA8 pixel buffer for the laid-out `<Chart>` node interior.
pub type ChartFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`ChartSkiaSystem`] on every Skia desktop surface.
pub struct ChartDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for ChartDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ChartDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for ChartDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(ChartSkiaSystem);
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub kinds_verified: usize,
    pub distinct_kind_frames: usize,
    pub log10_updated: bool,
    pub palette_updated: bool,
    pub data_updated: bool,
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-chart`'s laid-out interior.
pub fn render_chart_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<ChartFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
        "showcase-chart",
        0,
    )
}

/// Executes a headless CPU-Skia verification pass cycling through all 7 chart kinds, `Log10`
/// Y-axis toggle, palette swap, and live data perturbation on strictly cropped chart pixels.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // Non-vacuous check: without `ChartSkiaSystem`, cropped chart interior must be uniform/blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_chart_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if has_non_uniform_pixels(&blank.rgba) {
            return Err("cropped chart interior was non-blank without ChartSkiaSystem".to_owned());
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ChartSkiaSystem);

    let mut frame_id = FrameId(1);
    let mut frames: Vec<ChartFrame> = Vec::with_capacity(ALL_CHART_KINDS.len());

    let initial =
        render_chart_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial Line chart interior rendered blank pixels".to_owned());
    }
    frames.push(initial);

    for kind in ALL_CHART_KINDS.into_iter().skip(1) {
        press_test_id(&mut surface, kind_test_id(kind))?;
        frame_id = frame_id.next();
        let frame = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "chart kind `{}` rendered blank interior pixels",
                kind_label(kind)
            ));
        }
        frames.push(frame);
    }

    let mut distinct = 0usize;
    for (idx, frame) in frames.iter().enumerate() {
        if !frames[..idx].iter().any(|prev| prev.rgba == frame.rgba) {
            distinct += 1;
        }
    }
    if distinct != ALL_CHART_KINDS.len() {
        return Err(format!(
            "expected {} distinct rendered chart interior frames, got {distinct}",
            ALL_CHART_KINDS.len()
        ));
    }

    // Switch back to Line and verify Linear -> Log10 updates cropped interior pixels.
    press_test_id(&mut surface, kind_test_id(ChartKind::Line))?;
    frame_id = frame_id.next();
    let linear_line =
        render_chart_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;

    press_test_id(&mut surface, "toggle-scale-btn")?;
    frame_id = frame_id.next();
    let log10_line =
        render_chart_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if log10_line.rgba == linear_line.rgba {
        return Err("toggling Y-axis scale to Log10 did not change chart interior pixels".to_owned());
    }

    // Verify palette switch (Dark -> Light) updates chart interior pixels.
    press_test_id(&mut surface, PalettePreset::Light.test_id())?;
    frame_id = frame_id.next();
    let light_line =
        render_chart_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if light_line.rgba == log10_line.rgba {
        return Err("switching palette to Light did not change chart interior pixels".to_owned());
    }

    // Verify live data perturbation updates chart interior pixels.
    press_test_id(&mut surface, "perturb-data-btn")?;
    frame_id = frame_id.next();
    let perturbed =
        render_chart_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if perturbed.rgba == light_line.rgba {
        return Err("updating dataset did not change chart interior pixels".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(ChartDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        kinds_verified: ALL_CHART_KINDS.len(),
        distinct_kind_frames: distinct,
        log10_updated: true,
        palette_updated: true,
        data_updated: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Charts Showcase".to_owned(),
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
        Arc::new(ChartDesktopBridge::new()),
        ShowcaseApp::new,
    )
}
