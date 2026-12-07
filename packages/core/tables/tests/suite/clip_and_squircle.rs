use nativeview_store::{FlatResource, NodeStore, ValidatedWords};
use nativeview_tables::{
    CONTINUOUS_CORNER_EXTENSION, ClipShape, ClipShapeRes, ContinuousCornerParams, CornerCurve,
    Overflow, PathVerb, compute_fading_edge_extents, emit_continuous_rrect,
    fading_edge_mask_stops,
};
use nativeview_tables::tables::{Scroll, Visual, register_core_tables};
use nativeview_test_support::count_allocs;

#[test]
fn overflow_clip_predicates_match_css_overflow_3() {
    assert!(!Overflow::Visible.clips());
    assert!(Overflow::Hidden.clips());
    assert!(Overflow::Scroll.clips());
    assert!(Overflow::Auto.clips());
    assert!(Overflow::Clip.clips());

    assert!(!Overflow::Visible.is_scrollable());
    assert!(!Overflow::Hidden.is_scrollable());
    assert!(Overflow::Scroll.is_scrollable());
    assert!(Overflow::Auto.is_scrollable());
    assert!(!Overflow::Clip.is_scrollable());

    assert!(!Overflow::Visible.is_css_scroll_container());
    assert!(Overflow::Hidden.is_css_scroll_container());
    assert!(Overflow::Scroll.is_css_scroll_container());
    assert!(Overflow::Auto.is_css_scroll_container());
    assert!(!Overflow::Clip.is_css_scroll_container());
}

#[test]
fn continuous_corner_geometry_is_g2_symmetric_bounded_and_zero_alloc() {
    // Full squircle (r = 20 on 200x100 -> avail = 2.5 >= 1.528665).
    let c = ContinuousCornerParams::compute(200.0, 100.0, 20.0).unwrap();
    assert!(!c.is_circular);
    assert!((c.p - 20.0 * CONTINUOUS_CORNER_EXTENSION).abs() < 1e-3);
    assert!(c.p > c.c1a_x && c.c1a_x > c.c1b_x && c.c1b_x > c.p1.0);
    // Diagonal mirror symmetry: p2 == (p1.y, p1.x), c2b == (c2a.y, c2a.x).
    assert!((c.p2.0 - c.p1.1).abs() < 1e-5);
    assert!((c.p2.1 - c.p1.0).abs() < 1e-5);
    assert!((c.c2b.0 - c.c2a.1).abs() < 1e-5);
    assert!((c.c2b.1 - c.c2a.0).abs() < 1e-5);
    // Exact G1 collinearity at join P1: (P1 - C1b) is parallel to (C2a - P1).
    let t_in = (c.p1.0 - c.c1b_x, c.p1.1);
    let t_out = (c.c2a.0 - c.p1.0, c.c2a.1 - c.p1.1);
    let cross = (t_in.0 * t_out.1 - t_in.1 * t_out.0).abs();
    assert!(cross < 1e-3, "expected G1 tangent alignment at P1, cross={cross}");

    // Pill / full circle (r = 50 on 100x100) collapses cleanly to circular without overlap.
    let circle = ContinuousCornerParams::compute(100.0, 100.0, 50.0).unwrap();
    assert!(circle.is_circular);
    assert!((circle.p - 50.0).abs() < 1e-4);

    // Zero-allocation emission produces 1 MoveTo + 4 LineTo + 12 CubicTo + 1 Close = 18 verbs.
    let (count, allocs) = count_allocs(|| {
        let mut n = 0usize;
        emit_continuous_rrect(10.0, 20.0, 200.0, 100.0, 20.0, |v| {
            n += 1;
            match v {
                PathVerb::MoveTo(x, y) | PathVerb::LineTo(x, y) => {
                    assert!((10.0..=210.0).contains(&x) && (20.0..=120.0).contains(&y));
                }
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    for (px, py) in [(c1x, c1y), (c2x, c2y), (x, y)] {
                        assert!((9.99..=210.01).contains(&px) && (19.99..=120.01).contains(&py));
                    }
                }
                PathVerb::Close => {}
            }
        });
        n
    });
    assert_eq!(allocs, 0, "emit_continuous_rrect must be zero-alloc");
    assert_eq!(count, 18);
}

