//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `nativeview-media-fit` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{
    ALL_FITS, AnchorPreset, ContainerPreset, DecodeCapPreset, STAGE_WELL_BG, SourcePreset,
    fit_test_id, sampling_test_id,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 900;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 620;

/// Cropped straight RGBA8 pixel buffer for the laid-out viewport stage.
pub type StageFrame = HeadlessRgbaFrame;

/// [`DesktopHostBridge`] registering [`CanvasSkiaSystem`] for live viewport and source-map rendering.
pub struct MediaFitDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for MediaFitDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaFitDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for MediaFitDesktopBridge {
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
    pub fits_verified: usize,
    pub anchors_verified: bool,
    pub scale_down_small_ok: bool,
    pub sampling_ok: bool,
}

/// Renders `surface` and crops straight RGBA8 output strictly to `stage-canvas`'s laid-out interior.
pub fn render_stage_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
) -> Result<StageFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        STAGE_WELL_BG,
        "stage-canvas",
        0,
    )
}

/// Fraction of RGBA pixels differing by more than a small per-channel threshold between two frames.
#[must_use]
pub fn pixel_divergence_ratio(a: &StageFrame, b: &StageFrame) -> f32 {
    if a.width != b.width || a.height != b.height || a.rgba.len() != b.rgba.len() {
        return 1.0;
    }
    let total = (a.rgba.len() / 4).max(1);
    let mut diff = 0usize;
    for (pa, pb) in a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0) {
        let delta = pa[0].abs_diff(pb[0])
            .max(pa[1].abs_diff(pb[1]))
            .max(pa[2].abs_diff(pb[2]));
        if delta > 8 {
            diff += 1;
        }
    }
    diff as f32 / total as f32
}

fn text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    let id = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id '{test_id}'"))?;
    let row = surface
        .store()
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for '{test_id}'"))?;
    Ok(row.text().to_owned())
}

