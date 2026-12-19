use core::f32::consts::SQRT_2;

use nativeview_engine::shape::{
    BoxShapeExt, Callout, Cutout, EdgeNotch, PathVerb, box_shape_contains_point,
    box_shape_view_contains_point, emit_box_shape, emit_box_shape_view,
};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_tables::{
    BoxShape, BoxShapeRes, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, Side,
    pct, px,
};
use nativeview_test_support::count_allocs;

fn eval_cubic(p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    (
        mt2 * mt * p0.0 + 3.0 * mt2 * t * c1.0 + 3.0 * mt * t2 * c2.0 + t2 * t * p3.0,
        mt2 * mt * p0.1 + 3.0 * mt2 * t * c1.1 + 3.0 * mt * t2 * c2.1 + t2 * t * p3.1,
    )
}

#[test]
fn check_badge_180_deg_cutout_matches_exact_circular_arc_and_responsiveness() {
    let check = 24.0f32;
    let gap = 4.0f32;
    let r = check * 0.5 + gap; // 16.0
    let c = r * SQRT_2; // 22.6274

    // Manual polygon(round r, ...) matching the CSS snippet 1:1.
    let manual = BoxShape::polygon([
        (px(0.0), px(c)),
        (px(c), px(2.0 * c)),
        (px(2.0 * c), px(c)),
        (px(c), px(0.0)),
        (pct(100.0), px(0.0)),
        (pct(100.0), pct(100.0)),
        (px(0.0), pct(100.0)),
    ])
    .round(r);

    // High-level 1-liner intent builder.
    let ergonomic = BoxShape::rect(r)
        .cutout(Corner::TopLeft, Cutout::circle(check).gap(gap).hug_deg(180.0));
    assert_eq!(manual, ergonomic);

    // Verify exact 180° circular arc of radius `r` centered at `(c, c)` across two box sizes.
    for (w, h) in [(240.0f32, 120.0f32), (420.0f32, 200.0f32)] {
        // Center of badge and interior of cutout must NOT hit the card.
        assert!(!box_shape_contains_point(&ergonomic, c, c, w, h));
        assert!(!box_shape_contains_point(&ergonomic, 2.0, 2.0, w, h));
        assert!(!box_shape_contains_point(&ergonomic, c + r * 0.65, c + r * 0.65, w, h));

        // Points just outside the 180° hug arc MUST hit the card:
        // along 45° diagonal, 0° (right of badge), and 90° (below badge).
        let diag = (r + 1.5) / SQRT_2;
        assert!(box_shape_contains_point(&ergonomic, c + diag, c + diag, w, h));
        assert!(box_shape_contains_point(&ergonomic, c + r + 1.5, c, w, h));
        assert!(box_shape_contains_point(&ergonomic, c, c + r + 1.5, w, h));
        assert!(box_shape_contains_point(&ergonomic, w - 30.0, h - 30.0, w, h));
        // Rounded bottom-right corner outside arc must miss.
        assert!(!box_shape_contains_point(&ergonomic, w - 1.0, h - 1.0, w, h));

        // Sample the emitted cubics spanning the inner hug arc and verify radius == `r`.
        let mut verbs = Vec::new();
        emit_box_shape(&ergonomic, 0.0, 0.0, w, h, 0.0, |v| verbs.push(v));
        let mut cur = (0.0f32, 0.0f32);
        let mut arc_samples = 0usize;
        for &verb in &verbs {
            match verb {
                PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => cur = (x, y),
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    // Check if start & end both lie on circle `(c, c), r` (the 2 inner 90° arcs).
                    let d0 = (cur.0 - c).hypot(cur.1 - c);
                    let d3 = (x - c).hypot(y - c);
                    if (d0 - r).abs() < 0.05 && (d3 - r).abs() < 0.05 {
                        for step in 1..8 {
                            let pt = eval_cubic(cur, (c1x, c1y), (c2x, c2y), (x, y), step as f32 / 8.0);
                            let dist = (pt.0 - c).hypot(pt.1 - c);
                            assert!(
                                (dist - r).abs() < 0.05,
                                "inner hug arc deviated from exact circle r={r}: dist={dist} at {pt:?}"
                            );
                            arc_samples += 1;
                        }
                    }
                    cur = (x, y);
                }
                PathVerb::Close => {}
            }
        }
        assert!(arc_samples >= 14, "expected 2 inner 90° cubics forming a 180° arc, got {arc_samples} samples");
    }
}

