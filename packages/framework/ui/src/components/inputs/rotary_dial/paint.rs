//! Vector arc track, active fill sweep, radial detent ticks, and needle geometry builder for
//! [`super::RotaryDial`] using `nv.svg` (`SvgPicture`).

use core::f32::consts::{FRAC_PI_2, TAU};

use nativeview_abi::ColorRgba;
use nativeview_svg::{Paint, StrokeCap, SvgPicture, VectorPathCmd, VectorShape};

/// Visual colors and geometry parameters for painting a [`super::RotaryDial`] SVG ring.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DialPaintSpec {
    pub size: f32,
    pub track_radius: f32,
    pub track_width: f32,
    pub unbounded: bool,
    pub start_angle_rad: f32,
    pub sweep_angle_rad: f32,
    pub angle_rad: f32,
    pub velocity_rad_s: f32,
    pub overscroll_rad: f32,
    pub detent_count: Option<u32>,
    pub show_ticks: bool,
    pub show_needle: bool,
    pub track_color: ColorRgba,
    pub fill_color: ColorRgba,
    pub overscroll_color: ColorRgba,
    pub tick_color: ColorRgba,
    pub active_tick_color: ColorRgba,
    pub needle_color: ColorRgba,
}

/// Appends an exact cubic Bézier circular arc from `a0` to `a1` (radians, clockwise in screen
/// coordinates) around `(cx, cy)` with radius `r`.
pub(crate) fn append_arc_cmds(
    out: &mut Vec<VectorPathCmd>,
    cx: f32,
    cy: f32,
    r: f32,
    a0: f32,
    a1: f32,
) {
    let total = a1 - a0;
    if !total.is_finite() || total.abs() < 1e-4 || r <= 0.0 {
        return;
    }
    let segments = ((total.abs() / FRAC_PI_2).ceil() as usize).clamp(1, 8);
    let dt = total / (segments as f32);
    let k = (4.0 / 3.0) * (dt * 0.25).tan();

    for i in 0..segments {
        let t0 = a0 + (i as f32) * dt;
        let t1 = t0 + dt;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let p0x = cx + r * c0;
        let p0y = cy + r * s0;
        let p3x = cx + r * c1;
        let p3y = cy + r * s1;
        let c1x = p0x - k * r * s0;
        let c1y = p0y + k * r * c0;
        let c2x = p3x + k * r * s1;
        let c2y = p3y - k * r * c1;
        if i == 0 {
            out.push(VectorPathCmd::MoveTo(p0x, p0y));
        }
        out.push(VectorPathCmd::CubicTo(c1x, c1y, c2x, c2y, p3x, p3y));
    }
}

