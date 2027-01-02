//! Incremental O(1) zero-lag stroke smoother and variable-width outline generator
//! ([`StrokeOutline`]).
//!
//! Interior spine points are smoothed with a streamline filter while the active tip always sits at
//! the exact latest raw sample (`0.0 px` tip lag). Extending a stroke only updates the tail 1–3
//! spine vertices and allocates zero heap bytes once buffer capacity is reserved.

use core::f64::consts::{PI, TAU};

use nativeview_abi::svg_path::{push_unit_arc_sweep, SvgPathCmd};
use nativeview_abi::ColorRgba;
use nativeview_physics::pressure_to_stroke_width;

use crate::types::{finite_or, ExtendDelta, InkPoint, InkRect, StrokeStyle};

/// One smoothed centerline sample along a [`StrokeOutline`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinePoint {
    /// Centerline X coordinate.
    pub x: f32,
    /// Centerline Y coordinate.
    pub y: f32,
    /// Half stroke width (`width * 0.5`) at this spine point.
    pub radius: f32,
    /// Unit forward tangent X component.
    pub tx: f32,
    /// Unit forward tangent Y component.
    pub ty: f32,
}

/// Incremental, zero-allocation-in-steady-state variable-width outline for one ink stroke.
#[derive(Debug, Clone)]
pub struct StrokeOutline {
    style: StrokeStyle,
    raw_count: usize,
    last_raw: Option<InkPoint>,
    ema_x: f32,
    ema_y: f32,
    smoothed_speed: f32,
    smoothed_radius: f32,
    spine: Vec<SpinePoint>,
    left: Vec<(f32, f32)>,
    right: Vec<(f32, f32)>,
    bounds: Option<InkRect>,
}

impl StrokeOutline {
    /// Creates an empty [`StrokeOutline`] with `style`.
    #[inline]
    #[must_use]
    pub fn new(style: StrokeStyle) -> Self {
        Self::with_capacity(style, 0)
    }

    /// Creates an empty [`StrokeOutline`] with pre-allocated capacity for `point_capacity` spine
    /// samples so extending up to `point_capacity` points performs zero heap allocations.
    #[inline]
    #[must_use]
    pub fn with_capacity(style: StrokeStyle, point_capacity: usize) -> Self {
        let style = style.sanitized();
        let nom_r = style.nominal_width() * 0.5;
        Self {
            style,
            raw_count: 0,
            last_raw: None,
            ema_x: 0.0,
            ema_y: 0.0,
            smoothed_speed: 0.0,
            smoothed_radius: nom_r,
            spine: Vec::with_capacity(point_capacity),
            left: Vec::with_capacity(point_capacity),
            right: Vec::with_capacity(point_capacity),
            bounds: None,
        }
    }

