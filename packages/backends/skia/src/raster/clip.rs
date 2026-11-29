//! Physical-pixel clip stack with interior-span fast path for rounded-rect clips.

use nve_engine::LayoutRect;

/// Signed distance to a rounded rectangle centered at `(cx, cy)` with half-size `(hx, hy)`
/// and corner radius `r`. Negative inside, positive outside.
///
/// Uses an interior/edge branch so pixels outside the four `r x r` corner quadrants avoid `sqrt`.
#[inline]
pub(crate) fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    if qx > 0.0 && qy > 0.0 {
        (qx * qx + qy * qy).sqrt() - r
    } else {
        qx.max(qy) - r
    }
}

/// CSS border ring: the border box (outer radius `radius`) minus the padding box (inset by the
/// border width, inner radius `radius - width`). Square borders keep square corners at every
/// width, matching GPU Skia's miter-joined inset stroke, and coverage is exact for
/// integer-aligned edges.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BorderRing {
    cx: f32,
    cy: f32,
    outer_hx: f32,
    outer_hy: f32,
    outer_r: f32,
    inner_hx: f32,
    inner_hy: f32,
    inner_r: f32,
}

impl BorderRing {
    /// `rect` must be finite with positive size and `width > 0`.
    #[inline]
    pub(crate) fn new(rect: LayoutRect, radius: f32, width: f32) -> Self {
        let outer_hx = rect.width * 0.5;
        let outer_hy = rect.height * 0.5;
        let outer_r = if radius.is_finite() { radius.max(0.0) } else { 0.0 }.min(outer_hx.min(outer_hy));
        let inner_hx = outer_hx - width;
        let inner_hy = outer_hy - width;
        let inner_r = (outer_r - width).max(0.0).min(inner_hx.min(inner_hy).max(0.0));
        Self {
            cx: rect.x + outer_hx,
            cy: rect.y + outer_hy,
            outer_hx,
            outer_hy,
            outer_r,
            inner_hx,
            inner_hy,
            inner_r,
        }
    }

    /// Distance from the border box edge within which pixels can be partially covered: pixels
    /// deeper inside than this see only the (uncovered) padding box.
    #[inline]
    pub(crate) fn interior_margin(&self) -> f32 {
        (self.outer_hx - self.inner_hx) + self.outer_r + 1.5
    }

    /// Ring coverage of the pixel sampled at `(x, y)` in `0.0..=1.0`.
    #[inline]
    pub(crate) fn coverage(&self, x: f32, y: f32) -> f32 {
        let outer = (0.5
            - rounded_rect_sdf(x, y, self.cx, self.cy, self.outer_hx, self.outer_hy, self.outer_r))
        .clamp(0.0, 1.0);
        if outer <= 0.0 || self.inner_hx <= 0.0 || self.inner_hy <= 0.0 {
            return outer;
        }
        let inner = (0.5
            - rounded_rect_sdf(x, y, self.cx, self.cy, self.inner_hx, self.inner_hy, self.inner_r))
        .clamp(0.0, 1.0);
        (outer - inner).max(0.0)
    }
}

/// Signed distance and outward unit normal `(sdf, nx, ny)` to a rounded rectangle centered at
/// `(cx, cy)` with half-size `(hx, hy)` and corner radius `r`. Used by transform-aware software
/// shadows to normalize local SDF distances into exact device pixels under non-uniform scales.
#[inline]
pub(crate) fn rounded_rect_sdf_with_normal(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
) -> (f32, f32, f32) {
    let dx = px - cx;
    let dy = py - cy;
    let sx = if dx >= 0.0 { 1.0 } else { -1.0 };
    let sy = if dy >= 0.0 { 1.0 } else { -1.0 };
    let qx = dx.abs() - (hx - r);
    let qy = dy.abs() - (hy - r);
    if qx > 0.0 && qy > 0.0 {
        let len = (qx * qx + qy * qy).sqrt();
        // At the exact corner-arc center (`len <= 1e-6`) or overflow (`!len.is_finite()`), emit
        // a zero normal so `device_sdf_from_local` scales the fallback distance by `m_scale`.
        let inv = if len > 1e-6 && len.is_finite() {
            1.0 / len
        } else {
            0.0
        };
        (len - r, sx * qx * inv, sy * qy * inv)
    } else if qx > qy {
        (qx - r, sx, 0.0)
    } else {
        (qy - r, 0.0, sy)
    }
}