#[test]
fn all_four_corner_cutouts_and_intermediate_hug_angles_work() {
    let w = 240.0;
    let h = 160.0;
    let d = 24.0;
    let g = 4.0;
    let r = d * 0.5 + g;
    let c = r * SQRT_2;

    let tr = BoxShape::rect(12.0).cutout(Corner::TopRight, Cutout::circle(d).gap(g));
    assert!(!tr.contains_point(w - c, c, w, h));
    assert!(tr.contains_point(w * 0.5, h * 0.5, w, h));

    let br = BoxShape::rect(12.0).cutout(Corner::BottomRight, Cutout::circle(d).gap(g));
    assert!(!br.contains_point(w - c, h - c, w, h));
    assert!(br.contains_point(w * 0.5, h * 0.5, w, h));

    let bl = BoxShape::rect(12.0).cutout(Corner::BottomLeft, Cutout::circle(d).gap(g));
    assert!(!bl.contains_point(c, h - c, w, h));
    assert!(bl.contains_point(w * 0.5, h * 0.5, w, h));

    // 90° hug lowers directly to CornerKind::Scoop.
    let hug90 = BoxShape::rect(12.0).cutout(Corner::TopLeft, Cutout::circle(d).gap(g).hug_deg(90.0));
    assert!(matches!(hug90, BoxShape::Rect { corners } if corners[0].kind == CornerKind::Scoop));
    assert!(!hug90.contains_point(2.0, 2.0, w, h));
    assert!(hug90.contains_point(r + 2.0, r + 2.0, w, h));

    // 135° intermediate hug works cleanly.
    let hug135 = BoxShape::rect(12.0).cutout(Corner::TopLeft, Cutout::circle(d).gap(g).hug_deg(135.0));
    assert!(!hug135.contains_point(4.0, 4.0, w, h));
    assert!(hug135.contains_point(w * 0.5, h * 0.5, w, h));

    // Rectangular corner cutout.
    let rect_cut = BoxShape::rect(12.0).cutout(Corner::TopRight, Cutout::rect(48.0, 24.0).radius(8.0).gap(4.0));
    assert!(!rect_cut.contains_point(w - 10.0, 10.0, w, h));
    assert!(rect_cut.contains_point(w * 0.5, h * 0.5, w, h));
}

#[test]
fn rect_corner_kinds_and_concentric_insets_hit_test_accurately() {
    let w = 200.0;
    let h = 100.0;

    // Bevel: diagonal cuts through (30, 0) -> (0, 30), so (14, 14) is outside and (16, 16) is inside.
    let bevel = BoxShape::bevel(30.0);
    assert!(!bevel.contains_point(14.0, 14.0, w, h));
    assert!(bevel.contains_point(16.0, 16.0, w, h));

    // Scoop: concave arc centered at (0, 0) with r = 30 -> (20, 20) has dist 28.28 < 30 -> outside!
    let scoop = BoxShape::scoop(30.0);
    assert!(!scoop.contains_point(20.0, 20.0, w, h));
    assert!(scoop.contains_point(22.0, 22.0, w, h));

    // Notch: square cut [0..30] x [0..30] -> (29, 29) outside, (31, 15) inside.
    let notch = BoxShape::notch(30.0);
    assert!(!notch.contains_point(29.0, 29.0, w, h));
    assert!(notch.contains_point(31.0, 15.0, w, h));
    assert!(notch.contains_point(15.0, 31.0, w, h));

    // Mixed per-corner rect.
    let mixed = BoxShape::corners(
        CornerSpec::scoop(24.0),
        CornerSpec::bevel(24.0),
        CornerSpec::notch(24.0),
        CornerSpec::squircle(24.0),
    );
    assert!(!mixed.contains_point(15.0, 15.0, w, h)); // TL scoop
    assert!(!mixed.contains_point(w - 10.0, 10.0, w, h)); // TR bevel
    assert!(!mixed.contains_point(w - 23.0, h - 23.0, w, h)); // BR notch
    assert!(mixed.contains_point(12.0, h - 12.0, w, h)); // BL squircle interior

    // Superellipse spectrum: k = 1 matches round, k = -1 matches scoop, k = 0 matches bevel.
    let se_round = BoxShape::rect(30.0).corner_shape(CornerKind::Superellipse(1.0));
    let se_scoop = BoxShape::rect(30.0).corner_shape(CornerKind::Superellipse(-1.0));
    assert!(se_round.contains_point(15.0, 15.0, w, h));
    assert!(!se_scoop.contains_point(20.0, 20.0, w, h));
}

