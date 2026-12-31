//! Compare the entire export against independent scan conversions of the engine contour.
#![cfg(not(target_arch = "wasm32"))]

mod border_support;
mod parity_support;
#[path = "border_support/crossings.rs"]
mod crossings;

use border_support::{Case, PAD, circle_path};
use nativeview_engine::{PathVerb, emit_box_shape};
use nativeview_tables::shape::{BoxShape, DimCoord, PolyVertex, ShapeFillRule};

type Point = (f64, f64);
const TEAR: &str = "M80 0C230 160 -70 160 80 0Z";
const BOW: &str = "M0 0L100 100V0L0 100Z";
const SKEW: &str = "M0 0L160 110V0L0 100Z";
const LOOP: &str = "M0 160C220 -60 -60 -60 160 160Z";
const S_CURVE: &str = "M20 0C120 40 -40 100 60 160L160 160L160 0Z";
const EGG: &str =
    "M80 20C120 20 160 60 150 100C140 140 100 150 70 140C40 130 5 110 10 70C15 40 40 20 80 20Z";
const BLOB: &str = "M40 20C90 -20 150 10 155 70C160 130 110 170 60 150C10 130 -10 60 40 20Z";

/// Independent Bernstein evaluation. Uniform sampling here avoids sharing the exporter's
/// extrema, de Casteljau subdivision, intersection detection or normal classification.
fn outline(shape: &BoxShape, size: f32, horizontal: bool, samples: i32) -> Vec<(Point, Point)> {
    let point = |x: f32, y: f32| {
        if horizontal {
            (f64::from(y), f64::from(x))
        } else {
            (f64::from(x), f64::from(y))
        }
    };
    let (mut edges, mut start, mut cur) = (Vec::new(), (0., 0.), (0., 0.));
    emit_box_shape(shape, 0., 0., size, size, 0., |v| {
        let p = cur;
        let mut line = |q| {
            if cur != q {
                edges.push((cur, q));
            }
            cur = q;
        };
        match v {
            PathVerb::MoveTo(x, y) => {
                start = point(x, y);
                cur = start;
            }
            PathVerb::LineTo(x, y) => line(point(x, y)),
            PathVerb::Close => line(start),
            PathVerb::CubicTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (a, b, q) = (point(c1x, c1y), point(c2x, c2y), point(x, y));
                for i in 1..=samples {
                    let t = f64::from(i) / f64::from(samples);
                    let u = 1. - t;
                    let eval =
                        |p, a, b, q| u * u * u * p + 3. * u * t * (u * a + t * b) + t * t * t * q;
                    line((eval(p.0, a.0, b.0, q.0), eval(p.1, a.1, b.1, q.1)));
                }
            }
        }
    });
    edges
}

fn polygon(points: &[(f32, f32)], radius: f32) -> BoxShape {
    BoxShape::polygon(
        points
            .iter()
            .map(|&(x, y)| PolyVertex::new(DimCoord::px(x), DimCoord::px(y)).with_radius(radius)),
    )
}

/// Scan perpendicular to the sweep. Crossing order, without edge splitting, gives both
/// the fill and the inward normal. For a convex outline this is exactly the outer shape
/// minus the same shape shifted inward by the side width.
fn verify(name: &str, size: f32, shape: &BoxShape, widths: [f32; 4]) {
    let shot = Case::shape(size, size, shape.clone(), widths).follow_curve().shoot();
    let horizontal = widths[1].max(widths[3]) > widths[0].max(widths[2]);
    let edges = outline(shape, size, horizontal, 1024);
    let filled = |w: i32| match shape.fill_rule() {
        ShapeFillRule::EvenOdd => w & 1 != 0,
        ShapeFillRule::NonZero => w != 0,
    };
    let [t, r, b, l] = widths.map(f64::from);
    let (near, far) = if horizontal { (l, r) } else { (t, b) };
    let mixed = widths == [1., 1., 12., 1.];
    let pen = mixed.then(|| mixed_pen(name, &edges));
    let mut worst = (0., 0, 0, 0., 0.);
    let mut total = 0.;
    let mut failures = 0;
    const N: usize = 8;
    let sample = |i: usize| (i as f64 + 0.5) / N as f64 - PAD as f64;
    let mut coverage = vec![0u32; shot.w * shot.w];
    let mut events = Vec::new();
    for i in 0..shot.w * N {
        let x = sample(i);
        events.clear();
        for &((u, v), (a, b)) in &edges {
            if (u > x) != (a > x) {
                events.push((v + (x - u) * (b - v) / (a - u), if a > u { 1 } else { -1 }));
            }
        }
        events.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        let mut bands = Vec::new();
        for &(y, delta) in &events {
            let before = winding;
            winding += delta;
            // Each crossing points toward the filled interval. If both are filled,
            // take the one covered by more layers, independent of path direction.
            if filled(winding) && (!filled(before) || winding.abs() > before.abs()) {
                if near > 0. { bands.push((y, y + near)); }
            } else if far > 0. {
                bands.push((y - far, y));
            }
        }
        let mut k = 0;
        let nearby: Vec<_> = pen
            .iter()
            .flatten()
            .filter(|&&(a, b, _)| x >= a.0.min(b.0) - 1. && x <= a.0.max(b.0) + 1.)
            .collect();
        for j in 0..shot.w * N {
            let y = sample(j);
            while k < events.len() && events[k].0 <= y {
                winding += events[k].1;
                k += 1;
            }
            if !filled(winding) {
                continue;
            }
            let painted = if mixed {
                nearby.iter().any(|&&(a, b, ry)| in_pen((x, y), a, b, ry))
            } else {
                bands.iter().any(|&(lo, hi)| y >= lo && y <= hi)
            };
            let (col, row) = if horizontal { (j, i) } else { (i, j) };
            coverage[(row / N) * shot.w + col / N] += u32::from(painted);
        }
    }
    for (i, count) in coverage.into_iter().enumerate() {
        let (x, y) = (
            (i % shot.w) as i32 - PAD as i32,
            (i / shot.w) as i32 - PAD as i32,
        );
        let reference = f64::from(count) / (N * N) as f64;
        let actual = f64::from(shot.alpha(x, y)) / 255.;
        let error = (reference - actual).abs();
        if error > worst.0 {
            worst = (error, x, y, reference, actual);
        }
        total += error;
        failures += usize::from(error > 0.45);
    }
    // Allow different subpixel sampling and rounding by the SVG clip and mask rasterizers.
    assert!(
        failures == 0 && total < f64::from(size) * 0.5,
        "{name} {widths:?}: {failures} bad pixels, total error {total:.2}, worst (delta, x, y, expected, actual) {worst:?}"
    );
}

