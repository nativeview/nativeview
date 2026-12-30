//! Brute-force reference for self-intersections. The pen must reach every exposed
//! edge and may also follow authored edges inside a nonzero overlap.
use super::{BoxShape, Case, PAD, Point, ShapeFillRule, outline};
use crate::border_support::Shot;

nativeview_test_support::install_counting_allocator!();

type Segment = (Point, Point);

fn scan(edges: &[Segment], y: f64, events: &mut Vec<(f64, i32)>) {
    events.clear();
    for &((x, a), (u, b)) in edges {
        if (a > y) != (b > y) {
            events.push((x + (u - x) * ((y - a) / (b - a)), if b > a { 1 } else { -1 }));
        }
    }
    events.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
}

fn filled(rule: ShapeFillRule, winding: i32) -> bool {
    match rule {
        ShapeFillRule::NonZero => winding != 0,
        ShapeFillRule::EvenOdd => winding & 1 != 0,
    }
}

/// Find exposed spans independently, without using the SVG normals or index.
fn boundary(edges: &[Segment], rule: ShapeFillRule) -> Vec<Segment> {
    let mut result = Vec::new();
    let mut events = Vec::new();
    let mut inside = |(x, y): Point| {
        scan(edges, y, &mut events);
        filled(rule, events.iter().take_while(|e| e.0 <= x).map(|e| e.1).sum())
    };
    for &((x, y), (u, v)) in edges {
        let (dx, dy) = (u - x, v - y);
        let length = dx.hypot(dy);
        let at = |t: f64| (x + t * dx, y + t * dy);
        let mut cuts = vec![0., 1.];
        for &((a, b), (c, d)) in edges {
            let cross = |p, q| (p - x) * dy - (q - y) * dx;
            let (start, end) = (cross(a, b), cross(c, d));
            // A rounded endpoint within the writer's thousandth-pixel grid can
            // split the exposed length, even when both endpoints miss the line.
            for (p, q, side) in [(a, b, start), (c, d, end)] {
                if side.abs() <= 1e-3 * length {
                    let t = ((p - x) * dx + (q - y) * dy) / (dx * dx + dy * dy);
                    if t > 0. && t < 1. { cuts.push(t); }
                }
            }
            if start * end < 0. {
                let t = ((a - x) * (d - b) - (b - y) * (c - a)) / (start - end);
                if t > 0. && t < 1. { cuts.push(t); }
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.dedup();
        for span in cuts.windows(2) {
            // A projection and an intersection can describe the same contact.
            if (span[1] - span[0]) * length < 1e-4 { continue; }
            let (a, b) = at((span[0] + span[1]) * 0.5);
            // Clear the rounding of independently authored f32 endpoints before
            // probing the two faces. A subpixel gap wider than that stays visible.
            let eps = (a.abs().max(b.abs()) * f64::from(f32::EPSILON)).max(1e-6) / length;
            if inside((a + eps * dy, b - eps * dx)) != inside((a - eps * dy, b + eps * dx)) {
                result.push((at(span[0]), at(span[1])));
            }
        }
    }
    result
}

const ELBOW: &str = "M0 0H80V80H0Z M0 80V160H160V80H0Z";

#[test]
fn boundary_cuts_both_directions_at_a_one_sided_contact() {
    let mut edges = outline(&BoxShape::from_svg_path(ELBOW), 160., false, 1);
    for _ in 0..2 {
        for rule in [ShapeFillRule::NonZero, ShapeFillRule::EvenOdd] {
            let seam: Vec<_> = boundary(&edges, rule).into_iter()
                .filter(|&((_, y), (_, v))| y == 80. && v == 80.)
                .map(|((x, _), (u, _))| (x.min(u), x.max(u)))
                .collect();
            assert_eq!(seam, [(80., 160.)]);
        }
        for (a, b) in &mut edges { std::mem::swap(a, b); }
    }
}

/// Minimize squared elliptical distance along each part of the segment that
/// lies in a single quadrant relative to the sample. A zero radius allows
/// contact on that axis only, including the endpoints of the interval.
fn reaches((x, y): Point, ((a, b), (c, d)): Segment, [t, r, bottom, l]: [f64; 4]) -> bool {
    if x < a.min(c) - r || x > a.max(c) + l { return false; }
    let (u, v, dx, dy) = (x - a, y - b, c - a, d - b);
    let at = |s: f64| (u - s * dx, v - s * dy);
    let cut = |p: f64, q: f64| if q == 0. { 0. } else { (p / q).clamp(0., 1.) };
    let (i, j) = (cut(u, dx), cut(v, dy));
    let square = |p: f64, radius: f64| if p.abs() < 1e-9 { 0. } else { (p / radius).powi(2) };
    for [lo, hi] in [[0., i.min(j)], [i.min(j), i.max(j)], [i.max(j), 1.]] {
        if hi <= lo { continue; }
        let (px, py) = at((lo + hi) * 0.5);
        let (rx, ry) = (if px < 0. { r } else { l }, if py < 0. { bottom } else { t });
        let hit = |s| {
            let (x, y) = at(s);
            square(x, rx) + square(y, ry) <= 1.
        };
        if hit(lo) || hit(hi) { return true; }
        if rx > 0. && ry > 0. {
            let (sx, sy) = (dx / rx, dy / ry);
            let s = (sx * u / rx + sy * v / ry) / (sx * sx + sy * sy);
            if lo < s && s < hi && hit(s) { return true; }
        }
    }
    false
}

const N: usize = 4;

fn coverage(case: &Case, w: usize) -> Vec<[u8; 2]> {
    let shape = case.shape.as_ref().expect("path");
    let rule = shape.fill_rule();
    let edges = outline(shape, case.size.0, false, 64);
    let exposed = boundary(&edges, rule);
    let widths = case.widths.map(f64::from);
    let scale = w / case.pixels().0;
    let sample = |i| (i as f64 + 0.5) / (scale * N) as f64 - PAD as f64;
    let mut coverage = vec![[0u8; 2]; w * w];
    let mut events = Vec::new();
    for row in 0..w * N {
        let y = sample(row);
        scan(&edges, y, &mut events);
        if events.is_empty() { continue; }
        let nearby = |segments: &[Segment]| segments.iter().copied().filter(|&((_, a), (_, b))| {
            y >= a.min(b) - widths[2] && y <= a.max(b) + widths[0]
        }).collect::<Vec<_>>();
        let (required, allowed) = (nearby(&exposed), nearby(&edges));
        let (mut k, mut winding) = (0, 0);
        for col in 0..w * N {
            let x = sample(col);
            while k < events.len() && events[k].0 <= x {
                winding += events[k].1;
                k += 1;
            }
            if filled(rule, winding) {
                let hit = |&s| reaches((x, y), s, widths);
                let pixel = &mut coverage[row / N * w + col / N];
                let must = required.iter().any(hit);
                pixel[0] += u8::from(must);
                pixel[1] += u8::from(must || allowed.iter().any(hit));
            }
        }
    }
    coverage
}

fn errors(case: &Case, shot: &Shot) -> (usize, usize) {
    compare(&coverage(case, shot.w), shot)
}

fn compare(coverage: &[[u8; 2]], shot: &Shot) -> (usize, usize) {
    let (mut missing, mut extra) = (0, 0);
    for (&[lo, hi], pixel) in coverage.iter().zip(shot.rgba.as_chunks::<4>().0) {
        let alpha = f64::from(pixel[3]) / 255.;
        // The clip and mask rasterizers use different subpixel grids.
        missing += usize::from(f64::from(lo) / (N * N) as f64 - alpha > 0.4);
        extra += usize::from(alpha - f64::from(hi) / (N * N) as f64 > 0.4);
    }
    (missing, extra)
}

const WIDE: [f32; 4] = [10., 10., 10., 12.];

fn overlaps() -> Vec<(Case, usize)> {
    let plus = [
        "M60 10H100V150H60Z M10 60H150V100H10Z",
        "M60 10V150H100V10Z M10 60V100H150V60Z",
    ];
    let arrow = [
        "M80 5L150 80H10Z M55 60H105V155H55Z",
        "M80 5L10 80H150Z M55 60V155H105V60Z",
    ];
    let circles = [
        "M10 80A45 45 0 0 1 100 80A45 45 0 0 1 10 80Z M60 80A45 45 0 0 1 150 80A45 45 0 0 1 60 80Z",
        "M10 80A45 45 0 0 0 100 80A45 45 0 0 0 10 80Z M60 80A45 45 0 0 0 150 80A45 45 0 0 0 60 80Z",
    ];
    let star = [
        "M80 6L125.85 147.1L5.82 59.9H154.18L34.15 147.1Z",
        "M80 6L34.15 147.1L154.18 59.9H5.82L125.85 147.1Z",
    ];
    let mut cases = Vec::new();
    for (paths, widths) in [
        (plus, WIDE), (plus, [0., 12., 24., 0.]), (arrow, WIDE), (arrow, [0., 12., 24., 0.]),
        (circles, WIDE), (star, WIDE),
    ] {
        for d in paths {
            cases.push((Case::shape(160., 160., BoxShape::from_svg_path(d), widths), 1));
        }
    }
    cases
}

fn render((case, scale): &(Case, usize)) -> Shot {
    if *scale == 1 { return case.shoot(); }
    let (mut backend, store) = case.prepare(*scale as f32);
    let size = case.pixels().0;
    let w = size * scale;
    // Keep the viewBox in logical pixels in both rasterizers.
    let svg = backend.export_svg(&store).replacen(
        &format!(r#"width="{size}" height="{size}""#), &format!(r#"width="{w}" height="{w}""#), 1,
    );
    let rgba = crate::parity_support::rasterize_svg_rgba(&svg, w as u32, w as u32);
    Shot { svg, w, rgba }
}

fn verify(cases: &[(Case, usize)], chrome: bool) {
    let mut shots: Vec<_> = cases.iter().map(render).collect();
    if chrome { crate::border_support::chrome(shots.iter_mut()); }
    let mut failures = Vec::new();
    for ((case, scale), shot) in cases.iter().zip(shots) {
        let (missing, extra) = errors(case, &shot);
        if (missing, extra) != (0, 0) {
            failures.push(format!("{:?} {:?} at {scale}x: {missing} missing, {extra} extra", case.shape, case.widths));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn nonzero_overlaps_cover_every_inward_corner_in_both_directions() {
    verify(&overlaps(), false);
}

fn overshoots() -> Vec<(Case, usize)> {
    let mut cases = Vec::new();
    for drift in [0.0005, 0.002, 0.005, 0.02] {
        let (x, y) = (80. - drift, 80. + drift);
        for d in [
            format!("M{x} 80H160V160H0V0H80V{y}Z"),
            format!("M80 {y}V0H0V160H160V80H{x}Z"),
            format!("M0 0H80V{y}L{x} 80H160V160H0Z"),
            format!("M0 0V160H160V80H{x}L80 {y}V0Z"),
        ] {
            for rule in [ShapeFillRule::NonZero, ShapeFillRule::EvenOdd] {
                for widths in [WIDE, [18., 24., 1., 1.]] {
                    let shape = BoxShape::from_svg_path_with_rule(&d, rule);
                    cases.push((Case::shape(160., 160., shape, widths), 1));
                }
            }
        }
    }
    // The vertical overshoot doubles back onto itself. The horizontal
    // chord starts (or ends) exactly at the crossing.
    for d in ["m11.99 12h12v12h-24v-24h12v12.01z", "m11.99 12.01v-12.01h-12v24h24v-12h-12z"] {
        for rule in [ShapeFillRule::NonZero, ShapeFillRule::EvenOdd] {
            let shape = BoxShape::from_svg_path_with_rule(d, rule);
            cases.push((Case::shape(24., 24., shape, [2., 2., 2., 3.]), 3));
        }
    }
    cases
}

#[test]
fn reflex_crossings_keep_their_pen_at_the_seam_and_between_vertices() {
    verify(&overshoots(), false);
}

const TILED_PLUS: &str = "M60 10H100V60H60Z M10 60V100H150V60Z M60 100H100V150H60Z";
const ICON: [f32; 4] = [2., 2., 2., 3.];

fn fixture(d: &str, rule: ShapeFillRule, widths: [f32; 4], size: f32, scale: usize) -> (Case, usize) {
    (Case::shape(size, size, BoxShape::from_svg_path_with_rule(d, rule), widths), scale)
}

fn slanted() -> [(Case, usize); 4] {
    use ShapeFillRule::{EvenOdd, NonZero};
    let icon = [1., 1.5, 2., 1.25];
    let large = [6., 8., 10., 5.];
    let mut cases = [
        fixture("M0.8 17.4L5.6 12.6L10 17L5.2 21.8Z M20.2 6.6L16.9 3.3L6.6 13.6L9.9 16.9Z",
                NonZero, icon, 24., 5),
        fixture("M18.2 16.4L2.6 11.2L0.3 18.1L15.9 23.3Z M8 13L11.3 3.1L16.7 4.9L13.4 14.8Z",
                EvenOdd, icon, 24., 5),
        fixture("M47.48 46.73L116.32 114.88L64.26 140.76Z M54.364 53.545L95.668 94.435L133.1 36.12Z",
                NonZero, large, 160., 1),
        fixture("M131.99208 80.907524L80 80L79.092476 131.99208L131.08455 132.89961Z \
                 M80.22688 67.00198L79.546234 105.99604L27.554157 105.08852L28.2348 66.09445Z \
                 M118.5403 106.67668L66.54822 105.76916L66.09445 131.7652L118.08653 132.67273Z \
                 M92.317375 119.22094L53.323315 118.5403L54.45772 53.550198L93.45178 54.230843Z",
                EvenOdd, large, 160., 1),
    ];
    cases[0].0.scroll = (66. - PAD as f32, 18. - PAD as f32);
    cases[1].0.scroll = (234. - PAD as f32, 42. - PAD as f32);
    cases
}

// The same contact produces both an endpoint projection and an intersection.
// A one-ulp discrepancy in the selected vertex can disconnect the two pens.
fn projected_crossings() -> [(Case, usize); 4] {
    [
        ((192., 189.), "M36.06 65.80L118.89 15.28L135.92 21.92L53.09 72.44Z \
                        M135.92 21.92L118.89 15.28L91.28 32.12L108.31 38.76Z \
                        M118.89 15.28L84.83 2.00L2.00 52.52L36.06 65.80Z"),
        ((58., 221.), "M29.46 66.34L56.92 34.17L81.23 38.78L53.77 70.95Z \
                       M108.69 6.61L26.31 103.12L50.62 107.73L133.00 11.22Z \
                       M29.46 66.34L56.92 34.17L81.23 38.78L53.77 70.95Z"),
        ((33., 139.), "M85.67 86.48L143.00 31.22L115.11 21.48L57.78 76.74Z \
                       M76.89 58.32L57.78 76.74L2.00 57.26L21.11 38.84Z \
                       M143.00 31.22L87.22 11.74L29.89 67.00L85.67 86.48Z"),
        ((109., 31.), "M44.4 33.8L23.2 17.9L28.4 54.9L49.6 70.8Z \
                       M17.6 113.0L2.0 2.0L23.2 17.9L38.8 128.9Z \
                       M44.4 33.8L23.2 17.9L28.4 54.9L49.6 70.8Z"),
    ].map(|((x, y), path)| {
        let (mut case, scale) = fixture(path, ShapeFillRule::NonZero, [6., 8., 10., 5.], 160., 1);
        case.scroll = (x - PAD as f32, y - PAD as f32);
        (case, scale)
    })
}

fn adjacent_crossings() -> [(Case, usize); 3] {
    let wide = [6., 8., 10., 5.];
    [
        ((227., 59.), wide, "M42.57 60.38L38.70 117.77L75.40 158.01L79.27 100.62Z \
                             M2.00 77.53L42.57 60.38L38.70 117.77Z \
                             M79.27 100.62L77.98 119.75L41.28 79.51Z"),
        ((3., 3.), [4., 4., 4., 6.], "M96.58 42.65L49.29 76.70L25.35 158.00L72.64 123.95Z \
                                      M96.58 42.65L2.00 110.75L13.97 70.10L108.55 2.00Z \
                                      M49.29 76.70L72.64 123.95L96.58 42.65Z"),
        ((3., 3.), wide, "M79.16 2L116.88 32.9L39.72 127.1L2 96.2Z \
                          M77.44 158L154.6 63.8L116.88 32.9L39.72 127.1Z \
                          M91.16 64.3L128.88 95.2L77.44 158Z \
                          M65.44 95.7L27.72 64.8L53.44 33.4L91.16 64.3Z"),
    ].map(|((x, y), widths, path)| {
        let (mut case, scale) = fixture(path, ShapeFillRule::NonZero, widths, 160., 1);
        case.scroll = (x - PAD as f32, y - PAD as f32);
        (case, scale)
    })
}

#[test]
fn adjacent_crossings_retain_each_join() {
    verify(&adjacent_crossings(), false);
}

#[test]
fn adjacent_crossings_at_integer_origins() {
    let failures = adjacent_crossings().map(|item| sweep_origins(item, 30));
    assert_eq!(failures, [0; 3], "failures per 900 origins");
}

fn arc_count(shot: &Shot) -> usize {
    let mask = shot.svg.split_once("<mask").expect("pen").1.split_once("</mask>").expect("end of pen").0;
    mask.matches('A').count()
}

#[test]
fn adjacent_tiles_do_not_join_across_a_thin_gap() {
    for rule in [ShapeFillRule::NonZero, ShapeFillRule::EvenOdd] {
        let gap = "M0 0H80V80H0Z M0 80.0008V160H160V80.0008H0Z";
        for (path, joins) in [(ELBOW, 1), (gap, 0)] {
            let item = fixture(path, rule, WIDE, 160., 1);
            let shot = render(&item);
            assert_eq!(arc_count(&shot), joins, "{path} {rule:?}");
            assert_eq!(errors(&item.0, &shot), (0, 0));
        }
    }
}

#[test]
fn projected_seam_distinguishes_coordinate_rounding_from_a_real_gap() {
    // The short tile's C–D edge is exactly the middle third of the longer
    // tile's first edge in the authored decimal coordinates.
    let [_, (case, _), ..] = projected_crossings();
    let shape = case.shape.as_ref().expect("slanted path");
    let mut edges = outline(shape, case.size.0, false, 1);
    let touches_seam = |edges: &[Segment]| boundary(edges, shape.fill_rule()).into_iter()
        .any(|edge| reaches((67.5, 54.865), edge, [0.01; 4]));
    assert!(!touches_seam(&edges));
    for (a, b) in &mut edges[4..8] {
        a.0 += 0.0008;
        b.0 += 0.0008;
    }
    assert!(touches_seam(&edges));
}

#[test]
fn projected_endpoints_keep_the_join_at_the_true_crossing() {
    verify(&projected_crossings(), false);
}

#[test]
fn slanted_contacts_preserve_every_exposed_edge() {
    verify(&slanted(), false);
}

// Scroll back to the same viewport, so a single reference covers a square
// lattice of integer layout positions across changes of f32 precision.
fn sweep_origins(mut item: (Case, usize), steps: usize) -> usize {
    item.1 = item.1.min(3);
    let reference = coverage(&item.0, item.0.pixels().0 * item.1);
    let origin = |i| ((420 / steps) * i + 3) as f32 - PAD as f32;
    let mut failures = Vec::new();
    for y in 0..steps {
        for x in 0..steps {
            item.0.scroll = (origin(x), origin(y));
            let error = compare(&reference, &render(&item));
            if error != (0, 0) { failures.push((item.0.scroll, error)); }
        }
    }
    if let Some(first) = failures.first() {
        eprintln!("{}/{} failed, first (scroll, errors) {first:?}", failures.len(), steps * steps);
    }
    failures.len()
}

#[test]
fn projected_crossings_at_integer_origins() {
    let failures = projected_crossings().map(|item| sweep_origins(item, 30));
    assert_eq!(failures, [0; 4], "failures per 900 origins");
}

#[test]
fn slanted_quads_at_integer_origins() {
    let [quads, ..] = slanted();
    assert_eq!(sweep_origins(quads, 60), 0);
}

#[test]
fn slanted_tab_at_integer_origins() {
    let [_, tab, ..] = slanted();
    assert_eq!(sweep_origins(tab, 60), 0);
}

#[test]
fn slanted_triangles_at_integer_origins() {
    let [_, _, triangles, _] = slanted();
    assert_eq!(sweep_origins(triangles, 60), 0);
}

#[test]
fn slanted_tiles_at_integer_origins() {
    let [.., tiles] = slanted();
    assert_eq!(sweep_origins(tiles, 60), 0);
}

#[test]
fn slanted_boundary_includes_both_ends_of_a_nearly_collinear_contact() {
    // The short edge is displaced slightly off the diagonal by coordinate rounding.
    let [a, b, c] = [(5., 5. - 5e-8), (15., 15. - 1.5e-7), (15., 5.)];
    let mut edges = outline(&BoxShape::from_svg_path("M0 0L20 20H0Z"), 20., false, 1);
    edges.extend([(a, b), (b, c), (c, a)]);
    for rule in [ShapeFillRule::EvenOdd, ShapeFillRule::NonZero] {
        let length: f64 = boundary(&edges, rule).into_iter()
            .filter(|&((x, y), (u, v))| x == y && u == v)
            .map(|((x, _), (u, _))| u - x)
            .sum();
        assert!((length - 10.).abs() < 1e-6, "exposed diagonal projects onto {length}px");
    }
}

fn contacts() -> Vec<(Case, usize)> {
    use ShapeFillRule::{EvenOdd, NonZero};
    let mut cases = vec![
        fixture("M0 0H160V160H0Z M50 50H110V110H50V49.9995Z", EvenOdd, WIDE, 160., 1),
        fixture("M0 0h24v24H0z m5.99 6h12v12h-12v-12.01z", EvenOdd, ICON, 24., 3),
        fixture("M0 0H160V160H0Z M20 20H60V60H20V19.995Z M100 20H140V60H100V19.995Z \
                 M20 100H60V140H20V99.995Z M100 100H140V140H100V99.995Z",
                EvenOdd, [6., 6., 6., 8.], 160., 1),
        fixture("M50 50L130 130L70 90L50 120L120 90L70 90L70 130Z",
                EvenOdd, [4., 5., 6., 7.], 160., 1),
        fixture("M16 16H24V24H16Z M24 16H32V24H24Z M16 20H32V28H16Z M8 0H32V16H8Z M4 16H32V32H4Z",
                EvenOdd, [2., 3., 4., 3.], 32., 1),
    ];
    for rule in [NonZero, EvenOdd] {
        cases.push(fixture(TILED_PLUS, rule, WIDE, 160., 1));
        cases.push(fixture(ELBOW, rule, WIDE, 160., 1));
        cases.push(fixture("M9 0h6v9H9z M0 9v6h24V9z M9 15h6v9H9z", rule, ICON, 24., 3));
    }
    cases
}

#[test]
fn exposed_corners_survive_hole_seams_touching_tiles_and_repeated_vertices() {
    verify(&contacts(), false);
}

#[test]
fn reversing_all_tiles_preserves_the_mask_and_emits_each_reflex_arc_once() {
    let reversed = "M60 10V60H100V10Z M10 60H150V100H10Z M60 100V150H100V100Z";
    for rule in [ShapeFillRule::EvenOdd, ShapeFillRule::NonZero] {
        let [a, b] = [TILED_PLUS, reversed].map(|d| {
            let shot = render(&fixture(d, rule, WIDE, 160., 1));
            assert_eq!(arc_count(&shot), 4, "{d} {rule:?}");
            shot
        });
        assert_eq!(crate::border_support::difference(&a, &b), 0, "{rule:?}");
    }
}

#[test]
fn warm_exports_reuse_contact_geometry() {
    for (case, scale) in contacts().into_iter().chain(slanted()).chain(projected_crossings()).chain(adjacent_crossings()) {
        let (mut backend, store) = case.prepare(scale as f32);
        let mut svg = backend.export_svg(&store);
        let first = svg.clone();
        let (_, stats) = nativeview_test_support::measure_allocs(|| backend.export_svg_into(&store, &mut svg));
        assert_eq!(stats.allocs, 0, "{stats:?}");
        assert_eq!(first, svg);
    }
}

// Vary subpath order, direction and shared runs. Grid alignment keeps the pixel
// oracle independent of antialiasing at outer edges even on these small boxes.
fn tile_sweep(count: usize, mixed: bool) {
    use std::fmt::Write;
    let mut seed = 7u32;
    let mut pick = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let mut failures = Vec::new();
    for _ in 0..count {
        let mut path = String::new();
        let mut tiles: Vec<_> = (0..if mixed { 3 } else { 5 }).collect();
        tiles.rotate_left(pick(3) as usize);
        let direction = if mixed { 1 + pick(6) } else { 31 * pick(2) };
        let transpose = pick(2) == 1;
        for i in tiles {
            let (mut x, mut u) = (pick(4) * 4, 20 + pick(4) * 4);
            let (mut y, mut v) = match (mixed, i) {
                (true, _) => (i * 10, i * 10 + 10),
                (false, 0) => (0, 16),
                (false, 1) => (16, 32),
                // More tiles can touch, cross or coincide with the shared run.
                (false, _) => {
                    let mut range = || {
                        let start = 4 * pick(7);
                        (start, start + 8 + 4 * pick(7 - start / 4))
                    };
                    (x, u) = range();
                    range()
                }
            };
            if transpose {
                std::mem::swap(&mut x, &mut y);
                std::mem::swap(&mut u, &mut v);
            }
            if direction & (1 << i) != 0 {
                write!(path, "M{x} {y}H{u}V{v}H{x}Z").expect("tile");
            } else {
                write!(path, "M{x} {y}V{v}H{u}V{y}Z").expect("tile");
            }
        }
        for rule in [ShapeFillRule::EvenOdd, ShapeFillRule::NonZero] {
            if !mixed && rule == ShapeFillRule::NonZero { continue; }
            let case = fixture(&path, rule, [2., 3., 4., 3.], 32., 1);
            let error = errors(&case.0, &render(&case));
            if error != (0, 0) { failures.push((path.clone(), rule, error)); }
        }
    }
    let total = if mixed { 2 * count } else { count };
    assert!(failures.is_empty(), "{}/{total} layouts failed, first {:?}", failures.len(), failures.first());
}

#[test]
fn mixed_direction_tiles_cover_both_fill_rules() {
    tile_sweep(600, true);
}

#[test]
fn partly_coincident_even_odd_tiles_keep_their_corners() {
    tile_sweep(800, false);
}

#[test]
#[ignore = "requires Node 22+ and Chrome or Chromium"]
fn chrome_crossing_pixels() {
    let mut cases = Vec::from(adjacent_crossings());
    cases.extend(projected_crossings());
    cases.extend(slanted());
    cases.extend(contacts());
    cases.extend(overlaps());
    cases.extend(overshoots());
    verify(&cases, true);
}
