//! Vector arc track, active fill sweep, radial detent ticks, and needle geometry builders for
//! [`super::RotaryDial`] using `nv.svg` (`SvgPicture`).
//!
//! Static rail geometry ([`build_dial_rail_picture`]) is completely independent of value/angle so
//! dragging never rebuilds `rotary-dial-track`. Active fill, lit ticks, overscroll, and needle
//! ([`build_dial_fill_picture`]) layer on top.

use core::f32::consts::TAU;

use nativeview_abi::ColorRgba;
use nativeview_svg::{CircularArc, Paint, SvgPicture, VectorPathCmd, VectorShape};

/// Static geometry and style for the background rail and unlit ticks (`rotary-dial-track`).
#[derive(Debug, Clone, Copy)]
pub struct DialRailSpec {
    /// Outer dial square dimension in logical pixels.
    pub size: f32,
    /// Centerline arc radius in logical pixels.
    pub track_radius: f32,
    /// Stroke thickness of the rail in logical pixels.
    pub track_width: f32,
    /// Whether the dial rotates continuously (`360°`) without bounded stops.
    pub unbounded: bool,
    /// Arc start angle in radians.
    pub start_angle_rad: f32,
    /// Total arc sweep angle in radians.
    pub sweep_angle_rad: f32,
    /// Optional number of radial detent ticks.
    pub detent_count: Option<u32>,
    /// Whether radial ticks are rendered.
    pub show_ticks: bool,
    /// Whether forced-colors / high-contrast stroke geometry is active.
    pub high_contrast: bool,
    /// Background rail stroke color.
    pub track_color: ColorRgba,
    /// Unlit tick stroke color.
    pub tick_color: ColorRgba,
}

/// Dynamic value/angle geometry and style for active fill, lit ticks, overscroll, and needle
/// (`rotary-dial-fill`).
#[derive(Debug, Clone, Copy)]
pub struct DialFillSpec {
    /// Outer dial square dimension in logical pixels.
    pub size: f32,
    /// Centerline arc radius in logical pixels.
    pub track_radius: f32,
    /// Stroke thickness of the active arc in logical pixels.
    pub track_width: f32,
    /// Whether the dial rotates continuously (`360°`) without bounded stops.
    pub unbounded: bool,
    /// Arc start angle in radians.
    pub start_angle_rad: f32,
    /// Total arc sweep angle in radians.
    pub sweep_angle_rad: f32,
    /// Current pointer/value angle in radians.
    pub angle_rad: f32,
    /// Current angular velocity in radians per second.
    pub velocity_rad_s: f32,
    /// Rubber-band overscroll excursion past the stop in radians.
    pub overscroll_rad: f32,
    /// Optional number of radial detent ticks.
    pub detent_count: Option<u32>,
    /// Whether lit radial ticks are rendered.
    pub show_ticks: bool,
    /// Whether the radial needle pointer is rendered.
    pub show_needle: bool,
    /// Whether forced-colors / high-contrast stroke geometry is active.
    pub high_contrast: bool,
    /// Active fill sweep color.
    pub fill_color: ColorRgba,
    /// Overscroll arc color.
    pub overscroll_color: ColorRgba,
    /// Lit tick stroke color.
    pub active_tick_color: ColorRgba,
    /// Radial needle stroke color.
    pub needle_color: ColorRgba,
}

use crate::components::primitives::high_contrast_rail_width;

fn track_arc(
    cx: f32,
    cy: f32,
    r: f32,
    unbounded: bool,
    start_angle_rad: f32,
    sweep_angle_rad: f32,
) -> CircularArc {
    if unbounded {
        CircularArc::new((cx, cy), r, 0.0, TAU)
    } else {
        CircularArc::new((cx, cy), r, start_angle_rad, sweep_angle_rad)
    }
}

struct TickLayout {
    count: u32,
    total_ticks: u32,
    major_every: u32,
    tick_outer: f32,
    tick_inner_minor: f32,
    tick_inner_major: f32,
}

fn tick_layout(r: f32, tw: f32, unbounded: bool, detent_count: Option<u32>) -> TickLayout {
    let count = detent_count
        .filter(|&n| n > 0)
        .unwrap_or(if unbounded { 24 } else { 12 })
        .min(60);
    let tick_outer = r - tw * 0.5 - 4.0;
    let tick_inner_minor = (tick_outer - 5.0).max(4.0);
    let tick_inner_major = (tick_outer - 8.5).max(4.0);
    let total_ticks = if unbounded { count } else { count + 1 };
    let major_every = if count >= 12 && count.is_multiple_of(4) {
        count / 4
    } else if count >= 10 && count.is_multiple_of(5) {
        5
    } else {
        0
    };
    TickLayout {
        count,
        total_ticks,
        major_every,
        tick_outer,
        tick_inner_minor,
        tick_inner_major,
    }
}

