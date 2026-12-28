//! Renders chart specifications with the standalone vector renderer and the resolved palette.
#![warn(missing_docs)]

use nativeview_backend_svg::FragmentCache;
use nativeview_backend_svg::{
    CompositorTableSystem, SvgBackend, SvgPainter, SvgTableRegistry, SvgTableSystem,
};
use nativeview_charts::{Chart, ChartPalette, ChartSpec, render_standalone_svg};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::paint_watched_slots;

/// Registers the charts exporter before the first commit.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut SvgBackend<L>) {
    backend.register_table_system(ChartSvgSystem::default());
}

/// Registers the painter in a standalone registry.
pub fn register(registry: &mut SvgTableRegistry) {
    registry.register(ChartSvgSystem::default());
}

/// Standalone vector export for [Chart] nodes.
#[derive(Default)]
pub struct ChartSvgSystem(FragmentCache<(u64, ChartPalette, u32, u32)>);

impl CompositorTableSystem for ChartSvgSystem {
    fn slot(&self) -> TableSlot {
        Chart::slot()
    }
    fn watched_slots(&self) -> TableSet {
        paint_watched_slots()
    }
    fn reset(&self) {
        self.0.clear();
    }
}

impl SvgTableSystem for ChartSvgSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Chart>(node) else {
            return false;
        };
        if !painter.has_area() {
            return false;
        }
        let (w, h) = (painter.width(), painter.height());
        let Some(spec) = store.resource::<ChartSpec>(row.spec()) else {
            return false;
        };
        let palette = store.resource::<ChartPalette>(row.palette()).unwrap_or(
            if painter.is_dark_color_scheme() {
                ChartPalette::DEFAULT_DARK
            } else {
                ChartPalette::DEFAULT_LIGHT
            },
        );
        let key = (spec.content_hash(), palette, w.to_bits(), h.to_bits());
        let Some(svg) = self.0.get_or_build(key, || {
            Some((
                render_standalone_svg(&spec.to_owned(), &palette, w.max(2.0), h.max(2.0)),
                (),
            ))
        }) else {
            return false;
        };
        painter.title(if row.aria_label().is_empty() {
            row.title()
        } else {
            row.aria_label()
        });
        painter.push_clip_rect(0.0, 0.0, w, h);
        painter.write_body_with_prefix(|out, prefix| write_scoped_chart(&svg.0, prefix, node, out));
        painter.pop_clip();
        true
    }
}

// Only the chart emitter's quoted attributes can introduce local identifiers.
// Keep escaped label text (including literal url(#...) strings) untouched.
fn write_scoped_chart(markup: &str, prefix: &str, node: NodeId, out: &mut String) {
    use std::fmt::Write as _;
    let mut start = 0;
    for (offset, _) in markup.match_indices("nv-ch-") {
        let before = &markup[start..offset];
        if before.ends_with(" id=\"") || before.ends_with("=\"url(#") {
            out.push_str(before);
            let _ = write!(out, "{prefix}n{}-", node.raw());
            start = offset;
        }
    }
    out.push_str(&markup[start..]);
}
