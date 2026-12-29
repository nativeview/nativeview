//! Compose authored and bound axes in the same order as the renderer's transform matrix.

use nativeview_abi::num::write_f32;
use nativeview_motion::MotionChannel::{self, *};
use nativeview_tables::transform::{Transform2D, safe_skew_deg};

pub(crate) fn write_bound_transform(
    out: &mut String, tf: Transform2D, property: impl Fn(MotionChannel) -> Option<&'static str>,
) {
    if !tf.has_transform_ops() && !MotionChannel::ALL.into_iter()
        .any(|ch| ch.is_transform() && ch != Perspective && property(ch).is_some())
    {
        return;
    }
    let present = |ch, value: f32, identity: f32| property(ch).is_some() || (value.is_finite() && (value - identity).abs() > 1e-6);
    let axis = |out: &mut String, ch, value: f32, unit: &str| {
        if let Some(name) = property(ch) {
            out.push_str("var(");
            out.push_str(name);
            out.push(')');
        } else {
            let identity = if matches!(ch, ScaleX | ScaleY) { 1.0 } else { 0.0 };
            write_f32(out, if value.is_finite() { value } else { identity });
            out.push_str(unit);
        }
    };
    let mut sep = "";
    if tf.has_perspective() || property(Perspective).is_some() {
        out.push_str("perspective(");
        axis(out, Perspective, tf.perspective, "px");
        out.push(')');
        sep = " ";
    }
    let z = present(TranslateZ, tf.translate_z, 0.0);
    if z || present(TranslateX, tf.translate_x, 0.0) || present(TranslateY, tf.translate_y, 0.0) {
        out.push_str(sep);
        out.push_str(if z { "translate3d(" } else { "translate(" });
        axis(out, TranslateX, tf.translate_x, "px");
        out.push(',');
        axis(out, TranslateY, tf.translate_y, "px");
        if z {
            out.push(',');
            axis(out, TranslateZ, tf.translate_z, "px");
        }
        out.push(')');
        sep = " ";
    }
    if present(ScaleX, tf.scale_x, 1.0) || present(ScaleY, tf.scale_y, 1.0) {
        out.push_str(sep);
        out.push_str("scale(");
        axis(out, ScaleX, tf.scale_x, "");
        out.push(',');
        axis(out, ScaleY, tf.scale_y, "");
        out.push(')');
        sep = " ";
    }
    for (ch, name, value) in [(RotateDeg, "rotate(", tf.rotate_deg), (RotateX, "rotateX(", tf.rotate_x), (RotateY, "rotateY(", tf.rotate_y)] {
        if present(ch, value, 0.0) {
            out.push_str(sep);
            out.push_str(name);
            axis(out, ch, value, "deg");
            out.push(')');
            sep = " ";
        }
    }
    for (name, value) in [("skewX(", tf.skew_x), ("skewY(", tf.skew_y)] {
        let v = safe_skew_deg(value);
        if v.abs() > 1e-6 {
            out.push_str(sep);
            out.push_str(name);
            write_f32(out, v);
            out.push_str("deg)");
            sep = " ";
        }
    }
}

