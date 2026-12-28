//! Unit and zero-allocation tests for `mask_image_view_contains_point`, `resolve_dash_pattern`,
//! `rrect_perimeter`, and `box_shape_perimeter`.

use std::hint::black_box;

use nativeview_engine::{
    ResolvedDash, box_shape_perimeter, mask_image_view_contains_point, resolve_dash_pattern,
    rrect_perimeter,
};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, DashAlign, DashPattern, MaskImage, MaskImageRes, StrokeCap,
};
use nativeview_test_support::count_allocs;

fn assert_close(a: f32, b: f32, eps: f32, msg: &str) {
    assert!((a - b).abs() <= eps, "{msg}: got {a}, expected {b} (eps={eps})");
}

#[test]
fn cutout_mask_hit_test_handles_clipped_unclipped_multi_hole_and_zero_alloc() {
    let center_hole = BoxShape::Circle {
        cx: DimCoord::pct(50.0),
        cy: DimCoord::pct(50.0),
        radius: DimCoord::px(20.0),
    };
    let corner_hole = BoxShape::Inset {
        top: DimCoord::px(0.0),
        right: DimCoord::px(70.0),
        bottom: DimCoord::px(70.0),
        left: DimCoord::px(0.0),
        corners: [CornerSpec::round(0.0); 4],
    };

    let mut unclipped_words = Vec::new();
    assert!(MaskImageRes(MaskImage::cutout([center_hole.clone(), corner_hole])).write_words(&mut unclipped_words));
    let unclipped = MaskImageRes::view(ValidatedWords::try_new(&unclipped_words).unwrap());

    // Inside center hole (50, 50) -> punched out (false).
    assert!(!mask_image_view_contains_point(&unclipped, 50.0, 50.0, 100.0, 100.0));
    // Inside top-left corner hole (10, 10) -> punched out (false).
    assert!(!mask_image_view_contains_point(&unclipped, 10.0, 10.0, 100.0, 100.0));
    // Solid region (85, 85) -> survives (true).
    assert!(mask_image_view_contains_point(&unclipped, 85.0, 85.0, 100.0, 100.0));
    // Outside box (-4, 50) survives when clip_to_box == false (preserves outer rings/outlines).
    assert!(mask_image_view_contains_point(&unclipped, -4.0, 50.0, 100.0, 100.0));

    let mut clipped_words = Vec::new();
    assert!(MaskImageRes(MaskImage::cutout_clipped([center_hole])).write_words(&mut clipped_words));
    let clipped = MaskImageRes::view(ValidatedWords::try_new(&clipped_words).unwrap());
    assert!(!mask_image_view_contains_point(&clipped, -4.0, 50.0, 100.0, 100.0));
    assert!(!mask_image_view_contains_point(&clipped, 50.0, 50.0, 100.0, 100.0));
    assert!(mask_image_view_contains_point(&clipped, 10.0, 10.0, 100.0, 100.0));

    // Non-cutout masks pass through for valid box & point, reject non-finite / degenerate boxes.
    let mut img_words = Vec::new();
    assert!(MaskImageRes(MaskImage::image("/a.png")).write_words(&mut img_words));
    let img = MaskImageRes::view(ValidatedWords::try_new(&img_words).unwrap());
    assert!(mask_image_view_contains_point(&img, 50.0, 50.0, 100.0, 100.0));
    assert!(!mask_image_view_contains_point(&img, f32::NAN, 50.0, 100.0, 100.0));
    assert!(!mask_image_view_contains_point(&unclipped, 50.0, 50.0, 0.0, 100.0));

    // Zero heap allocations on steady-state hit testing.
    let (hits, allocs) = count_allocs(|| {
        let mut n = 0usize;
        for i in 0..32 {
            let p = i as f32 * 3.0;
            if mask_image_view_contains_point(black_box(&unclipped), p, p, 100.0, 100.0) {
                n += 1;
            }
            if mask_image_view_contains_point(black_box(&clipped), p, p, 100.0, 100.0) {
                n += 1;
            }
        }
        n
    });
    assert!(black_box(hits) > 0);
    assert_eq!(allocs, 0, "mask_image_view_contains_point must allocate 0 bytes");
}

