//! Desktop Skia window runner and headless CPU-Skia pixel + parity smoke verifier.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{
    FRACTIONAL_PARITY_TOLERANCE_PX, PARITY_TOLERANCE_PX, ParityPreset, ScalePreset, compute_parity,
    max_dpr_rounding_shift,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 924;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 688;

/// Minimal [`DesktopHostBridge`] for the standalone layout-yoga parity showcase.
pub struct LayoutYogaDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for LayoutYogaDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutYogaDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for LayoutYogaDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq)]
pub struct SmokeReport {
    pub presets_verified: usize,
    pub min_preset_diff_pixels: usize,
    pub yoga_available: bool,
    pub worst_max_delta_px: Option<f32>,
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

/// Runs headless CPU-Skia verification asserting:
/// 1. Non-uniform rendering across all 4 interactive presets on both `comparison-stage` and
///    `stage-yoga` (cropped strictly inside the border/radius).
/// 2. Pairwise distinct rendered pixels when switching between presets (including on `stage-yoga`
///    when RN Yoga is active).
/// 3. Interactive `dpr-2x` toggle updates rendered pixels and produces genuinely distinct 1x vs 2x
///    rounded rects on `AspectRatioClamps`.
/// 4. Strict Taffy-vs-Yoga parity with zero missing tracked node rects across all 4 presets at 1x
///    and 2x DPR (`max_delta_px < 0.5`, and `<= 0.01` on fractional `AspectRatioClamps`) when
///    `YogaLayoutEngine::new().is_ok()`, or clean `YogaUnavailableError` fallback otherwise.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 17, 32);
    let yoga_available = YogaLayoutEngine::new().is_ok();

    let mut frame_id = FrameId(1);
    let mut preset_frames = Vec::with_capacity(ParityPreset::ALL.len());
    let mut yoga_stage_frames = Vec::with_capacity(ParityPreset::ALL.len());

