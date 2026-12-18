//! Corner-shape interpolation (`CornerKind::lerp`, `CornerSpec::lerp`, `BoxShape::lerp`), the
//! CSS normalized-half-corner mapping, and the continuity of the emitted superellipse family.

use std::hint::black_box;

use nativeview_engine::shape::{
    BoxShapeExt, CornerKindExt, PathVerb, ShapeLerp, emit_box_shape,
    superellipse_from_half_corner, superellipse_half_corner,
};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec, DimCoord};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_test_support::count_allocs;

const KINDS: [CornerKind; 10] = [
    CornerKind::Round,
    CornerKind::Squircle,
    CornerKind::Bevel,
    CornerKind::Scoop,
    CornerKind::Notch,
    CornerKind::Superellipse(3.5),
    CornerKind::Superellipse(-0.4),
    CornerKind::Superellipse(0.6),
    CornerKind::Smooth(0.35),
    CornerKind::Superellipse(40.0),
];

fn rect(kind: CornerKind, r: f32) -> BoxShape {
    BoxShape::Rect { corners: [CornerSpec::new(r, kind); 4] }
}

fn verbs(shape: &BoxShape, w: f32, h: f32) -> Vec<PathVerb> {
    let mut out = Vec::new();
    emit_box_shape(shape, 0.0, 0.0, w, h, 0.0, |v| out.push(v));
    out
}

/// Points sampled along every segment of the outline (8 per cubic, 4 per line).
fn samples(shape: &BoxShape, w: f32, h: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    let mut cur = (0.0, 0.0);
    for v in verbs(shape, w, h) {
        match v {
            PathVerb::MoveTo(x, y) => {
                cur = (x, y);
                pts.push(cur);
            }
            PathVerb::LineTo(x, y) => {
                for i in 1..=4 {
                    let t = i as f32 / 4.0;
                    pts.push((cur.0 + (x - cur.0) * t, cur.1 + (y - cur.1) * t));
                }
                cur = (x, y);
            }
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                for i in 1..=8 {
                    let t = i as f32 / 8.0;
                    let mt = 1.0 - t;
                    let b = |a: f32, b: f32, c: f32, d: f32| {
                        mt * mt * mt * a + 3.0 * mt * mt * t * b + 3.0 * mt * t * t * c + t * t * t * d
                    };
                    pts.push((b(cur.0, c1x, c2x, x), b(cur.1, c1y, c2y, y)));
                }
                cur = (x, y);
            }
            PathVerb::Close => {}
        }
    }
    pts
}

/// Largest distance from any sample of `a` to the polyline through the samples of `b`
/// (one-sided Hausdorff distance, symmetrized).
fn outline_distance(a: &BoxShape, b: &BoxShape, w: f32, h: f32) -> f32 {
    let (pa, pb) = (samples(a, w, h), samples(b, w, h));
    let one_sided = |from: &[(f32, f32)], to: &[(f32, f32)]| {
        from.iter()
            .map(|&p| {
                to.windows(2)
                    .map(|s| seg_dist(p, s[0], s[1]))
                    .fold(f32::INFINITY, f32::min)
            })
            .fold(0.0f32, f32::max)
    };
    one_sided(&pa, &pb).max(one_sided(&pb, &pa))
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    ((p.0 - a.0 - dx * t).powi(2) + (p.1 - a.1 - dy * t).powi(2)).sqrt()
}

