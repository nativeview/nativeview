//! Fritsch–Carlson monotone cubic Hermite spline interpolation converting ordered `(x, y)` points
//! into overshoot-free cubic Bézier segments shared across SVG, Skia, TUI, and native renderers.

/// One cubic Bézier curve segment from `p0` to `p1` with control points `c1` and `c2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicSegment {
    /// Segment start anchor.
    pub p0: (f32, f32),
    /// First cubic control point.
    pub c1: (f32, f32),
    /// Second cubic control point.
    pub c2: (f32, f32),
    /// Segment end anchor.
    pub p1: (f32, f32),
}

/// Reusable scratch buffers for zero-allocation Fritsch–Carlson monotone cubic spline evaluation.
#[derive(Debug, Default, Clone)]
pub struct CubicScratch {
    h: Vec<f32>,
    d: Vec<f32>,
    m: Vec<f32>,
}

/// Computes overshoot-free Fritsch–Carlson monotone cubic Bézier segments for `pts`.
pub fn compute_monotone_cubic_segments(pts: &[(f32, f32)]) -> Vec<CubicSegment> {
    let mut out = Vec::with_capacity(pts.len().saturating_sub(1));
    let mut scratch = CubicScratch::default();
    compute_monotone_cubic_with_scratch(pts, &mut scratch, &mut out);
    out
}

/// Scratch-buffer variant of [`compute_monotone_cubic_segments`] clearing and filling `out`.
pub fn compute_monotone_cubic_into(pts: &[(f32, f32)], out: &mut Vec<CubicSegment>) {
    let mut scratch = CubicScratch::default();
    compute_monotone_cubic_with_scratch(pts, &mut scratch, out);
}

/// Zero-allocation Fritsch–Carlson monotone cubic spline evaluation reusing `scratch` and `out`.
pub fn compute_monotone_cubic_with_scratch(
    pts: &[(f32, f32)],
    scratch: &mut CubicScratch,
    out: &mut Vec<CubicSegment>,
) {
    out.clear();
    let n = pts.len();
    if n < 2 {
        return;
    }
    if n == 2 {
        let p0 = pts[0];
        let p1 = pts[1];
        let dx = (p1.0 - p0.0) / 3.0;
        let dy = (p1.1 - p0.1) / 3.0;
        out.push(CubicSegment {
            p0,
            c1: (p0.0 + dx, p0.1 + dy),
            c2: (p1.0 - dx, p1.1 - dy),
            p1,
        });
        return;
    }

    let seg_count = n - 1;
    scratch.h.clear();
    scratch.d.clear();
    scratch.m.clear();
    for i in 0..seg_count {
        let dx = pts[i + 1].0 - pts[i].0;
        let dy = pts[i + 1].1 - pts[i].1;
        scratch.h.push(dx);
        if dx.abs() > 1e-6 && dx.is_finite() && dy.is_finite() {
            scratch.d.push(dy / dx);
        } else {
            scratch.d.push(0.0);
        }
    }

    scratch.m.resize(n, 0.0f32);
    scratch.m[0] = scratch.d[0];
    scratch.m[n - 1] = scratch.d[seg_count - 1];
    for i in 1..seg_count {
        if scratch.d[i - 1] == 0.0
            || scratch.d[i] == 0.0
            || (scratch.d[i - 1] > 0.0) != (scratch.d[i] > 0.0)
        {
            scratch.m[i] = 0.0;
        } else {
            let w1 = 2.0 * scratch.h[i] + scratch.h[i - 1];
            let w2 = scratch.h[i] + 2.0 * scratch.h[i - 1];
            let denom = w1 / scratch.d[i - 1] + w2 / scratch.d[i];
            scratch.m[i] = if denom.abs() > 1e-9 { (w1 + w2) / denom } else { 0.0 };
        }
    }

    for i in 0..seg_count {
        if scratch.d[i].abs() <= 1e-9 {
            scratch.m[i] = 0.0;
            scratch.m[i + 1] = 0.0;
            continue;
        }
        let alpha = scratch.m[i] / scratch.d[i];
        let beta = scratch.m[i + 1] / scratch.d[i];
        if alpha < 0.0 || beta < 0.0 {
            scratch.m[i] = 0.0;
            scratch.m[i + 1] = 0.0;
            continue;
        }
        let sq = alpha * alpha + beta * beta;
        if sq > 9.0 {
            let tau = 3.0 / sq.sqrt();
            scratch.m[i] = tau * alpha * scratch.d[i];
            scratch.m[i + 1] = tau * beta * scratch.d[i];
        }
    }

    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[i + 1];
        let dx = scratch.h[i];
        let c1 = (p0.0 + dx / 3.0, p0.1 + scratch.m[i] * dx / 3.0);
        let c2 = (p1.0 - dx / 3.0, p1.1 - scratch.m[i + 1] * dx / 3.0);
        out.push(CubicSegment { p0, c1, c2, p1 });
    }
}

/// Evaluates `segments` into a dense polyline with `subdivisions` steps per segment (for renderers
/// that only accept straight polylines).
pub fn sample_cubic_polyline(segments: &[CubicSegment], subdivisions: usize) -> Vec<(f32, f32)> {
    if segments.is_empty() {
        return Vec::new();
    }
    let steps = subdivisions.clamp(2, 32);
    let mut out = Vec::with_capacity(segments.len() * steps + 1);
    out.push(segments[0].p0);
    for seg in segments {
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            let x = u * u * u * seg.p0.0
                + 3.0 * u * u * t * seg.c1.0
                + 3.0 * u * t * t * seg.c2.0
                + t * t * t * seg.p1.0;
            let y = u * u * u * seg.p0.1
                + 3.0 * u * u * t * seg.c1.1
                + 3.0 * u * t * t * seg.c2.1
                + t * t * t * seg.p1.1;
            out.push((x, y));
        }
    }
    out
}