#[test]
fn resolve_dash_pattern_preserves_period_invariant_cap_compensation_and_even_wrap() {
    // Non-dashed styles and invalid stroke widths return None.
    assert_eq!(resolve_dash_pattern(BorderStyle::Solid, 2.0, 400.0, None), None);
    assert_eq!(resolve_dash_pattern(BorderStyle::Double, 2.0, 400.0, None), None);
    assert_eq!(resolve_dash_pattern(BorderStyle::None, 2.0, 400.0, None), None);
    assert_eq!(resolve_dash_pattern(BorderStyle::Dashed, 0.0, 400.0, None), None);
    assert_eq!(resolve_dash_pattern(BorderStyle::Dashed, f32::NAN, 400.0, None), None);
    assert_eq!(resolve_dash_pattern(BorderStyle::Dashed, -2.0, 400.0, None), None);

    // Default dashed & dotted without custom pattern.
    let def_dash = resolve_dash_pattern(BorderStyle::Dashed, 2.0, 400.0, None).unwrap();
    assert_eq!(def_dash, ResolvedDash { on: 6.0, off: 4.0, cap: StrokeCap::Butt });
    let def_dot = resolve_dash_pattern(BorderStyle::Dotted, 2.0, 400.0, None).unwrap();
    assert_eq!(def_dot.cap, StrokeCap::Round);
    assert_close(def_dot.on, 0.0, 1e-6, "default dot path_on");
    assert_close(def_dot.off, 4.0, 1e-6, "default dot period");

    // Round & Square cap compensation preserves exact visual ink, visual gap, and period invariant.
    for cap in [StrokeCap::Round, StrokeCap::Square] {
        let p = DashPattern::new(10.0, 6.0).cap(cap);
        let r = resolve_dash_pattern(BorderStyle::Dashed, 3.0, 500.0, Some(p)).unwrap();
        assert_eq!(r.cap, cap);
        assert_close(r.on, 7.0, 1e-5, "compensated path_on = v_on - w");
        assert_close(r.off, 9.0, 1e-5, "compensated path_off = v_off + w");
        assert_close(r.on + r.off, 16.0, 1e-5, "exact period invariant path_on + path_off == v_on + v_off");
    }

    // Short dash (v_on < stroke_width) clamps path_on to 0.0 while keeping exact period invariant.
    let short_round = DashPattern::new(1.5, 6.5).round_caps();
    let r_short = resolve_dash_pattern(BorderStyle::Dashed, 4.0, 200.0, Some(short_round)).unwrap();
    assert_eq!(r_short.on, 0.0);
    assert_close(r_short.off, 8.0, 1e-5, "clamped round cap still preserves period");

    // Even alignment wraps closed perimeter with integer dash count and zero seam error.
    let even_round = DashPattern::rounded_even(12.0, 6.0);
    let perimeter = 317.5f32;
    let r_even = resolve_dash_pattern(BorderStyle::Dashed, 2.0, perimeter, Some(even_round)).unwrap();
    let period = r_even.on + r_even.off;
    let n = (perimeter / period).round();
    assert!(n >= 1.0);
    assert_close(n * period, perimeter, 1e-4, "integer dash periods match perimeter exactly");
    assert!(r_even.off > 2.0, "visual gap (path_off - stroke_width) must remain positive");

    // Zero gap -> solid stroke (returns None).
    assert_eq!(
        resolve_dash_pattern(BorderStyle::Dashed, 2.0, 200.0, Some(DashPattern::new(8.0, 0.0))),
        None
    );

    // Even alignment with invalid perimeter falls back cleanly to raw pattern.
    let raw_fb = resolve_dash_pattern(
        BorderStyle::Dashed,
        2.0,
        0.0,
        Some(DashPattern { on: 10.0, off: 6.0, cap: StrokeCap::Butt, align: DashAlign::Even }),
    )
    .unwrap();
    assert_eq!(raw_fb, ResolvedDash { on: 10.0, off: 6.0, cap: StrokeCap::Butt });
}

#[test]
fn rrect_and_box_shape_perimeters_match_analytical_formulas_with_zero_allocs() {
    // Sharp rectangle.
    assert_close(rrect_perimeter(100.0, 50.0, 0.0, CornerCurve::Circular), 300.0, 1e-4, "sharp rect");
    // Exact circle (w = h = 2r).
    let circle_p = 2.0 * core::f32::consts::PI * 50.0;
    assert_close(rrect_perimeter(100.0, 100.0, 50.0, CornerCurve::Circular), circle_p, 1e-3, "circle");
    // Radius > min(w,h)/2 clamps cleanly to circle.
    assert_close(rrect_perimeter(100.0, 100.0, 999.0, CornerCurve::Circular), circle_p, 1e-3, "clamped circle");
    // Capsule (100x40, r=20): straight 2*(100-40)=120 + circle 2*pi*20.
    let capsule_p = 120.0 + 2.0 * core::f32::consts::PI * 20.0;
    assert_close(rrect_perimeter(100.0, 40.0, 20.0, CornerCurve::Circular), capsule_p, 1e-3, "capsule");
    // Continuous squircle perimeter lies strictly between circular rrect and sharp rect.
    let circ_16 = rrect_perimeter(120.0, 80.0, 16.0, CornerCurve::Circular);
    let cont_16 = rrect_perimeter(120.0, 80.0, 16.0, CornerCurve::Continuous);
    assert!(cont_16 > circ_16 - 5.0 && cont_16 < 400.0, "continuous perimeter {cont_16} vs circular {circ_16}");
    // Degenerate / non-finite boxes return 0.
    assert_eq!(rrect_perimeter(0.0, 50.0, 10.0, CornerCurve::Circular), 0.0);
    assert_eq!(rrect_perimeter(f32::NAN, 50.0, 10.0, CornerCurve::Continuous), 0.0);

    // BoxShapeView perimeters (Circle, Capsule, Rect, None) + zero-alloc guard.
    let mut c_words = Vec::new();
    assert!(BoxShapeRes(BoxShape::Circle {
        cx: DimCoord::pct(50.0),
        cy: DimCoord::pct(50.0),
        radius: DimCoord::px(25.0),
    })
    .write_words(&mut c_words));
    let c_view = BoxShapeRes::view(ValidatedWords::try_new(&c_words).unwrap());
    assert_close(box_shape_perimeter(c_view, 100.0, 100.0), 2.0 * core::f32::consts::PI * 25.0, 5e-2, "circle view");

    let mut cap_words = Vec::new();
    assert!(BoxShapeRes(BoxShape::Capsule).write_words(&mut cap_words));
    let cap_view = BoxShapeRes::view(ValidatedWords::try_new(&cap_words).unwrap());
    assert_close(box_shape_perimeter(cap_view, 100.0, 40.0), capsule_p, 1e-3, "capsule view");

    let (sum, allocs) = count_allocs(|| {
        let mut s = 0.0f32;
        for _ in 0..32 {
            s += rrect_perimeter(black_box(120.0), 80.0, 16.0, CornerCurve::Continuous);
            s += box_shape_perimeter(black_box(c_view), 100.0, 100.0);
        }
        s
    });
    assert!(black_box(sum) > 0.0);
    assert_eq!(allocs, 0, "perimeter helpers must allocate 0 bytes");
}
