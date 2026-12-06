//! Deterministic hexagonal lattice disc packing for leaf siblings.
//!
//! Lattice points are spaced `2 * radius + gap` apart, ordered from the centre outward by squared
//! distance and integer pseudo-angle so no two leaves ever overlap and prefixes remain stable as
//! leaves are added.

use crate::geom::Pt;

/// Computes centred offsets for `n` equal discs of `radius` separated by at least `gap`.
pub fn hex(n: usize, radius: f32, gap: f32) -> Vec<Pt> {
    if n == 0 {
        return Vec::new();
    }
    let r = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    };
    let g = if gap.is_finite() && gap >= 0.0 {
        gap
    } else {
        0.0
    };
    let d = 2.0 * r + g;
    let h = d * 3.0_f32.sqrt() * 0.5;
    // A hexagon of side `k` holds `3k(k+1)+1` points; its inscribed disc holds ~2.7 * k^2 points.
    let mut k: i32 = 1;
    while (2.7 * (k as f32) * (k as f32)) < n as f32 {
        k += 1;
    }
    let mut pts: Vec<(i64, i64, i32, i32)> = Vec::new();
    for q in -k..=k {
        for s in (-k).max(-q - k)..=k.min(-q + k) {
            let x2 = i64::from(2 * q + s);
            let y = i64::from(s);
            let dist = x2 * x2 + 3 * y * y;
            pts.push((dist, pseudo_angle(x2, y), q, s));
        }
    }
    pts.sort_unstable();
    pts.truncate(n);
    pts.into_iter()
        .map(|(_, _, q, s)| Pt::new(d * (q as f32 + s as f32 * 0.5), h * s as f32))
        .collect()
}

/// Exact integer monotonic angle key counter-clockwise from the positive x-axis.
fn pseudo_angle(x: i64, y: i64) -> i64 {
    const SCALE: i64 = 1 << 20;
    let (quadrant, a, b) = match (x >= 0, y >= 0) {
        (true, true) if x > 0 || y == 0 => (0, y, x),
        (_, true) => (1, -x, y),
        (false, false) => (2, -y, -x),
        (true, false) => (3, x, -y),
    };
    let t = if a + b == 0 { 0 } else { a * SCALE / (a + b) };
    quadrant * SCALE + t
}