/// Builds the complete content-hashed [`SvgPicture`] for a rotary dial's track, ticks, active
/// progress arc, and optional center needle indicator.
pub(crate) fn build_dial_picture(spec: &DialPaintSpec) -> SvgPicture {
    let size = spec.size.max(32.0);
    let cx = size * 0.5;
    let cy = size * 0.5;
    let r = spec.track_radius.max(8.0);
    let tw = spec.track_width.max(2.0);
    let mut shapes = Vec::with_capacity(8);

    // 1. Background track arc (full circle for unbounded spinner, open arc for bounded dial).
    let mut track_cmds = Vec::with_capacity(8);
    if spec.unbounded {
        append_arc_cmds(&mut track_cmds, cx, cy, r, 0.0, TAU - 1e-3);
        track_cmds.push(VectorPathCmd::Close);
    } else {
        append_arc_cmds(
            &mut track_cmds,
            cx,
            cy,
            r,
            spec.start_angle_rad,
            spec.start_angle_rad + spec.sweep_angle_rad,
        );
    }
    if !track_cmds.is_empty() {
        shapes.push(
            VectorShape::stroked(track_cmds, Paint::Color(spec.track_color), tw)
                .with_stroke_cap(StrokeCap::Round),
        );
    }

    // 2. Radial detent tick marks (batched into inactive + active paths for minimal shape count).
    if spec.show_ticks {
        let count = spec
            .detent_count
            .filter(|&n| n > 0)
            .unwrap_or(if spec.unbounded { 24 } else { 12 })
            .min(60);
        let tick_outer = r - tw * 0.5 - 4.0;
        let tick_inner_minor = (tick_outer - 5.0).max(4.0);
        let tick_inner_major = (tick_outer - 8.5).max(4.0);
        let total_ticks = if spec.unbounded { count } else { count + 1 };
        let major_every = if count >= 12 && count.is_multiple_of(4) {
            count / 4
        } else if count >= 10 && count.is_multiple_of(5) {
            5
        } else {
            0
        };

        let mut inactive_cmds = Vec::with_capacity((total_ticks as usize) * 2);
        let mut active_cmds = Vec::with_capacity((total_ticks as usize) * 2);

        let wrapped_cur = nativeview_primitives::rotary_dial::wrap_angle_0_tau(spec.angle_rad);
        for i in 0..total_ticks {
            let theta = if spec.unbounded {
                (i as f32 / count as f32) * TAU
            } else {
                spec.start_angle_rad + (i as f32 / count as f32) * spec.sweep_angle_rad
            };
            let is_major = major_every > 0 && i.is_multiple_of(major_every);
            let r_in = if is_major {
                tick_inner_major
            } else {
                tick_inner_minor
            };
            let (s, c) = theta.sin_cos();
            let is_active = if spec.unbounded {
                let d = nativeview_primitives::rotary_dial::wrap_angle_delta(theta - wrapped_cur).abs();
                d <= (TAU / count as f32) * 0.55
            } else {
                theta <= spec.angle_rad + 1e-3
            };
            let dst = if is_active {
                &mut active_cmds
            } else {
                &mut inactive_cmds
            };
            dst.push(VectorPathCmd::MoveTo(cx + r_in * c, cy + r_in * s));
            dst.push(VectorPathCmd::LineTo(cx + tick_outer * c, cy + tick_outer * s));
        }

        if !inactive_cmds.is_empty() {
            shapes.push(
                VectorShape::stroked(inactive_cmds, Paint::Color(spec.tick_color), 1.5)
                    .with_stroke_cap(StrokeCap::Round),
            );
        }
        if !active_cmds.is_empty() {
            shapes.push(
                VectorShape::stroked(active_cmds, Paint::Color(spec.active_tick_color), 2.0)
                    .with_stroke_cap(StrokeCap::Round),
            );
        }
    }

    // 3. Active fill arc.
    let mut fill_cmds = Vec::with_capacity(8);
    if spec.unbounded {
        // Sleek directional momentum arc trailing behind the current angle.
        let vel_boost = (spec.velocity_rad_s.abs() * 0.05).clamp(0.0, 1.4);
        let tail_span = 0.45 + vel_boost;
        let dir = if spec.velocity_rad_s < -0.1 { -1.0 } else { 1.0 };
        let a0 = spec.angle_rad - dir * tail_span;
        let a1 = spec.angle_rad;
        append_arc_cmds(&mut fill_cmds, cx, cy, r, a0.min(a1), a0.max(a1));
    } else {
        let end_clamped = spec
            .angle_rad
            .clamp(spec.start_angle_rad, spec.start_angle_rad + spec.sweep_angle_rad);
        if end_clamped - spec.start_angle_rad > 1e-3 {
            append_arc_cmds(&mut fill_cmds, cx, cy, r, spec.start_angle_rad, end_clamped);
        }
    }
    if !fill_cmds.is_empty() {
        let color = if spec.overscroll_rad.abs() > 1e-3 {
            spec.overscroll_color
        } else {
            spec.fill_color
        };
        shapes.push(
            VectorShape::stroked(fill_cmds, Paint::Color(color), tw)
                .with_stroke_cap(StrokeCap::Round),
        );
    }

    // 4. Optional overscroll elastic extension past bounded ends.
    if !spec.unbounded && spec.overscroll_rad.abs() > 1e-3 {
        let mut over_cmds = Vec::with_capacity(4);
        if spec.overscroll_rad > 0.0 {
            let hi = spec.start_angle_rad + spec.sweep_angle_rad;
            append_arc_cmds(&mut over_cmds, cx, cy, r, hi, hi + spec.overscroll_rad);
        } else {
            let lo = spec.start_angle_rad;
            append_arc_cmds(&mut over_cmds, cx, cy, r, lo + spec.overscroll_rad, lo);
        }
        if !over_cmds.is_empty() {
            shapes.push(
                VectorShape::stroked(over_cmds, Paint::Color(spec.overscroll_color), tw)
                    .with_stroke_cap(StrokeCap::Round),
            );
        }
    }

    // 5. Optional radial needle / rotor indicator line from inner hub toward the thumb.
    if spec.show_needle {
        let inner_r = (r * 0.42).max(10.0);
        let outer_r = (r - tw * 0.65).max(inner_r + 6.0);
        let (s, c) = spec.angle_rad.sin_cos();
        shapes.push(
            VectorShape::stroked(
                vec![
                    VectorPathCmd::MoveTo(cx + inner_r * c, cy + inner_r * s),
                    VectorPathCmd::LineTo(cx + outer_r * c, cy + outer_r * s),
                ],
                Paint::Color(spec.needle_color),
                2.5,
            )
            .with_stroke_cap(StrokeCap::Round),
        );
    }

    SvgPicture::new((0.0, 0.0, size, size), shapes)
}
