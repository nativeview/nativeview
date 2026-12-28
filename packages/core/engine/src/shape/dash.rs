//! Pure zero-allocation dash pattern resolution (with endcap compensation and even perimeter
//! distribution) and exact rounded-rect / [`BoxShapeView`] perimeter measurement.

use nativeview_abi::finite_non_neg_f32;
use nativeview_tables::shape::BoxShapeView;
use nativeview_tables::tables::{BorderStyle, CornerCurve, DashAlign, DashPattern, StrokeCap};

use crate::shape::geometry::emit_box_shape_view;
use crate::shape::squircle::{ContinuousCornerParams, PathVerb};

/// Path-level dash intervals and endcap ready for Skia, CoreGraphics, Android, Cairo, Qt, Win2D,
/// SVG, and HTML Canvas stroke APIs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedDash {
    /// Path-level "on" interval passed to the rasterizer (`>= 0.0`, finite).
    pub on: f32,
    /// Path-level "off" interval passed to the rasterizer (`> 0.0`, finite).
    pub off: f32,
    /// Endcap style to apply on the stroke paint.
    pub cap: StrokeCap,
}

/// Resolves a border's [`BorderStyle`] and optional custom [`DashPattern`] into path-level
/// [`ResolvedDash`] intervals for a stroke of thickness `stroke_width` along a contour of length
/// `perimeter_px`.
///
/// ## Mathematical Invariants
///
/// - Returns `None` for non-dashed styles (`Solid`, `Double`, `None`), non-positive/non-finite
///   `stroke_width`, or patterns with zero visual gap (solid stroke).
/// - When `align == DashAlign::Even` and `perimeter_px > 0` is finite, scales `(v_on, v_off)`
///   proportionally to `n = round(perimeter_px / (v_on + v_off)).max(1)` periods so dashes meet
///   seamlessly around a closed contour.
/// - When `cap != StrokeCap::Butt`, compensates for the `+stroke_width` ink extension added by
///   round/square caps (`path_on = (v_on - stroke_width).max(0.0)`,
///   `path_off = (v_on + v_off) - path_on`), preserving the exact period invariant
///   `path_on + path_off == v_on + v_off` so visual gaps never collapse and closed-perimeter
///   alignment never drifts.
#[inline]
pub fn resolve_dash_pattern(
    style: BorderStyle,
    stroke_width: f32,
    perimeter_px: f32,
    pattern: Option<DashPattern>,
) -> Option<ResolvedDash> {
    if !stroke_width.is_finite() || stroke_width <= 0.0 {
        return None;
    }
    if !matches!(style, BorderStyle::Dashed | BorderStyle::Dotted) {
        return None;
    }

    let (mut v_on, mut v_off, cap, align) = match pattern {
        Some(p) => (
            finite_non_neg_f32(p.on),
            finite_non_neg_f32(p.off),
            p.cap,
            p.align,
        ),
        None => match style {
            BorderStyle::Dashed => (
                (stroke_width * 3.0).max(3.0),
                (stroke_width * 2.0).max(2.0),
                StrokeCap::Butt,
                DashAlign::Raw,
            ),
            BorderStyle::Dotted => {
                let step = (stroke_width * 2.0).max(2.0);
                (stroke_width, (step - stroke_width).max(stroke_width), StrokeCap::Round, DashAlign::Raw)
            }
            _ => return None,
        },
    };

    if v_off <= 0.0 {
        return None;
    }
    let raw_period = v_on + v_off;
    if !raw_period.is_finite() || raw_period <= 0.0 {
        return None;
    }

    if align == DashAlign::Even && perimeter_px.is_finite() && perimeter_px > 0.0 {
        let count = (perimeter_px / raw_period).round().max(1.0);
        if count.is_finite() && count > 0.0 {
            let target_period = perimeter_px / count;
            if target_period.is_finite() && target_period > 0.0 {
                let scale = target_period / raw_period;
                v_on *= scale;
                v_off *= scale;
            }
        }
    }

    let period = v_on + v_off;
    if !period.is_finite() || period <= 0.0 {
        return None;
    }

    let (on, off) = if cap == StrokeCap::Butt {
        (v_on, v_off)
    } else {
        let path_on = (v_on - stroke_width).max(0.0);
        let path_off = (period - path_on).max(0.0);
        (path_on, path_off)
    };
    if !on.is_finite() || !off.is_finite() || off <= 0.0 {
        return None;
    }
    Some(ResolvedDash { on, off, cap })
}

