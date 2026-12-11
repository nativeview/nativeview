//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-canvas` (`nv.canvas`).
//!
//! Renders direct in-process [`DirectCanvasRegistry`] callbacks and recorded [`DrawList`] streams
//! through [`GuardedPainter<TinySkiaCanvasSink>`] onto a reusable `tiny-skia` [`Pixmap`], and
//! submits pixels via [`TuiPainter::paint_raster_keyed`] (Kitty `U=1`, iTerm2, Sixel, or
//! pure-Unicode blocks).
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_canvas_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod sink;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use nativeview_backend_tui::{
    unpremultiply_rgba_into, NodeScratchPool, PixelBuffer, RasterProtocol, TuiBackend, TuiPainter,
    TuiTableRegistry, TuiTableSystem,
};
use nativeview_canvas::{
    Canvas, CanvasPaintSize, DirectCanvasRegistry, DrawList, GuardedPainter,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, ResourceId, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Visual};
use tiny_skia::{Color, Mask, Pixmap};

pub use sink::TinySkiaCanvasSink;

/// Upper edge cap for terminal canvas surfaces.
const MAX_TUI_CANVAS_EDGE: u32 = 2048;
/// Maximum retained per-node canvas scratch slots before recency eviction.
const MAX_CANVAS_SCRATCH_NODES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordedCacheKey {
    node: u32,
    draw_list: ResourceId,
    generation: u32,
    px_w: u32,
    px_h: u32,
    logical_w_bits: u32,
    logical_h_bits: u32,
}

#[derive(Default)]
struct CanvasNodeScratch {
    pixmap: Option<Pixmap>,
    mask: Option<Mask>,
    rgba: Vec<u8>,
    last_recorded: Option<RecordedCacheKey>,
}

impl CanvasNodeScratch {
    fn ensure_buffers(
        &mut self,
        px_w: u32,
        px_h: u32,
    ) -> Option<(&mut Pixmap, &mut Option<Mask>, &mut Vec<u8>)> {
        let need_new = self
            .pixmap
            .as_ref()
            .is_none_or(|pm| pm.width() != px_w || pm.height() != px_h);
        if need_new {
            self.pixmap = Pixmap::new(px_w, px_h);
            self.last_recorded = None;
        }
        let byte_len = (px_w as usize).checked_mul(px_h as usize)?.checked_mul(4)?;
        if self.rgba.len() != byte_len {
            self.rgba.resize(byte_len, 0);
            self.last_recorded = None;
        }
        let pm = self.pixmap.as_mut()?;
        Some((pm, &mut self.mask, &mut self.rgba))
    }
}

/// [`TuiTableSystem`] painting [`Canvas`] (`nv.canvas`) nodes via `tiny-skia` and `PixelPresenter`.
///
/// Retains bounded per-node `Pixmap`, clip `Mask`, and RGBA8 buffers across frames so steady-state
/// multi-canvas repaints perform zero heap allocations.
#[derive(Clone)]
pub struct CanvasTuiSystem {
    direct: Option<DirectCanvasRegistry>,
    pool: Arc<Mutex<NodeScratchPool<CanvasNodeScratch>>>,
}

impl Default for CanvasTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasTuiSystem {
    /// Creates a recorded-only TUI canvas plugin.
    #[must_use]
    pub fn new() -> Self {
        Self {
            direct: None,
            pool: Arc::new(Mutex::new(NodeScratchPool::new(MAX_CANVAS_SCRATCH_NODES))),
        }
    }

    /// Creates a TUI canvas plugin backed by an in-process [`DirectCanvasRegistry`], falling back
    /// to recorded [`DrawList`] replay for nodes without a bound direct closure.
    #[must_use]
    pub fn with_direct(registry: DirectCanvasRegistry) -> Self {
        Self {
            direct: Some(registry),
            pool: Arc::new(Mutex::new(NodeScratchPool::new(MAX_CANVAS_SCRATCH_NODES))),
        }
    }

    /// Returns the attached [`DirectCanvasRegistry`], if configured.
    #[inline]
    pub fn direct(&self) -> Option<&DirectCanvasRegistry> {
        self.direct.as_ref()
    }
}

