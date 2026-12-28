//! Skia adapter for `nativeview-canvas` (`SkiaTableSystem`).
//!
//! Direct in-process [`DirectCanvasRegistry`] closures and recorded [`DrawList`] streams both
//! draw through one [`SkiaCanvasPainter`] (`GuardedPainter<SkiaCanvasSink>`) onto the
//! renderer's [`PluginCanvas`], which records them into a cached Skia picture.

mod readback;
mod sink;

pub use sink::{SkiaCanvasPainter, SkiaCanvasSink};

use nativeview_backend_skia::{CompositorTableSystem, PluginCanvas, SkiaTableSystem};
use nativeview_canvas::{Canvas, DirectCanvasRegistry, DrawList};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// `SkiaTableSystem` plugin painting [`Canvas`] (`nv.canvas`) nodes via direct in-process
/// [`DirectCanvasRegistry`] callbacks or recorded [`DrawList`] streams.
#[derive(Debug, Default, Clone)]
pub struct CanvasSkiaSystem {
    direct: Option<DirectCanvasRegistry>,
}

impl CanvasSkiaSystem {
    /// Creates a recorded-only Skia canvas plugin (for out-of-process / wire hosts).
    #[inline]
    pub fn new() -> Self {
        Self { direct: None }
    }

    /// Creates a Skia canvas plugin backed by an in-process [`DirectCanvasRegistry`], falling back
    /// to recorded [`DrawList`] replay for nodes without a bound direct closure.
    #[inline]
    pub fn with_direct(registry: DirectCanvasRegistry) -> Self {
        Self {
            direct: Some(registry),
        }
    }

    /// Returns the attached [`DirectCanvasRegistry`], if configured.
    #[inline]
    pub fn direct(&self) -> Option<&DirectCanvasRegistry> {
        self.direct.as_ref()
    }
}

impl CompositorTableSystem for CanvasSkiaSystem {
    fn slot(&self) -> TableSlot {
        Canvas::slot()
    }

    fn may_handle_remove_node(&self) -> bool {
        self.direct.is_some()
    }

    fn remove_node(&self, node: NodeId) {
        if let Some(reg) = &self.direct {
            reg.remove(node);
        }
    }

    fn reset(&self) {
        if let Some(reg) = &self.direct {
            reg.clear();
        }
    }
}

impl SkiaTableSystem for CanvasSkiaSystem {
    /// [`SkiaCanvasSink`] isolates its own `Clear` / `Src` clears.
    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Canvas>(node) else {
            return false;
        };
        let (mut painter, size) = SkiaCanvasPainter::new(target);
        if let Some(reg) = &self.direct
            && reg.paint(node, &mut painter, size)
        {
            return true;
        }
        let Some(dl) = store.resource::<DrawList>(row.draw_list()) else {
            return false;
        };
        dl.replay(&mut painter);
        true
    }
}

#[cfg(test)]
mod tests;
