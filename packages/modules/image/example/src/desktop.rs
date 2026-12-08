//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `Image` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopWindowHost, HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_image::{ImageCache, ImageFit, ImageSampling};
use nativeview_image_skia::ImageSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::{STAGE_BACKDROP, ShowcaseApp};
use crate::state::{
    ALL_FITS, ImagePreset, StageShape, TintPreset, fit_test_id, sampling_test_id,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 768;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 640;

/// Cropped straight RGBA8 pixel buffer for the laid-out `showcase-image` node interior.
pub type ImageFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`ImageSkiaSystem`] on every Skia desktop surface.
pub struct ImageDesktopBridge {
    core: Arc<CoreHostServices>,
    cache: Arc<ImageCache>,
}

impl Default for ImageDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageDesktopBridge {
    /// Creates a bridge using the shared [`ImageCache`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
            cache: ImageCache::shared(),
        }
    }

    /// Creates a bridge backed by an isolated [`ImageCache`] for deterministic headless runs.
    #[must_use]
    pub fn isolated() -> Self {
        Self {
            core: CoreHostServices::new(),
            cache: Arc::new(ImageCache::new(64, 16 * 1024 * 1024)),
        }
    }
}

impl DesktopHostBridge for ImageDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&self.cache)));
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub presets_verified: usize,
    pub fits_verified: usize,
    pub sampling_diff_pixels: usize,
    pub tints_verified: usize,
    pub rounded_clip_verified: bool,
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return 0;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn sample_rgba(frame: &ImageFrame, x: u32, y: u32) -> [u8; 4] {
    if x >= frame.width || y >= frame.height {
        return [0, 0, 0, 0];
    }
    let idx = ((y * frame.width + x) as usize) * 4;
    if idx + 4 > frame.rgba.len() {
        return [0, 0, 0, 0];
    }
    [
        frame.rgba[idx],
        frame.rgba[idx + 1],
        frame.rgba[idx + 2],
        frame.rgba[idx + 3],
    ]
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-image`'s laid-out interior.
pub fn render_image_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<ImageFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        STAGE_BACKDROP,
        "showcase-image",
        0,
    )
}

/// Executes a deterministic headless CPU-Skia verification pass covering all 4 offline PNG
/// presets, all 5 [`ImageFit`] modes, [`ImageSampling::Nearest`] vs [`ImageSampling::Linear`],
/// all 4 [`TintPreset`]s (with alpha silhouette preservation), and rounded-corner clipping.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // 1. Non-vacuity check: without `ImageSkiaSystem`, cropped `showcase-image` is uniform backdrop.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_image_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if has_non_uniform_pixels(&blank.rgba) {
            return Err("cropped image interior was non-blank without ImageSkiaSystem".to_owned());
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    let cache = Arc::new(ImageCache::new(64, 16 * 1024 * 1024));
    backend.register_table_system(ImageSkiaSystem::with_cache(cache));
    let mut frame_id = FrameId(1);

    // 2. Mount initial frame, then verify all 4 offline PNG presets render non-blank, pairwise-distinct pixels on 180x180.
    let initial = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial LandscapeBands frame rendered blank pixels".to_owned());
    }

    let mut preset_frames: Vec<ImageFrame> = Vec::with_capacity(ImagePreset::ALL.len());
    for preset in ImagePreset::ALL {
        press_test_id(&mut surface, preset.test_id())?;
        frame_id = frame_id.next();
        let frame = render_image_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("preset `{}` rendered blank pixels", preset.label()));
        }
        preset_frames.push(frame);
    }
    for i in 0..preset_frames.len() {
        for j in (i + 1)..preset_frames.len() {
            if preset_frames[i].rgba == preset_frames[j].rgba {
                return Err(format!(
                    "presets `{}` and `{}` produced identical pixels",
                    ImagePreset::ALL[i].label(),
                    ImagePreset::ALL[j].label()
                ));
            }
        }
    }

    // 3. Verify all 5 ImageFit modes on LandscapeBands (64x32) inside 180x180 Square stage:
    //    Cover, Contain, Fill, and None are pairwise distinct, and Contain letterboxes the top row
    //    with STAGE_BACKDROP while Cover fills it with image pixels.
    press_test_id(&mut surface, ImagePreset::LandscapeBands.test_id())?;
    press_test_id(&mut surface, StageShape::Square.test_id())?;
    let mut square_fits: Vec<(ImageFit, ImageFrame)> = Vec::with_capacity(ALL_FITS.len());
    for fit in ALL_FITS {
        press_test_id(&mut surface, fit_test_id(fit))?;
        frame_id = frame_id.next();
        let frame = render_image_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("fit `{fit:?}` rendered blank pixels on 180x180"));
        }
        square_fits.push((fit, frame));
    }
    let cover_frame = &square_fits[0].1;
    let contain_frame = &square_fits[1].1;
    let fill_frame = &square_fits[2].1;
    let none_frame = &square_fits[3].1;
    for (name, a, b) in [
        ("Cover vs Contain", cover_frame, contain_frame),
        ("Cover vs Fill", cover_frame, fill_frame),
        ("Contain vs Fill", contain_frame, fill_frame),
        ("Contain vs None", contain_frame, none_frame),
        ("Cover vs None", cover_frame, none_frame),
    ] {
        if a.rgba == b.rgba {
            return Err(format!("{name} rendered identical pixels on 180x180"));
        }
    }
    // Top-center pixel on Contain (64x32 inside 180x180 -> 180x90 centered, y=0..45 is backdrop)
    // must match STAGE_BACKDROP, while Cover fills the entire 180x180 viewport.
    let top_mid_x = contain_frame.width / 2;
    let contain_top = sample_rgba(contain_frame, top_mid_x, 4);
    let cover_top = sample_rgba(cover_frame, top_mid_x, 4);
    let bg = [STAGE_BACKDROP.r, STAGE_BACKDROP.g, STAGE_BACKDROP.b, 255];
    if contain_top != bg {
        return Err(format!(
            "Contain expected letterbox backdrop {bg:?} at top edge, got {contain_top:?}"
        ));
    }
    if cover_top == bg {
        return Err("Cover left top edge unfilled backdrop".to_owned());
    }

    // 3b. On Compact 48x48 (smaller than 64x32), ScaleDown shrinks while None stays 1:1 clipped.
    press_test_id(&mut surface, StageShape::Compact.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::None))?;
    frame_id = frame_id.next();
    let compact_none = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, fit_test_id(ImageFit::ScaleDown))?;
    frame_id = frame_id.next();
    let compact_scale_down = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if compact_none.rgba == compact_scale_down.rgba {
        return Err("ScaleDown and None produced identical pixels on 48x48 Compact stage".to_owned());
    }

    // 4. Verify ImageSampling::Nearest vs ImageSampling::Linear on upscaled 8x8 PixelSprite.
    press_test_id(&mut surface, StageShape::Square.test_id())?;
    press_test_id(&mut surface, ImagePreset::PixelSprite.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::Fill))?;
    press_test_id(&mut surface, sampling_test_id(ImageSampling::Nearest))?;
    frame_id = frame_id.next();
    let sprite_nearest = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, sampling_test_id(ImageSampling::Linear))?;
    frame_id = frame_id.next();
    let sprite_linear = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let sampling_diff_pixels = count_diff_pixels(&sprite_nearest.rgba, &sprite_linear.rgba);
    if sampling_diff_pixels < 100 {
        return Err(format!(
            "Nearest vs Linear on upscaled 8x8 sprite differed by only {sampling_diff_pixels} pixels"
        ));
    }

    // 5. Verify Image::tint presets on AlphaBadge (center takes tint RGB; transparent corners keep backdrop).
    press_test_id(&mut surface, ImagePreset::AlphaBadge.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::Contain))?;
    press_test_id(&mut surface, sampling_test_id(ImageSampling::Auto))?;
    let mut tint_frames: Vec<(TintPreset, ImageFrame)> = Vec::with_capacity(TintPreset::ALL.len());
    for tint in TintPreset::ALL {
        press_test_id(&mut surface, tint.test_id())?;
        frame_id = frame_id.next();
        let frame = render_image_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        let corner = sample_rgba(&frame, 2, 2);
        if corner != bg {
            return Err(format!(
                "AlphaBadge tint `{}` painted over transparent corner: got {corner:?}, expected {bg:?}",
                tint.label()
            ));
        }
        let center = sample_rgba(&frame, frame.width / 2, frame.height / 2);
        match tint {
            TintPreset::Original => {
                if center[0] < 200 || center[1] < 200 || center[2] < 200 {
                    return Err(format!("Original AlphaBadge center expected near-white, got {center:?}"));
                }
            }
            TintPreset::Cyan => {
                if !(center[2] > 200 && center[1] > 150 && center[0] < 100) {
                    return Err(format!("Cyan tint center mismatch: {center:?}"));
                }
            }
            TintPreset::Amber => {
                if !(center[0] > 210 && center[1] > 150 && center[2] < 80) {
                    return Err(format!("Amber tint center mismatch: {center:?}"));
                }
            }
            TintPreset::Rose => {
                if !(center[0] > 200 && center[2] > 70 && center[1] < 100) {
                    return Err(format!("Rose tint center mismatch: {center:?}"));
                }
            }
        }
        tint_frames.push((tint, frame));
    }
    for i in 0..tint_frames.len() {
        for j in (i + 1)..tint_frames.len() {
            if tint_frames[i].1.rgba == tint_frames[j].1.rgba {
                return Err(format!(
                    "tints `{}` and `{}` produced identical pixels",
                    tint_frames[i].0.label(),
                    tint_frames[j].0.label()
                ));
            }
        }
    }

    // 6. Verify rounded-corner clip toggle visibly clips the corners of a full-bleed Cover image.
    press_test_id(&mut surface, TintPreset::Original.test_id())?;
    press_test_id(&mut surface, ImagePreset::LandscapeBands.test_id())?;
    press_test_id(&mut surface, fit_test_id(ImageFit::Fill))?;
    frame_id = frame_id.next();
    let sharp = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, "toggle-rounded")?;
    frame_id = frame_id.next();
    let rounded = render_image_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let sharp_corner = sample_rgba(&sharp, 1, 1);
    let rounded_corner = sample_rgba(&rounded, 1, 1);
    if sharp_corner == rounded_corner {
        return Err(format!(
            "toggle-rounded did not clip corner pixel (still {rounded_corner:?})"
        ));
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(ImageDesktopBridge::isolated()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        presets_verified: ImagePreset::ALL.len(),
        fits_verified: ALL_FITS.len(),
        sampling_diff_pixels,
        tints_verified: TintPreset::ALL.len(),
        rounded_clip_verified: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Image Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window.
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let options = default_window_options();
    let host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(options.surface_id, ShowcaseApp::new),
        options,
        Arc::new(ImageDesktopBridge::new()),
    )?;
    host.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_verifies_presets_fits_sampling_tints_and_rounded_clip() {
        let report = run_headless_smoke(None).expect("image headless smoke");
        assert_eq!(report.presets_verified, ImagePreset::ALL.len());
        assert_eq!(report.fits_verified, ALL_FITS.len());
        assert!(report.sampling_diff_pixels >= 100);
        assert_eq!(report.tints_verified, TintPreset::ALL.len());
        assert!(report.rounded_clip_verified);
    }
}
