//! Headless CPU-Skia frame capture, node-interior cropping, and synthetic press helpers shared by
//! desktop showcases and offscreen smoke tests.

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

/// Cropped straight RGBA8 pixel buffer (`width * height * 4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessRgbaFrame {
    /// Frame width in physical pixels.
    pub width: u32,
    /// Frame height in physical pixels.
    pub height: u32,
    /// Tight row-major straight-alpha RGBA8 bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

impl HeadlessRgbaFrame {
    /// Reads the straight RGBA8 pixel at local `(x, y)`, returning transparent black if OOB.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.rgba.get(idx..idx + 4).and_then(|s| s.try_into().ok()).unwrap_or([0, 0, 0, 0])
    }

    /// Counts pixels differing from the top-left corner background on the `(left, right)` halves.
    #[must_use]
    pub fn horizontal_ink_balance(&self) -> (usize, usize) {
        let (bg, mid) = (self.pixel(0, 0), self.width / 2);
        let (mut left, mut right) = (0usize, 0usize);
        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixel(x, y) != bg {
                    if x < mid { left += 1; } else { right += 1; }
                }
            }
        }
        (left, right)
    }
}

/// Returns `true` when `rgba` contains at least two distinct pixel colors (non-blank paint).
#[must_use]
pub fn has_non_uniform_pixels(rgba: &[u8]) -> bool {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels.split_first().is_some_and(|(first, rest)| rest.iter().any(|px| px != first))
}

/// Commits `surface` into a CPU Skia backend and returns tight RGBA8 pixels (`width * height * 4`).
pub fn render_surface_rgba(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
    clear: ColorRgba,
) -> Result<Vec<u8>, String> {
    backend.set_viewport(surface.surface_id(), Viewport { width: width as f32, height: height as f32, scale_factor: 1.0 });
    surface.commit_to(frame_id, backend).map_err(|e| format!("commit frame {}: {e}", frame_id.0))?;
    let mut cpu = CpuSkiaSurface::new(width, height).map_err(|e| format!("create CpuSkiaSurface({width}x{height}): {e}"))?;
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((surface.store(), registry)))
        .map_err(|e| format!("render Skia scene: {e}"))?;
    let mut buf = PixelBuffer::new_transparent_rgba(width, height);
    cpu.copy_to_pixel_buffer(&mut buf).map_err(|e| format!("readback PixelBuffer: {e}"))?;
    Ok(buf.to_rgba8())
}

/// Crops `full_rgba` (`full_w x full_h`) to `rect` inset by `inset_px` on each edge.
pub fn crop_rect_rgba(
    full_rgba: &[u8],
    full_w: u32,
    full_h: u32,
    rect: LayoutRect,
    inset_px: u32,
) -> Result<HeadlessRgbaFrame, String> {
    let (rx, ry) = (rect.x.round().max(0.0) as u32, rect.y.round().max(0.0) as u32);
    let (rw, rh) = (rect.width.round().max(0.0) as u32, rect.height.round().max(0.0) as u32);
    if rw <= inset_px.saturating_mul(2) || rh <= inset_px.saturating_mul(2) {
        return Err(format!("rect {rect:?} too small for inset {inset_px}px"));
    }
    let (x0, y0, cw, ch) = (rx.saturating_add(inset_px), ry.saturating_add(inset_px), rw - inset_px * 2, rh - inset_px * 2);
    if x0.saturating_add(cw) > full_w || y0.saturating_add(ch) > full_h {
        return Err(format!("crop ({x0},{y0},{cw}x{ch}) exceeds framebuffer ({full_w}x{full_h})"));
    }
    let (stride, row_bytes) = ((full_w as usize) * 4, (cw as usize) * 4);
    let mut rgba = Vec::with_capacity(row_bytes * (ch as usize));
    for row in 0..ch {
        let start = ((y0 + row) as usize) * stride + (x0 as usize) * 4;
        let slice = full_rgba.get(start..start + row_bytes).ok_or_else(|| "framebuffer slice OOB".to_owned())?;
        rgba.extend_from_slice(slice);
    }
    Ok(HeadlessRgbaFrame { width: cw, height: ch, rgba })
}

/// Renders `surface` and crops RGBA8 output strictly to the laid-out interior of `test_id`.
#[allow(clippy::too_many_arguments)]
pub fn render_node_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
    clear: ColorRgba,
    test_id: &str,
    inset_px: u32,
) -> Result<HeadlessRgbaFrame, String> {
    let full = render_surface_rgba(surface, backend, frame_id, width, height, clear)?;
    let node = surface.store().get_by_test_id(test_id).map_err(|e| format!("missing `{test_id}` node: {e}"))?;
    let rect = backend.visual_rect_of(surface.store(), node).ok_or_else(|| format!("missing laid-out rect for `{test_id}`"))?;
    crop_rect_rgba(&full, width, height, rect, inset_px)
}

/// Delivers changed layout, resize, and newly subscribed scroll observations after a headless
/// surface commit, returning `true` when any observer dirtied app state.
pub fn dispatch_layout_events(surface: &mut ReactiveSurface, backend: &mut SkiaBackend) -> bool {
    let mut batch = EventBatchBuf::new();
    backend.push_changed_layout_events(
        surface.store(),
        surface.last_changes(),
        surface.surface_id(),
        TimestampUs::ZERO,
        &mut batch,
    );
    !batch.is_empty() && surface.dispatch_events(batch.as_validated())
}

/// Dispatches a synthetic press event to the UI node identified by `test_id`.
pub fn press_test_id(surface: &mut ReactiveSurface, test_id: &str) -> Result<(), String> {
    let node = surface.store().get_by_test_id(test_id).map_err(|e| format!("missing node with test_id `{test_id}`: {e}"))?;
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(surface.surface_id(), node, TimestampUs::ZERO, 4.0, 4.0);
    surface.dispatch_events(batch.as_validated());
    Ok(())
}

/// Parses `--help`, `--headless-smoke`, and `--screenshot <path>` for desktop showcase binaries,
/// printing `run_smoke`'s summary line in headless mode or launching `run_window` otherwise.
pub fn run_showcase_cli<E: Into<Box<dyn std::error::Error>>, W: Into<Box<dyn std::error::Error>>>(
    usage: &str,
    run_smoke: impl FnOnce(Option<&std::path::Path>) -> Result<String, E>,
    run_window: impl FnOnce() -> Result<(), W>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut headless, mut shot, mut args) = (false, None, std::env::args().skip(1));
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => { println!("{usage}"); return Ok(()); }
            "--headless-smoke" => headless = true,
            "--screenshot" => {
                shot = Some(std::path::PathBuf::from(args.next().ok_or("--screenshot requires a path argument")?));
                headless = true;
            }
            other => return Err(format!("unknown argument `{other}` (try --help)").into()),
        }
    }
    if headless { println!("{}", run_smoke(shot.as_deref()).map_err(Into::into)?); return Ok(()); }
    run_window().map_err(Into::into)
}
