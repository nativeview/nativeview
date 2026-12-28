//! Deterministic, XSS-safe inline `<svg>` / `<defs>` / `<path>` formatting and `viewBox`
//! transform helpers.

mod items;
mod ops;

use core::fmt::Write as _;

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;

use crate::gradient::{Affine2D, Gradient, GradientStop, LayerEffect, SpreadMethod};
use crate::path_parser::MAX_SVG_COORD_ABS;
use crate::shape::{FillRule, Paint, StrokeCap, StrokeJoin, VectorPathCmd};

pub(crate) use items::{write_items_svg_children_into, write_shapes_svg_children_into};
pub(crate) use ops::{
    write_ops_svg_body_into, write_ops_svg_children_into, write_ops_svg_defs_inner_into,
};

pub(crate) fn write_css_color(color: ColorRgba, out: &mut String) {
    if color.a == 255 {
        let _ = write!(out, "{}", color.hex_rgb());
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

use nativeview_abi::write_hex_rgb;

/// Formats `nv-{hash:016x}` into a 19-byte stack buffer with zero heap allocation.
pub(crate) fn format_hash_prefix(hash: u64, buf: &mut [u8; 19]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    buf[0] = b'n';
    buf[1] = b'v';
    buf[2] = b'-';
    let mut i = 0usize;
    while i < 16 {
        let shift = (15 - i) * 4;
        buf[3 + i] = HEX[((hash >> shift) & 0xF) as usize];
        i += 1;
    }
    // SAFETY: `buf` contains only ASCII `'n'`, `'v'`, `'-'`, and `'0'..='9'`/`'a'..='f'`.
    unsafe { core::str::from_utf8_unchecked(buf) }
}

/// Writes an XSS-safe ID prefix (keeps only ASCII alphanumeric, `-`, and `_`).
#[inline]
fn write_safe_prefix(prefix: &str, out: &mut String) {
    for b in prefix.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b as char);
        }
    }
}

