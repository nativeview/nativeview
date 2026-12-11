//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-gpu-canvas` (`nv.gpu_surface`).
//!
//! Presents live frames published to [`GpuSurfaceFrameHub`] through
//! [`TuiPainter::paint_raster_keyed`] with zero steady-state allocations, provides a pure-CPU
//! `tiny-skia` [`GpuScene2D`](nativeview_gpu_canvas::GpuScene2D) rasterizer (`cpu`), an optional
//! `wgpu` offscreen GPU readback renderer (`--features wgpu`), and a clean placeholder frame when
//! no surface frame is ready yet.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod cpu;
#[cfg(feature = "wgpu")]
pub mod wgpu_readback;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, BorderGlyphs, CellAttrs, CellMetrics, CellRect, PixelBuffer, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_gpu_canvas::{GpuSurface, GpuSurfaceFrameHub};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_media_fit::{compute_placement, ImageFit};
use nativeview_resources::external_frame::FramePixelFormat;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

pub use cpu::{publish_scene_cpu, rasterize_scene_cpu};

const PLACEHOLDER_BG_DARK: ColorRgba = ColorRgba::rgb(20, 24, 34);
const PLACEHOLDER_BG_LIGHT: ColorRgba = ColorRgba::rgb(238, 242, 248);
const PLACEHOLDER_BORDER_DARK: ColorRgba = ColorRgba::rgb(71, 85, 105);
const PLACEHOLDER_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(148, 163, 184);
const PLACEHOLDER_FG_DARK: ColorRgba = ColorRgba::rgb(203, 213, 225);
const PLACEHOLDER_FG_LIGHT: ColorRgba = ColorRgba::rgb(30, 41, 59);

/// Dynamic cell-multiple [`LeafMeasureHook`] for `nv.gpu_surface` nodes on terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct GpuCanvasTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for GpuCanvasTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl GpuCanvasTuiMeasureHook {
    /// Creates a GPU canvas measure hook using `metrics` as fallback when `ctx.text_measurer` is
    /// absent.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for GpuCanvasTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let _row = ctx.store.try_row::<GpuSurface>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(32.0f32, |w| (w / cw).round().max(1.0));
        let rows = ctx
            .known_dimensions
            .height
            .filter(|h| h.is_finite() && *h > 0.0)
            .map_or(12.0f32, |h| (h / ch).round().max(1.0));

        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

/// [`TuiTableSystem`] presenting [`GpuSurface`] (`nv.gpu_surface`) external frames onto terminal
/// grids through [`TuiPainter::paint_raster_keyed`].
#[derive(Clone)]
pub struct GpuCanvasTuiSystem {
    hub: Arc<GpuSurfaceFrameHub>,
    scratch: Arc<Mutex<Vec<u8>>>,
}

impl Default for GpuCanvasTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuCanvasTuiSystem {
    /// Creates a [`GpuCanvasTuiSystem`] backed by a fresh [`GpuSurfaceFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_hub(Arc::new(GpuSurfaceFrameHub::new()))
    }

    /// Creates a [`GpuCanvasTuiSystem`] bound to `hub`.
    #[must_use]
    pub fn with_hub(hub: Arc<GpuSurfaceFrameHub>) -> Self {
        Self {
            hub,
            scratch: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Returns the attached [`GpuSurfaceFrameHub`].
    #[inline]
    pub fn hub(&self) -> &Arc<GpuSurfaceFrameHub> {
        &self.hub
    }
}

fn unpack_rgba8(
    plane: &[u8],
    stride: usize,
    width: u32,
    height: u32,
    format: FramePixelFormat,
    dst: &mut Vec<u8>,
) -> bool {
    let w = width as usize;
    let h = height as usize;
    let row_bytes = match w.checked_mul(4) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    let stride = stride.max(row_bytes);
    let total = match row_bytes.checked_mul(h) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    let needed_src = match stride.checked_mul(h.saturating_sub(1)).and_then(|n| n.checked_add(row_bytes)) {
        Some(n) => n,
        None => return false,
    };
    if plane.len() < needed_src {
        return false;
    }

    dst.clear();
    if dst.capacity() < total {
        dst.reserve(total - dst.capacity());
    }
    match format {
        FramePixelFormat::Rgba8 => {
            for y in 0..h {
                let start = y * stride;
                dst.extend_from_slice(&plane[start..start + row_bytes]);
            }
            true
        }
        FramePixelFormat::Bgra8 => {
            for y in 0..h {
                let row = &plane[y * stride..y * stride + row_bytes];
                let (chunks, _) = row.as_chunks::<4>();
                for px in chunks {
                    dst.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
            true
        }
        _ => false,
    }
}

fn paint_placeholder(painter: &mut TuiPainter<'_>, surface_id: u32) {
    let (w, h) = (painter.width(), painter.height());
    let dark = painter.is_dark_color_scheme();
    let bg = if dark {
        PLACEHOLDER_BG_DARK
    } else {
        PLACEHOLDER_BG_LIGHT
    };
    let border = if dark {
        PLACEHOLDER_BORDER_DARK
    } else {
        PLACEHOLDER_BORDER_LIGHT
    };
    let fg = ensure_min_contrast(
        if dark {
            PLACEHOLDER_FG_DARK
        } else {
            PLACEHOLDER_FG_LIGHT
        },
        bg,
        4.5,
    );
    let bounds = CellRect::new(0, 0, w, h);
    painter.fill_rect(bounds, bg);
    if w >= 3 && h >= 3 {
        painter.stroke_border(bounds, BorderGlyphs::ROUNDED, border, CellAttrs::NONE);
    }

    let mut stack_buf = [0u8; 32];
    let title: &str = if surface_id == 0 {
        "GPU Surface"
    } else {
        let len = {
            let mut s = StackStr::new(&mut stack_buf);
            let _ = write!(s, "GPU #{surface_id}");
            s.len
        };
        std::str::from_utf8(&stack_buf[..len]).unwrap_or("GPU Surface")
    };
    let inner = if w >= 3 && h >= 3 {
        CellRect::new(1, 1, w - 2, h - 2)
    } else {
        bounds
    };
    if inner.height >= 2 {
        let top = CellRect::new(inner.x, inner.y + inner.height / 2 - 1, inner.width, 1);
        let bot = CellRect::new(inner.x, inner.y + inner.height / 2, inner.width, 1);
        painter.draw_text_centered(top, title, fg, CellAttrs::BOLD);
        let sub = if surface_id == 0 {
            "Unbound"
        } else {
            "Waiting for frame"
        };
        painter.draw_text_centered(bot, sub, fg, CellAttrs::DIM);
    } else {
        painter.draw_text_centered(inner, title, fg, CellAttrs::BOLD);
    }
}

struct StackStr<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> StackStr<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }
}

impl std::fmt::Write for StackStr<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.len);
        let copy = bytes.len().min(avail);
        self.buf[self.len..self.len + copy].copy_from_slice(&bytes[..copy]);
        self.len += copy;
        Ok(())
    }
}