    for (idx, preset) in ParityPreset::ALL.into_iter().enumerate() {
        if idx > 0 {
            press_test_id(&mut surface, preset.test_id())?;
            frame_id = frame_id.next();
        }
        let frame = render_node_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "comparison-stage",
            0,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "preset `{}` rendered uniform pixels on comparison-stage",
                preset.label()
            ));
        }
        preset_frames.push(frame);

        frame_id = frame_id.next();
        let yoga_stage = render_node_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "stage-yoga",
            8,
        )?;
        if !has_non_uniform_pixels(&yoga_stage.rgba) {
            return Err(format!(
                "preset `{}` rendered uniform pixels on stage-yoga",
                preset.label()
            ));
        }
        yoga_stage_frames.push(yoga_stage);
    }

    let mut min_preset_diff_pixels = usize::MAX;
    for i in 0..preset_frames.len() {
        for j in (i + 1)..preset_frames.len() {
            let diff = diff_pixel_count(&preset_frames[i].rgba, &preset_frames[j].rgba);
            min_preset_diff_pixels = min_preset_diff_pixels.min(diff);
            if diff < 500 {
                return Err(format!(
                    "presets `{}` and `{}` differed by only {diff} pixels (expected >= 500)",
                    ParityPreset::ALL[i].label(),
                    ParityPreset::ALL[j].label(),
                ));
            }
            if yoga_available {
                let y_diff = diff_pixel_count(&yoga_stage_frames[i].rgba, &yoga_stage_frames[j].rgba);
                if y_diff < 250 {
                    return Err(format!(
                        "stage-yoga presets `{}` and `{}` differed by only {y_diff} pixels (expected >= 250)",
                        ParityPreset::ALL[i].label(),
                        ParityPreset::ALL[j].label(),
                    ));
                }
            }
        }
    }

    // Exercise interactive 1x -> 2x DPR toggle on the fractional AspectRatioClamps preset.
    press_test_id(&mut surface, ParityPreset::AspectRatioClamps.test_id())?;
    frame_id = frame_id.next();
    let table_1x = render_node_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "delta-table",
        4,
    )?;
    press_test_id(&mut surface, ScalePreset::TwoX.test_id())?;
    frame_id = frame_id.next();
    let table_2x = render_node_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "delta-table",
        4,
    )?;
    let dpr_table_diff = diff_pixel_count(&table_1x.rgba, &table_2x.rgba);
    if dpr_table_diff < 20 {
        return Err(format!(
            "clicking dpr-2x on AspectRatioClamps changed only {dpr_table_diff} delta-table pixels (expected >= 20)"
        ));
    }
    frame_id = frame_id.next();
    let yoga_stage_2x = render_node_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "stage-yoga",
        8,
    )?;
    if !has_non_uniform_pixels(&yoga_stage_2x.rgba) {
        return Err("stage-yoga rendered uniform pixels after switching to dpr-2x".to_owned());
    }

    let mut worst_max_delta_px: Option<f32> = None;
    for preset in ParityPreset::ALL {
        for scale in ScalePreset::ALL {
            let snap = compute_parity(preset, scale);
            if snap.nodes.is_empty() {
                return Err(format!("`{}` produced zero tracked nodes", preset.label()));
            }
            for node in &snap.nodes {
                if node.taffy.is_none() {
                    return Err(format!(
                        "`{}` ({}) missing Taffy rect for `{}`",
                        preset.label(),
                        scale.label(),
                        node.label
                    ));
                }
            }
            if yoga_available {
                if !snap.yoga_status.is_available() {
                    return Err(format!(
                        "Yoga engine available but `{}` ({}) reported unavailable",
                        preset.label(),
                        scale.label()
                    ));
                }
                for node in &snap.nodes {
                    if node.yoga.is_none() || node.delta_px.is_none() {
                        return Err(format!(
                            "`{}` ({}) missing Yoga rect for `{}`",
                            preset.label(),
                            scale.label(),
                            node.label
                        ));
                    }
                }
                let delta = snap.max_delta_px.ok_or_else(|| {
                    format!(
                        "Yoga engine available but `{}` ({}) reported no delta",
                        preset.label(),
                        scale.label()
                    )
                })?;
                if !snap.within_tolerance() {
                    return Err(format!(
                        "Taffy-vs-Yoga parity failed for `{}` ({}): max_delta_px={delta:.3} >= {PARITY_TOLERANCE_PX}",
                        preset.label(),
                        scale.label()
                    ));
                }
                if preset == ParityPreset::AspectRatioClamps
                    && delta > FRACTIONAL_PARITY_TOLERANCE_PX
                {
                    return Err(format!(
                        "Taffy-vs-Yoga fractional parity failed for `{}` ({}): max_delta_px={delta:.3} > {FRACTIONAL_PARITY_TOLERANCE_PX}",
                        preset.label(),
                        scale.label()
                    ));
                }
                worst_max_delta_px = Some(worst_max_delta_px.map_or(delta, |cur| cur.max(delta)));
            } else {
                if snap.yoga_status.is_available() {
                    return Err(format!(
                        "expected YogaUnavailableError fallback for `{}`",
                        preset.label()
                    ));
                }
                for node in &snap.nodes {
                    if node.yoga.is_some() || node.delta_px.is_some() {
                        return Err(format!(
                            "`{}` ({}) unexpectedly produced Yoga rect when unavailable",
                            preset.label(),
                            scale.label()
                        ));
                    }
                }
            }
        }
    }

    let (taffy_dpr_shift, yoga_dpr_shift) = max_dpr_rounding_shift(ParityPreset::AspectRatioClamps)?;
    if taffy_dpr_shift < 0.25 {
        return Err(format!(
            "AspectRatioClamps 1x vs 2x Taffy rect shift was only {taffy_dpr_shift:.3}px (expected >= 0.25px)"
        ));
    }
    if yoga_available {
        let y_shift = yoga_dpr_shift.ok_or_else(|| {
            "AspectRatioClamps missing Yoga 1x vs 2x DPR shift when Yoga available".to_owned()
        })?;
        if y_shift < 0.25 {
            return Err(format!(
                "AspectRatioClamps 1x vs 2x Yoga rect shift was only {y_shift:.3}px (expected >= 0.25px)"
            ));
        }
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(LayoutYogaDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        presets_verified: ParityPreset::ALL.len(),
        min_preset_diff_pixels,
        yoga_available,
        worst_max_delta_px,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Layout-Yoga Parity Comparator".to_owned(),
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
        Arc::new(LayoutYogaDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_skia_smoke_verifies_presets_and_taffy_yoga_parity() {
        let report = run_headless_smoke(None).expect("headless Skia smoke");
        assert_eq!(report.presets_verified, 4);
        assert!(report.min_preset_diff_pixels >= 500);
        if YogaLayoutEngine::is_available() {
            assert!(report.yoga_available);
            assert!(
                report
                    .worst_max_delta_px
                    .is_some_and(|d| d < PARITY_TOLERANCE_PX)
            );
        } else {
            assert!(!report.yoga_available);
            assert!(report.worst_max_delta_px.is_none());
        }
    }
}
