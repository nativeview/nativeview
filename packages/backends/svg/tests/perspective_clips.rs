//! Flattened perspective and filter regions follow what is visible, not what a clip hides.
#![cfg(not(target_arch = "wasm32"))]

mod parity_support;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgDocumentBuffers, SvgReplaySink};
use nativeview_compositor::ReplaySink;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    FadingEdgeExtents, FlexDirection, Layout, MaskImage, Overflow, Position, Scroll, ScrollAxes, Transform, Visual,
};
use nativeview_tables::transform::Mat4;
use parity_support::rasterize_svg_rgba;
use usvg::roxmltree::Document;

const W: u32 = 400;
const H: u32 = 400;
/// The 200×300 card at (100, 50).
const CARD: LayoutRect = LayoutRect { x: 100., y: 50., width: 200., height: 300. };

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hides {
    Overflow { radius: f32 },
    Scroll { offset: f32 },
    ClipPath,
}

/// `(x0, y0, x1, y1)` of everything more than half opaque.
fn ink(svg: &str) -> Option<(u32, u32, u32, u32)> {
    Document::parse(svg).expect("well-formed XML");
    let rgba = rasterize_svg_rgba(svg, W, H);
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if p[3] > 128 {
            let (x, y) = (i as u32 % W, i as u32 / W);
            let b = found.unwrap_or((x, y, x, y));
            found = Some((b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)));
        }
    }
    found
}

/// The card tilted by `perspective(600) rotate_x(30)`, holding a list of `rows` 50px rows.
fn card(rows: usize, background: bool, hides: Hides) -> String {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(W as f32)).height(Length::points(H as f32));
    let node = tx.create();
    tx.edit::<Layout>(node)
        .position(Position::Absolute)
        .inset_left(Length::points(CARD.x))
        .inset_top(Length::points(CARD.y))
        .width(Length::points(CARD.width))
        .height(Length::points(CARD.height))
        .flex_direction(FlexDirection::Column);
    if background {
        tx.edit::<Visual>(node).background(Rgba::rgb(40, 60, 90));
    }
    tx.edit::<Transform>(node).perspective(600.).rotate_x(30.);
    let list = tx.create();
    tx.edit::<Layout>(list)
        .width(Length::points(CARD.width))
        .height(Length::points(CARD.height))
        .flex_direction(FlexDirection::Column);
    match hides {
        Hides::Overflow { radius } => {
            tx.edit::<Visual>(list).border_radius(radius).overflow_x(Overflow::Clip).overflow_y(Overflow::Clip);
        }
        Hides::Scroll { offset } => {
            tx.edit::<Scroll>(list)
                .axes(ScrollAxes::Vertical)
                .requested_scroll_y(Some(offset))
                .requested_scroll_seq(1);
        }
        Hides::ClipPath => {
            tx.edit::<Visual>(list).clip_path(Some(&BoxShapeRes(BoxShape::rect(0.))));
        }
    }
    let children: Vec<_> = (0..rows)
        .map(|i| {
            let row = tx.create();
            tx.edit::<Layout>(row).width(Length::points(CARD.width)).height(Length::points(50.)).flex_shrink(0.);
            tx.edit::<Visual>(row).background(if i % 2 == 0 { Rgba::WHITE } else { Rgba::rgb(200, 210, 220) });
            row
        })
        .collect();
    tx.set_children(list, &children);
    tx.set_children(node, &[list]);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut changes);
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: W as f32, height: H as f32, scale_factor: 1. });
    backend.commit(&store, &changes).expect("commit");
    backend.export_svg(&store)
}

#[test]
fn a_tilted_card_with_a_long_clipped_list_stays_where_the_plain_card_is() {
    let plain = ink(&card(0, true, Hides::Overflow { radius: 0. })).expect("plain card");
    assert!(plain.1.abs_diff(70) <= 1 && plain.3.abs_diff(329) <= 1, "{plain:?}");
    let ways = [
        Hides::Overflow { radius: 0. },
        Hides::Overflow { radius: 12. },
        Hides::Scroll { offset: 0. },
        Hides::Scroll { offset: 400. },
        Hides::ClipPath,
    ];
    for hides in ways {
        // 3000px was culled (`w <= 0` at its center), 1600px thrown to y = -1870..-633.
        for rows in [6, 32, 60, 400] {
            for background in [true, false] {
                let svg = card(rows, background, hides);
                let got = ink(&svg).unwrap_or_else(|| panic!("{hides:?} {rows} rows culled\n{svg}"));
                let off = [
                    got.0.abs_diff(plain.0),
                    got.1.abs_diff(plain.1),
                    got.2.abs_diff(plain.2),
                    got.3.abs_diff(plain.3),
                ];
                assert!(off.iter().all(|&d| d <= 1), "{hides:?} {rows} rows: {got:?} not {plain:?}\n{svg}");
            }
        }
    }
}

