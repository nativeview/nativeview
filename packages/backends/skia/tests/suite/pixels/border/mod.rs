//! Skia border geometry, pixel by pixel: a white border over a black backdrop, so a pixel's red
//! channel is the border's coverage. Ports the coverage tests of the deleted software
//! `BorderRing` (CSS border box minus the padding box): square inner miter, inner arc radius
//! `r - w`, sub-pixel widths, and widths of at least half the box filling it.

mod shape;
mod shape_edges;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Visual};

/// A `w x h` node at the origin with a white `width` border of `radius` over a black backdrop.
struct Ring {
    buf: PixelBuffer,
}

impl Ring {
    fn new(w: f32, h: f32, radius: f32, width: f32) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (vw, vh) = (w.max(1.0) + 8.0, h.max(1.0) + 8.0);
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(vw))
                .height(Length::points(vh));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
            let node = tx.create();
            tx.edit::<Layout>(node)
                .width(Length::points(w))
                .height(Length::points(h));
            tx.edit::<Visual>(node)
                .border_color(Rgba::WHITE)
                .border_width(width)
                .border_radius(radius);
            tx.set_children(NodeId::ROOT, &[node]);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::with_layout_and_text_engine(
            nativeview_layout::TaffyStoreLayout::new(),
            Arc::new(CosmicTextEngine::new_without_system_fonts()),
        );
        let viewport = Viewport {
            width: vw,
            height: vh,
            scale_factor: 1.0,
        };
        backend.set_viewport(SurfaceId::ROOT, viewport);
        backend.commit(&store, &changes).expect("commit");
        let mut buf = PixelBuffer::new(vw as u32, vh as u32);
        backend.rasterize(&mut buf, ColorRgba::BLACK);
        Self { buf }
    }

    /// Border coverage of pixel `(x, y)` in `0.0..=1.0`.
    fn px(&self, x: u32, y: u32) -> f32 {
        let (r, g, b) = self.buf.get_rgb(x, y).expect("pixel in bounds");
        assert!(r == g && g == b, "white over black stays gray at ({x}, {y})");
        f32::from(r) / 255.0
    }
}

#[test]
fn square_6px_border_keeps_square_corners_and_an_empty_padding_box() {
    let r = Ring::new(40.0, 40.0, 0.0, 6.0);
    assert_eq!(r.px(0, 0), 1.0, "outer corner pixel is fully covered");
    assert_eq!(r.px(5, 5), 1.0, "inner corner pixel stays square (miter), fully covered");
    assert_eq!(r.px(5, 20), 1.0, "last border column");
    assert_eq!(r.px(6, 6), 0.0, "first padding-box pixel");
    assert_eq!(r.px(6, 20), 0.0);
    assert_eq!(r.px(20, 20), 0.0, "padding box center");
    assert_eq!(r.px(39, 39), 1.0, "opposite corner");
    assert_eq!(r.px(40, 20), 0.0, "outside the border box");
}

#[test]
fn rounded_border_has_an_inner_arc_of_radius_minus_width() {
    // 40x40, radius 16, width 4: inner radius 12; both arcs centered at (16, 16).
    let r = Ring::new(40.0, 40.0, 16.0, 4.0);
    // (5.5, 5.5) is 14.8px from the arc center: outside the inner arc (12), inside the outer
    // (16). A square inner corner would put it in the padding box.
    assert_eq!(r.px(5, 5), 1.0, "inside the ring between the two arcs");
    // (8.5, 8.5) is 10.6px from the arc center: inside the padding box's rounded corner.
    assert_eq!(r.px(8, 8), 0.0, "inner-arc pixel inside the padding box");
    assert_eq!(r.px(0, 0), 0.0, "outside the outer arc");
    assert_eq!(r.px(1, 20), 1.0, "straight edge inside the 4px border");
    assert_eq!(r.px(4, 20), 0.0, "straight edge just inside the padding box");
    // Symmetric on every corner.
    assert_eq!(r.px(34, 34), 1.0);
    assert_eq!(r.px(31, 31), 0.0);
}

#[test]
fn sub_pixel_width_covers_its_fraction_of_the_edge_pixel() {
    let r = Ring::new(20.0, 20.0, 0.0, 0.5);
    for x in [0, 19] {
        assert!((r.px(x, 10) - 0.5).abs() <= 2.0 / 255.0, "x {x}: {}", r.px(x, 10));
    }
    assert_eq!(r.px(1, 10), 0.0);
    assert_eq!(r.px(18, 10), 0.0);
    // Row coverage sums to both edges' width.
    let row: f32 = (0..20).map(|x| r.px(x, 10)).sum();
    assert!((row - 1.0).abs() <= 4.0 / 255.0, "{row}");
}

#[test]
fn width_of_at_least_half_the_box_fills_the_whole_border_box() {
    for width in [5.0, 8.0, 1e6] {
        let square = Ring::new(10.0, 10.0, 0.0, width);
        for (x, y) in [(0, 0), (5, 5), (9, 9), (0, 9), (4, 6)] {
            assert_eq!(square.px(x, y), 1.0, "width {width} at ({x}, {y})");
        }
        if width * 2.0 <= 10.0 {
            // Wider borders grow the border box (layout floors it at both borders, like CSS).
            assert_eq!(square.px(10, 5), 0.0, "width {width}: outside the box");
        }
        let circle = Ring::new(10.0, 10.0, 5.0, width);
        assert_eq!(circle.px(5, 5), 1.0, "width {width}: filled center");
        assert_eq!(circle.px(0, 0), 0.0, "width {width}: outside the circle");
    }
    // Non-square box: width over half the short side fills it too.
    let bar = Ring::new(30.0, 6.0, 0.0, 4.0);
    assert!((0..30).all(|x| (0..6).all(|y| bar.px(x, y) == 1.0)));
}