#[test]
fn edge_notch_callout_regular_polygon_and_path_work() {
    let w = 240.0;
    let h = 100.0;

    let fab = BoxShape::rect(16.0).edge_notch(Side::Bottom, EdgeNotch::circle(48.0).gap(6.0).at(pct(50.0)));
    assert!(!fab.contains_point(120.0, 95.0, w, h), "FAB cradle interior must be excluded");
    assert!(fab.contains_point(120.0, 40.0, w, h));

    let tooltip = BoxShape::rect(10.0).callout(Side::Bottom, Callout::triangle(20.0, 12.0).round(2.0).at(pct(50.0)));
    assert!(tooltip.contains_point(120.0, 96.0, w, h), "callout arrow tip area must be inside");
    assert!(!tooltip.contains_point(30.0, 96.0, w, h), "below body outside arrow must be outside");

    let hex = BoxShape::regular_polygon(6, 8.0);
    assert!(hex.contains_point(50.0, 50.0, 100.0, 100.0));
    assert!(!hex.contains_point(2.0, 2.0, 100.0, 100.0));

    let custom_path = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), px(0.0)),
        ShapeCmd::QuadTo { cx: pct(100.0), cy: pct(100.0), x: px(0.0), y: pct(100.0) },
        ShapeCmd::Close,
    ]);
    assert!(custom_path.contains_point(30.0, 30.0, 100.0, 100.0));
    assert!(!custom_path.contains_point(95.0, 95.0, 100.0, 100.0));
}

#[test]
fn polygon_lowerings_keep_squircle_base_corners_smooth() {
    let smoothing_of = |shape: BoxShape| -> Vec<(f32, f32)> {
        let BoxShape::RoundedPolygon(verts) = shape else { panic!("expected polygon, got {shape:?}") };
        verts.iter().map(|v| (v.radius, v.smoothing)).collect()
    };
    let squircle = || BoxShape::Rect { corners: [CornerSpec::squircle(12.0); 4] };

    let callout = smoothing_of(squircle().callout(Side::Bottom, Callout::triangle(20.0, 12.0).at(pct(50.0))));
    let corners: Vec<_> = callout.iter().filter(|&&(r, _)| r == 12.0).collect();
    assert_eq!(corners.len(), 4, "all four box corners keep the 12px radius: {callout:?}");
    assert!(corners.iter().all(|&&(_, s)| s == 1.0), "callout must keep squircle smoothing: {callout:?}");
    assert!(callout.iter().filter(|&&(r, _)| r != 12.0).all(|&(_, s)| s == 0.0), "arrow vertices stay unsmoothed");

    let mixed = BoxShape::corners(
        CornerSpec::squircle(8.0),
        CornerSpec::new(8.0, CornerKind::Round),
        CornerSpec::squircle(8.0),
        CornerSpec::new(8.0, CornerKind::Round),
    );
    let mixed_smoothing: Vec<f32> = smoothing_of(mixed.callout(Side::Top, Callout::triangle(16.0, 8.0).at(pct(50.0))))
        .into_iter().filter(|&(r, _)| r == 8.0).map(|(_, s)| s).collect();
    assert_eq!(mixed_smoothing, [1.0, 0.0, 1.0, 0.0]);

    for (shape, kept_corners) in [
        (squircle().cutout(Corner::TopLeft, Cutout::circle(24.0).hug_deg(180.0)), 3),
        (squircle().edge_notch(Side::Bottom, EdgeNotch::circle(24.0).at(pct(50.0))), 4),
    ] {
        let s = smoothing_of(shape);
        assert_eq!(s.iter().filter(|&&(r, sm)| r == 12.0 && sm == 1.0).count(), kept_corners, "{s:?}");
    }
}