#[inline]
pub(super) fn write_id(prefix: &str, kind: char, idx: usize, out: &mut String) {
    write_safe_prefix(prefix, out);
    out.push('-');
    out.push(kind);
    let _ = write!(out, "{idx}");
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

/// How `Paint::CurrentColor` is emitted in inline `<svg>` attributes.
#[derive(Clone, Copy)]
pub(crate) enum PaintEmitMode {
    Inline(Option<ColorRgba>),
    CssVar,
}

fn write_paint_attr(attr: &str, opacity_attr: &str, paint: Paint, css_var: bool, out: &mut String) {
    out.push(' ');
    out.push_str(attr);
    out.push_str("=\"");
    match paint {
        Paint::Color(c) => {
            write_css_color(c, out);
            out.push('"');
        }
        Paint::CurrentColor { alpha } => {
            out.push_str(if css_var { "var(--nv-svg-tint,currentColor)\"" } else { "currentColor\"" });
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

fn write_gradient_spread_and_transform(spread: SpreadMethod, tr: Affine2D, out: &mut String) {
    if spread != SpreadMethod::Pad {
        out.push_str(" spreadMethod=\"");
        out.push_str(spread.as_svg_attr());
        out.push('"');
    }
    if !tr.is_identity() {
        out.push_str(" gradientTransform=\"matrix(");
        for (i, v) in [tr.a, tr.b, tr.c, tr.d, tr.e, tr.f].iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            write_f32(out, sanitize_coord(*v));
        }
        out.push_str(")\"");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_linear_grad_open(
    prefix: &str,
    idx: usize,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    spread: SpreadMethod,
    tr: Affine2D,
    out: &mut String,
) {
    out.push_str("<linearGradient id=\"");
    write_id(prefix, 'g', idx, out);
    out.push_str("\" gradientUnits=\"userSpaceOnUse\" x1=\"");
    write_f32(out, sanitize_coord(x1));
    out.push_str("\" y1=\"");
    write_f32(out, sanitize_coord(y1));
    out.push_str("\" x2=\"");
    write_f32(out, sanitize_coord(x2));
    out.push_str("\" y2=\"");
    write_f32(out, sanitize_coord(y2));
    out.push('"');
    write_gradient_spread_and_transform(spread, tr, out);
    out.push('>');
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_radial_grad_open(
    prefix: &str,
    idx: usize,
    cx: f32,
    cy: f32,
    r: f32,
    fx: f32,
    fy: f32,
    fr: f32,
    spread: SpreadMethod,
    tr: Affine2D,
    out: &mut String,
) {
    out.push_str("<radialGradient id=\"");
    write_id(prefix, 'g', idx, out);
    out.push_str("\" gradientUnits=\"userSpaceOnUse\" cx=\"");
    write_f32(out, sanitize_coord(cx));
    out.push_str("\" cy=\"");
    write_f32(out, sanitize_coord(cy));
    out.push_str("\" r=\"");
    write_f32(out, sanitize_coord(r).max(0.0));
    out.push('"');
    if fx != cx || fy != cy {
        out.push_str(" fx=\"");
        write_f32(out, sanitize_coord(fx));
        out.push_str("\" fy=\"");
        write_f32(out, sanitize_coord(fy));
        out.push('"');
    }
    if fr > 0.0 {
        out.push_str(" fr=\"");
        write_f32(out, sanitize_coord(fr).max(0.0));
        out.push('"');
    }
    write_gradient_spread_and_transform(spread, tr, out);
    out.push('>');
}

pub(super) fn write_gradient_stop(stop: GradientStop, out: &mut String) {
    out.push_str("<stop offset=\"");
    let off = if stop.offset.is_finite() {
        stop.offset.clamp(0.0, 1.0)
    } else {
        0.0
    };
    write_f32(out, off);
    out.push_str("\" stop-color=\"");
    write_hex_rgb(out, stop.color);
    out.push('"');
    if stop.color.a < 255 {
        out.push_str(" stop-opacity=\"");
        write_f32(out, f32::from(stop.color.a) / 255.0);
        out.push('"');
    }
    out.push_str("/>");
}

pub(super) fn write_gradient_def(prefix: &str, idx: usize, grad: &Gradient, out: &mut String) {
    match grad {
        Gradient::Linear(g) => {
            write_linear_grad_open(prefix, idx, g.x1, g.y1, g.x2, g.y2, g.spread, g.transform, out);
            for &stop in g.stops.iter() {
                write_gradient_stop(stop, out);
            }
            out.push_str("</linearGradient>");
        }
        Gradient::Radial(g) => {
            write_radial_grad_open(
                prefix,
                idx,
                g.cx,
                g.cy,
                g.r,
                g.fx,
                g.fy,
                g.fr,
                g.spread,
                g.transform,
                out,
            );
            for &stop in g.stops.iter() {
                write_gradient_stop(stop, out);
            }
            out.push_str("</radialGradient>");
        }
    }
}

pub(super) fn write_clip_def(
    prefix: &str,
    idx: usize,
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill_rule: FillRule,
    out: &mut String,
) {
    out.push_str("<clipPath id=\"");
    write_id(prefix, 'c', idx, out);
    out.push_str("\"><path d=\"");
    for (i, cmd) in cmds.into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_path_cmd_into(cmd, out);
    }
    out.push('"');
    if fill_rule == FillRule::EvenOdd {
        out.push_str(" clip-rule=\"evenodd\"");
    }
    out.push_str("/></clipPath>");
}

pub(super) fn write_filter_def(
    prefix: &str,
    idx: usize,
    effect: LayerEffect,
    view_box: (f32, f32, f32, f32),
    out: &mut String,
) {
    let (vx, vy, vw, vh) = sanitize_view_box(view_box);
    let blur_pad = if effect.blur_sigma.is_finite() && effect.blur_sigma > 0.0 {
        effect.blur_sigma * 3.0
    } else {
        0.0
    };
    let (morph_pad_x, morph_pad_y) = match effect.morphology {
        Some(m) if m.is_active() => (
            sanitize_coord(m.rx).max(0.0),
            sanitize_coord(m.ry).max(0.0),
        ),
        _ => (0.0, 0.0),
    };
    let (shadow_pad_x, shadow_pad_y) = match effect.drop_shadow {
        Some(sh) if sh.color.a > 0 => {
            let s = if sh.sigma.is_finite() && sh.sigma > 0.0 {
                sh.sigma * 3.0
            } else {
                0.0
            };
            let sp = if effect.shadow_spread.is_finite() && effect.shadow_spread > 0.0 {
                effect.shadow_spread
            } else {
                0.0
            };
            (
                sanitize_coord(sh.dx).abs() + s + sp,
                sanitize_coord(sh.dy).abs() + s + sp,
            )
        }
        _ => (0.0, 0.0),
    };
    let pad_x = blur_pad + morph_pad_x + shadow_pad_x;
    let pad_y = blur_pad + morph_pad_y + shadow_pad_y;
    let clamp_bound = |v: f64| -> f32 {
        if v.is_finite() {
            v.clamp(-f64::from(MAX_SVG_COORD_ABS), f64::from(MAX_SVG_COORD_ABS)) as f32
        } else if v.is_sign_negative() {
            -MAX_SVG_COORD_ABS
        } else if v.is_sign_positive() {
            MAX_SVG_COORD_ABS
        } else {
            0.0
        }
    };
    let x0 = clamp_bound(f64::from(vx) - f64::from(pad_x));
    let x1 = clamp_bound(f64::from(vx) + f64::from(vw) + f64::from(pad_x));
    let y0 = clamp_bound(f64::from(vy) - f64::from(pad_y));
    let y1 = clamp_bound(f64::from(vy) + f64::from(vh) + f64::from(pad_y));
    let fw = (x1 - x0).max(vw);
    let fh = (y1 - y0).max(vh);
    out.push_str("<filter id=\"");
    write_id(prefix, 'f', idx, out);
    out.push_str("\" filterUnits=\"userSpaceOnUse\" x=\"");
    write_f32(out, x0);
    out.push_str("\" y=\"");
    write_f32(out, y0);
    out.push_str("\" width=\"");
    write_f32(out, fw);
    out.push_str("\" height=\"");
    write_f32(out, fh);
    out.push_str("\" color-interpolation-filters=\"sRGB\">");
    let has_fg_morph = effect.morphology.is_some_and(|m| m.is_active());
    let has_fg_blur = effect.blur_sigma > 0.0 && effect.blur_sigma.is_finite();
    let has_spread_shadow = effect.drop_shadow.is_some_and(|sh| sh.color.a > 0)
        && effect.shadow_spread.is_finite()
        && effect.shadow_spread != 0.0;
    if let Some(m) = effect.morphology
        && m.is_active()
    {
        out.push_str("<feMorphology operator=\"");
        out.push_str(m.operator.as_svg_attr());
        out.push_str("\" radius=\"");
        write_f32(out, sanitize_coord(m.rx).max(0.0));
        if (m.rx - m.ry).abs() > 1e-4 {
            out.push(' ');
            write_f32(out, sanitize_coord(m.ry).max(0.0));
        }
        out.push_str(if has_spread_shadow && !has_fg_blur { "\" result=\"_nv_fg\"/>" } else { "\"/>" });
    }
    if has_fg_blur {
        out.push_str("<feGaussianBlur stdDeviation=\"");
        write_f32(out, sanitize_coord(effect.blur_sigma).max(0.0));
        out.push_str(if has_spread_shadow { "\" result=\"_nv_fg\"/>" } else { "\"/>" });
    }
    if let Some(sh) = effect.drop_shadow
        && sh.color.a > 0
    {
        if has_spread_shadow {
            let fg_in = if has_fg_morph || has_fg_blur { "_nv_fg" } else { "SourceGraphic" };
            let sh_in = if has_fg_morph || has_fg_blur { "_nv_fg" } else { "SourceAlpha" };
            let sp = effect.shadow_spread.abs();
            let op = if effect.shadow_spread > 0.0 { "dilate" } else { "erode" };
            out.push_str("<feMorphology in=\"");
            out.push_str(sh_in);
            out.push_str("\" operator=\"");
            out.push_str(op);
            out.push_str("\" radius=\"");
            write_f32(out, sanitize_coord(sp));
            out.push_str("\" result=\"_nv_sp\"/>");
            out.push_str("<feOffset in=\"_nv_sp\" dx=\"");
            write_f32(out, sanitize_coord(sh.dx));
            out.push_str("\" dy=\"");
            write_f32(out, sanitize_coord(sh.dy));
            out.push_str("\" result=\"_nv_off\"/>");
            out.push_str("<feGaussianBlur in=\"_nv_off\" stdDeviation=\"");
            write_f32(out, sanitize_coord(sh.sigma).max(0.0));
            out.push_str("\" result=\"_nv_bl\"/>");
            out.push_str("<feFlood flood-color=\"");
            write_hex_rgb(out, sh.color);
            out.push('"');
            if sh.color.a < 255 {
                out.push_str(" flood-opacity=\"");
                write_f32(out, f32::from(sh.color.a) / 255.0);
                out.push('"');
            }
            out.push_str(" result=\"_nv_fl\"/>");
            out.push_str("<feComposite in=\"_nv_fl\" in2=\"_nv_bl\" operator=\"in\" result=\"_nv_sh\"/>");
            out.push_str("<feMerge><feMergeNode in=\"_nv_sh\"/><feMergeNode in=\"");
            out.push_str(fg_in);
            out.push_str("\"/></feMerge>");
        } else {
            out.push_str("<feDropShadow dx=\"");
            write_f32(out, sanitize_coord(sh.dx));
            out.push_str("\" dy=\"");
            write_f32(out, sanitize_coord(sh.dy));
            out.push_str("\" stdDeviation=\"");
            write_f32(out, sanitize_coord(sh.sigma).max(0.0));
            out.push_str("\" flood-color=\"");
            write_hex_rgb(out, sh.color);
            out.push('"');
            if sh.color.a < 255 {
                out.push_str(" flood-opacity=\"");
                write_f32(out, f32::from(sh.color.a) / 255.0);
                out.push('"');
            }
            out.push_str("/>");
        }
    }
    out.push_str("</filter>");
}

pub(super) fn write_layer_open(
    prefix: &str,
    effect: LayerEffect,
    filter_idx: &mut usize,
    out: &mut String,
) {
    out.push_str("<g");
    if effect.opacity < 1.0 && effect.opacity.is_finite() {
        out.push_str(" opacity=\"");
        write_f32(out, effect.opacity.clamp(0.0, 1.0));
        out.push('"');
    }
    if effect.needs_filter_def() {
        out.push_str(" filter=\"url(#");
        write_id(prefix, 'f', *filter_idx, out);
        out.push_str(")\"");
        *filter_idx += 1;
    }
    out.push('>');
}

fn write_dash_attrs(pairs: &[(f32, f32)], offset: Option<f32>, out: &mut String) {
    if pairs.is_empty() {
        return;
    }
    out.push_str(" stroke-dasharray=\"");
    for (i, &(on, off)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_f32(out, sanitize_coord(on).max(0.0));
        out.push(' ');
        write_f32(out, sanitize_coord(off).max(0.0));
    }
    out.push('"');
    if let Some(off) = offset
        && off.is_finite()
        && off != 0.0
    {
        out.push_str(" stroke-dashoffset=\"");
        write_f32(out, sanitize_coord(off));
        out.push('"');
    }
}

/// Writes one `<path .../>` element (nothing for an empty path) supporting solid, `currentColor`,
/// and gradient paints plus stroke dash attributes.
#[allow(clippy::too_many_arguments)]
pub(super) fn write_full_path_into(
    cmds: impl IntoIterator<Item = VectorPathCmd>,
    fill: Option<Paint>,
    fill_grad_id: Option<usize>,
    stroke: Option<Paint>,
    stroke_grad_id: Option<usize>,
    stroke_width: f32,
    stroke_cap: StrokeCap,
    stroke_join: StrokeJoin,
    fill_rule: FillRule,
    dash_pairs: &[(f32, f32)],
    dash_offset: Option<f32>,
    css_var: bool,
    id_prefix: &str,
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
    if let Some(gid) = fill_grad_id {
        out.push_str(" fill=\"url(#");
        write_id(id_prefix, 'g', gid, out);
        out.push_str(")\"");
    } else {
        match fill {
            Some(paint) => write_paint_attr("fill", "fill-opacity", paint, css_var, out),
            None => out.push_str(" fill=\"none\""),
        }
    }
    if fill_rule == FillRule::EvenOdd {
        out.push_str(" fill-rule=\"evenodd\"");
    }
    if stroke_width.is_finite() && stroke_width > 0.0 && (stroke_grad_id.is_some() || stroke.is_some())
    {
        if let Some(gid) = stroke_grad_id {
            out.push_str(" stroke=\"url(#");
            write_id(id_prefix, 'g', gid, out);
            out.push_str(")\"");
        } else if let Some(paint) = stroke {
            write_paint_attr("stroke", "stroke-opacity", paint, css_var, out);
        }
        out.push_str(" stroke-width=\"");
        write_f32(out, stroke_width);
        out.push_str("\" stroke-linecap=\"");
        out.push_str(stroke_cap.as_svg_attr());
        out.push_str("\" stroke-linejoin=\"");
        out.push_str(stroke_join.as_svg_attr());
        out.push('"');
        write_dash_attrs(dash_pairs, dash_offset, out);
    }
    out.push_str("/>");
}

#[inline]
pub(super) fn resolve_mode(paint: Option<Paint>, mode: PaintEmitMode) -> Option<Paint> {
    match mode {
        PaintEmitMode::Inline(Some(tint)) => paint.map(|p| Paint::Color(p.resolve(Some(tint)))),
        PaintEmitMode::Inline(None) | PaintEmitMode::CssVar => paint,
    }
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
    let vw = if vb.2.is_finite() && vb.2 > 0.0 {
        vb.2
    } else {
        24.0
    };
    let vh = if vb.3.is_finite() && vb.3 > 0.0 {
        vb.3
    } else {
        24.0
    };
    (vx, vy, vw, vh)
}
