//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the SVG showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_backend_skia_desktop::{
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    ShellSkiaBackend,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::create_showcase_surface;
use crate::state::{ShowcaseScene, ShowcaseTint};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 720;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 488;

/// Cropped straight RGBA8 pixel buffer for the laid-out `<Svg>` node interior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvgFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl SvgFrame {
    /// Reads the straight RGBA8 pixel at SVG-local `(x, y)`, returning transparent black if OOB.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        match self.rgba.get(idx..idx + 4) {
            Some([r, g, b, a]) => [*r, *g, *b, *a],
            _ => [0, 0, 0, 0],
        }
    }

    /// Counts pixels that differ from the top-left corner background on the `(left, right)` halves.
    #[must_use]
    pub fn horizontal_ink_balance(&self) -> (usize, usize) {
        let bg = self.pixel(0, 0);
        let mid = self.width / 2;
        let mut left = 0usize;
        let mut right = 0usize;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixel(x, y) != bg {
                    if x < mid {
                        left += 1;
                    } else {
                        right += 1;
                    }
                }
            }
        }
        (left, right)
    }
}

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

/// Commits `surface` into a CPU Skia backend and returns tight RGBA8 pixels (`width * height * 4`).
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

/// Crops `full_rgba` (`full_w x full_h`) to `rect` inset by `inset_px` on each edge.
pub fn crop_rect_rgba(
    full_rgba: &[u8],
    full_w: u32,
    full_h: u32,
    rect: LayoutRect,
    inset_px: u32,
) -> Result<SvgFrame, String> {
    let rx = rect.x.round().max(0.0) as u32;
    let ry = rect.y.round().max(0.0) as u32;
    let rw = rect.width.round().max(0.0) as u32;
    let rh = rect.height.round().max(0.0) as u32;
    if rw <= inset_px.saturating_mul(2) || rh <= inset_px.saturating_mul(2) {
        return Err(format!("svg rect {rect:?} too small for inset {inset_px}px"));
    }
    let x0 = rx.saturating_add(inset_px);
    let y0 = ry.saturating_add(inset_px);
    let cw = rw - inset_px * 2;
    let ch = rh - inset_px * 2;
    if x0.saturating_add(cw) > full_w || y0.saturating_add(ch) > full_h {
        return Err(format!(
            "svg crop ({x0},{y0},{cw}x{ch}) exceeds framebuffer ({full_w}x{full_h})"
        ));
    }

    let stride = (full_w as usize) * 4;
    let row_bytes = (cw as usize) * 4;
    let mut out = Vec::with_capacity(row_bytes * (ch as usize));
    for row in 0..ch {
        let start = ((y0 + row) as usize) * stride + (x0 as usize) * 4;
        let slice = full_rgba
            .get(start..start + row_bytes)
            .ok_or_else(|| "framebuffer slice out of bounds during svg crop".to_owned())?;
        out.extend_from_slice(slice);
    }
    Ok(SvgFrame {
        width: cw,
        height: ch,
        rgba: out,
    })
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-svg`'s laid-out interior.
pub fn render_svg_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<SvgFrame, String> {
    let full = render_surface_rgba(surface, backend, frame_id, width, height)?;
    let svg_node = surface
        .store()
        .get_by_test_id("showcase-svg")
        .map_err(|err| format!("missing `showcase-svg` node: {err}"))?;
    let rect = backend
        .visual_rect_of(surface.store(), svg_node)
        .ok_or_else(|| "missing laid-out rect for `showcase-svg`".to_owned())?;
    crop_rect_rgba(&full, width, height, rect, 0)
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

/// Returns `true` when `rgba` contains at least two distinct pixel colors (proving non-blank paint).
#[must_use]
pub fn has_non_uniform_pixels(rgba: &[u8]) -> bool {
    let (pixels, _) = rgba.as_chunks::<4>();
    let Some((first, rest)) = pixels.split_first() else {
        return false;
    };
    rest.iter().any(|px| px != first)
}

/// Executes a headless CPU-Skia verification pass cycling through all 4 scenes, tint changes, and
/// `Direction::Ltr`/`Rtl` horizontal mirroring while asserting strictly cropped `<Svg>` interior pixels.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // Non-vacuous check: without `SvgSkiaSystem`, cropped `<Svg>` interior must be uniform/blank.
    {
        let mut bare_surface = create_showcase_surface(SurfaceId::ROOT);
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

    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);

    let mut frame_id = FrameId(1);
    let mut frames: Vec<SvgFrame> = Vec::with_capacity(ShowcaseScene::ALL.len());

    let initial =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial Icons & Tint svg interior rendered blank pixels".to_owned());
    }
    frames.push(initial);

    for scene in ShowcaseScene::ALL.into_iter().skip(1) {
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
    if distinct != ShowcaseScene::ALL.len() {
        return Err(format!(
            "expected {} distinct rendered svg interior frames, got {distinct}",
            ShowcaseScene::ALL.len()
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
        scenes_verified: ShowcaseScene::ALL.len(),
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