/// For the mixed pen, use the known bottom arcs and analytically intersect the bow-tie
/// diagonals. Orient each segment with the filled face on its right. The other
/// edges carry a unit circle. These fixtures have no concave joins.
fn mixed_pen(name: &str, edges: &[(Point, Point)]) -> Vec<(Point, Point, f64)> {
    if matches!(name, "teardrop" | "circle") {
        return edges
            .iter()
            .map(|&(p, q)| (p, q, if q.0 < p.0 { 12. } else { 1. }))
            .collect();
    }
    let ((a, b), (c, d)) = (edges[0], edges[2]);
    let t = d.1 / (d.1 + b.1);
    let cross = (b.0 * t, b.1 * t);
    vec![
        (a, cross, 1.),
        (b, cross, 12.),
        (c, b, 1.),
        (cross, c, 1.),
        (cross, d, 12.),
        (d, a, 1.),
    ]
}

/// In ellipse coordinates, the inward strip has unit depth and ends at the
/// perpendiculars through the endpoints. No round caps reach the opposite lobe.
fn in_pen((x, y): Point, a: Point, b: Point, ry: f64) -> bool {
    if y < a.1.min(b.1) - ry || y > a.1.max(b.1) + ry {
        return false;
    }
    let (u, v) = (x - a.0, (y - a.1) / ry);
    let (dx, dy) = (b.0 - a.0, (b.1 - a.1) / ry);
    let length2 = dx * dx + dy * dy;
    let depth = dx * v - dy * u;
    (0.0..=length2).contains(&(u * dx + v * dy)) && depth >= 0. && depth * depth <= length2
}

const TOP: [f32; 4] = [20., 0., 0., 0.];
const BOTTOM: [f32; 4] = [0., 0., 24., 0.];
const MIXED: [f32; 4] = [1., 1., 12., 1.];
const DOWN: [f32; 4] = [0., 0., 10., 0.];

#[test]
fn extrema_change_the_facing_of_a_cubic() {
    for (name, path, widths) in [
        ("teardrop", TEAR, TOP),
        ("teardrop", TEAR, BOTTOM),
        ("teardrop", TEAR, MIXED),
        ("S", S_CURVE, BOTTOM),
        ("S", S_CURVE, TOP),
        ("egg", EGG, TOP),
        ("blob", BLOB, [0., 24., 0., 0.]),
    ] {
        verify(name, 160., &BoxShape::from_svg_path(path), widths);
    }
}

#[test]
fn crossing_diagonals_reverse_the_normal_in_each_lobe() {
    let points = [(0., 0.), (100., 100.), (100., 0.), (0., 100.)];
    for shape in [BoxShape::from_svg_path(BOW), polygon(&points, 0.)] {
        for widths in [[0., 10., 0., 0.], DOWN, MIXED] {
            verify("bow", 100., &shape, widths);
        }
    }
    for widths in [DOWN, MIXED] {
        verify("skew", 160., &BoxShape::from_svg_path(SKEW), widths);
    }
}

#[test]
fn crossing_cubic_keeps_both_lobes() {
    for widths in [TOP, [0., 20., 0., 0.]] {
        verify("loop", 160., &BoxShape::from_svg_path(LOOP), widths);
    }
}

