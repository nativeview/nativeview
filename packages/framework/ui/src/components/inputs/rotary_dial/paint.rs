//! Vector arc track, active fill sweep, radial detent ticks, and needle geometry builder for
//! [`super::RotaryDial`] using `nv.svg` (`SvgPicture`).

use core::f32::consts::TAU;

use nativeview_abi::ColorRgba;
use nativeview_svg::{CircularArc, SvgPicture, VectorPathCmd, VectorShape};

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
    let arc = |from: f32, to: f32| CircularArc::new((cx, cy), r, from, to - from);
    let track = if spec.unbounded {
        arc(0.0, TAU)
    } else {
        arc(spec.start_angle_rad, spec.start_angle_rad + spec.sweep_angle_rad)
    };
    if track.sweep_rad.abs() > 1e-4 {
        shapes.push(track.stroke(tw, spec.track_color));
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

        let mut inactive_cmds: Vec<VectorPathCmd> = Vec::with_capacity((total_ticks as usize) * 2);
        let mut active_cmds = Vec::with_capacity((total_ticks as usize) * 2);

        let wrapped_cur = nativeview_primitives::rotary_dial::wrap_angle_0_tau(spec.angle_rad);
        for i in 0..total_ticks {
            let t = i as f32 / count as f32;
            let theta = track.angle_at(t);
            let is_major = major_every > 0 && i.is_multiple_of(major_every);
            let r_in = if is_major {
                tick_inner_major
            } else {
                tick_inner_minor
            };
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
            track.push_tick(dst, t, r_in - r, tick_outer - r);
        }

        if !inactive_cmds.is_empty() {
            shapes.push(VectorShape::stroked(inactive_cmds, spec.tick_color, 1.5));
        }
        if !active_cmds.is_empty() {
            shapes.push(VectorShape::stroked(active_cmds, spec.active_tick_color, 2.0));
        }
    }

    // 3. Active fill arc.
    let fill = if spec.unbounded {
        // Sleek directional momentum arc trailing behind the current angle.
        let vel_boost = (spec.velocity_rad_s.abs() * 0.05).clamp(0.0, 1.4);
        let tail_span = 0.45 + vel_boost;
        let dir = if spec.velocity_rad_s < -0.1 { -1.0 } else { 1.0 };
        Some(arc(spec.angle_rad - dir * tail_span, spec.angle_rad))
    } else {
        let end = spec.angle_rad.clamp(spec.start_angle_rad, spec.start_angle_rad + spec.sweep_angle_rad);
        (end - spec.start_angle_rad > 1e-3).then(|| arc(spec.start_angle_rad, end))
    };
    let overscrolled = spec.overscroll_rad.abs() > 1e-3;
    let fill_color = if overscrolled { spec.overscroll_color } else { spec.fill_color };
    shapes.extend(fill.map(|f| f.stroke(tw, fill_color)));

    // 4. Optional overscroll elastic extension past bounded ends.
    if !spec.unbounded && overscrolled {
        let end = if spec.overscroll_rad > 0.0 { track.angle_at(1.0) } else { spec.start_angle_rad };
        shapes.push(arc(end, end + spec.overscroll_rad).stroke(tw, spec.overscroll_color));
    }

    // 5. Optional radial needle / rotor indicator line from inner hub toward the thumb.
    if spec.show_needle {
        let inner_r = (r * 0.42).max(10.0);
        let outer_r = (r - tw * 0.65).max(inner_r + 6.0);
        let mut needle = Vec::with_capacity(2);
        arc(spec.angle_rad, spec.angle_rad).push_tick(&mut needle, 0.0, inner_r - r, outer_r - r);
        shapes.push(VectorShape::stroked(needle, spec.needle_color, 2.5));
    }

    SvgPicture::new((0.0, 0.0, size, size), shapes)
}
