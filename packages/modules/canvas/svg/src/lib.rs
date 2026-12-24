//! Vector-export [`SvgTableSystem`] leaf adapter for `nativeview-canvas` (`nv.canvas`).
//!
//! Replays direct in-process [`DirectCanvasRegistry`] callbacks and recorded [`DrawList`] streams
//! through [`GuardedPainter<SvgCanvasSink<'_>>`] onto [`SvgPainter`], emitting native vector
//! rectangles, circles, lines, polylines, and clip groups.
//!
//! ## Example
//!
//! ```rust
//! use nativeview_backend_svg::SvgBackend;
//!
//! let mut backend = SvgBackend::new();
//! nativeview_canvas_svg::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use nativeview_abi::{finite_non_neg_f32, ColorRgba};
use nativeview_backend_svg::{SvgBackend, SvgPainter, SvgTableRegistry, SvgTableSystem};
use nativeview_canvas::{
    Canvas, CanvasPaintSize, CanvasSink, DirectCanvasRegistry, DrawList, GuardedPainter,
    PolylinePoints,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Visual};

/// Post-sanitization [`CanvasSink`] emitting native SVG vector elements onto an [`SvgPainter`].
pub struct SvgCanvasSink<'a, 'b> {
    painter: &'a mut SvgPainter<'b>,
    width: f32,
    height: f32,
}

impl<'a, 'b> SvgCanvasSink<'a, 'b> {
    /// Creates a new sink targeting `painter`.
    #[inline]
    pub fn new(painter: &'a mut SvgPainter<'b>) -> Self {
        let width = finite_non_neg_f32(painter.width());
        let height = finite_non_neg_f32(painter.height());
        Self {
            painter,
            width,
            height,
        }
    }
}

impl CanvasSink for SvgCanvasSink<'_, '_> {
    #[inline]
    fn clear(&mut self, color: ColorRgba) {
        if color.a == 0 || self.width <= 0.0 || self.height <= 0.0 {
            return;
        }
        self.painter
            .fill_rect(0.0, 0.0, self.width, self.height, color);
    }

    #[inline]
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        self.painter.fill_rect(x, y, w, h, color);
    }

    #[inline]
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: ColorRgba) {
        self.painter.fill_rounded_rect(x, y, w, h, radius, color);
    }

    #[inline]
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        self.painter.fill_circle(cx, cy, radius, color);
    }

    #[inline]
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        self.painter.stroke_line(x0, y0, x1, y1, width, color);
    }

    #[inline]
    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        self.painter.stroke_polyline(points.iter(), width, color);
    }

    #[inline]
    fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.painter.push_clip_rect(x, y, w, h);
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.painter.pop_clip();
    }
}

/// [`SvgTableSystem`] plugin painting [`Canvas`] (`nv.canvas`) nodes via [`DirectCanvasRegistry`]
/// callbacks or recorded [`DrawList`] streams.
#[derive(Debug, Default, Clone)]
pub struct CanvasSvgSystem {
    direct: Option<DirectCanvasRegistry>,
}

impl CanvasSvgSystem {
    /// Creates a recorded-only canvas plugin for `SvgBackend`.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self { direct: None }
    }

    /// Creates a canvas plugin backed by an in-process [`DirectCanvasRegistry`], falling back to
    /// recorded [`DrawList`] replay for nodes without a bound closure.
    #[inline]
    #[must_use]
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

impl CompositorTableSystem for CanvasSvgSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Canvas::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::Foreground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit())
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        self.direct.is_some()
    }

    #[inline]
    fn remove_node(&self, node: NodeId) {
        if let Some(reg) = &self.direct {
            reg.remove(node);
        }
    }

    #[inline]
    fn reset(&self) {
        if let Some(reg) = &self.direct {
            reg.clear();
        }
    }
}

impl SvgTableSystem for CanvasSvgSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Canvas>(node) else {
            return false;
        };
        let size = CanvasPaintSize::new(
            finite_non_neg_f32(painter.width()),
            finite_non_neg_f32(painter.height()),
        );
        if size.width <= 0.0 || size.height <= 0.0 {
            return false;
        }
        let has_direct = self.direct.as_ref().is_some_and(|reg| reg.contains(node));
        let draw_list = (!has_direct)
            .then(|| store.resource::<DrawList>(row.draw_list()))
            .flatten();
        if !has_direct && draw_list.is_none() {
            return false;
        }
        painter.push_clip_rect(0.0, 0.0, size.width, size.height);
        let painted = {
            let sink = SvgCanvasSink::new(painter);
            let mut guarded = GuardedPainter::new(sink);
            if let Some(reg) = &self.direct
                && reg.paint(node, &mut guarded, size)
            {
                true
            } else if let Some(dl) = draw_list {
                dl.replay(&mut guarded);
                true
            } else {
                false
            }
        };
        painter.pop_clip();
        painted
    }
}

/// Registers a recorded-only [`CanvasSvgSystem`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut SvgBackend<L>) {
    backend.register_table_system(CanvasSvgSystem::new());
}

/// Registers a [`CanvasSvgSystem`] with an in-process [`DirectCanvasRegistry`] on `backend`.
pub fn register_on_with_direct<L: StoreLayoutEngine>(
    backend: &mut SvgBackend<L>,
    direct: DirectCanvasRegistry,
) {
    backend.register_table_system(CanvasSvgSystem::with_direct(direct));
}

/// Registers [`CanvasSvgSystem`] on `registry`.
pub fn register(registry: &mut SvgTableRegistry) {
    registry.register(CanvasSvgSystem::new());
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_svg::SvgBackend;
    use nativeview_canvas::{Canvas, DrawListRecorder};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::Layout;

    use super::*;

    #[test]
    fn replays_draw_list_into_vector_svg() {
        let mut rec = DrawListRecorder::new();
        rec.clear(ColorRgba::rgb(10, 20, 30));
        rec.fill_rounded_rect(4.0, 4.0, 40.0, 20.0, 6.0, ColorRgba::rgb(255, 128, 0));
        rec.fill_circle(30.0, 30.0, 8.0, ColorRgba::rgb(0, 200, 120));
        rec.stroke_polyline(&[(2.0, 2.0), (16.0, 10.0), (32.0, 6.0)], 2.0, ColorRgba::WHITE);
        let dl = rec.finish();

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(64.0))
                .height(Length::points(48.0));
            tx.edit::<Canvas>(NodeId::ROOT).draw_list(Some(&dl));
            tx.commit_into(&mut changes);
        }

        let mut backend = SvgBackend::new();
        register_on(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 64.0,
                height: 48.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");
        let svg = backend.export_svg(&store);
        assert!(svg.contains("#0a141e"), "{svg}");
        assert!(svg.contains("<circle cx=\"30\" cy=\"30\" r=\"8\""), "{svg}");
        assert!(svg.contains("M2 2 L16 10 L32 6"), "{svg}");
    }

    #[test]
    fn empty_canvas_emits_no_clip_or_group() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(64.0))
                .height(Length::points(48.0));
            tx.edit::<Canvas>(NodeId::ROOT).draw_list(None);
            tx.commit_into(&mut changes);
        }
        let mut backend = SvgBackend::new();
        register_on(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 64.0,
                height: 48.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");
        let svg = backend.export_svg(&store);
        assert!(!svg.contains("<clipPath"), "empty canvas must not intern clipPath: {svg}");
        assert!(!svg.contains("<g"), "empty canvas must not emit empty group: {svg}");
    }
}