fn fit_cell_rect(
    inner: CellRect,
    cell_aspect: f32,
    src_w: u32,
    src_h: u32,
) -> CellRect {
    let dst_w_px = f32::from(inner.width) * cell_aspect.max(0.25);
    let dst_h_px = f32::from(inner.height);
    let Some(p) = compute_placement(
        0.0,
        0.0,
        dst_w_px,
        dst_h_px,
        src_w,
        src_h,
        ImageFit::Contain,
    ) else {
        return inner;
    };
    let inv_a = 1.0 / cell_aspect.max(0.25);
    let x = inner.x.saturating_add((p.dst_x * inv_a).round().max(0.0) as u16);
    let y = inner.y.saturating_add(p.dst_y.round().max(0.0) as u16);
    let w = (p.dst_w * inv_a)
        .round()
        .clamp(1.0, f32::from(inner.right().saturating_sub(x)).max(1.0)) as u16;
    let h = p
        .dst_h
        .round()
        .clamp(1.0, f32::from(inner.bottom().saturating_sub(y)).max(1.0)) as u16;
    CellRect::new(x, y, w, h)
}

impl CompositorTableSystem for GpuCanvasTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        GpuSurface::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBorders
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit() | Typography::slot().bit())
    }
}

impl TuiTableSystem for GpuCanvasTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<GpuSurface>(node) else {
            return false;
        };
        let (w, h) = (painter.width(), painter.height());
        if w == 0 || h == 0 {
            return false;
        }
        let surface_id = row.surface_id();
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        if surface_id != 0
            && let Some(lease) = self.hub.acquire_latest_surface(surface_id)
            && let Some(mapped) = lease.map_cpu()
            && let Some(plane0) = mapped.plane(0)
        {
            let frame = lease.frame();
            let stride = mapped.plane_stride(0).unwrap_or(frame.width.saturating_mul(4)) as usize;
            let format = FramePixelFormat::try_from_u8(frame.pixel_format)
                .unwrap_or(FramePixelFormat::Rgba8);
            let metrics = painter.metrics();
            let cell_aspect = metrics.cell_width / metrics.cell_height.max(1.0);
            let dst = fit_cell_rect(inner, cell_aspect, frame.width, frame.height);
            let stable_key = 0x4750_5554_0000_0000u64 ^ u64::from(node.raw()).max(1);

            // Fast path: tightly packed straight RGBA8 needs zero copy into scratch.
            if format == FramePixelFormat::Rgba8
                && stride == (frame.width as usize).saturating_mul(4)
            {
                let pb = PixelBuffer::new(plane0, frame.width, frame.height);
                if pb.is_valid() {
                    return painter.paint_raster_keyed(dst, stable_key, &pb);
                }
            }

            let mut guard = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
            if unpack_rgba8(plane0, stride, frame.width, frame.height, format, &mut guard) {
                let pb = PixelBuffer::new(&guard, frame.width, frame.height);
                return painter.paint_raster_keyed(dst, stable_key, &pb);
            }
        }

        paint_placeholder(painter, surface_id);
        true
    }
}

/// Registers [`GpuCanvasTuiSystem`] (with a fresh [`GpuSurfaceFrameHub`]) into `registry`.
pub fn register_into(registry: &mut TuiTableRegistry) {
    registry.register(GpuCanvasTuiSystem::new());
}

/// Registers [`GpuCanvasTuiSystem`] (with a fresh [`GpuSurfaceFrameHub`]) and
/// [`GpuCanvasTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_hub(backend, Arc::new(GpuSurfaceFrameHub::new()));
}

/// Registers [`GpuCanvasTuiSystem`] bound to `hub` and [`GpuCanvasTuiMeasureHook`] on `backend`.
pub fn register_on_with_hub<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    hub: Arc<GpuSurfaceFrameHub>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(GpuCanvasTuiSystem::with_hub(hub));
    backend.register_measure_hook(
        GpuSurface::slot(),
        Arc::new(GpuCanvasTuiMeasureHook::new(metrics)),
    );
}