impl CompositorTableSystem for CanvasTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Canvas::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBorders
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit())
    }
}

impl TuiTableSystem for CanvasTuiSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Canvas>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        let rec = painter.recommended_raster_size(inner.width, inner.height);
        let is_unicode = matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
        let metrics = painter.metrics();
        let (px_w, px_h) = metrics.raster_pixel_size(
            inner.width,
            inner.height,
            rec,
            is_unicode,
            MAX_TUI_CANVAS_EDGE,
        );
        if px_w == 0 || px_h == 0 {
            return false;
        }
        let logical_w = (f32::from(inner.width) * metrics.cell_width).max(1.0);
        let logical_h = (f32::from(inner.height) * metrics.cell_height).max(1.0);
        let paint_size = CanvasPaintSize::new(logical_w, logical_h);
        let stable_key = node_stable_key(node);

        let (mut slot, rebound) = NodeScratchPool::lease(&self.pool, node.raw());
        if rebound {
            slot.last_recorded = None;
        }

        // Check direct callback first (always dynamic).
        let has_direct = self
            .direct
            .as_ref()
            .is_some_and(|reg| reg.contains(node));

        if !has_direct {
            let draw_list_res = row.draw_list();
            let Some(dl) = store.resource::<DrawList>(draw_list_res) else {
                return false;
            };
            let key = RecordedCacheKey {
                node: node.raw(),
                draw_list: draw_list_res,
                generation: row.generation(),
                px_w,
                px_h,
                logical_w_bits: logical_w.to_bits(),
                logical_h_bits: logical_h.to_bits(),
            };
            if slot.last_recorded == Some(key)
                && slot.rgba.len() == (px_w as usize) * (px_h as usize) * 4
            {
                let buf = PixelBuffer::new(&slot.rgba, px_w, px_h);
                return painter.paint_raster_keyed(inner, stable_key, &buf);
            }
            let Some((pm, mask_scratch, rgba)) = slot.ensure_buffers(px_w, px_h) else {
                return false;
            };
            pm.fill(Color::TRANSPARENT);
            {
                let sink =
                    TinySkiaCanvasSink::with_mask_scratch(pm.as_mut(), logical_w, logical_h, mask_scratch);
                let mut guarded = GuardedPainter::new(sink);
                dl.replay(&mut guarded);
            }
            unpremultiply_rgba_into(pm.data(), rgba);
            slot.last_recorded = Some(key);
            let buf = PixelBuffer::new(&slot.rgba, px_w, px_h);
            return painter.paint_raster_keyed(inner, stable_key, &buf);
        }

        slot.last_recorded = None;
        let Some((pm, mask_scratch, rgba)) = slot.ensure_buffers(px_w, px_h) else {
            return false;
        };
        pm.fill(Color::TRANSPARENT);
        let painted = {
            let sink =
                TinySkiaCanvasSink::with_mask_scratch(pm.as_mut(), logical_w, logical_h, mask_scratch);
            let mut guarded = GuardedPainter::new(sink);
            self.direct
                .as_ref()
                .is_some_and(|reg| reg.paint(node, &mut guarded, paint_size))
        };
        if !painted {
            return false;
        }
        unpremultiply_rgba_into(pm.data(), rgba);
        let buf = PixelBuffer::new(&slot.rgba, px_w, px_h);
        painter.paint_raster_keyed(inner, stable_key, &buf)
    }
}

#[inline]
fn node_stable_key(node: NodeId) -> u64 {
    0x434E_5600_0000_0000u64 ^ u64::from(node.raw()).max(1)
}

/// Registers a recorded-only [`CanvasTuiSystem`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(CanvasTuiSystem::new());
}

/// Registers a [`CanvasTuiSystem`] with an in-process [`DirectCanvasRegistry`] on `backend`.
pub fn register_on_with_direct<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    direct: DirectCanvasRegistry,
) {
    backend.register_table_system(CanvasTuiSystem::with_direct(direct));
}

/// Registers [`CanvasTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(CanvasTuiSystem::new());
}