#[test]
fn flat_resource_roundtrip_validation_and_zero_alloc_hot_paths() {
    let check_card = BoxShape::rect(16.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let mixed = BoxShape::corners(
        CornerSpec::scoop(20.0),
        CornerSpec::bevel(16.0),
        CornerSpec::notch(12.0),
        CornerSpec::superellipse(18.0, 2.0),
    );
    let inset = BoxShape::inset(4.0, 8.0, 4.0, 8.0, 10.0);
    let circle = BoxShape::circle(pct(50.0), pct(50.0), px(40.0));
    let ellipse = BoxShape::ellipse(pct(50.0), pct(50.0), pct(40.0), px(30.0));
    let custom = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(10.0)),
        ShapeCmd::LineTo(pct(100.0) - px(10.0), px(0.0)),
        ShapeCmd::CubicTo {
            c1x: pct(100.0),
            c1y: px(20.0),
            c2x: pct(80.0),
            c2y: pct(100.0),
            x: px(0.0),
            y: pct(100.0),
        },
        ShapeCmd::Close,
    ]);

    for shape in [BoxShape::None, BoxShape::Capsule, check_card.clone(), mixed.clone(), inset, circle, ellipse, custom] {
        let mut words = Vec::new();
        assert!(BoxShapeRes(shape.clone()).write_words(&mut words));
        let vw = ValidatedWords::<BoxShapeRes>::try_new(&words).expect("valid BoxShapeRes");
        let view = BoxShapeRes::view(vw);
        assert_eq!(view.to_owned(), shape);
    }

    // Zero-alloc emission and hit-testing through BoxShapeView.
    let mut words = Vec::new();
    assert!(BoxShapeRes(check_card.clone()).write_words(&mut words));
    let vw = ValidatedWords::<BoxShapeRes>::try_new(&words).unwrap();
    let view = BoxShapeRes::view(vw);

    let (verbs_and_hits, allocs) = count_allocs(|| {
        let mut count = 0usize;
        emit_box_shape_view(view, 0.0, 0.0, 240.0, 120.0, 0.0, |_| count += 1);
        emit_box_shape_view(view, 0.0, 0.0, 240.0, 120.0, 2.0, |_| count += 1);
        emit_box_shape_view(view, 0.0, 0.0, 240.0, 120.0, -3.0, |_| count += 1);
        let h1 = box_shape_view_contains_point(view, 120.0, 60.0, 240.0, 120.0);
        let h2 = box_shape_view_contains_point(view, 22.0, 22.0, 240.0, 120.0);
        (count, h1, h2)
    });
    assert_eq!(allocs, 0, "emit_box_shape_view & box_shape_view_contains_point must be zero-alloc");
    assert!(verbs_and_hits.0 > 20);
    assert!(verbs_and_hits.1);
    assert!(!verbs_and_hits.2);

    // Reject malformed wire payloads.
    assert!(!BoxShapeRes::validate(&[]));
    assert!(!BoxShapeRes::validate(&[99]));
    assert!(!BoxShapeRes::validate(&[1, 0])); // truncated Rect
    assert!(!BoxShapeRes::validate(&[2, 1, 0, 0, 0, 0, (-1.0f32).to_bits(), 0])); // negative radius
    assert!(!BoxShapeRes::validate(&[2, 1, 0, 0, 0, 0, 0, 1.5f32.to_bits()])); // smoothing > 1
    assert!(!BoxShapeRes::validate(&[4, f32::NAN.to_bits(), 0, 0, 0, 0, 0])); // NaN circle
    assert!(!BoxShapeRes::validate(&[7, 1, 99])); // invalid path cmd
}

