//! Draws circular and linear gauges, including tinted tracks and outlined value labels.
#![warn(missing_docs)]

use nativeview_abi::ColorRgba;
use nativeview_backend_svg::{
    CompositorTableSystem, SvgBackend, SvgPainter, SvgTableRegistry, SvgTableSystem,
};
use nativeview_gauge::Gauge;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::paint_watched_slots;

/// Registers the gauge exporter before the first commit.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut SvgBackend<L>) {
    backend.register_table_system(GaugeSvgSystem);
}

/// Registers the painter in a standalone registry.
pub fn register(registry: &mut SvgTableRegistry) {
    registry.register(GaugeSvgSystem);
}

/// Standalone vector export for [Gauge] nodes.
#[derive(Default)]
pub struct GaugeSvgSystem;

impl CompositorTableSystem for GaugeSvgSystem {
    fn slot(&self) -> TableSlot {
        Gauge::slot()
    }
    fn watched_slots(&self) -> TableSet {
        paint_watched_slots()
    }
}

impl SvgTableSystem for GaugeSvgSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Gauge>(node) else {
            return false;
        };
        if !painter.has_area() {
            return false;
        }
        let (w, h) = (painter.width(), painter.height());
        let fraction = row.normalized_fraction();
        let color = row
            .tint()
            .map(ColorRgba::from)
            .unwrap_or_else(|| painter.inherited_text_color());
        let track = color.with_alpha(((u16::from(color.a) + 2) / 5) as u8);
        painter.title(row.label());
        if row.style().is_circular() {
            let diameter = w.min(h);
            let stroke = (diameter * 0.14).clamp(2.0, 12.0).min(diameter * 0.45);
            let radius = (diameter - stroke) * 0.5;
            painter.stroke_ring(radius, stroke, 1.0, track);
            painter.stroke_ring(radius, stroke, fraction, color);
            if !row.value_text().is_empty() {
                painter.centered_label(row.value_text(), (diameter * 0.25).clamp(8.0, 28.0), 600);
            }
        } else {
            let height = if h <= 12.0 { h } else { 8.0 };
            let y = (h - height) * 0.5;
            let radius = height * 0.5;
            painter.fill_rounded_rect(0.0, y, w, height, radius, track);
            if fraction > 0.0 {
                let fill = w * fraction;
                let x = leading_edge(w, fill, painter.is_rtl());
                painter.push_clip_rounded_rect(
                    0.0,
                    y,
                    w,
                    height,
                    radius,
                    nativeview_tables::tables::CornerCurve::Circular,
                );
                painter.fill_rounded_rect(x, y, fill, height, radius, color);
                painter.pop_clip();
            }
        }
        true
    }
}

fn leading_edge(width: f32, fill: f32, rtl: bool) -> f32 {
    if rtl { width - fill } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_fill_tracks_the_leading_edge() {
        assert_eq!(leading_edge(120.0, 40.0, true), 80.0);
        assert_eq!(leading_edge(120.0, 40.0, false), 0.0);
        assert_eq!(leading_edge(120.0, 120.0, true), 0.0);
    }
}
