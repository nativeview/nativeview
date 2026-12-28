//! Pixel-verified `BoxShape` edge cases on the Skia backend, each also checked for flat
//! `DisplayList` vs retained `CompositorScene` parity:
//! - collapsed inner path (`border_width >= min(w, h) / 2`) and collapsed inset-shadow hole
//! - outer shadow with negative `spread_radius`
//! - negative `outline-offset`
//! - `BoxShape::Path` border, spread outer/inset shadows, and outline
//! - `overflow: clip` + `border_shape` + `clip-path` on one node

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, ShapeCmd, pct, px};
use nativeview_tables::tables::{
    BoxShadow, BoxShadows, Layout, Overflow, Position, Visual, register_core_tables,
};
use nativeview_engine::StoreBackend;

use super::border_shape::{close_rgb, make_backend, rgb};

const BG: (u8, u8, u8) = (0, 0, 0);
const RED: (u8, u8, u8) = (255, 0, 0);
const GREEN: (u8, u8, u8) = (0, 255, 0);
const WHITE: (u8, u8, u8) = (255, 255, 255);
const YELLOW: (u8, u8, u8) = (250, 204, 21);
const MAGENTA: (u8, u8, u8) = (236, 72, 153);
const CARD: (u8, u8, u8) = (30, 30, 36);

#[inline]
fn c(v: (u8, u8, u8)) -> Rgba {
    Rgba::rgb(v.0, v.1, v.2)
}

/// Builds a black root of `vw x vh`, lets `build` add absolutely positioned children, rasterizes
/// the retained scene, and asserts the flat `DisplayList` renders the same pixels.
fn render(
    vw: f32,
    vh: f32,
    build: impl FnOnce(&mut Transaction<'_>) -> Vec<NodeId>,
) -> PixelBuffer {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(c(BG));
        let kids = build(&mut tx);
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
    }
    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let mut pb = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut pb, ColorRgba::BLACK);

    let dl = backend.materialize_display_list().clone();
    let mut surface = CpuSkiaSurface::new(vw as u32, vh as u32).expect("dl surface");
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, None)
        .expect("render dl");
    let mut dl_pb = PixelBuffer::new(vw as u32, vh as u32);
    surface.copy_to_pixel_buffer(&mut dl_pb).expect("readback dl");
    assert!(pb.to_rgba8() == dl_pb.to_rgba8(), "DisplayList must match retained scene pixels");
    pb
}

fn abs_box(tx: &mut Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    id
}

fn fill_child(tx: &mut Transaction<'_>, parent: NodeId, w: f32, h: f32) {
    let child = tx.create();
    tx.edit::<Layout>(child).width(Length::points(w)).height(Length::points(h));
    tx.edit::<Visual>(child).background(c(MAGENTA));
    tx.set_children(parent, &[child]);
}

/// Triangle `BoxShape::Path` with its apex at the top center and its base on the bottom edge.
fn triangle() -> BoxShape {
    BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), pct(100.0)),
        ShapeCmd::LineTo(pct(50.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), pct(100.0)),
        ShapeCmd::Close,
    ])
}

#[test]
fn collapsed_inner_path_fills_border_and_collapsed_inset_hole_fills_solid() {
    let border = (250u8, 250u8, 250u8);
    let pb = render(160.0, 70.0, |tx| {
        // 40x30 box, 16px border >= min(w, h) / 2 = 15: the inner path collapses.
        let thick = abs_box(tx, 10.0, 10.0, 40.0, 30.0);
        tx.edit::<Visual>(thick)
            .background(Rgba::rgb(20, 40, 200))
            .border_width(16.0)
            .border_color(c(border))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(2.0, 2.0, 0.0, c(GREEN)).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(4.0))));
        fill_child(tx, thick, 40.0, 30.0);

        // 60x40 box, inset shadow spread 25 > 20: the hole collapses to a solid blurred fill.
        let solid = abs_box(tx, 80.0, 10.0, 60.0, 40.0);
        tx.edit::<Visual>(solid)
            .background(c(CARD))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(0.0, 0.0, 6.0, c(GREEN)).spread(25.0).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(6.0))));
        vec![thick, solid]
    });

    // The border covers the whole box: no background, inset shadow, or clipped child shows.
    for (x, y) in [(30, 25), (14, 14), (46, 36), (25, 18)] {
        assert_eq!(rgb(&pb, x, y), border, "collapsed inner path at ({x},{y})");
    }
    assert_eq!(rgb(&pb, 10, 10), BG, "rounded corner stays outside the shape");
    assert_eq!(rgb(&pb, 30, 42), BG, "no inset shadow or child below the box");

    // Collapsed hole: the padding box is solid shadow color, edge to edge.
    for (x, y) in [(110, 30), (82, 30), (137, 30), (110, 12), (110, 47)] {
        assert_eq!(rgb(&pb, x, y), GREEN, "collapsed inset-shadow hole at ({x},{y})");
    }
    assert_eq!(rgb(&pb, 78, 30), BG, "inset shadow stays inside the box");
}