/// Builds the static background rail + all ticks (`rotary-dial-track`), independent of value/angle.
pub fn build_dial_rail_picture(spec: &DialRailSpec) -> SvgPicture {
    let size = spec.size.max(32.0);
    let (cx, cy) = (size * 0.5, size * 0.5);
    let r = spec.track_radius.max(8.0);
    let tw = spec.track_width.max(2.0);
    let mut shapes = Vec::with_capacity(2);

    let track = track_arc(
        cx,
        cy,
        r,
        spec.unbounded,
        spec.start_angle_rad,
        spec.sweep_angle_rad,
    );
    if track.sweep_rad.abs() > 1e-4 {
        let (width, paint): (f32, Paint) = if spec.high_contrast {
            (high_contrast_rail_width(tw), Paint::CURRENT_COLOR)
        } else {
            (tw, spec.track_color.into())
        };
        shapes.push(track.stroke(width, paint));
    }

    if spec.show_ticks {
        let tl = tick_layout(r, tw, spec.unbounded, spec.detent_count);
        let mut cmds: Vec<VectorPathCmd> = Vec::with_capacity((tl.total_ticks as usize) * 2);
        for i in 0..tl.total_ticks {
            let t = i as f32 / tl.count as f32;
            let is_major = tl.major_every > 0 && i.is_multiple_of(tl.major_every);
            let full_in = if is_major {
                tl.tick_inner_major
            } else {
                tl.tick_inner_minor
            };
            let r_in = if spec.high_contrast {
                tl.tick_outer - (tl.tick_outer - full_in) * 0.45
            } else {
                full_in
            };
            track.push_tick(&mut cmds, t, r_in - r, tl.tick_outer - r);
        }
        if !cmds.is_empty() {
            let (width, paint): (f32, Paint) = if spec.high_contrast {
                (1.25, Paint::CURRENT_COLOR)
            } else {
                (1.5, spec.tick_color.into())
            };
            shapes.push(VectorShape::stroked(cmds, paint, width));
        }
    }

    SvgPicture::new((0.0, 0.0, size, size), shapes)
}

/// Builds the dynamic active fill arc, lit ticks (layered over the rail ticks), overscroll arc,
/// and optional radial needle (`rotary-dial-fill`).
pub fn build_dial_fill_picture(spec: &DialFillSpec) -> SvgPicture {
    let size = spec.size.max(32.0);
    let (cx, cy) = (size * 0.5, size * 0.5);
    let r = spec.track_radius.max(8.0);
    let tw = spec.track_width.max(2.0);
    let mut shapes = Vec::with_capacity(4);

    let arc = |from: f32, to: f32| CircularArc::new((cx, cy), r, from, to - from);
    let track = track_arc(
        cx,
        cy,
        r,
        spec.unbounded,
        spec.start_angle_rad,
        spec.sweep_angle_rad,
    );

    // 1. Active/lit radial ticks layered over the rail ticks.
    if spec.show_ticks {
        let tl = tick_layout(r, tw, spec.unbounded, spec.detent_count);
        let mut active_cmds = Vec::with_capacity((tl.total_ticks as usize) * 2);
        let wrapped_cur = nativeview_primitives::rotary_dial::wrap_angle_0_tau(spec.angle_rad);
        for i in 0..tl.total_ticks {
            let t = i as f32 / tl.count as f32;
            let theta = track.angle_at(t);
            let is_active = if spec.unbounded {
                let d =
                    nativeview_primitives::rotary_dial::wrap_angle_delta(theta - wrapped_cur).abs();
                d <= (TAU / tl.count as f32) * 0.55
            } else {
                theta <= spec.angle_rad + 1e-3
            };
            if !is_active {
                continue;
            }
            let is_major = tl.major_every > 0 && i.is_multiple_of(tl.major_every);
            let r_in = if is_major {
                tl.tick_inner_major
            } else {
                tl.tick_inner_minor
            };
            track.push_tick(&mut active_cmds, t, r_in - r, tl.tick_outer - r);
        }
        if !active_cmds.is_empty() {
            let (width, paint): (f32, Paint) = if spec.high_contrast {
                (2.25, Paint::CURRENT_COLOR)
            } else {
                (2.0, spec.active_tick_color.into())
            };
            shapes.push(VectorShape::stroked(active_cmds, paint, width));
        }
    }

    // 2. Active fill arc (full weight in both normal and high-contrast modes).
    let fill = if spec.unbounded {
        let vel_boost = (spec.velocity_rad_s.abs() * 0.05).clamp(0.0, 1.4);
        let tail_span = 0.45 + vel_boost;
        let dir = if spec.velocity_rad_s < -0.1 {
            -1.0
        } else {
            1.0
        };
        Some(arc(spec.angle_rad - dir * tail_span, spec.angle_rad))
    } else {
        let end = spec.angle_rad.clamp(
            spec.start_angle_rad,
            spec.start_angle_rad + spec.sweep_angle_rad,
        );
        (end - spec.start_angle_rad > 1e-3).then(|| arc(spec.start_angle_rad, end))
    };
    let overscrolled = spec.overscroll_rad.abs() > 1e-3;
    let fill_paint: Paint = if spec.high_contrast {
        Paint::CURRENT_COLOR
    } else if overscrolled {
        spec.overscroll_color.into()
    } else {
        spec.fill_color.into()
    };
    shapes.extend(fill.map(|f| f.stroke(tw, fill_paint)));

    // 3. Optional overscroll elastic extension past bounded ends.
    if !spec.unbounded && overscrolled {
        let end = if spec.overscroll_rad > 0.0 {
            track.angle_at(1.0)
        } else {
            spec.start_angle_rad
        };
        let ov_paint: Paint = if spec.high_contrast {
            Paint::CURRENT_COLOR
        } else {
            spec.overscroll_color.into()
        };
        shapes.push(arc(end, end + spec.overscroll_rad).stroke(tw, ov_paint));
    }

    // 4. Optional radial needle / rotor indicator line from inner hub toward the thumb.
    if spec.show_needle {
        let inner_r = (r * 0.42).max(10.0);
        let outer_r = (r - tw * 0.65).max(inner_r + 6.0);
        let mut needle = Vec::with_capacity(2);
        arc(spec.angle_rad, spec.angle_rad).push_tick(&mut needle, 0.0, inner_r - r, outer_r - r);
        let needle_paint: Paint = if spec.high_contrast {
            Paint::CURRENT_COLOR
        } else {
            spec.needle_color.into()
        };
        shapes.push(VectorShape::stroked(needle, needle_paint, 2.5));
    }

    SvgPicture::new((0.0, 0.0, size, size), shapes)
}