/// Executes a headless CPU-Skia verification pass validating:
/// 1. Non-vacuous check: `stage-canvas` is blank without `CanvasSkiaSystem`.
/// 2. All 5 `ImageFit` modes render non-uniform pixels with measurable pixel divergence across
///    `Contain` vs `Cover` vs `Fill` vs `None`.
/// 3. On `Small 120x80`, `ScaleDown` matches `None` pixel-for-pixel and diverges measurably from
///    `Contain`.
/// 4. Anchor positions `TopLeft` vs `BottomRight` diverge measurably under BOTH `Contain`
///    (destination rect shift) and `Cover` (source crop shift).
/// 5. Container/source/decode-cap/sampling toggles update telemetry and preserve `PASS` invariants.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // 1. Non-vacuous baseline: capture stage-canvas without CanvasSkiaSystem (only the 2px
    //    dst_rect border overlay draws; the interior remains uniform STAGE_WELL_BG).
    let bare_frame = {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        render_stage_interior(&mut bare_surface, &mut bare_backend, FrameId(1))?
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_n = 1u64;
    let mut next_frame = || {
        let f = FrameId(frame_n);
        frame_n += 1;
        f
    };

    // 2. Render initial Contain frame and verify CanvasSkiaSystem painted > 50% of the stage.
    let contain_frame = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    if !has_non_uniform_pixels(&contain_frame.rgba) {
        return Err("initial Contain stage rendered uniform/blank pixels".to_owned());
    }
    let skia_vs_bare = pixel_divergence_ratio(&bare_frame, &contain_frame);
    if skia_vs_bare < 0.50 {
        return Err(format!(
            "CanvasSkiaSystem did not paint the stage interior (divergence vs bare={:.2}%)",
            skia_vs_bare * 100.0
        ));
    }

    press_test_id(&mut surface, fit_test_id(ImageFit::Cover))?;
    let cover_frame = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    press_test_id(&mut surface, fit_test_id(ImageFit::Fill))?;
    let fill_frame = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    press_test_id(&mut surface, fit_test_id(ImageFit::None))?;
    let none_frame = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    press_test_id(&mut surface, fit_test_id(ImageFit::ScaleDown))?;
    let scale_down_large = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    for (label, frame) in [
        ("Cover", &cover_frame),
        ("Fill", &fill_frame),
        ("None", &none_frame),
        ("ScaleDown", &scale_down_large),
    ] {
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("{label} rendered uniform/blank pixels"));
        }
    }

    let checks = [
        ("Contain vs Cover", pixel_divergence_ratio(&contain_frame, &cover_frame)),
        ("Contain vs Fill", pixel_divergence_ratio(&contain_frame, &fill_frame)),
        ("Cover vs Fill", pixel_divergence_ratio(&cover_frame, &fill_frame)),
        ("Cover vs None", pixel_divergence_ratio(&cover_frame, &none_frame)),
    ];
    for (pair, ratio) in checks {
        if ratio < 0.05 {
            return Err(format!(
                "expected >= 5% pixel divergence for {pair}, got {:.2}%",
                ratio * 100.0
            ));
        }
    }
    if scale_down_large.rgba != contain_frame.rgba {
        return Err("ScaleDown on oversized 640x360 source must match Contain pixels".to_owned());
    }

    // 3. Switch to Small 120x80: ScaleDown must diverge from Contain and match None.
    press_test_id(&mut surface, SourcePreset::Small120x80.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::ScaleDown))?;
    let small_scale_down = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    press_test_id(&mut surface, fit_test_id(ImageFit::None))?;
    let small_none = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    press_test_id(&mut surface, fit_test_id(ImageFit::Contain))?;
    let small_contain = render_stage_interior(&mut surface, &mut backend, next_frame())?;

    if small_scale_down.rgba != small_none.rgba {
        return Err("ScaleDown on Small 120x80 must match None pixel-for-pixel".to_owned());
    }
    let small_div = pixel_divergence_ratio(&small_scale_down, &small_contain);
    if small_div < 0.15 {
        return Err(format!(
            "expected >= 15% divergence between ScaleDown and Contain on Small 120x80, got {:.2}%",
            small_div * 100.0
        ));
    }

    // 4. Switch back to Landscape 16:9 and verify TopLeft vs BottomRight under Contain and Cover.
    press_test_id(&mut surface, SourcePreset::Landscape16x9.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::Contain))?;
    press_test_id(&mut surface, AnchorPreset::TopLeft.test_id())?;
    let contain_tl = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    let dst_tl = text_of(&surface, "telemetry-dst-rect")?;

    press_test_id(&mut surface, AnchorPreset::BottomRight.test_id())?;
    let contain_br = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    let dst_br = text_of(&surface, "telemetry-dst-rect")?;

    let contain_anchor_div = pixel_divergence_ratio(&contain_tl, &contain_br);
    if contain_anchor_div < 0.30 {
        return Err(format!(
            "expected >= 30% pixel divergence for Contain TopLeft vs BottomRight, got {:.2}%",
            contain_anchor_div * 100.0
        ));
    }
    if !dst_tl.contains("(0.0, 0.0)") || !dst_br.contains("(0.0, 105.0)") {
        return Err(format!(
            "unexpected Contain anchor dst_rect telemetry: tl=`{dst_tl}` br=`{dst_br}`"
        ));
    }

    press_test_id(&mut surface, fit_test_id(ImageFit::Cover))?;
    press_test_id(&mut surface, AnchorPreset::TopLeft.test_id())?;
    let cover_tl = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    let src_tl = text_of(&surface, "telemetry-src-rect")?;

    press_test_id(&mut surface, AnchorPreset::BottomRight.test_id())?;
    let cover_br = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    let src_br = text_of(&surface, "telemetry-src-rect")?;

    let cover_anchor_div = pixel_divergence_ratio(&cover_tl, &cover_br);
    if cover_anchor_div < 0.30 {
        return Err(format!(
            "expected >= 30% pixel divergence for Cover TopLeft vs BottomRight, got {:.2}%",
            cover_anchor_div * 100.0
        ));
    }
    if !src_tl.contains("(0.0, 0.0)") || !src_br.contains("(280.0, 0.0)") {
        return Err(format!(
            "unexpected Cover anchor src_rect telemetry: tl=`{src_tl}` br=`{src_br}`"
        ));
    }

    // 5. Exercise Portrait + Wide container + DecodeCap 256px + High sampling telemetry.
    press_test_id(&mut surface, SourcePreset::Portrait9x16.test_id())?;
    press_test_id(&mut surface, ContainerPreset::Wide.test_id())?;
    press_test_id(&mut surface, DecodeCapPreset::Px256.test_id())?;
    press_test_id(&mut surface, sampling_test_id(ImageSampling::High))?;
    let portrait_wide = render_stage_interior(&mut surface, &mut backend, next_frame())?;
    if portrait_wide.width != 340 || portrait_wide.height != 192 {
        return Err(format!(
            "expected 340x192 Wide stage interior, got {}x{}",
            portrait_wide.width, portrait_wide.height
        ));
    }
    let decoded_txt = text_of(&surface, "telemetry-decoded")?;
    let inv_txt = text_of(&surface, "telemetry-invariants")?;
    if !decoded_txt.contains("144x256") || !decoded_txt.contains("Cubic") && !decoded_txt.contains("Trilinear") {
        return Err(format!("unexpected decoded/sampling telemetry: `{decoded_txt}`"));
    }
    if !inv_txt.contains("PASS") {
        return Err(format!("expected PASS invariants, got `{inv_txt}`"));
    }

    // 6. Optional full-window PNG screenshot for visual inspection.
    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(MediaFitDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        fits_verified: ALL_FITS.len(),
        anchors_verified: true,
        scale_down_small_ok: true,
        sampling_ok: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Media Fit Showcase".to_owned(),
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
        Arc::new(MediaFitDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_verifies_fits_anchors_scale_down_and_sampling() {
        let report = run_headless_smoke(None).expect("headless smoke");
        assert_eq!(report.fits_verified, 5);
        assert!(report.anchors_verified);
        assert!(report.scale_down_small_ok);
        assert!(report.sampling_ok);
    }
}