const INLINE_CLIP_DEPTH: usize = 16;

/// Active physical-pixel clip stack supporting nested rectangular and rounded-rect clips.
/// Uses an inline stack up to depth 16 for zero heap allocations on typical UI frames.
#[derive(Debug, Clone)]
pub(crate) struct ClipStack {
    buf_w: i32,
    buf_h: i32,
    inline: [ClipEntry; INLINE_CLIP_DEPTH],
    len: usize,
    overflow: Vec<ClipEntry>,
    bounds: [i32; 4], // [x0, y0, x1, y1]
    rounded_count: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct ClipEntry {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    radius: f32,
    /// Precomputed `hx - radius` and `hy - radius` for fast inner-inset rejection.
    inner_hx: f32,
    inner_hy: f32,
    bounds: [i32; 4],
}

impl ClipStack {
    pub(crate) fn new(buf_w: u32, buf_h: u32) -> Self {
        let w = buf_w as i32;
        let h = buf_h as i32;
        Self {
            buf_w: w,
            buf_h: h,
            inline: [ClipEntry::default(); INLINE_CLIP_DEPTH],
            len: 0,
            overflow: Vec::new(),
            bounds: [0, 0, w, h],
            rounded_count: 0,
        }
    }

    #[inline]
    fn inline_slice(&self) -> &[ClipEntry] {
        &self.inline[..self.len.min(INLINE_CLIP_DEPTH)]
    }

    #[inline]
    fn last_entry(&self) -> Option<&ClipEntry> {
        if self.len == 0 {
            None
        } else if self.len <= INLINE_CLIP_DEPTH {
            Some(&self.inline[self.len - 1])
        } else {
            self.overflow.last()
        }
    }

    pub(crate) fn push(&mut self, rect: LayoutRect, radius: f32) {
        let x0 = (rect.x.floor() as i32)
            .max(self.bounds[0])
            .clamp(0, self.buf_w);
        let y0 = (rect.y.floor() as i32)
            .max(self.bounds[1])
            .clamp(0, self.buf_h);
        let x1 = ((rect.x + rect.width).ceil() as i32)
            .min(self.bounds[2])
            .clamp(0, self.buf_w);
        let y1 = ((rect.y + rect.height).ceil() as i32)
            .min(self.bounds[3])
            .clamp(0, self.buf_h);
        let hx = (rect.width * 0.5).max(0.0);
        let hy = (rect.height * 0.5).max(0.0);
        let r = radius.clamp(0.0, hx.min(hy));
        if r > 0.01 {
            self.rounded_count += 1;
        }
        let next_bounds = if x0 < x1 && y0 < y1 {
            [x0, y0, x1, y1]
        } else {
            [0, 0, 0, 0]
        };
        let entry = ClipEntry {
            cx: rect.x + hx,
            cy: rect.y + hy,
            hx,
            hy,
            radius: r,
            inner_hx: hx - r,
            inner_hy: hy - r,
            bounds: next_bounds,
        };
        if self.len < INLINE_CLIP_DEPTH {
            self.inline[self.len] = entry;
        } else {
            self.overflow.push(entry);
        }
        self.len += 1;
        self.bounds = next_bounds;
    }

    pub(crate) fn pop(&mut self) {
        if self.len == 0 {
            return;
        }
        self.len -= 1;
        let popped = if self.len < INLINE_CLIP_DEPTH {
            Some(self.inline[self.len])
        } else {
            self.overflow.pop()
        };
        if let Some(popped) = popped {
            if popped.radius > 0.01 {
                self.rounded_count = self.rounded_count.saturating_sub(1);
            }
            self.bounds = self
                .last_entry()
                .map_or([0, 0, self.buf_w, self.buf_h], |e| e.bounds);
        }
    }

