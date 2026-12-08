//! Desktop Skia window runner and deterministic headless CPU-Skia verifier for the
//! `nativeview-adaptive-paint` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_adaptive_paint::{AdaptivePaint, SemanticTone, SystemColor};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use crate::app::{
    BRAND_CARD_TEST_ID, CANVAS_TEST_ID, FIXED_CARD_TEST_ID, LIGHT_CANVAS_BACKDROP,
    SANDBOX_CARD_TEST_ID, ShowcaseApp,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 920;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 620;

/// Minimal [`DesktopHostBridge`] for the standalone adaptive-paint showcase.
pub struct AdaptivePaintDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for AdaptivePaintDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptivePaintDesktopBridge {
    /// Creates a bridge backed by `CoreHostServices`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for AdaptivePaintDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary returned by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub adaptive_row_count: usize,
    pub canvas_diff_pixels: usize,
    pub brand_diff_pixels: usize,
    pub fixed_card_invariant: bool,
    pub sandbox_detached_on_fixed: bool,
}

fn text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    let id = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id `{test_id}`"))?;
    let row = surface
        .store()
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for `{test_id}`"))?;
    Ok(row.text().to_owned())
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return usize::MAX;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// Runs a headless CPU-Skia verification pass proving:
/// 1. Non-uniform CPU-Skia rendering on the showcase canvas.
/// 2. Real `AdaptivePaint` sparse rows attached on adaptive cards, `SystemColor` swatches, and
///    custom Light/Dark brand pair card, with **zero** `AdaptivePaint` row on `fixed-rgba-card`.
/// 3. Toggling Light -> Dark produces large measurable pixel divergence on canvas and brand card
///    while leaving `fixed-rgba-card` pixels byte-for-byte identical.
/// 4. Switching Precedence Sandbox to Tier 2 (`SemanticTone::Warning`) updates its `AdaptivePaint`
///    row fields, and switching to Tier 3 (`Fixed RGBA`) detaches its `AdaptivePaint` row cleanly.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();

    let mut frame_n = 1u64;
    let mut next_frame = || {
        let f = FrameId(frame_n);
        frame_n += 1;
        f
    };

    // 1. Render initial Light frame and inspect pixels + real NodeStore AdaptivePaint rows.
    let light_canvas = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        CANVAS_TEST_ID,
        0,
    )?;
    if !has_non_uniform_pixels(&light_canvas.rgba) {
        return Err("adaptive-paint-canvas rendered uniform pixels in Light mode".to_owned());
    }

    let light_brand = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        BRAND_CARD_TEST_ID,
        0,
    )?;
    // Inset by 14px so rounded-corner backdrop pixels outside the 12px border radius are excluded.
    let light_fixed = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        FIXED_CARD_TEST_ID,
        14,
    )?;

    let adaptive_row_count = surface.store().row_owners::<AdaptivePaint>().len();
    if adaptive_row_count < 12 {
        return Err(format!(
            "expected at least 12 sparse AdaptivePaint rows on mounted showcase, got {adaptive_row_count}"
        ));
    }

    let fixed_id = surface
        .store()
        .find_by_test_id(FIXED_CARD_TEST_ID)
        .ok_or_else(|| "missing fixed-rgba-card".to_owned())?;
    if surface.store().has::<AdaptivePaint>(fixed_id) {
        return Err("fixed-rgba-card must allocate 0 AdaptivePaint rows".to_owned());
    }

    let brand_id = surface
        .store()
        .find_by_test_id(BRAND_CARD_TEST_ID)
        .ok_or_else(|| "missing brand-pair-card".to_owned())?;
    let brand_ap = surface
        .store()
        .try_row::<AdaptivePaint>(brand_id)
        .ok_or_else(|| "brand-pair-card missing AdaptivePaint row".to_owned())?;
    if brand_ap.bg_system() != SystemColor::None || brand_ap.dark_bg().is_none() {
        return Err(format!(
            "brand-pair-card expected Tier 2 custom pair, got bg_system={:?} dark_bg={:?}",
            brand_ap.bg_system(),
            brand_ap.dark_bg(),
        ));
    }

    let accent_chip_id = surface
        .store()
        .find_by_test_id("swatch-chip-accent")
        .ok_or_else(|| "missing swatch-chip-accent".to_owned())?;
    let accent_ap = surface
        .store()
        .try_row::<AdaptivePaint>(accent_chip_id)
        .ok_or_else(|| "swatch-chip-accent missing AdaptivePaint row".to_owned())?;
    if accent_ap.bg_system() != SystemColor::Accent {
        return Err(format!(
            "swatch-chip-accent expected SystemColor::Accent, got {:?}",
            accent_ap.bg_system()
        ));
    }

    let sandbox_id = surface
        .store()
        .find_by_test_id(SANDBOX_CARD_TEST_ID)
        .ok_or_else(|| "missing precedence-sandbox-card".to_owned())?;
    let sandbox_ap = surface
        .store()
        .try_row::<AdaptivePaint>(sandbox_id)
        .ok_or_else(|| "precedence-sandbox-card missing initial AdaptivePaint row".to_owned())?;
    if sandbox_ap.bg_system() != SystemColor::SurfaceElevated {
        return Err(format!(
            "expected initial sandbox bg_system=SurfaceElevated, got {:?}",
            sandbox_ap.bg_system()
        ));
    }

    // 2. Toggle to Dark mode and verify measurable pixel divergence + fixed card invariance.
    press_test_id(&mut surface, "scheme-btn-dark")?;
    let dark_canvas = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        CANVAS_TEST_ID,
        0,
    )?;
    let dark_brand = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        BRAND_CARD_TEST_ID,
        0,
    )?;
    let dark_fixed = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        FIXED_CARD_TEST_ID,
        14,
    )?;

    let scheme_txt = text_of(&surface, "telemetry-scheme")?;
    if !scheme_txt.contains("Dark") {
        return Err(format!("expected Dark scheme telemetry, got `{scheme_txt}`"));
    }

    let canvas_diff_pixels = count_diff_pixels(&light_canvas.rgba, &dark_canvas.rgba);
    if canvas_diff_pixels < 10_000 {
        return Err(format!(
            "expected large Light-vs-Dark canvas pixel divergence, got {canvas_diff_pixels}"
        ));
    }
    let brand_diff_pixels = count_diff_pixels(&light_brand.rgba, &dark_brand.rgba);
    if brand_diff_pixels < 1_000 {
        return Err(format!(
            "expected measurable Light-vs-Dark pixel divergence on brand-pair-card, got {brand_diff_pixels}"
        ));
    }
    if light_fixed.rgba != dark_fixed.rgba {
        return Err("fixed-rgba-card pixels changed between Light and Dark mode".to_owned());
    }
    if surface.store().has::<AdaptivePaint>(fixed_id) {
        return Err("fixed-rgba-card unexpectedly attached AdaptivePaint in Dark mode".to_owned());
    }

    // 3. Switch sandbox to Tier 2 (Custom Pair) + SemanticTone::Warning and verify row update.
    press_test_id(&mut surface, "tier-btn-pair")?;
    press_test_id(&mut surface, "tone-btn-warning")?;
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        SANDBOX_CARD_TEST_ID,
        0,
    )?;
    let sandbox_pair = surface
        .store()
        .try_row::<AdaptivePaint>(sandbox_id)
        .ok_or_else(|| "sandbox missing AdaptivePaint in Tier 2".to_owned())?;
    if sandbox_pair.bg_system() != SystemColor::None || sandbox_pair.bg_tone() != SemanticTone::Warning {
        return Err(format!(
            "expected Tier 2 Warning pair on sandbox, got bg_system={:?} bg_tone={:?}",
            sandbox_pair.bg_system(),
            sandbox_pair.bg_tone(),
        ));
    }

    // 4. Switch sandbox to Tier 3 (Fixed RGBA) and verify sparse AdaptivePaint row detaches cleanly.
    let rows_before_fixed = surface.store().row_owners::<AdaptivePaint>().len();
    press_test_id(&mut surface, "tier-btn-fixed")?;
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        LIGHT_CANVAS_BACKDROP,
        SANDBOX_CARD_TEST_ID,
        0,
    )?;
    if surface.store().has::<AdaptivePaint>(sandbox_id) {
        return Err("switching sandbox to Tier 3 Fixed RGBA must detach AdaptivePaint row".to_owned());
    }
    let rows_after_fixed = surface.store().row_owners::<AdaptivePaint>().len();
    if rows_after_fixed >= rows_before_fixed {
        return Err(format!(
            "expected AdaptivePaint row count to drop after Tier 3 Fixed switch ({rows_before_fixed} -> {rows_after_fixed})"
        ));
    }

    // 5. Optional full-window PNG screenshot for visual inspection.
    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(AdaptivePaintDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        adaptive_row_count,
        canvas_diff_pixels,
        brand_diff_pixels,
        fixed_card_invariant: true,
        sandbox_detached_on_fixed: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Adaptive Paint Showcase".to_owned(),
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
        Arc::new(AdaptivePaintDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_verifies_skia_pixels_divergence_and_sparse_rows() {
        let report = run_headless_smoke(None).expect("headless smoke");
        assert!(report.adaptive_row_count >= 12);
        assert!(report.canvas_diff_pixels >= 10_000);
        assert!(report.brand_diff_pixels >= 1_000);
        assert!(report.fixed_card_invariant);
        assert!(report.sandbox_detached_on_fixed);
    }
}
