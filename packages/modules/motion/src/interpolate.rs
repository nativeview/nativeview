//! Safe scalar, premultiplied-color, [`VisualSnapshot`], and [`Transform2D`] interpolation.

use nativeview_abi::ColorRgba;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;

use crate::table::TransitionProperty;

/// Interpolates `from -> to` at `t` with exact endpoints; `t` outside `[0, 1]` extrapolates so
/// anticipation (`t < 0`) and overshoot (`t > 1`) curves keep their shape. Non-finite `t` holds
/// `from`.
#[inline]
pub fn lerp_f32(from: f32, to: f32, t: f32) -> f32 {
    if !t.is_finite() || t == 0.0 {
        return from;
    }
    if t == 1.0 {
        return to;
    }
    from + (to - from) * t
}

/// Premultiplied-alpha [`ColorRgba`] interpolation avoiding dark fringes when fading to or from
/// transparent colors, with exact endpoints and safe clamping under spring overshoot.
pub fn lerp_color_rgba(from: ColorRgba, to: ColorRgba, t: f32) -> ColorRgba {
    if from == to || !t.is_finite() || t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    let a0 = f32::from(from.a) / 255.0;
    let a1 = f32::from(to.a) / 255.0;
    let a = (a0 + (a1 - a0) * t).clamp(0.0, 1.0);
    if a <= 1e-6 {
        return ColorRgba::TRANSPARENT;
    }
    let pm = |c0: u8, c1: u8| {
        let v = f32::from(c0) * a0 + (f32::from(c1) * a1 - f32::from(c0) * a0) * t;
        (v / a).round().clamp(0.0, 255.0) as u8
    };
    ColorRgba::rgba(
        pm(from.r, to.r),
        pm(from.g, to.g),
        pm(from.b, to.b),
        (a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Interpolates all continuous visual fields of [`VisualSnapshot`] at progress `t`.
pub fn lerp_style_props(from: &VisualSnapshot, to: &VisualSnapshot, t: f32) -> VisualSnapshot {
    if !t.is_finite() || t == 0.0 {
        return *from;
    }
    if t == 1.0 {
        return *to;
    }
    VisualSnapshot {
        background: lerp_color_rgba(from.background, to.background, t),
        text_color: lerp_color_rgba(from.text_color, to.text_color, t),
        border_color: lerp_color_rgba(from.border_color, to.border_color, t),
        border_width: lerp_f32(from.border_width, to.border_width, t).max(0.0),
        border_radius: lerp_f32(from.border_radius, to.border_radius, t).max(0.0),
        corner_curve: if t >= 0.5 { to.corner_curve } else { from.corner_curve },
        corner_shape: if t >= 0.5 { to.corner_shape } else { from.corner_shape },
        corner_radius_mode: if t >= 0.5 { to.corner_radius_mode } else { from.corner_radius_mode },
        border_corner_join: if t >= 0.5 { to.border_corner_join } else { from.border_corner_join },
        border_style: if t >= 0.5 { to.border_style } else { from.border_style },
        outline_style: if t >= 0.5 { to.outline_style } else { from.outline_style },
        corners_logical: if t >= 0.5 { to.corners_logical } else { from.corners_logical },
        color_scheme: if t >= 0.5 { to.color_scheme } else { from.color_scheme },
        outline_color: lerp_color_rgba(from.outline_color, to.outline_color, t),
        outline_width: lerp_f32(from.outline_width, to.outline_width, t).max(0.0),
        outline_offset: lerp_f32(from.outline_offset, to.outline_offset, t),
        opacity: lerp_f32(from.opacity, to.opacity, t).clamp(0.0, 1.0),
        font_size: lerp_f32(from.font_size, to.font_size, t).max(1.0),
        z_index: if t >= 0.5 { to.z_index } else { from.z_index },
        mix_blend_mode: if t >= 0.5 { to.mix_blend_mode } else { from.mix_blend_mode },
    }
}

/// Interpolates one visual [`TransitionProperty`] from `from` toward `to` into `out`.
pub fn lerp_style_property(
    from: &VisualSnapshot,
    to: &VisualSnapshot,
    prop: TransitionProperty,
    t: f32,
    out: &mut VisualSnapshot,
) {
    match prop {
        TransitionProperty::All => *out = lerp_style_props(from, to, t),
        TransitionProperty::BackgroundColor => {
            out.background = lerp_color_rgba(from.background, to.background, t);
        }
        TransitionProperty::Color => {
            out.text_color = lerp_color_rgba(from.text_color, to.text_color, t);
        }
        TransitionProperty::BorderColor => {
            out.border_color = lerp_color_rgba(from.border_color, to.border_color, t);
        }
        TransitionProperty::BorderRadius => {
            out.border_radius = lerp_f32(from.border_radius, to.border_radius, t).max(0.0);
        }
        TransitionProperty::Opacity => {
            out.opacity = lerp_f32(from.opacity, to.opacity, t).clamp(0.0, 1.0);
        }
        TransitionProperty::Transform
        | TransitionProperty::Width
        | TransitionProperty::Height
        | TransitionProperty::Padding
        | TransitionProperty::Gap
        | TransitionProperty::Inset
        | TransitionProperty::CornerShape
        | TransitionProperty::Filter
        | TransitionProperty::BackdropFilter => {}
    }
}

/// Linearly interpolates every continuous component of [`Transform2D`] / 3D transform at progress
/// `t`. When transitioning between `perspective == 0` (none) and a positive perspective, holds the
/// active positive distance rather than passing through `0` (`1/d -> ∞`).
#[inline]
pub fn lerp_transform_2d(from: &Transform2D, to: &Transform2D, t: f32) -> Transform2D {
    if !t.is_finite() || t == 0.0 {
        return *from;
    }
    if t == 1.0 {
        return *to;
    }
    let perspective = if from.has_perspective() && to.has_perspective() {
        lerp_f32(from.perspective, to.perspective, t).max(1.0)
    } else if to.has_perspective() {
        to.perspective
    } else if from.has_perspective() {
        from.perspective
    } else {
        0.0
    };
    Transform2D {
        translate_x: lerp_f32(from.translate_x, to.translate_x, t),
        translate_y: lerp_f32(from.translate_y, to.translate_y, t),
        scale_x: lerp_f32(from.scale_x, to.scale_x, t),
        scale_y: lerp_f32(from.scale_y, to.scale_y, t),
        rotate_deg: lerp_f32(from.rotate_deg, to.rotate_deg, t),
        origin_x: lerp_f32(from.origin_x, to.origin_x, t).clamp(0.0, 1.0),
        origin_y: lerp_f32(from.origin_y, to.origin_y, t).clamp(0.0, 1.0),
        rotate_x: lerp_f32(from.rotate_x, to.rotate_x, t),
        rotate_y: lerp_f32(from.rotate_y, to.rotate_y, t),
        translate_z: lerp_f32(from.translate_z, to.translate_z, t),
        perspective,
        perspective_origin_x: lerp_f32(from.perspective_origin_x, to.perspective_origin_x, t)
            .clamp(0.0, 1.0),
        perspective_origin_y: lerp_f32(from.perspective_origin_y, to.perspective_origin_y, t)
            .clamp(0.0, 1.0),
        transform_style: to.transform_style,
        backface_visibility: to.backface_visibility,
        skew_x: lerp_f32(from.skew_x, to.skew_x, t),
        skew_y: lerp_f32(from.skew_y, to.skew_y, t),
    }
}
