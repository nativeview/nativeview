//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the SVG showcase.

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
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{SvgScene, ShowcaseTint};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 720;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 488;

/// Cropped straight RGBA8 pixel buffer for the laid-out `<Svg>` node interior.
pub type SvgFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`SvgSkiaSystem`] on every Skia desktop surface.
pub struct SvgDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for SvgDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl SvgDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for SvgDesktopBridge {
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
    pub scenes_verified: usize,
    pub distinct_scene_frames: usize,
    pub rtl_mirrored: bool,
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-svg`'s laid-out interior.
pub fn render_svg_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<SvgFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
        "showcase-svg",
        0,
    )
}

/// Executes a headless CPU-Skia verification pass cycling through all 4 scenes, tint changes, and
/// `Direction::Ltr`/`Rtl` horizontal mirroring while asserting strictly cropped `<Svg>` interior pixels.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // Non-vacuous check: without `SvgSkiaSystem`, cropped `<Svg>` interior must be uniform/blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_svg_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if has_non_uniform_pixels(&blank.rgba) {
            return Err("cropped svg interior was non-blank without SvgSkiaSystem".to_owned());
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);

    let mut frame_id = FrameId(1);
    let mut frames: Vec<SvgFrame> = Vec::with_capacity(SvgScene::ALL.len());

    let initial =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial Icons & Tint svg interior rendered blank pixels".to_owned());
    }
    frames.push(initial);

    for scene in SvgScene::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, scene.test_id())?;
        frame_id = frame_id.next();
        let svg_frame =
            render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
        if !has_non_uniform_pixels(&svg_frame.rgba) {
            return Err(format!(
                "scene `{}` svg interior rendered blank pixels",
                scene.label()
            ));
        }
        frames.push(svg_frame);
    }

    let mut distinct = 0usize;
    for (idx, frame) in frames.iter().enumerate() {
        if !frames[..idx].iter().any(|prev| prev.rgba == frame.rgba) {
            distinct += 1;
        }
    }
    if distinct != SvgScene::ALL.len() {
        return Err(format!(
            "expected {} distinct rendered svg interior frames, got {distinct}",
            SvgScene::ALL.len()
        ));
    }

    // On the last scene (`RtlMirroring`), verify LTR is left-heavy and toggling RTL flips it right-heavy.
    let ltr_frame = frames
        .last()
        .ok_or_else(|| "missing RtlMirroring LTR frame".to_owned())?;
    let (ltr_left, ltr_right) = ltr_frame.horizontal_ink_balance();
    if ltr_left <= ltr_right.saturating_mul(2) {
        return Err(format!(
            "expected left-heavy LTR balance on RtlMirroring scene, got left={ltr_left} right={ltr_right}"
        ));
    }

    press_test_id(&mut surface, "toggle-dir-btn")?;
    frame_id = frame_id.next();
    let rtl_frame =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    let (rtl_left, rtl_right) = rtl_frame.horizontal_ink_balance();
    if rtl_right <= rtl_left.saturating_mul(2) || rtl_frame.rgba == ltr_frame.rgba {
        return Err(format!(
            "expected right-heavy mirrored RTL balance, got left={rtl_left} right={rtl_right}"
        ));
    }

    // Verify tint switch updates pixels on the cropped interior directly.
    press_test_id(&mut surface, ShowcaseTint::Sunset.test_id())?;
    frame_id = frame_id.next();
    let tinted =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if tinted.rgba == rtl_frame.rgba {
        return Err("switching tint did not change cropped svg interior pixels".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(SvgDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        scenes_verified: SvgScene::ALL.len(),
        distinct_scene_frames: distinct,
        rtl_mirrored: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView SVG Showcase".to_owned(),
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
        Arc::new(SvgDesktopBridge::new()),
        ShowcaseApp::new,
    )
}
