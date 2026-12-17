#![cfg(feature = "core")]

//! The shape API is reachable through `nativeview::prelude` alone, and the snippets of
//! `docs/content/guides/shapes.mdx` build the shapes the guide describes.

use nativeview::prelude::*;

const W: f32 = 200.0;
const H: f32 = 120.0;

#[test]
fn guide_snippets_build_expected_shapes_from_prelude() {
    // Corner cutout: pocket at the top-left misses, the other corners keep their radius.
    let card = BoxShape::rect(20.0)
        .cutout(Corner::TopLeft, Cutout::circle(44.0).gap(6.0).hug_deg(180.0));
    assert!(matches!(card, BoxShape::RoundedPolygon(_)));
    assert!(!card.contains_point(4.0, 4.0, W, H));
    assert!(card.contains_point(W * 0.5, H * 0.5, W, H));
    assert!(card.contains_point(W - 12.0, H * 0.5, W, H));

    // Ticket punch on the left edge, centered by default.
    let ticket = BoxShape::rect(16.0).edge_notch(Side::Left, EdgeNotch::circle(18.0));
    assert!(!ticket.contains_point(2.0, H * 0.5, W, H));
    assert!(ticket.contains_point(2.0, 30.0, W, H));
    // A second intent builder on a polygon is a no-op, as the guide states.
    assert_eq!(ticket.clone().edge_notch(Side::Right, EdgeNotch::circle(18.0)), ticket);

    // Speech-bubble arrow drawn inside the box: the bottom strip is shape only under the tip.
    let bubble = BoxShape::rect(14.0)
        .callout(Side::Bottom, Callout::triangle(16.0, 10.0).round(3.0).at(px(28.0)));
    assert!(!bubble.contains_point(W * 0.5, H - 2.0, W, H));
    assert!(bubble.contains_point(28.0, H - 5.0, W, H));

    // Responsive coordinates.
    let offset = pct(50.0) - px(16.0);
    assert_eq!((offset.pct, offset.px), (pct(50.0).pct, -16.0));
    let tag = BoxShape::polygon([
        (px(0.0), px(0.0)),
        (pct(100.0) - px(16.0), px(0.0)),
        (pct(100.0), pct(50.0)),
        (pct(100.0) - px(16.0), pct(100.0)),
        (px(0.0), pct(100.0)),
    ])
    .round(6.0);
    assert!(tag.contains_point(W - 2.0, H * 0.5, W, H));
    assert!(!tag.contains_point(W - 2.0, 2.0, W, H));

    let hexagon = BoxShape::regular_polygon(6, 8.0);
    assert!(matches!(&hexagon, BoxShape::RoundedPolygon(v) if v.len() == 6));

    let wave = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), pct(80.0)),
        ShapeCmd::QuadTo { cx: pct(50.0), cy: pct(110.0), x: px(0.0), y: pct(80.0) },
        ShapeCmd::Close,
    ]);
    assert!(wave.contains_point(W * 0.5, H * 0.9, W, H));
    assert!(!wave.contains_point(4.0, H - 2.0, W, H));

    let sheet = BoxShape::corners(
        CornerSpec::squircle(28.0),
        CornerSpec::squircle(28.0),
        CornerSpec::SQUARE,
        CornerSpec::SQUARE,
    );
    assert!(!sheet.contains_point(1.0, 1.0, W, H));
    assert!(sheet.contains_point(1.0, H - 1.0, W, H));
    assert_eq!(PolyVertex::new(px(1.0), pct(2.0)).with_radius(3.0).radius, 3.0);
    assert_eq!(BoxShape::rect(8.0).corner_shape(CornerKind::Bevel), BoxShape::bevel(8.0));
}

#[test]
fn typed_style_border_shape_and_clip_path_are_independent() {
    let style = TypedStyle::new()
        .radius(12.0)
        .corner_radius(Corner::BottomLeft, 0.0)
        .corner_kind(Corner::TopRight, CornerKind::Scoop)
        .clip_path(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)));
    let expected = BoxShape::corners(
        CornerSpec::round(12.0),
        CornerSpec::scoop(12.0),
        CornerSpec::round(12.0),
        CornerSpec::SQUARE,
    );
    assert_eq!(style.border_shape_value(), Some(&expected));
    assert_eq!(style.clip_path_value(), Some(&BoxShape::circle(pct(50.0), pct(50.0), pct(50.0))));
}