#[test]
fn outer_shadow_with_negative_spread_shrinks_the_shadow_shape() {
    let pb = render(100.0, 100.0, |tx| {
        let b = abs_box(tx, 20.0, 10.0, 60.0, 60.0);
        tx.edit::<Visual>(b)
            .background(Rgba::rgb(20, 40, 200))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(0.0, 20.0, 0.0, c(RED)).spread(-10.0),
            ])))
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(10.0))));
        vec![b]
    });
    // Shadow = box shrunk by 10 and shifted down 20: x 30..70, y 40..80 (visible below y = 70).
    assert_eq!(rgb(&pb, 50, 75), RED, "shrunk shadow below the box");
    assert_eq!(rgb(&pb, 35, 77), RED, "shrunk shadow near its bottom-left");
    assert_eq!(rgb(&pb, 25, 75), BG, "negative spread pulls the left edge in to x = 30");
    assert_eq!(rgb(&pb, 74, 75), BG, "negative spread pulls the right edge in to x = 70");
    assert_eq!(rgb(&pb, 50, 82), BG, "negative spread pulls the bottom edge up to y = 80");
    assert_eq!(rgb(&pb, 50, 40), (20, 40, 200), "shadow never shows under the box");
}

#[test]
fn negative_outline_offset_draws_the_ring_inside_the_shape() {
    let card = (30u8, 42u8, 66u8);
    let pb = render(120.0, 80.0, |tx| {
        let b = abs_box(tx, 20.0, 10.0, 80.0, 60.0);
        tx.edit::<Visual>(b)
            .background(c(card))
            .outline_width(3.0)
            .outline_offset(-6.0)
            .outline_color(c(YELLOW))
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(8.0))));
        vec![b]
    });
    // Ring between insets 3 and 6: y 13..16 on the top edge, x 94..97 on the right edge.
    assert_eq!(rgb(&pb, 60, 14), YELLOW, "ring inside top edge");
    assert_eq!(rgb(&pb, 95, 40), YELLOW, "ring inside right edge");
    assert_eq!(rgb(&pb, 60, 11), card, "fill between edge and ring");
    assert_eq!(rgb(&pb, 60, 18), card, "fill inside the ring");
    assert_eq!(rgb(&pb, 60, 40), card, "center untouched");
    assert_eq!(rgb(&pb, 60, 8), BG, "nothing outside the shape");
}

#[test]
fn box_shape_path_border_spread_shadows_and_outline() {
    let fill = (60u8, 200u8, 120u8);
    let pb = render(420.0, 150.0, |tx| {
        let bordered = abs_box(tx, 20.0, 20.0, 100.0, 100.0);
        tx.edit::<Visual>(bordered)
            .background(c(fill))
            .border_width(3.0)
            .border_color(c(WHITE))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(0.0, 0.0, 0.0, c(RED)).spread(6.0),
            ])))
            .border_shape(Some(&BoxShapeRes(triangle())));

        let inset = abs_box(tx, 160.0, 20.0, 100.0, 100.0);
        tx.edit::<Visual>(inset)
            .background(c(CARD))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(0.0, 0.0, 0.0, c(GREEN)).spread(10.0).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(triangle())));

        let outlined = abs_box(tx, 290.0, 20.0, 100.0, 100.0);
        tx.edit::<Visual>(outlined)
            .background(Rgba::rgb(20, 40, 200))
            .outline_width(2.0)
            .outline_offset(4.0)
            .outline_color(c(YELLOW))
            .border_shape(Some(&BoxShapeRes(triangle())));
        vec![bordered, inset, outlined]
    });

    // Bordered triangle: base on y = 120, apex at (70, 20).
    assert_eq!(rgb(&pb, 70, 90), fill, "path fill");
    assert_eq!(rgb(&pb, 70, 118), WHITE, "3px border inside the base");
    assert_eq!(rgb(&pb, 70, 123), RED, "6px spread shadow below the base");
    assert_eq!(rgb(&pb, 70, 128), BG, "spread ends 6px below the base");
    assert_eq!(rgb(&pb, 70, 16), RED, "round-joined spread around the apex");
    assert_eq!(rgb(&pb, 70, 11), BG, "spread ends 6px above the apex");
    assert_eq!(rgb(&pb, 23, 23), BG, "AABB corner outside the path");

    // Inset spread on a path: a 10px band inside every edge.
    assert_eq!(rgb(&pb, 210, 116), GREEN, "inset spread band above the base");
    assert_eq!(rgb(&pb, 210, 105), CARD, "fill beyond the inset spread");
    assert_eq!(rgb(&pb, 210, 123), BG, "inset shadow stays inside the path");

    // Outline offset 4, width 2: ring 4..6px outside the base.
    assert_eq!(rgb(&pb, 340, 125), YELLOW, "outline ring below the base");
    assert_eq!(rgb(&pb, 340, 122), BG, "outline offset gap");
    assert_eq!(rgb(&pb, 340, 128), BG, "outline ends 6px below the base");
    assert_eq!(rgb(&pb, 340, 90), (20, 40, 200), "path fill under the outline");
}