    #[inline]
    pub(crate) fn bounds(&self) -> [i32; 4] {
        self.bounds
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.bounds[0] >= self.bounds[2] || self.bounds[1] >= self.bounds[3]
    }

    #[inline]
    pub(crate) fn has_rounded(&self) -> bool {
        self.rounded_count > 0
    }

    /// Evaluates exact antialiased rounded-clip coverage in `0.0..=1.0` at `(fx, fy)`.
    ///
    /// Pixels strictly inside the inner corner inset (or outside the outer `+0.5px` envelope)
    /// bypass `sqrt` completely.
    #[inline]
    pub(crate) fn rounded_coverage(&self, fx: f32, fy: f32) -> f32 {
        if self.rounded_count == 0 {
            return 1.0;
        }
        let mut cov = 1.0f32;
        for entry in self.inline_slice().iter().chain(self.overflow.iter()) {
            if entry.radius <= 0.01 {
                continue;
            }
            let ax = (fx - entry.cx).abs();
            let ay = (fy - entry.cy).abs();
            // Outside the +0.5px AA envelope: coverage is identically 0.0 (no sqrt).
            if ax >= entry.hx + 0.5 || ay >= entry.hy + 0.5 {
                return 0.0;
            }
            let qx = ax - entry.inner_hx;
            let qy = ay - entry.inner_hy;
            // Strictly inside the inner corner inset or straight interior band: coverage == 1.0 (no sqrt).
            if (qx <= 0.0 || qy <= 0.0) && ax <= entry.hx - 0.5 && ay <= entry.hy - 0.5 {
                continue;
            }
            let sdf = if qx > 0.0 && qy > 0.0 {
                let r_in = (entry.radius - 0.5).max(0.0);
                let dist_sq = qx * qx + qy * qy;
                if entry.radius >= 0.5 && dist_sq <= r_in * r_in {
                    continue;
                }
                let r_out = entry.radius + 0.5;
                if dist_sq >= r_out * r_out {
                    return 0.0;
                }
                dist_sq.sqrt() - entry.radius
            } else {
                qx.max(qy) - entry.radius
            };
            let c = (0.5 - sdf).clamp(0.0, 1.0);
            if c <= 0.0 {
                return 0.0;
            }
            cov = cov.min(c);
        }
        cov
    }

    /// Returns a guaranteed-coverage-`1.0` horizontal span `[span_l, span_r)` inside `[min_x, max_x)`
    /// for scanline `py` across all active rounded clips, enabling fast `blend_span` fills with
    /// zero per-pixel `sqrt` inside the interior of rounded containers.
    #[inline]
    pub(crate) fn interior_span_for_row(&self, py: i32, min_x: i32, max_x: i32) -> (i32, i32) {
        if min_x >= max_x {
            return (max_x, max_x);
        }
        if self.rounded_count == 0 {
            return (min_x, max_x);
        }
        let fy = py as f32 + 0.5;
        let mut l = min_x;
        let mut r = max_x;
        for entry in self.inline_slice().iter().chain(self.overflow.iter()) {
            if entry.radius <= 0.01 {
                continue;
            }
            let ay = (fy - entry.cy).abs();
            if ay > entry.hy - 0.5 {
                return (max_x, max_x);
            }
            let raw_half_x = if ay <= entry.inner_hy {
                entry.hx - 0.5
            } else {
                entry.inner_hx.min(entry.hx - 0.5)
            };
            // Subtract a tiny epsilon to protect against float boundary rounding at non-integer rects.
            let safe_half_x = raw_half_x - 1e-4;
            if safe_half_x <= 0.0 {
                return (max_x, max_x);
            }
            let entry_l = (entry.cx - safe_half_x - 0.5).ceil() as i32;
            let entry_r = (entry.cx + safe_half_x - 0.5).floor() as i32 + 1;
            l = l.max(entry_l);
            r = r.min(entry_r);
            if l >= r {
                return (max_x, max_x);
            }
        }
        (l, r)
    }
}

#[cfg(test)]
mod border_ring_tests {
    use super::*;

