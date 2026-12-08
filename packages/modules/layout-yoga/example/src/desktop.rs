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
use crate::state::{PARITY_TOLERANCE_PX, ParityPreset, ScalePreset, compute_parity};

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
/// 1. Non-uniform rendering across all 4 interactive presets.
/// 2. Pairwise distinct rendered pixels when switching between presets.
/// 3. Exact Taffy-vs-Yoga parity (`max_delta_px < 0.5`) across all 4 presets at 1x and 2x DPR
///    when `YogaLayoutEngine::new().is_ok()`, or clean `YogaUnavailableError` fallback otherwise.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 17, 32);

    let mut frame_id = FrameId(1);
    let mut preset_frames = Vec::with_capacity(ParityPreset::ALL.len());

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
                "preset `{}` rendered uniform pixels",
                preset.label()
            ));
        }
        preset_frames.push(frame);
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
        }
    }

    let yoga_available = YogaLayoutEngine::new().is_ok();
    let mut worst_max_delta_px: Option<f32> = None;
    for preset in ParityPreset::ALL {
        for scale in ScalePreset::ALL {
            let snap = compute_parity(preset, scale);
            if yoga_available {
                let delta = snap.max_delta_px.ok_or_else(|| {
                    format!(
                        "Yoga engine available but `{}` ({}) reported no delta",
                        preset.label(),
                        scale.label()
                    )
                })?;
                if !delta.is_finite() || delta >= PARITY_TOLERANCE_PX {
                    return Err(format!(
                        "Taffy-vs-Yoga parity failed for `{}` ({}): max_delta_px={delta:.3} >= {PARITY_TOLERANCE_PX}",
                        preset.label(),
                        scale.label()
                    ));
                }
                worst_max_delta_px = Some(worst_max_delta_px.map_or(delta, |cur| cur.max(delta)));
            } else if snap.yoga_status.is_available() {
                return Err(format!(
                    "expected YogaUnavailableError fallback for `{}`",
                    preset.label()
                ));
            }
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
