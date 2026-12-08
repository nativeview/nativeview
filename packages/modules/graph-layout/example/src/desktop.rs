//! Desktop Skia window runner and headless CPU-Skia pixel smoke verifier for the graph layout
//! showcase.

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
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{GraphPreset, ViewMode};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 772;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 572;

/// Cropped straight RGBA8 pixel buffer for the laid-out graph viewport interior.
pub type GraphFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`SvgSkiaSystem`] on every Skia desktop surface.
pub struct GraphLayoutDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for GraphLayoutDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphLayoutDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for GraphLayoutDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(SvgSkiaSystem);
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub presets_verified: usize,
    pub bare_vs_svg_diff_pixels: usize,
    pub overview_vs_focus_diff_pixels: usize,
    pub shortest_path_diff_pixels: usize,
    pub hops_diff_pixels: usize,
}

/// Counts how many RGBA pixels differ between two equal-sized frames.
#[must_use]
pub fn diff_pixel_count(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-svg`'s laid-out interior.
pub fn render_graph_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<GraphFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(11, 17, 32),
        "showcase-svg",
        0,
    )
}

/// Executes a headless CPU-Skia verification pass asserting:
/// 1. Non-vacuous SVG vector rendering (`SvgSkiaSystem` adds thousands of pixels over bare backend).
/// 2. Non-uniform, pairwise-distinct pixels across all 3 graph presets (`Engine DAG`,
///    `Microservices Mesh`, `Org Tree`).
/// 3. Measurable pixel difference between `Overview` and `Focus (Sugiyama)` modes.
/// 4. Measurable pixel difference when changing Sugiyama `k`-hop depth (`k=1` vs `k=2`).
/// 5. Measurable pixel difference when toggling `Shortest Path` highlighting.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // 1. Non-vacuity baseline without `SvgSkiaSystem`
    let bare_frame = {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        render_graph_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);

    let mut frame_id = FrameId(1);
    let engine_overview =
        render_graph_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&engine_overview.rgba) {
        return Err("initial Engine DAG Overview rendered uniform pixels".to_owned());
    }
    let bare_vs_svg_diff_pixels = diff_pixel_count(&bare_frame.rgba, &engine_overview.rgba);
    if bare_vs_svg_diff_pixels < 1_000 {
        return Err(format!(
            "expected SvgSkiaSystem to paint >= 1000 vector pixels over bare backend, got {bare_vs_svg_diff_pixels}"
        ));
    }

    // 2. Verify all 3 presets in Overview mode are non-uniform and pairwise distinct.
    let mut preset_frames = vec![engine_overview.clone()];
    for preset in GraphPreset::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, preset.test_id())?;
        frame_id = frame_id.next();
        let frame = render_graph_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "preset `{}` rendered uniform pixels",
                preset.label()
            ));
        }
        preset_frames.push(frame);
    }

    for i in 0..preset_frames.len() {
        for j in (i + 1)..preset_frames.len() {
            let diff = diff_pixel_count(&preset_frames[i].rgba, &preset_frames[j].rgba);
            if diff < 500 {
                return Err(format!(
                    "presets `{}` and `{}` differed by only {diff} pixels (expected >= 500)",
                    GraphPreset::ALL[i].label(),
                    GraphPreset::ALL[j].label(),
                ));
            }
        }
    }

    // Return to Engine DAG Overview before comparing Overview vs Focus (Sugiyama) and Shortest Path.
    press_test_id(&mut surface, GraphPreset::EngineDag.test_id())?;
    frame_id = frame_id.next();
    let overview_path_on =
        render_graph_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;

    // 3. Toggle Shortest Path Off and assert measurable pixel difference.
    press_test_id(&mut surface, "toggle-path-btn")?;
    frame_id = frame_id.next();
    let overview_path_off =
        render_graph_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    let shortest_path_diff_pixels =
        diff_pixel_count(&overview_path_on.rgba, &overview_path_off.rgba);
    if shortest_path_diff_pixels < 100 {
        return Err(format!(
            "toggling Shortest Path changed only {shortest_path_diff_pixels} pixels (expected >= 100)"
        ));
    }

    // Turn Shortest Path back On and switch to Focus (Sugiyama).
    press_test_id(&mut surface, "toggle-path-btn")?;
    press_test_id(&mut surface, ViewMode::Focus.test_id())?;
    frame_id = frame_id.next();
    let focus_k2 =
        render_graph_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&focus_k2.rgba) {
        return Err("Focus (Sugiyama) mode rendered uniform pixels".to_owned());
    }
    let overview_vs_focus_diff_pixels = diff_pixel_count(&overview_path_on.rgba, &focus_k2.rgba);
    if overview_vs_focus_diff_pixels < 1_000 {
        return Err(format!(
            "Overview vs Focus (Sugiyama) differed by only {overview_vs_focus_diff_pixels} pixels (expected >= 1000)"
        ));
    }

    // 4. Switch Sugiyama hops k=2 -> k=1 and verify measurable pixel difference.
    press_test_id(&mut surface, "hops-btn-1")?;
    frame_id = frame_id.next();
    let focus_k1 =
        render_graph_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    let hops_diff_pixels = diff_pixel_count(&focus_k2.rgba, &focus_k1.rgba);
    if hops_diff_pixels < 200 {
        return Err(format!(
            "switching Focus hops k=2 -> k=1 changed only {hops_diff_pixels} pixels (expected >= 200)"
        ));
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(GraphLayoutDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        presets_verified: GraphPreset::ALL.len(),
        bare_vs_svg_diff_pixels,
        overview_vs_focus_diff_pixels,
        shortest_path_diff_pixels,
        hops_diff_pixels,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Graph Layout Showcase".to_owned(),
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
        Arc::new(GraphLayoutDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_skia_smoke_verifies_presets_modes_hops_and_shortest_path() {
        let report = run_headless_smoke(None).expect("headless Skia smoke");
        assert_eq!(report.presets_verified, 3);
        assert!(report.bare_vs_svg_diff_pixels >= 1_000);
        assert!(report.overview_vs_focus_diff_pixels >= 1_000);
        assert!(report.shortest_path_diff_pixels >= 100);
        assert!(report.hops_diff_pixels >= 200);
    }
}
