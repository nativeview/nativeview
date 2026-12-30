//! Brute-force reference for self-intersections. The pen must reach every exposed
//! edge and may also follow authored edges inside a nonzero overlap.
use super::{BoxShape, Case, PAD, Point, ShapeFillRule, outline};
use crate::border_support::Shot;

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
        let at = |t: f64| (x + t * dx, y + t * dy);
        let mut cuts = vec![0., 1.];
        for &((a, b), (c, d)) in edges {
            let cross = |p, q| (p - x) * dy - (q - y) * dx;
            if (cross(a, b) > 0.) != (cross(c, d) > 0.) {
                let t = ((a - x) * (d - b) - (b - y) * (c - a)) / (dx * (d - b) - dy * (c - a));
                if t > 0. && t < 1. { cuts.push(t); }
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        for span in cuts.windows(2) {
            let (a, b) = at((span[0] + span[1]) * 0.5);
            let eps = 1e-6 / dx.hypot(dy);
            if inside((a + eps * dy, b - eps * dx)) != inside((a - eps * dy, b + eps * dx)) {
                result.push((at(span[0]), at(span[1])));
            }
        }
    }
    result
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

fn errors(case: &Case, shot: &Shot) -> (usize, usize) {
    const N: usize = 4;
    let shape = case.shape.as_ref().expect("path");
    let rule = shape.fill_rule();
    let edges = outline(shape, case.size.0, false, 64);
    let exposed = boundary(&edges, rule);
    let widths = case.widths.map(f64::from);
    let scale = shot.w / case.pixels().0;
    let sample = |i| (i as f64 + 0.5) / (scale * N) as f64 - PAD as f64;
    let mut coverage = vec![[0u8; 2]; shot.w * shot.w];
    let mut events = Vec::new();
    for row in 0..shot.w * N {
        let y = sample(row);
        scan(&edges, y, &mut events);
        if events.is_empty() { continue; }
        let nearby = |segments: &[Segment]| segments.iter().copied().filter(|&((_, a), (_, b))| {
            y >= a.min(b) - widths[2] && y <= a.max(b) + widths[0]
        }).collect::<Vec<_>>();
        let (required, allowed) = (nearby(&exposed), nearby(&edges));
        let (mut k, mut winding) = (0, 0);
        for col in 0..shot.w * N {
            let x = sample(col);
            while k < events.len() && events[k].0 <= x {
                winding += events[k].1;
                k += 1;
            }
            if filled(rule, winding) {
                let hit = |&s| reaches((x, y), s, widths);
                let pixel = &mut coverage[row / N * shot.w + col / N];
                let must = required.iter().any(hit);
                pixel[0] += u8::from(must);
                pixel[1] += u8::from(must || allowed.iter().any(hit));
            }
        }
    }
    let (mut missing, mut extra) = (0, 0);
    for ([lo, hi], pixel) in coverage.into_iter().zip(shot.rgba.as_chunks::<4>().0) {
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

#[test]
#[ignore = "requires Node 22+ and Chrome or Chromium"]
fn chrome_crossing_pixels() {
    let mut cases = overlaps();
    cases.extend(overshoots());
    verify(&cases, true);
}