/// Computes the exact perimeter in logical pixels of a rounded rectangle `(w × h)` with uniform
/// corner radius `r` and corner curvature `curve` (`Circular` or `Continuous` G2 squircle).
///
/// Returns `0.0` for non-finite or non-positive `(w, h)`. Zero heap allocations.
#[inline]
pub fn rrect_perimeter(w: f32, h: f32, r: f32, curve: CornerCurve) -> f32 {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let r = if r.is_finite() && r > 0.0 {
        r.min(0.5 * w).min(0.5 * h)
    } else {
        0.0
    };
    if r <= 0.0 {
        return 2.0 * (w + h);
    }
    match curve {
        CornerCurve::Circular => {
            2.0 * (w + h) - (8.0 - 2.0 * core::f32::consts::PI) * r
        }
        CornerCurve::Continuous => {
            let Some(c) = ContinuousCornerParams::compute(w, h, r) else {
                return 2.0 * (w + h);
            };
            if c.is_circular {
                return 2.0 * (w + h) - (8.0 - 2.0 * core::f32::consts::PI) * r;
            }
            let straight = 2.0 * (w - 2.0 * c.p).max(0.0) + 2.0 * (h - 2.0 * c.p).max(0.0);
            // Measure one symmetric quadrant corner (entry clothoid + core arc + exit clothoid) × 4.
            let seg1 = cubic_arc_length((c.p, 0.0), (c.c1a_x, 0.0), (c.c1b_x, 0.0), c.p1);
            let seg2 = cubic_arc_length(c.p1, c.c2a, c.c2b, c.p2);
            // Exit clothoid is the exact mirror of entry clothoid (`seg3 == seg1`).
            straight + 4.0 * (2.0 * seg1 + seg2)
        }
    }
}

/// Computes the perimeter in logical pixels of any [`BoxShapeView`] anchored in `(0..w, 0..h)`
/// with **zero heap allocations**.
///
/// Returns `0.0` for non-finite or non-positive `(w, h)`, and `2 * (w + h)` for `BoxShapeView::None`.
#[inline]
pub fn box_shape_perimeter(view: BoxShapeView<'_>, w: f32, h: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    match view {
        BoxShapeView::None => 2.0 * (w + h),
        BoxShapeView::Capsule => rrect_perimeter(w, h, 0.5 * w.min(h), CornerCurve::Circular),
        _ => {
            let mut acc = PathLength::new();
            emit_box_shape_view(view, 0.0, 0.0, w, h, 0.0, |v| acc.feed(v));
            acc.total
        }
    }
}

/// 5-point Gauss-Legendre quadrature on `[0, 1]` for cubic Bézier arc length (`< 1e-6` relative
/// error on smooth quarter-arcs, zero allocations).
#[inline]
fn cubic_arc_length(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> f32 {
    const NODES: [f32; 5] = [
        0.046_910_08,
        0.230_765_34,
        0.5,
        0.769_234_66,
        0.953_089_9,
    ];
    const WEIGHTS: [f32; 5] = [
        0.118_463_44,
        0.239_314_34,
        0.284_444_44,
        0.239_314_34,
        0.118_463_44,
    ];
    let ax = p1.0 - p0.0;
    let ay = p1.1 - p0.1;
    let bx = p2.0 - p1.0;
    let by = p2.1 - p1.1;
    let cx = p3.0 - p2.0;
    let cy = p3.1 - p2.1;
    let mut sum = 0.0f32;
    for i in 0..5 {
        let t = NODES[i];
        let mt = 1.0 - t;
        let dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx;
        let dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy;
        sum += WEIGHTS[i] * dx.hypot(dy);
    }
    sum
}

struct PathLength {
    start: (f32, f32),
    cur: (f32, f32),
    has_subpath: bool,
    total: f32,
}

impl PathLength {
    #[inline]
    const fn new() -> Self {
        Self {
            start: (0.0, 0.0),
            cur: (0.0, 0.0),
            has_subpath: false,
            total: 0.0,
        }
    }

    #[inline]
    fn feed(&mut self, verb: PathVerb) {
        match verb {
            PathVerb::MoveTo(x, y) => {
                self.start = (x, y);
                self.cur = (x, y);
                self.has_subpath = true;
            }
            PathVerb::LineTo(x, y) => {
                self.total += (x - self.cur.0).hypot(y - self.cur.1);
                self.cur = (x, y);
            }
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                self.total += cubic_arc_length(self.cur, (c1x, c1y), (c2x, c2y), (x, y));
                self.cur = (x, y);
            }
            PathVerb::Close => {
                if self.has_subpath {
                    self.total += (self.start.0 - self.cur.0).hypot(self.start.1 - self.cur.1);
                    self.cur = self.start;
                    self.has_subpath = false;
                }
            }
        }
    }
}