    fn ring(x: f32, y: f32, w: f32, h: f32, radius: f32, width: f32) -> BorderRing {
        BorderRing::new(LayoutRect { x, y, width: w, height: h }, radius, width)
    }

    /// Coverage of pixel `(px, py)` sampled at its center.
    fn px(r: &BorderRing, px: u32, py: u32) -> f32 {
        r.coverage(px as f32 + 0.5, py as f32 + 0.5)
    }

    #[test]
    fn square_6px_border_keeps_square_corners_and_an_empty_padding_box() {
        let r = ring(0.0, 0.0, 40.0, 40.0, 0.0, 6.0);
        assert_eq!(px(&r, 0, 0), 1.0, "outer corner pixel is fully covered");
        assert_eq!(px(&r, 5, 5), 1.0, "inner corner pixel stays square (miter), fully covered");
        assert_eq!(px(&r, 5, 20), 1.0, "last border column");
        assert_eq!(px(&r, 6, 6), 0.0, "first padding-box pixel");
        assert_eq!(px(&r, 6, 20), 0.0);
        assert_eq!(px(&r, 20, 20), 0.0, "padding box center");
        assert_eq!(px(&r, 39, 39), 1.0, "opposite corner");
        assert_eq!(r.coverage(40.5, 20.0), 0.0, "outside the border box");
    }

    #[test]
    fn rounded_border_has_an_inner_arc_of_radius_minus_width() {
        // 40x40, radius 16, width 4: inner radius 12; both arcs centered at (16, 16).
        let r = ring(0.0, 0.0, 40.0, 40.0, 16.0, 4.0);
        // (5.5, 5.5) is 14.8px from the arc center: outside the inner arc (12), inside the outer
        // (16). A square inner corner would put it in the padding box.
        assert_eq!(px(&r, 5, 5), 1.0, "inside the ring between the two arcs");
        // (8.5, 8.5) is 10.6px from the arc center: inside the padding box's rounded corner.
        assert_eq!(px(&r, 8, 8), 0.0, "inner-arc pixel inside the padding box");
        assert_eq!(px(&r, 0, 0), 0.0, "outside the outer arc");
        assert_eq!(px(&r, 1, 20), 1.0, "straight edge inside the 4px border");
        assert_eq!(px(&r, 4, 20), 0.0, "straight edge just inside the padding box");
    }

    #[test]
    fn sub_pixel_width_covers_its_fraction_of_the_edge_pixel() {
        let r = ring(0.0, 0.0, 20.0, 20.0, 0.0, 0.5);
        assert!((px(&r, 0, 10) - 0.5).abs() < 1e-6, "{}", px(&r, 0, 10));
        assert!((px(&r, 19, 10) - 0.5).abs() < 1e-6, "{}", px(&r, 19, 10));
        assert_eq!(px(&r, 1, 10), 0.0);
        // Row coverage sums to both edges' width.
        let row: f32 = (0..20).map(|x| px(&r, x, 10)).sum();
        assert!((row - 1.0).abs() < 1e-5, "{row}");
    }

    #[test]
    fn width_of_at_least_half_the_box_fills_the_whole_border_box() {
        for width in [5.0, 8.0, 1e6] {
            let square = ring(0.0, 0.0, 10.0, 10.0, 0.0, width);
            for (x, y) in [(0, 0), (5, 5), (9, 9), (0, 9), (4, 6)] {
                assert_eq!(px(&square, x, y), 1.0, "width {width} at ({x}, {y})");
            }
            let circle = ring(0.0, 0.0, 10.0, 10.0, 5.0, width);
            assert_eq!(px(&circle, 5, 5), 1.0, "width {width}: filled center");
            assert_eq!(px(&circle, 0, 0), 0.0, "width {width}: outside the circle");
        }
        // Non-square box: width over half the short side fills it too.
        let bar = ring(0.0, 0.0, 30.0, 6.0, 0.0, 4.0);
        assert!((0..30).all(|x| (0..6).all(|y| px(&bar, x, y) == 1.0)));
    }
}