fn sink(draw: impl FnOnce(&mut SvgReplaySink<'_>)) -> String {
    let mut buffers = SvgDocumentBuffers::new();
    draw(&mut SvgReplaySink::new(&mut buffers, 1.));
    let mut out = String::new();
    buffers.finish_into(W as f32, H as f32, None, false, &mut out);
    out
}

/// `perspective(600) rotate_x(30)` about the center of the card.
fn tilt() -> [f32; 16] {
    let (cx, cy) = (CARD.x + CARD.width / 2., CARD.y + CARD.height / 2.);
    Mat4::perspective_about(600., cx, cy)
        .mul(&Mat4::translation(cx, cy, 0.))
        .mul(&Mat4::rotate_x(30.))
        .mul(&Mat4::translation(-cx, -cy, 0.))
        .0
}

fn long(sink: &mut SvgReplaySink<'_>) {
    sink.paint_backdrop(LayoutRect { height: 3000., ..CARD }, ColorRgba::WHITE);
}

#[test]
fn every_scope_that_hides_content_bounds_the_perspective_center() {
    let opaque = [GradientStop::new(0., ColorRgba::WHITE), GradientStop::new(1., ColorRgba::WHITE)];
    let hole = MaskImage::cutout_clipped([BoxShape::circle(20., 20., 5.)]);
    let masked = |mask: MaskImage| {
        sink(|s| {
            s.push_transform_3d(tilt());
            s.push_mask_layer(CARD, &mask);
            long(s);
            s.pop_mask_layer();
            s.pop_transform();
        })
    };
    let scoped = [
        ("clip", sink(|s| {
            s.push_transform_3d(tilt());
            s.push_clip(CARD, 0.);
            long(s);
            s.pop_clip();
            s.pop_transform();
        })),
        ("nested clips", sink(|s| {
            s.push_transform_3d(tilt());
            s.push_clip(LayoutRect { height: 2000., ..CARD }, 0.);
            s.push_opacity(0.9);
            s.push_clip(LayoutRect { y: -3000., height: 3350., ..CARD }, 0.);
            s.paint_backdrop(LayoutRect { y: -3000., height: 9000., ..CARD }, ColorRgba::WHITE);
            s.pop_clip();
            s.pop_opacity();
            s.pop_clip();
            s.pop_transform();
        })),
        ("clip under a 2D transform", sink(|s| {
            s.push_transform_3d(tilt());
            s.push_transform([1., 0., 0., 1., 0., -500.]);
            s.push_clip(LayoutRect { y: 550., ..CARD }, 0.);
            s.paint_backdrop(LayoutRect { height: 3000., ..CARD }, ColorRgba::WHITE);
            s.pop_clip();
            s.pop_transform();
            s.pop_transform();
        })),
        ("clip path", sink(|s| {
            s.push_transform_3d(tilt());
            s.push_clip_path(CARD, &BoxShape::rect(0.));
            long(s);
            s.pop_clip_path();
            s.pop_transform();
        })),
        ("border shape", sink(|s| {
            s.push_transform_3d(tilt());
            let around = LayoutRect { x: 96., y: 46., width: 208., height: 308. };
            s.push_border_shape_clip(around, &BoxShape::rect(0.), 4.);
            long(s);
            s.pop_border_shape_clip();
            s.pop_transform();
        })),
        ("fading edge", sink(|s| {
            s.push_transform_3d(tilt());
            s.push_fading_edge(CARD, FadingEdgeExtents { top: 0., bottom: 1., ..Default::default() });
            long(s);
            s.pop_fading_edge();
            s.pop_transform();
        })),
        ("gradient mask", masked(MaskImage::linear(180., opaque))),
        ("cutout", masked(hole)),
    ];
    for (name, svg) in scoped {
        let (x0, y0, x1, y1) = ink(&svg).unwrap_or_else(|| panic!("{name} culled\n{svg}"));
        let near = |a: u32, b: u32| a.abs_diff(b) <= 2;
        assert!(near(y0, 70) && near(y1, 329), "{name}: y {y0}..{y1}\n{svg}");
        // The far edge of the card is narrower than the near one in an affine tilt about its center.
        assert!(x0 >= 60 && x1 <= 340 && x1 - x0 >= 190, "{name}: x {x0}..{x1}\n{svg}");
    }
}

#[test]
fn content_hidden_completely_neither_paints_nor_moves_its_siblings() {
    let away = LayoutRect { x: 100., y: 2000., width: 200., height: 3000. };
    let svg = sink(|s| {
        s.push_transform_3d(tilt());
        s.paint_backdrop(CARD, ColorRgba::WHITE);
        for clip in [CARD, LayoutRect { width: 0., ..CARD }, LayoutRect { x: f32::NAN, ..CARD }] {
            s.push_clip(clip, 0.);
            s.paint_backdrop(away, ColorRgba::rgb(255, 0, 0));
            s.pop_clip();
        }
        s.push_clip_path(CARD, &BoxShape::circle(0., 0., 0.));
        s.paint_backdrop(away, ColorRgba::rgb(255, 0, 0));
        s.pop_clip_path();
        s.pop_transform();
    });
    let (_, y0, _, y1) = ink(&svg).unwrap_or_else(|| panic!("culled\n{svg}"));
    assert!(y0.abs_diff(70) <= 1 && y1.abs_diff(329) <= 1, "{y0}..{y1}\n{svg}");
    let only_hidden = sink(|s| {
        s.push_transform_3d(tilt());
        s.push_clip(CARD, 0.);
        s.paint_backdrop(away, ColorRgba::WHITE);
        s.pop_clip();
        s.pop_transform();
    });
    assert_eq!(ink(&only_hidden), None, "{only_hidden}");
}

#[test]
fn a_filter_region_covers_only_what_its_clip_shows() {
    let blur = FilterList::from([Filter::Blur(4.)]).lower();
    let svg = sink(|s| {
        s.push_filter(&blur);
        s.push_clip(CARD, 0.);
        long(s);
        s.pop_clip();
        s.pop_filter();
    });
    let doc = Document::parse(&svg).unwrap();
    let filter = doc.descendants().find(|n| n.has_tag_name("filter")).expect("filter");
    let height: f32 = filter.attribute("height").unwrap().parse().unwrap();
    assert!((CARD.height..CARD.height + 60.).contains(&height), "{height}\n{svg}");
    let (_, y0, _, y1) = ink(&svg).expect("visible");
    assert!(y0.abs_diff(50) <= 2 && y1.abs_diff(349) <= 2, "{y0}..{y1}\n{svg}");
}