    /// Reserves capacity for at least `additional` more spine samples.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.spine.reserve(additional);
        self.left.reserve(additional);
        self.right.reserve(additional);
    }

    /// Clears the outline for reuse with `style` while keeping all heap capacities intact.
    #[inline]
    pub fn reset(&mut self, style: StrokeStyle) {
        self.style = style.sanitized();
        self.raw_count = 0;
        self.last_raw = None;
        self.ema_x = 0.0;
        self.ema_y = 0.0;
        self.smoothed_speed = 0.0;
        self.smoothed_radius = self.style.nominal_width() * 0.5;
        self.spine.clear();
        self.left.clear();
        self.right.clear();
        self.bounds = None;
    }

    /// Sanitized [`StrokeStyle`] governing this outline.
    #[inline]
    #[must_use]
    pub const fn style(&self) -> StrokeStyle {
        self.style
    }

    /// Number of spine vertices currently in the outline.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.spine.len()
    }

    /// Returns `true` when no samples have been accepted yet.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spine.is_empty()
    }

    /// Returns `true` when the outline represents a single-point tap dot.
    #[inline]
    #[must_use]
    pub fn is_dot(&self) -> bool {
        self.spine.len() == 1
    }

    /// Centerline spine points (the last point is always at the exact raw tip position).
    #[inline]
    #[must_use]
    pub fn spine(&self) -> &[SpinePoint] {
        &self.spine
    }

    /// Left boundary vertices in forward draw order (1:1 with [`Self::spine`]).
    #[inline]
    #[must_use]
    pub fn left_edge(&self) -> &[(f32, f32)] {
        &self.left
    }

    /// Right boundary vertices in forward draw order (1:1 with [`Self::spine`]).
    #[inline]
    #[must_use]
    pub fn right_edge(&self) -> &[(f32, f32)] {
        &self.right
    }

    /// Tight bounding rectangle enclosing the outline including stroke widths, or `None` if empty.
    #[inline]
    #[must_use]
    pub const fn bounds(&self) -> Option<InkRect> {
        self.bounds
    }

    /// Computes target half-width from pressure (if present) or smoothed velocity.
    #[inline]
    fn target_radius(&mut self, pressure: Option<f32>, dist: f32, dt_us: u64, is_first: bool) -> f32 {
        let s = self.style;
        let width = if let Some(p) = pressure.filter(|p| p.is_finite()) {
            pressure_to_stroke_width(p.clamp(0.0, 1.0), s.min_width, s.max_width, s.pressure_gamma)
        } else if is_first {
            s.nominal_width()
        } else {
            let dt_s = (dt_us as f64) * 1e-6;
            if dt_s >= 1e-4 && dist > 0.0 {
                let inst_speed = ((f64::from(dist) / dt_s) as f32).clamp(0.0, 100_000.0);
                self.smoothed_speed = if self.raw_count <= 1 {
                    inst_speed
                } else {
                    self.smoothed_speed * 0.72 + inst_speed * 0.28
                };
            }
            let u = (self.smoothed_speed / s.velocity_max_px_per_s).clamp(0.0, 1.0);
            let mid = (s.min_width + s.max_width) * 0.5;
            let slow_w = mid + (s.max_width - mid) * s.velocity_sensitivity;
            let fast_w = mid - (mid - s.min_width) * s.velocity_sensitivity;
            slow_w + (fast_w - slow_w) * u
        };
        let target_r = (width * 0.5).clamp(s.min_width * 0.5, s.max_width * 0.5);
        if is_first {
            self.smoothed_radius = target_r;
        } else {
            self.smoothed_radius =
                (self.smoothed_radius * 0.35 + target_r * 0.65).clamp(s.min_width * 0.5, s.max_width * 0.5);
        }
        self.smoothed_radius
    }

    #[inline]
    fn expand_bounds(&mut self, x: f32, y: f32, r: f32) {
        let circle = InkRect::from_min_max(x - r, y - r, x + r, y + r);
        self.bounds = Some(match self.bounds {
            Some(cur) => cur.union(circle),
            None => circle,
        });
    }

    /// Recomputes unit tangent and left/right edge vertices for spine index `idx` in O(1).
    #[inline]
    fn refresh_vertex(&mut self, idx: usize) {
        let n = self.spine.len();
        if idx >= n {
            return;
        }
        let cur = self.spine[idx];
        let (tx, ty) = if n == 1 {
            (1.0, 0.0)
        } else if idx == 0 {
            unit_dir(cur.x, cur.y, self.spine[1].x, self.spine[1].y, (1.0, 0.0))
        } else if idx + 1 == n {
            let prev = self.spine[idx - 1];
            unit_dir(prev.x, prev.y, cur.x, cur.y, (prev.tx, prev.ty))
        } else {
            let prev = self.spine[idx - 1];
            let next = self.spine[idx + 1];
            let (in_x, in_y) = unit_dir(prev.x, prev.y, cur.x, cur.y, (prev.tx, prev.ty));
            let (out_x, out_y) = unit_dir(cur.x, cur.y, next.x, next.y, (in_x, in_y));
            let sx = in_x + out_x;
            let sy = in_y + out_y;
            let len = sx.hypot(sy);
            // Guard exact 180° hairpin reversals where `t_in + t_out == 0` so normals never NaN.
            if len > 1e-4 {
                (sx / len, sy / len)
            } else {
                (out_x, out_y)
            }
        };
        self.spine[idx].tx = tx;
        self.spine[idx].ty = ty;
        let nx = -ty;
        let ny = tx;
        self.left[idx] = (cur.x + nx * cur.radius, cur.y + ny * cur.radius);
        self.right[idx] = (cur.x - nx * cur.radius, cur.y - ny * cur.radius);
    }

    /// Appends one raw sample incrementally in O(1) time (0 allocations once capacity is warm).
    ///
    /// Rejects non-finite coordinates and strictly out-of-order timestamps (`time_us < last_time_us`).
    /// Coalesces sub-`min_distance` points without emitting degenerate zero-length segments.
    pub fn push_point(&mut self, raw: InkPoint) -> ExtendDelta {
        let Some(pt) = InkPoint::try_new(raw.x, raw.y, raw.time_us, raw.pressure) else {
            return ExtendDelta { first_changed: self.spine.len(), new_len: self.spine.len(), accepted_samples: 0 };
        };

        let Some(prev_raw) = self.last_raw else {
            // First point of the stroke (starts as a circular dot).
            let r = self.target_radius(pt.pressure, 0.0, 0, true);
            self.raw_count = 1;
            self.last_raw = Some(pt);
            self.ema_x = pt.x;
            self.ema_y = pt.y;
            self.spine.push(SpinePoint { x: pt.x, y: pt.y, radius: r, tx: 1.0, ty: 0.0 });
            self.left.push((pt.x, pt.y + r));
            self.right.push((pt.x, pt.y - r));
            self.expand_bounds(pt.x, pt.y, r);
            return ExtendDelta { first_changed: 0, new_len: 1, accepted_samples: 1 };
        };

        // Strictly out-of-order timestamps are dropped so strokes and replay stay monotonic.
        if pt.time_us < prev_raw.time_us {
            return ExtendDelta { first_changed: self.spine.len(), new_len: self.spine.len(), accepted_samples: 0 };
        }

        let dx = pt.x - prev_raw.x;
        let dy = pt.y - prev_raw.y;
        let dist = dx.hypot(dy);
        let dt_us = pt.time_us - prev_raw.time_us;

        if dist < self.style.min_distance {
            // Stationary press on a tap dot can widen the dot if pressure increases.
            // Rejected samples (`accepted_samples == 0`) must leave all outline state — including
            // `last_raw.time_us` — untouched so the live outline matches committed replay exactly.
            if self.spine.len() == 1
                && let Some(p) = pt.pressure
            {
                let r = (pressure_to_stroke_width(
                    p,
                    self.style.min_width,
                    self.style.max_width,
                    self.style.pressure_gamma,
                ) * 0.5)
                    .max(self.spine[0].radius);
                if (r - self.spine[0].radius).abs() > 1e-4 {
                    self.last_raw = Some(InkPoint { time_us: pt.time_us, ..prev_raw });
                    self.spine[0].radius = r;
                    self.smoothed_radius = r;
                    self.refresh_vertex(0);
                    self.expand_bounds(self.spine[0].x, self.spine[0].y, r);
                    return ExtendDelta { first_changed: 0, new_len: 1, accepted_samples: 1 };
                }
            }
            return ExtendDelta { first_changed: self.spine.len(), new_len: self.spine.len(), accepted_samples: 0 };
        }

        let prev_idx = self.spine.len() - 1;
        // Settle previous tip into its smoothed interior position (index 0 stays pinned to start).
        if prev_idx > 0 {
            // Fast movement reduces smoothing slightly so sharp rapid strokes keep crisp corners.
            let alpha = (1.0 - self.style.smoothing).clamp(0.05, 1.0);
            self.ema_x += alpha * (prev_raw.x - self.ema_x);
            self.ema_y += alpha * (prev_raw.y - self.ema_y);
            self.spine[prev_idx].x = self.ema_x;
            self.spine[prev_idx].y = self.ema_y;
            let pr = self.spine[prev_idx].radius;
            self.expand_bounds(self.ema_x, self.ema_y, pr);
        }

        let r = self.target_radius(pt.pressure, dist, dt_us, false);
        self.raw_count += 1;
        self.last_raw = Some(pt);

        // Append the new live tip at the EXACT raw coordinate (zero spatial lag at the tip).
        self.spine.push(SpinePoint { x: pt.x, y: pt.y, radius: r, tx: 1.0, ty: 0.0 });
        self.left.push((pt.x, pt.y + r));
        self.right.push((pt.x, pt.y - r));
        self.expand_bounds(pt.x, pt.y, r);

        // Refresh only the affected tail vertices (at most 3 points -> strict O(1)).
        let first_changed = prev_idx.saturating_sub(1);
        for idx in first_changed..self.spine.len() {
            self.refresh_vertex(idx);
        }
        ExtendDelta { first_changed, new_len: self.spine.len(), accepted_samples: 1 }
    }

    /// Streams the closed filled outline path commands ([`SvgPathCmd`]) with zero allocations.
    ///
    /// - Single-point tap: exact 4-cubic-Bézier circular dot.
    /// - Multi-point stroke: smooth midpoint quadratic left edge, round cubic end cap at the tip,
    ///   smooth midpoint quadratic right edge back to start, round cubic start cap, and `Close`.
    pub fn emit_path_commands(&self, mut emit: impl FnMut(SvgPathCmd)) {
        let n = self.spine.len();
        if n == 0 {
            return;
        }
        if n == 1 {
            let s = self.spine[0];
            let r = finite_or(s.radius, 0.5).max(0.25);
            let start = (s.x + r, s.y);
            emit(SvgPathCmd::MoveTo(start.0, start.1));
            push_unit_arc_sweep(
                0.0,
                TAU,
                |ux, uy| (s.x + r * ux as f32, s.y + r * uy as f32),
                Some(start),
                &mut emit,
            );
            emit(SvgPathCmd::Close);
            return;
        }

        // 1. Forward left boundary from start to tip.
        let l0 = self.left[0];
        emit(SvgPathCmd::MoveTo(l0.0, l0.1));
        if n == 2 {
            let l1 = self.left[1];
            emit(SvgPathCmd::LineTo(l1.0, l1.1));
        } else {
            let first_mid = midpoint(self.left[0], self.left[1]);
            emit(SvgPathCmd::LineTo(first_mid.0, first_mid.1));
            for i in 1..(n - 1) {
                let ctrl = self.left[i];
                let mid = midpoint(ctrl, self.left[i + 1]);
                emit(SvgPathCmd::QuadTo(ctrl.0, ctrl.1, mid.0, mid.1));
            }
            let last_l = self.left[n - 1];
            emit(SvgPathCmd::LineTo(last_l.0, last_l.1));
        }

        // 2. Round semicircular end cap around the live tip (left[n-1] -> right[n-1] over +tangent).
        let tip = self.spine[n - 1];
        let last_l = self.left[n - 1];
        let last_r = self.right[n - 1];
        emit_round_cap(tip.x, tip.y, tip.radius, last_l, last_r, &mut emit);

        // 3. Reverse right boundary from tip back to start.
        if n == 2 {
            let r0 = self.right[0];
            emit(SvgPathCmd::LineTo(r0.0, r0.1));
        } else {
            let first_rev_mid = midpoint(self.right[n - 1], self.right[n - 2]);
            emit(SvgPathCmd::LineTo(first_rev_mid.0, first_rev_mid.1));
            for i in (1..(n - 1)).rev() {
                let ctrl = self.right[i];
                let mid = midpoint(ctrl, self.right[i - 1]);
                emit(SvgPathCmd::QuadTo(ctrl.0, ctrl.1, mid.0, mid.1));
            }
            let r0 = self.right[0];
            emit(SvgPathCmd::LineTo(r0.0, r0.1));
        }

        // 4. Round semicircular start cap around the origin (right[0] -> left[0] over -tangent).
        let head = self.spine[0];
        emit_round_cap(head.x, head.y, head.radius, self.right[0], l0, &mut emit);
        emit(SvgPathCmd::Close);
    }

    /// Writes this outline's closed [`SvgPathCmd`] sequence into a caller-reused `Vec`.
    pub fn write_path_commands(&self, out: &mut Vec<SvgPathCmd>) {
        out.clear();
        self.emit_path_commands(|cmd| out.push(cmd));
    }

    /// Materializes this outline's closed [`SvgPathCmd`] sequence (directly usable in
    /// `nativeview_svg::VectorShape::filled`).
    #[must_use]
    pub fn to_path_commands(&self) -> Vec<SvgPathCmd> {
        let mut out = Vec::with_capacity(self.spine.len().saturating_mul(2).saturating_add(10));
        self.write_path_commands(&mut out);
        out
    }

    /// Paints this stroke directly onto any [`nativeview_canvas::CanvasPainter`] with zero heap
    /// allocations (dot via `fill_circle`, variable-width round-capped segments via `stroke_line`).
    #[cfg(feature = "canvas")]
    pub fn paint_canvas<P: nativeview_canvas::CanvasPainter + ?Sized>(
        &self,
        painter: &mut P,
        color: ColorRgba,
    ) {
        let n = self.spine.len();
        if n == 0 {
            return;
        }
        if n == 1 {
            let s = self.spine[0];
            painter.fill_circle(s.x, s.y, s.radius.max(0.25), color);
            return;
        }
        for pair in self.spine.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let width = (a.radius + b.radius).max(0.25);
            painter.stroke_line(a.x, a.y, b.x, b.y, width, color);
        }
    }
}

#[inline]
fn midpoint(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
}

#[inline]
fn unit_dir(x0: f32, y0: f32, x1: f32, y1: f32, fallback: (f32, f32)) -> (f32, f32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = dx.hypot(dy);
    if len > 1e-5 && len.is_finite() {
        (dx / len, dy / len)
    } else {
        fallback
    }
}

#[inline]
fn emit_round_cap(
    cx: f32,
    cy: f32,
    r: f32,
    from: (f32, f32),
    to: (f32, f32),
    emit: &mut impl FnMut(SvgPathCmd),
) {
    let r = finite_or(r, 0.5).max(0.05);
    let theta = f64::from(from.1 - cy).atan2(f64::from(from.0 - cx));
    if !theta.is_finite() {
        emit(SvgPathCmd::LineTo(to.0, to.1));
        return;
    }
    push_unit_arc_sweep(
        theta,
        -PI,
        |ux, uy| (cx + r * ux as f32, cy + r * uy as f32),
        Some(to),
        emit,
    );
}