#[test]
fn pentagram_normals_follow_the_fill_rule() {
    let points: [_; 5] = std::array::from_fn(|i| {
        let (s, c) = (i as f32 * std::f32::consts::TAU * 2. / 5.).sin_cos();
        (80. + 80. * s, 80. - 80. * c)
    });
    verify("star", 160., &polygon(&points, 0.), DOWN);
    let mut points = points.map(|(x, y)| (DimCoord::px(x), DimCoord::px(y)));
    for rule in [ShapeFillRule::EvenOdd, ShapeFillRule::NonZero] {
        verify("star", 160., &border_support::path(&points, rule), DOWN);
        points.reverse();
        verify("reversed star", 160., &border_support::path(&points, rule), DOWN);
    }
}

#[test]
fn wide_crescents_are_bounded_by_the_shifted_outline() {
    for (d, width) in [(160, 100.), (160, 60.), (40, 24.)] {
        verify("circle", d as f32, &circle_path(d), [0., 0., width, 0.]);
    }
    let diamond = polygon(&[(80., 0.), (160., 80.), (80., 160.), (0., 80.)], 12.);
    verify("diamond", 160., &diamond, BOTTOM);
}

#[test]
fn each_side_of_a_circle_reaches_the_translated_arc() {
    verify("circle", 160., &circle_path(160), MIXED);
    for i in 0..4 {
        let mut w = [0.; 4];
        w[i] = 24.;
        verify("circle", 160., &circle_path(160), w);
    }
}

#[test]
fn implicit_closures_classify_authored_edges_without_stroking_the_gap() {
    let mut failures = Vec::new();
    for (d, bottom, right) in [
        ("M0 120A80 80 0 0 1 160 120", 120, 160),
        ("M20 140V20H140V140", 140, 160),
        ("M140 20H20V140H140", 160, 140),
        ("M20 140V20H60V140 M100 140V20H140V140", 140, 160),
    ] {
        for widths in [[24., 2., 2., 2.], [24., 0., 0., 0.], [2., 24., 2., 2.]] {
            let shoot = |path| Case::shape(160., 160., BoxShape::from_svg_path(path), widths).follow_curve().shoot();
            let open = shoot(d);
            let closed = shoot(&format!("{}Z", d.replace(" M", "Z M")));
            // Only the explicit closing stroke may differ.
            let xmax = if right == 140 { right - widths[1] as i32 } else { right };
            let ymax = if bottom < 160 {
                bottom - widths[2] as i32
            } else {
                bottom
            };
            let wrong = (0..xmax)
                .flat_map(|x| (0..ymax).map(move |y| (x, y)))
                .filter(|&(x, y)| open.alpha(x, y).abs_diff(closed.alpha(x, y)) > 8)
                .count();
            let gap = if right == 140 {
                (139, 80)
            } else if d.contains(" M") {
                (29, 139)
            } else {
                (80, bottom - 1)
            };
            assert_eq!(open.alpha(gap.0, gap.1), 0, "implicit edge painted on {d} {widths:?}");
            if wrong != 0 {
                failures.push((d, widths, wrong));
            }
        }
    }
    assert!(failures.is_empty(), "wrong authored pixels {failures:?}");
}

#[test]
fn bottom_strips_cannot_reach_another_bar_or_lobe() {
    let mut failures = Vec::new();
    for (path, start) in [("M0 0H160V70H0Z M0 76H160V160H0Z", 76), ("M0 0H160L0 160H160Z", 80)] {
        let shot = Case::shape(160., 160., BoxShape::from_svg_path(path), BOTTOM).follow_curve().shoot();
        let wrong = (start..136)
            .flat_map(|y| (0..160).map(move |x| (x, y)))
            .filter(|&(x, y)| shot.alpha(x, y) != 0)
            .count();
        if wrong > 0 {
            failures.push((path, wrong));
        }
        assert_eq!(shot.column(80, 136..160), 24.);
        assert_eq!(shot.alpha(80, 65), 255);
    }
    assert!(
        failures.is_empty(),
        "pixels painted outside the inward strip {failures:?}"
    );
}

#[test]
fn an_implicit_diagonal_can_split_an_authored_edge_but_cannot_leave_ink() {
    for rule in [ShapeFillRule::EvenOdd, ShapeFillRule::NonZero] {
        let path = BoxShape::from_svg_path_with_rule("M0 0H160L0 160H160", rule);
        let shot = Case::shape(160., 160., path, BOTTOM).follow_curve().shoot();
        // The visible diagonal faces down only above the crossing.
        assert_eq!(shot.alpha(120, 32), 255);
        assert_eq!(shot.alpha(40, 128), 0);
        // The other diagonal only participates in the fill.
        assert_eq!(shot.alpha(40, 32), 0);
        assert_eq!(shot.alpha(120, 128), 0);
    }
}