#[test]
fn extreme_clamping_and_degenerate_inputs_never_nan_or_panic() {
    // Huge radius on tiny box must clamp cleanly with finite coordinates.
    let tiny = BoxShape::polygon([
        PolyVertex::new(px(0.0), px(0.0)).with_radius(500.0).with_smoothing(1.0),
        PolyVertex::new(pct(100.0), px(0.0)).with_radius(500.0).with_smoothing(1.0),
        PolyVertex::new(pct(100.0), pct(100.0)).with_radius(500.0).with_smoothing(1.0),
        PolyVertex::new(px(0.0), pct(100.0)).with_radius(500.0).with_smoothing(1.0),
    ]);
    let mut count = 0usize;
    emit_box_shape(&tiny, 0.0, 0.0, 10.0, 10.0, 0.0, |v| {
        count += 1;
        match v {
            PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => {
                assert!(x.is_finite() && y.is_finite());
            }
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                assert!(c1x.is_finite() && c1y.is_finite() && c2x.is_finite() && c2y.is_finite() && x.is_finite() && y.is_finite());
            }
            PathVerb::Close => {}
        }
    });
    assert!(count > 0);
    assert!(tiny.contains_point(5.0, 5.0, 10.0, 10.0));
    assert!(!tiny.contains_point(5.0, 5.0, 0.0, 10.0));
    assert!(!tiny.contains_point(f32::NAN, 5.0, 10.0, 10.0));
    assert_eq!(DimCoord::new(f32::NAN, f32::INFINITY), DimCoord::ZERO);
}

fn collect_verbs(shape: &BoxShape, w: f32, h: f32, inset_px: f32) -> Vec<PathVerb> {
    let mut verbs = Vec::new();
    emit_box_shape(shape, 0.0, 0.0, w, h, inset_px, |v| verbs.push(v));
    verbs
}

#[test]
fn asymmetric_squircle_leads_share_the_edge_without_bowtie() {
    // Natural leads 20 * 1.5287 + 48 * 1.5287 = 103.95 exceed the 100px top edge.
    let (w, h) = (100.0f32, 200.0f32);
    let shape = BoxShape::corners(
        CornerSpec::squircle(20.0),
        CornerSpec::squircle(48.0),
        CornerSpec::squircle(0.0),
        CornerSpec::squircle(0.0),
    );
    let verbs = collect_verbs(&shape, w, h, 0.0);
    let (PathVerb::MoveTo(start_x, start_y), PathVerb::LineTo(end_x, end_y)) = (verbs[0], verbs[1]) else {
        panic!("expected MoveTo + LineTo along the top edge, got {verbs:?}");
    };
    assert_eq!((start_y, end_y), (0.0, 0.0));
    assert!(start_x <= end_x + 1e-4, "top edge runs backwards: {start_x} -> {end_x}");
    assert!(start_x >= 20.0 - 1e-4 && w - end_x >= 48.0 - 1e-4, "leads must stay >= radii");
    // Every emitted point stays in the box and the contour is one closed, non-crossing outline.
    for v in &verbs {
        let pts: &[(f32, f32)] = &match *v {
            PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => vec![(x, y)],
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
            _ => vec![],
        };
        for &(x, y) in pts {
            assert!((-1e-3..=w + 1e-3).contains(&x) && (-1e-3..=h + 1e-3).contains(&y), "({x}, {y})");
        }
    }
    assert!(shape.contains_point(50.0, 2.0, w, h));
    assert!(shape.contains_point(50.0, 100.0, w, h));
}

#[test]
fn polygon_inset_past_half_extent_emits_nothing() {
    let square = BoxShape::polygon([
        (px(0.0), px(0.0)),
        (pct(100.0), px(0.0)),
        (pct(100.0), pct(100.0)),
        (px(0.0), pct(100.0)),
    ]);
    // Point-reflected (both axes) and single-axis-flipped insets must both collapse.
    assert!(collect_verbs(&square, 100.0, 100.0, 60.0).is_empty());
    assert!(collect_verbs(&square, 100.0, 100.0, 50.0).is_empty());
    assert!(collect_verbs(&square, 200.0, 100.0, 60.0).is_empty());
    let hex = BoxShape::regular_polygon(6, 8.0);
    assert!(collect_verbs(&hex, 100.0, 100.0, 50.0).is_empty());
    // Valid insets and outsets still emit a contour.
    assert!(!collect_verbs(&square, 100.0, 100.0, 10.0).is_empty());
    assert!(!collect_verbs(&square, 100.0, 100.0, -10.0).is_empty());
    assert!(!collect_verbs(&hex, 100.0, 100.0, 10.0).is_empty());
}