#[test]
fn clip_shape_contains_point_wire_validation_and_css() {
    register_core_tables();
    let inset = ClipShape::inset(10.0, 20.0, 10.0, 20.0, 12.0);
    assert!(inset.contains_point(50.0, 50.0, 100.0, 100.0));
    assert!(!inset.contains_point(10.0, 50.0, 100.0, 100.0));
    assert!(!inset.contains_point(21.0, 11.0, 100.0, 100.0), "outside rounded corner");
    assert_eq!(inset.to_css(), "inset(10px 20px 10px 20px round 12px)");

    let circle = ClipShape::circle(0.5, 0.5, 0.5);
    assert!(circle.contains_point(50.0, 50.0, 100.0, 100.0));
    assert!(circle.contains_point(99.0, 50.0, 100.0, 100.0));
    assert!(!circle.contains_point(5.0, 5.0, 100.0, 100.0), "corner outside inscribed circle");
    assert_eq!(circle.to_css(), "circle(50% at 50% 50%)");

    let ellipse = ClipShape::ellipse(0.5, 0.5, 0.5, 0.25);
    assert!(ellipse.contains_point(50.0, 50.0, 200.0, 100.0));
    assert!(ellipse.contains_point(190.0, 50.0, 200.0, 100.0));
    assert!(!ellipse.contains_point(100.0, 10.0, 200.0, 100.0));
    assert_eq!(ellipse.to_css(), "ellipse(50% 25% at 50% 50%)");

    let tri = ClipShape::polygon([(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]);
    assert!(tri.contains_point(50.0, 60.0, 100.0, 100.0));
    assert!(!tri.contains_point(10.0, 10.0, 100.0, 100.0));
    assert_eq!(tri.to_css(), "polygon(evenodd, 50% 0%, 100% 100%, 0% 100%)");

    // Self-intersecting 5-point star uses EvenOdd fill rule (center hole excluded).
    let star = ClipShape::polygon([
        (0.5, 0.0),
        (0.8, 1.0),
        (0.0, 0.38),
        (1.0, 0.38),
        (0.2, 1.0),
    ]);
    assert!(!star.contains_point(50.0, 52.0, 100.0, 100.0), "star center must be excluded under evenodd");
    assert!(star.contains_point(50.0, 20.0, 100.0, 100.0), "star top point must be included");
    assert!(star.to_css().starts_with("polygon(evenodd, "));

    // FlatResource roundtrip + zero-alloc view hit-testing.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.edit::<Visual>(node)
        .corner_curve(CornerCurve::Continuous)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip)
        .clip_path(Some(&ClipShapeRes(circle.clone())));
    tx.edit::<Scroll>(node).fading_edge_length(24.0);
    let mut changes = nativeview_store::ChangeSet::default();
    tx.commit_into(&mut changes);

    let v = store.row::<Visual>(node);
    assert_eq!(v.corner_curve(), CornerCurve::Continuous);
    assert_eq!(v.overflow_x(), Overflow::Clip);
    let rid = v.clip_path();
    let (hit, allocs) = count_allocs(|| {
        let view = store.resource::<ClipShapeRes>(rid).unwrap();
        (
            view.contains_point(50.0, 50.0, 100.0, 100.0),
            view.contains_point(2.0, 2.0, 100.0, 100.0),
        )
    });
    assert_eq!(allocs, 0, "clip_shape_view_contains_point must be zero-alloc");
    assert_eq!(hit, (true, false));
    assert_eq!(store.row::<Scroll>(node).fading_edge_length(), 24.0);

    // Reject malformed payloads.
    assert!(!ClipShapeRes::validate(&[]));
    assert!(!ClipShapeRes::validate(&[99]));
    assert!(!ClipShapeRes::validate(&[1, 0, 0, 0, 0, (-1.0f32).to_bits()]));
    assert!(!ClipShapeRes::validate(&[2, f32::NAN.to_bits(), 0, 0]));
    assert!(!ClipShapeRes::validate(&[3, 0, 0, (-0.1f32).to_bits(), 0]));
    assert!(!ClipShapeRes::validate(&[4, 1, f32::INFINITY.to_bits(), 0]));
    let mut words = Vec::new();
    assert!(ClipShapeRes(tri.clone()).write_words(&mut words));
    let vw = ValidatedWords::<ClipShapeRes>::try_new(&words).unwrap();
    assert_eq!(ClipShapeRes::view(vw).to_owned(), tri);
}

#[test]
fn fading_edge_extents_and_stops_ramp_smoothly_and_clamp() {
    // No overflow or disabled -> (0, 0).
    assert_eq!(compute_fading_edge_extents(0.0, 200.0, 200.0, 32.0), (0.0, 0.0));
    assert_eq!(compute_fading_edge_extents(50.0, 500.0, 200.0, 0.0), (0.0, 0.0));
    assert_eq!(compute_fading_edge_extents(f32::NAN, 500.0, 200.0, 32.0), (0.0, 0.0));

    // At start: start=0, end=32.
    assert_eq!(compute_fading_edge_extents(0.0, 500.0, 200.0, 32.0), (0.0, 32.0));
    // Partial ramp near start: start=10, end=32.
    assert_eq!(compute_fading_edge_extents(10.0, 500.0, 200.0, 32.0), (10.0, 32.0));
    // Middle: both full 32.
    assert_eq!(compute_fading_edge_extents(150.0, 500.0, 200.0, 32.0), (32.0, 32.0));
    // Near end (max_scroll = 300): start=32, end=8.
    assert_eq!(compute_fading_edge_extents(292.0, 500.0, 200.0, 32.0), (32.0, 8.0));
    // At end: start=32, end=0.
    assert_eq!(compute_fading_edge_extents(300.0, 500.0, 200.0, 32.0), (32.0, 0.0));
    // Tiny viewport caps each fade to viewport * 0.5 so stops never invert.
    assert_eq!(compute_fading_edge_extents(100.0, 500.0, 40.0, 32.0), (20.0, 20.0));

    let (pos, alphas) = fading_edge_mask_stops(0.0, 32.0, 200.0).unwrap();
    assert_eq!(pos[0], 0.0);
    assert_eq!(pos[1], 0.0);
    assert!((pos[2] - 0.84).abs() < 1e-6);
    assert_eq!(pos[3], 1.0);
    assert_eq!(alphas, [1.0, 1.0, 1.0, 0.0]);
    assert!(fading_edge_mask_stops(0.0, 0.0, 200.0).is_none());
}