/// Writes a concrete CSS `transform` list in the renderer's exact matrix order, substituting
/// `value(ch)` for each bound channel (no CSS custom property indirection, so WAAPI keyframes run
/// directly on the GPU compositor).
pub(crate) fn write_concrete_transform(
    out: &mut String,
    tf: Transform2D,
    value: impl Fn(MotionChannel) -> Option<f32>,
) {
    let any_bound = MotionChannel::ALL
        .into_iter()
        .any(|ch| ch.is_transform() && ch != Perspective && value(ch).is_some());
    if !tf.has_transform_ops() && !any_bound {
        return;
    }
    let clean = |ch, v: f32| {
        let identity = if matches!(ch, ScaleX | ScaleY) { 1.0 } else { 0.0 };
        if v.is_finite() { v } else { identity }
    };
    let resolve = |ch, authored: f32| clean(ch, value(ch).unwrap_or(authored));
    let present = |ch, authored: f32, identity: f32| {
        value(ch).is_some() || (authored.is_finite() && (authored - identity).abs() > 1e-6)
    };
    let write_axis = |out: &mut String, ch, authored: f32, unit: &str| {
        let v = resolve(ch, authored);
        if matches!(ch, ScaleX | ScaleY) {
            nativeview_abi::num::write_f32_fixed(out, v, 5);
        } else {
            write_f32(out, v);
        }
        out.push_str(unit);
    };
    let mut sep = "";
    if tf.has_perspective() || value(Perspective).is_some() {
        out.push_str("perspective(");
        write_axis(out, Perspective, tf.perspective, "px");
        out.push(')');
        sep = " ";
    }
    let z = present(TranslateZ, tf.translate_z, 0.0);
    if z || present(TranslateX, tf.translate_x, 0.0) || present(TranslateY, tf.translate_y, 0.0) {
        out.push_str(sep);
        out.push_str(if z { "translate3d(" } else { "translate(" });
        write_axis(out, TranslateX, tf.translate_x, "px");
        out.push(',');
        write_axis(out, TranslateY, tf.translate_y, "px");
        if z {
            out.push(',');
            write_axis(out, TranslateZ, tf.translate_z, "px");
        }
        out.push(')');
        sep = " ";
    }
    if present(ScaleX, tf.scale_x, 1.0) || present(ScaleY, tf.scale_y, 1.0) {
        out.push_str(sep);
        out.push_str("scale(");
        write_axis(out, ScaleX, tf.scale_x, "");
        out.push(',');
        write_axis(out, ScaleY, tf.scale_y, "");
        out.push(')');
        sep = " ";
    }
    for (ch, name, authored) in [
        (RotateDeg, "rotate(", tf.rotate_deg),
        (RotateX, "rotateX(", tf.rotate_x),
        (RotateY, "rotateY(", tf.rotate_y),
    ] {
        if present(ch, authored, 0.0) {
            out.push_str(sep);
            out.push_str(name);
            write_axis(out, ch, authored, "deg");
            out.push(')');
            sep = " ";
        }
    }
    for (name, authored) in [("skewX(", tf.skew_x), ("skewY(", tf.skew_y)] {
        let v = safe_skew_deg(authored);
        if v.abs() > 1e-6 {
            out.push_str(sep);
            out.push_str(name);
            write_f32(out, v);
            out.push_str("deg)");
            sep = " ";
        }
    }
}

#[test]
fn bound_axes_replace_only_their_own_authored_components() {
    let base = Transform2D {
        translate_x: 70.0, translate_y: 11.0, scale_x: 3.0, rotate_deg: 30.0, skew_x: 5.0,
        ..Transform2D::IDENTITY
    };
    let mut css = String::new();
    write_bound_transform(&mut css, base, |ch| {
        matches!(ch, TranslateX | ScaleY).then_some(crate::waapi_value::channel_css(ch).property)
    });
    assert_eq!(css, "translate(var(--nv-mv-tx),11px) scale(3,var(--nv-mv-sy)) rotate(30deg) skewX(5deg)");
}

#[test]
fn no_geometry_keeps_child_perspective_and_invalid_siblings_are_identity() {
    let mut css = String::new();
    write_bound_transform(&mut css, Transform2D::IDENTITY, |c| (c == Perspective).then_some("--p"));
    assert!(css.is_empty(), "standalone perspective belongs on its own CSS property");
    let tf = Transform2D {
        translate_x: f32::NAN, scale_y: f32::INFINITY, rotate_deg: f32::NEG_INFINITY,
        ..Transform2D::IDENTITY
    };
    write_bound_transform(&mut css, tf, |c| match c {
        TranslateY => Some("--y"),
        ScaleX => Some("--sx"),
        _ => None,
    });
    assert_eq!(css, "translate(0px,var(--y)) scale(var(--sx),1)");
}