#[test]
fn half_corner_matches_css_borders_4_keyword_values_and_inverts() {
    let cases = [
        (f32::NEG_INFINITY, 0.0),
        (-1.0, 1.0 - core::f32::consts::FRAC_1_SQRT_2),
        (0.0, 0.5),
        (1.0, core::f32::consts::FRAC_1_SQRT_2),
        (2.0, 0.5f32.powf(0.25)),
        (f32::INFINITY, 1.0),
    ];
    for (k, v) in cases {
        assert!((superellipse_half_corner(k) - v).abs() < 1e-6, "half corner of {k}");
    }
    assert_eq!(superellipse_from_half_corner(0.0), f32::NEG_INFINITY);
    assert_eq!(superellipse_from_half_corner(0.5), 0.0);
    assert_eq!(superellipse_from_half_corner(1.0), f32::INFINITY);
    assert_eq!(superellipse_from_half_corner(-3.0), f32::NEG_INFINITY, "clamped below");
    assert_eq!(superellipse_from_half_corner(f32::NAN), 0.0, "NaN reads as the midpoint");
    assert!((superellipse_half_corner(f32::NAN) - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    let mut prev = -1.0;
    for i in -60..=60 {
        let k = i as f32 * 0.1;
        let v = superellipse_half_corner(k);
        assert!(v > prev, "strictly increasing at k = {k}");
        prev = v;
        let back = superellipse_from_half_corner(v);
        assert!((back - k).abs() < 2e-3 * k.abs().max(1.0), "round trip {k} -> {v} -> {back}");
    }
}

#[test]
fn kind_lerp_returns_exact_endpoints_for_every_pair() {
    for a in KINDS {
        for b in KINDS {
            assert_eq!(a.lerp(b, 0.0), a.canonical(), "{a:?} -> {b:?} at 0");
            assert_eq!(a.lerp(b, 1.0), b.canonical(), "{a:?} -> {b:?} at 1");
            assert_eq!(a.lerp(b, -0.5), a.canonical(), "undershoot clamps");
            assert_eq!(a.lerp(b, 1.7), b.canonical(), "overshoot clamps");
            assert_eq!(a.lerp(b, f32::NAN), a.canonical(), "NaN progress stays at the start");
        }
    }
}

#[test]
fn kind_lerp_moves_monotonically_along_the_superellipse_axis() {
    let pairs = [
        (CornerKind::Notch, CornerKind::Superellipse(30.0)),
        (CornerKind::Round, CornerKind::Bevel),
        (CornerKind::Scoop, CornerKind::Round),
        (CornerKind::Bevel, CornerKind::Superellipse(2.0)),
    ];
    for (a, b) in pairs {
        let increasing = superellipse_half_corner(b.superellipse_param()) > superellipse_half_corner(a.superellipse_param());
        let mut prev = superellipse_half_corner(a.superellipse_param());
        for i in 1..=50 {
            let k = a.lerp(b, i as f32 / 50.0).superellipse_param();
            let v = superellipse_half_corner(k);
            assert!(if increasing { v >= prev } else { v <= prev }, "{a:?} -> {b:?} step {i}");
            prev = v;
        }
        // The midpoint in normalized half-corner units is the CSS midpoint.
        let mid = superellipse_half_corner(a.lerp(b, 0.5).superellipse_param());
        let want = 0.5 * (superellipse_half_corner(a.superellipse_param()) + superellipse_half_corner(b.superellipse_param()));
        assert!((mid - want).abs() < 1e-4, "{a:?} -> {b:?} midpoint {mid} vs {want}");
    }
}

#[test]
fn g2_corners_blend_smoothing_and_detour_through_round() {
    assert_eq!(CornerKind::Round.lerp(CornerKind::Squircle, 0.25), CornerKind::Smooth(0.25));
    assert_eq!(CornerKind::Squircle.lerp(CornerKind::Round, 0.25), CornerKind::Smooth(0.75));
    // Squircle -> bevel un-smooths first, then follows the axis; both stretches are monotone.
    let mut seen_axis = false;
    let mut prev_s = 1.0;
    let mut prev_v = superellipse_half_corner(1.0);
    for i in 1..100 {
        match CornerKind::Squircle.lerp(CornerKind::Bevel, i as f32 / 100.0) {
            CornerKind::Smooth(s) => {
                assert!(!seen_axis, "never returns to the G2 branch");
                assert!(s < prev_s);
                prev_s = s;
            }
            CornerKind::Superellipse(k) => {
                seen_axis = true;
                let v = superellipse_half_corner(k);
                assert!(v <= prev_v + 1e-6 && (0.0..1.0).contains(&k));
                prev_v = v;
            }
            CornerKind::Round => {}
            other => panic!("unexpected intermediate {other:?}"),
        }
    }
    assert!(seen_axis);
    // A G2 corner and the superellipse axis meet at `round`.
    assert_eq!(CornerKind::Smooth(0.0).canonical(), CornerKind::Round);
    assert_eq!(CornerKind::Smooth(1.0).canonical(), CornerKind::Squircle);
    assert_eq!(CornerKind::Smooth(f32::NAN).canonical(), CornerKind::Round);
    assert!((CornerKind::Smooth(1.0).superellipse_param() - 2.0).abs() < 1e-3);
    assert!((CornerKind::Smooth(0.0).superellipse_param() - 1.0).abs() < 1e-5);
}

#[test]
fn superellipse_keyword_parameters_emit_the_keyword_outline() {
    for (k, named) in [
        (1.0, CornerKind::Round),
        (0.0, CornerKind::Bevel),
        (-1.0, CornerKind::Scoop),
        (f32::NEG_INFINITY, CornerKind::Notch),
    ] {
        let lit = BoxShape::Rect { corners: [CornerSpec { radius: DimCoord::px(24.0), kind: CornerKind::Superellipse(k) }; 4] };
        assert_eq!(verbs(&lit, 200.0, 120.0), verbs(&rect(named, 24.0), 200.0, 120.0), "superellipse({k})");
    }
    let smooth = |s| BoxShape::Rect { corners: [CornerSpec { radius: DimCoord::px(24.0), kind: CornerKind::Smooth(s) }; 4] };
    assert_eq!(verbs(&smooth(0.0), 200.0, 120.0), verbs(&rect(CornerKind::Round, 24.0), 200.0, 120.0));
    assert_eq!(verbs(&smooth(1.0), 200.0, 120.0), verbs(&rect(CornerKind::Squircle, 24.0), 200.0, 120.0));
}

#[test]
fn superellipse_cubics_track_the_exact_curve() {
    let r = 100.0;
    for k in [-4.0f32, -2.0, -1.0, -0.5, -0.1, 0.1, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0] {
        let shape = rect(CornerKind::Superellipse(k), r);
        let n = 2.0f32.powf(k.abs());
        // Exact superellipse of the top-right corner, in box coords of a 400x400 box: sharp
        // corner (400, 0), the curve runs from (300, 0) to (400, 100).
        let pts = samples(&shape, 400.0, 400.0);
        let mut worst = 0.0f32;
        for i in 0..=64 {
            let th = i as f32 / 64.0 * core::f32::consts::FRAC_PI_2;
            let (mut u, mut v) = (1.0 - th.sin().max(0.0).powf(2.0 / n), 1.0 - th.cos().max(0.0).powf(2.0 / n));
            if k < 0.0 {
                (u, v) = (1.0 - v, 1.0 - u);
            }
            let p = (400.0 - u * r, v * r);
            let d = pts.windows(2).map(|s| seg_dist(p, s[0], s[1])).fold(f32::INFINITY, f32::min);
            worst = worst.max(d);
        }
        // Within 1.5 % of the radius everywhere (well under a pixel for UI radii).
        assert!(worst < 0.015 * r, "superellipse({k}) deviates {worst}");
    }
}

#[test]
fn outline_moves_continuously_across_the_whole_parameter_range() {
    let (w, h) = (180.0, 120.0);
    // Notch -> square through every keyword, and squircle -> bevel through the G2 branch.
    for (a, b) in [
        (CornerKind::Notch, CornerKind::Superellipse(60.0)),
        (CornerKind::Squircle, CornerKind::Bevel),
        (CornerKind::Scoop, CornerKind::Squircle),
    ] {
        let steps = 200;
        let mut prev = rect(a, 30.0);
        for i in 1..=steps {
            let next = rect(a.lerp(b, i as f32 / steps as f32), 30.0);
            let d = outline_distance(&prev, &next, w, h);
            assert!(d < 1.6, "{a:?} -> {b:?} jumps {d}px at step {i}");
            prev = next;
        }
    }
    // The square / notch ends of the parameter range converge to the sharp polylines.
    let square = rect(CornerKind::Round, 0.0);
    assert!(outline_distance(&rect(CornerKind::Superellipse(60.0), 30.0), &square, w, h) < 0.5);
    assert!(outline_distance(&rect(CornerKind::Superellipse(-25.0), 30.0), &rect(CornerKind::Notch, 30.0), w, h) < 0.5);
}

#[test]
fn box_shape_lerp_interpolates_rect_like_shapes_and_rejects_others() {
    let a = BoxShape::Rect {
        corners: [CornerSpec::round(8.0), CornerSpec::bevel(16.0), CornerSpec::scoop(4.0), CornerSpec::squircle(12.0)],
    };
    let b = BoxShape::Rect { corners: [CornerSpec::squircle(24.0); 4] };
    let BoxShape::Rect { corners } = a.lerp(&b, 0.5).expect("rects interpolate") else { panic!("rect stays rect") };
    assert_eq!(corners[0], CornerSpec { radius: DimCoord::px(16.0), kind: CornerKind::Smooth(0.5) });
    assert_eq!(corners[3], CornerSpec { radius: DimCoord::px(18.0), kind: CornerKind::Squircle });
    assert_eq!(a.lerp(&b, 0.0), Some(a.clone()));
    assert_eq!(a.lerp(&b, 1.0), Some(b.clone()));

    // Capsule is round corners of 50 % of the shorter side: same outline as its lerp endpoint.
    let cap = BoxShape::Capsule.lerp(&b, 0.0).expect("capsule interpolates");
    assert!(outline_distance(&cap, &BoxShape::Capsule, 160.0, 48.0) < 1e-3);
    // Rect <-> Inset interpolates insets from zero.
    let inset = BoxShape::Inset {
        top: DimCoord::px(10.0),
        right: DimCoord::pct(10.0),
        bottom: DimCoord::ZERO,
        left: DimCoord::px(4.0),
        corners: [CornerSpec::notch(6.0); 4],
    };
    let BoxShape::Inset { top, right, .. } = b.lerp(&inset, 0.5).expect("inset") else { panic!("inset") };
    assert_eq!(top, DimCoord::px(5.0));
    assert!((right.pct - 0.05).abs() < 1e-6 && right.px == 0.0);
    // Spring overshoot extrapolates radii but never below zero, kinds clamp at the end.
    let BoxShape::Rect { corners } = a.lerp(&b, -1.0).expect("overshoot") else { panic!() };
    assert_eq!(corners[0].radius, DimCoord::px(0.0));
    assert_eq!(corners[1].kind, CornerKind::Bevel);
    // Non-rect pairs fall back to a switch.
    assert_eq!(BoxShape::Rect { corners: [CornerSpec::round(4.0); 4] }.lerp(&BoxShape::None, 0.5), None);
    assert!(BoxShape::Circle { cx: DimCoord::HALF, cy: DimCoord::HALF, radius: DimCoord::frac(0.5) }
        .lerp(&BoxShape::Circle { cx: DimCoord::HALF, cy: DimCoord::HALF, radius: DimCoord::px(10.0) }, 0.5)
        .is_some());
}

#[test]
fn smooth_corners_round_trip_through_the_resource_wire() {
    let shape = BoxShape::Rect {
        corners: [CornerSpec::smooth(12.0, 0.4), CornerSpec::round(3.0), CornerSpec::superellipse(9.0, -2.5), CornerSpec::notch(1.0)],
    };
    let mut words = Vec::new();
    assert!(BoxShapeRes(shape.clone()).write_words(&mut words));
    let view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&words).expect("valid words"));
    assert_eq!(view.to_owned(), shape);
}

#[test]
fn per_frame_lerp_and_emit_allocate_nothing() {
    let a = BoxShape::Inset {
        top: DimCoord::px(2.0),
        right: DimCoord::ZERO,
        bottom: DimCoord::px(2.0),
        left: DimCoord::ZERO,
        corners: [CornerSpec::round(12.0), CornerSpec::scoop(12.0), CornerSpec::notch(8.0), CornerSpec::bevel(10.0)],
    };
    let b = BoxShape::Rect { corners: [CornerSpec::squircle(28.0); 4] };
    let _ = a.lerp(&b, 0.5);
    let (_, allocs) = count_allocs(|| {
        let mut acc = 0.0f32;
        for i in 0..=120 {
            let shape = a.lerp(&b, i as f32 / 120.0).expect("rect-like");
            emit_box_shape(&shape, 0.0, 0.0, 240.0, 96.0, 1.0, |v| {
                if let PathVerb::CubicTo { x, .. } = v {
                    acc += x;
                }
            });
        }
        black_box(acc)
    });
    assert_eq!(allocs, 0, "per-frame corner interpolation + emission must not allocate");
}
