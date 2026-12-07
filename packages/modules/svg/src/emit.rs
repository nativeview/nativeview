//! Deterministic, XSS-safe inline `<svg>` / `<path>` formatting and `viewBox` transform helpers.

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;

use crate::path_parser::MAX_SVG_COORD_ABS;
use crate::picture::{FillRule, Paint, StrokeCap, StrokeJoin, VectorPathCmd};

pub(crate) fn write_css_color(color: ColorRgba, out: &mut String) {
    use core::fmt::Write as _;
    if color.a == 255 {
        let _ = write!(out, "#{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    } else {
        let _ = write!(
            out,
            "rgba({},{},{},{})",
            color.r,
            color.g,
            color.b,
            f32::from(color.a) / 255.0
        );
    }
}

/// Uniform `xMidYMid meet` transform `(scale, offset_x, offset_y)` mapping `view_box` coordinates
/// into the target rectangle `(dst_x, dst_y, dst_w, dst_h)`; `None` when nothing can be drawn.
/// Every native host driver mirrors this exact rule.
#[inline]
pub fn view_box_transform(
    view_box: (f32, f32, f32, f32),
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
) -> Option<(f32, f32, f32)> {
    let (vx, vy, vw, vh) = sanitize_view_box(view_box);
    if !dst_w.is_finite() || !dst_h.is_finite() || dst_w <= 0.0 || dst_h <= 0.0 {
        return None;
    }
    if vw <= 1e-6 || vh <= 1e-6 {
        return None;
    }
    let scale = (dst_w / vw).min(dst_h / vh);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let ox = dst_x + (dst_w - vw * scale) * 0.5 - vx * scale;
    let oy = dst_y + (dst_h - vh * scale) * 0.5 - vy * scale;
    Some((scale, ox, oy))
}

/// Writes the canonical `viewBox` attribute value (`"vx vy vw vh"`) into `out`.
pub(crate) fn write_view_box_into(view_box: (f32, f32, f32, f32), out: &mut String) {
    let (vx, vy, vw, vh) = sanitize_view_box(view_box);
    write_f32(out, vx);
    out.push(' ');
    write_f32(out, vy);
    out.push(' ');
    write_f32(out, vw);
    out.push(' ');
    write_f32(out, vh);
}

fn write_paint_attr(attr: &str, opacity_attr: &str, paint: Paint, out: &mut String) {
    out.push(' ');
    out.push_str(attr);
    out.push_str("=\"");
    match paint {
        Paint::Color(c) => {
            write_css_color(c, out);
            out.push('"');
        }
        Paint::CurrentColor { alpha } => {
            out.push_str("var(--nv-svg-tint,currentColor)\"");
            if alpha < 255 {
                out.push(' ');
                out.push_str(opacity_attr);
                out.push_str("=\"");
                write_f32(out, f32::from(alpha) / 255.0);
                out.push('"');
            }
        }
    }
}

/// Writes one `<path .../>` element (nothing for an empty path) preserving `Paint::CurrentColor`
/// as `currentColor` (with `fill-opacity` / `stroke-opacity` when `alpha < 255`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_shape_paints_into(
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill: Option<Paint>,
    stroke: Option<Paint>,
    stroke_width: f32,
    stroke_cap: StrokeCap,
    stroke_join: StrokeJoin,
    fill_rule: FillRule,
    out: &mut String,
) {
    let mark = out.len();
    out.push_str("<path d=\"");
    let body = out.len();
    for (idx, cmd) in cmds.into_iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        write_path_cmd_into(cmd, out);
    }
    if out.len() == body {
        out.truncate(mark);
        return;
    }
    out.push('"');
    match fill {
        Some(paint) => write_paint_attr("fill", "fill-opacity", paint, out),
        None => out.push_str(" fill=\"none\""),
    }
    if fill_rule == FillRule::EvenOdd {
        out.push_str(" fill-rule=\"evenodd\"");
    }
    if let Some(paint) = stroke
        && stroke_width.is_finite()
        && stroke_width > 0.0
    {
        write_paint_attr("stroke", "stroke-opacity", paint, out);
        out.push_str(" stroke-width=\"");
        write_f32(out, stroke_width);
        out.push_str("\" stroke-linecap=\"");
        out.push_str(stroke_cap.as_svg_attr());
        out.push_str("\" stroke-linejoin=\"");
        out.push_str(stroke_join.as_svg_attr());
        out.push('"');
    }
    out.push_str("/>");
}

/// Writes one `<path .../>` element (nothing for an empty path) with already tinted paints.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_shape_into(
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill: Option<ColorRgba>,
    stroke: Option<ColorRgba>,
    stroke_width: f32,
    stroke_cap: StrokeCap,
    stroke_join: StrokeJoin,
    fill_rule: FillRule,
    out: &mut String,
) {
    write_shape_paints_into(
        cmds,
        fill.map(Paint::Color),
        stroke.map(Paint::Color),
        stroke_width,
        stroke_cap,
        stroke_join,
        fill_rule,
        out,
    );
}

/// Formats one typed [`VectorPathCmd`] into `out`.
#[inline]
pub(crate) fn write_path_cmd_into(cmd: VectorPathCmd, out: &mut String) {
    match cmd {
        VectorPathCmd::MoveTo(x, y) => {
            out.push('M');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::LineTo(x, y) => {
            out.push('L');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::QuadTo(cx, cy, x, y) => {
            out.push('Q');
            write_f32(out, sanitize_coord(cx));
            out.push(' ');
            write_f32(out, sanitize_coord(cy));
            out.push(' ');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
            out.push('C');
            write_f32(out, sanitize_coord(c1x));
            out.push(' ');
            write_f32(out, sanitize_coord(c1y));
            out.push(' ');
            write_f32(out, sanitize_coord(c2x));
            out.push(' ');
            write_f32(out, sanitize_coord(c2y));
            out.push(' ');
            write_f32(out, sanitize_coord(x));
            out.push(' ');
            write_f32(out, sanitize_coord(y));
        }
        VectorPathCmd::Close => out.push('Z'),
    }
}

/// Formats typed [`VectorPathCmd`]s as canonical SVG `d="..."` string (injection-free numeric only).
pub fn write_path_data_into(cmds: &[VectorPathCmd], out: &mut String) {
    for (idx, &cmd) in cmds.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        write_path_cmd_into(cmd, out);
    }
}

#[inline]
fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_SVG_COORD_ABS, MAX_SVG_COORD_ABS)
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn sanitize_view_box(vb: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let vx = if vb.0.is_finite() { vb.0 } else { 0.0 };
    let vy = if vb.1.is_finite() { vb.1 } else { 0.0 };
    let vw = if vb.2.is_finite() && vb.2 > 0.0 { vb.2 } else { 24.0 };
    let vh = if vb.3.is_finite() && vb.3 > 0.0 { vb.3 } else { 24.0 };
    (vx, vy, vw, vh)
}