#[test]
fn overflow_clip_border_shape_and_clip_path_combine_on_one_node() {
    let pb = render(140.0, 140.0, |tx| {
        let b = abs_box(tx, 20.0, 20.0, 100.0, 100.0);
        tx.edit::<Visual>(b)
            .background(Rgba::rgb(20, 40, 200))
            .border_width(4.0)
            .border_color(c(WHITE))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .clip_path(Some(&BoxShapeRes(BoxShape::inset(0.0, 50.0, 0.0, 0.0, 0.0))))
            .border_shape(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), px(50.0)))));
        fill_child(tx, b, 100.0, 100.0);
        vec![b]
    });
    // Circle centered (70, 70) r = 50; clip-path keeps x < 70; overflow clips at r = 46.
    assert_eq!(rgb(&pb, 40, 70), MAGENTA, "child inside circle and clip-path");
    assert_eq!(rgb(&pb, 68, 70), MAGENTA, "child just left of the clip-path edge");
    assert_eq!(rgb(&pb, 72, 70), BG, "clip-path removes the right half");
    assert_eq!(rgb(&pb, 100, 70), BG, "clip-path removes the right half deep inside");
    assert_eq!(rgb(&pb, 21, 70), WHITE, "border on the circle edge");
    assert!(close_rgb(rgb(&pb, 26, 70), MAGENTA, 8), "child clipped at the inner border edge");
    assert_eq!(rgb(&pb, 24, 24), BG, "border-shape clips the AABB corner");
    assert_eq!(rgb(&pb, 40, 21), BG, "border-shape clips above the arc");
}

#[test]
fn svg_clip_path_nonzero_and_evenodd_stars_render_distinct_centers() {
    // Two 100x100 magenta cards side-by-side clipped by the same 5-point self-intersecting star:
    // left uses default NonZero (center filled), right uses EvenOdd (center punched out to BG).
    let star_d = "M 50 0 L 80 100 L 0 38 L 100 38 L 20 100 Z";
    let nz = BoxShapeRes(BoxShape::from_svg_path(star_d));
    let eo = BoxShapeRes(BoxShape::from_svg_path(&format!("evenodd, {star_d}")));

    let pb = render(220.0, 120.0, |tx| {
        let left = abs_box(tx, 10.0, 10.0, 100.0, 100.0);
        tx.edit::<Visual>(left).background(c(MAGENTA)).clip_path(Some(&nz));

        let right = abs_box(tx, 110.0, 10.0, 100.0, 100.0);
        tx.edit::<Visual>(right).background(c(MAGENTA)).clip_path(Some(&eo));
        vec![left, right]
    });

    assert_eq!(rgb(&pb, 60, 62), MAGENTA, "NonZero star center must be filled");
    assert_eq!(rgb(&pb, 60, 28), MAGENTA, "NonZero star top arm must be filled");
    assert_eq!(rgb(&pb, 15, 15), BG, "outside NonZero star must stay BG");

    assert_eq!(rgb(&pb, 160, 62), BG, "EvenOdd star center must be clipped out to BG");
    assert_eq!(rgb(&pb, 160, 28), MAGENTA, "EvenOdd star top arm must be filled");
    assert_eq!(rgb(&pb, 115, 15), BG, "outside EvenOdd star must stay BG");
}
