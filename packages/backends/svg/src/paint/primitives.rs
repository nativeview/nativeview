//! Rounded-rect and [`BoxShape`] fill and border emitters.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;

use super::defs::{DefId, DefKind, DefRegistry};
use super::gradient::{resolve_background_fill, write_conic_wedges, ResolvedFill};
use super::writer::{
    safe_radius, write_box_shape_subpath, write_fill_attrs, write_num, write_rect_subpath,
    write_rrect_element_open, write_rrect_subpath, write_stroke_attrs,
};

pub(crate) fn paint_fill_rrect(
    body: &mut String,
    rect: LayoutRect,
    radius: f32,
    color: ColorRgba,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || color.a == 0 {
        return;
    }
    write_rrect_element_open(body, rect, radius, curve);
    write_fill_attrs(body, color);
    body.push_str("/>");
}

pub(crate) fn paint_border_rrect(
    body: &mut String,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !width.is_finite() || width <= 0.0 || color.a == 0 {
        return;
    }
    let outer_r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    if width * 2.0 >= rect.width.min(rect.height) {
        write_rrect_element_open(body, rect, outer_r, curve);
        write_fill_attrs(body, color);
        body.push_str("/>");
        return;
    }
    let inner = LayoutRect {
        x: rect.x + width,
        y: rect.y + width,
        width: rect.width - width * 2.0,
        height: rect.height - width * 2.0,
    };
    let inner_r = (outer_r - width).max(0.0);
    body.push_str("<path d=\"");
    let mut first = true;
    write_rrect_subpath(body, rect, outer_r, curve, &mut first);
    write_rrect_subpath(body, inner, inner_r, curve, &mut first);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_fill_attrs(body, color);
    body.push_str("/>");
}

#[inline]
fn vector_fill_rule(shape: &BoxShape) -> &'static str {
    match shape.fill_rule() {
        nativeview_tables::ShapeFillRule::NonZero => "nonzero",
        nativeview_tables::ShapeFillRule::EvenOdd => "evenodd",
    }
}

pub(crate) fn paint_fill_shape(
    body: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    color: ColorRgba,
) {
    if !rect.is_finite_non_empty() || color.a == 0 || shape.is_none() {
        return;
    }
    let mark = body.len();
    body.push_str("<path d=\"");
    let mut first = true;
    if !write_box_shape_subpath(body, rect, shape, 0.0, &mut first) {
        body.truncate(mark);
        return;
    }
    body.push_str("\" fill-rule=\"");
    body.push_str(vector_fill_rule(shape));
    body.push('"');
    write_fill_attrs(body, color);
    body.push_str("/>");
}

/// Interns an even-odd inverse `<clipPath>` covering `[cl, cr] × [ct, cb]` minus `hole_path_d`.
pub(crate) fn intern_inverse_path_clip(
    defs: &mut DefRegistry,
    cl: f32,
    ct: f32,
    cr: f32,
    cb: f32,
    hole_path_d: &str,
) -> Option<DefId> {
    if !(cl.is_finite() && ct.is_finite() && cr.is_finite() && cb.is_finite()) || hole_path_d.is_empty() {
        return None;
    }
    Some(defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push_str("><path d=\"");
        let mut first = true;
        write_rect_subpath(out, cl, ct, cr, cb, &mut first);
        out.push(' ');
        out.push_str(hole_path_d);
        out.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
    }))
}

pub(crate) fn paint_border_shape(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset_px: f32,
    color: ColorRgba,
) {
    if !rect.is_finite_non_empty() || !width.is_finite() || width <= 0.0 || !inset_px.is_finite() || color.a == 0 || shape.is_none() {
        return;
    }
    if inset_px == 0.0 {
        let mut has_outer = false;
        let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
            out.push_str("><path d=\"");
            let mut first = true;
            has_outer = write_box_shape_subpath(out, rect, shape, 0.0, &mut first);
            out.push_str("\" clip-rule=\"");
            out.push_str(vector_fill_rule(shape));
            out.push_str("\"/></clipPath>");
        });
        if !has_outer {
            return;
        }
        emit_clipped_shape_stroke(defs, body, clip_id, rect, shape, width * 2.0, color);
        return;
    }
    if matches!(shape, BoxShape::Path(_)) {
        // `emit_box_shape` ignores `inset_px` for `BoxShape::Path`; stroke instead of self-canceling evenodd.
        if inset_px < 0.0 {
            let pad = (-inset_px + width).max(width) + 4.0;
            let mut has_path = false;
            let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
                out.push_str("><path d=\"");
                let mut first = true;
                write_rect_subpath(out, rect.x - pad, rect.y - pad, rect.x + rect.width + pad, rect.y + rect.height + pad, &mut first);
                has_path = write_box_shape_subpath(out, rect, shape, 0.0, &mut first);
                out.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
            });
            if !has_path {
                return;
            }
            let sw = if (inset_px + width).abs() <= 1e-3 { width * 2.0 } else { width };
            emit_clipped_shape_stroke(defs, body, clip_id, rect, shape, sw, color);
            return;
        }
        let mark = body.len();
        body.push_str("<path d=\"");
        let mut first = true;
        if !write_box_shape_subpath(body, rect, shape, 0.0, &mut first) {
            body.truncate(mark);
            return;
        }
        body.push_str("\" fill=\"none\"");
        write_stroke_attrs(body, color);
        body.push_str(" stroke-width=\"");
        write_num(body, width);
        body.push_str("\" stroke-linejoin=\"round\"/>");
        return;
    }
    let mark = body.len();
    body.push_str("<path d=\"");
    let mut first = true;
    if !write_box_shape_subpath(body, rect, shape, inset_px, &mut first) {
        body.truncate(mark);
        return;
    }
    let _ = write_box_shape_subpath(body, rect, shape, inset_px + width, &mut first);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_fill_attrs(body, color);
    body.push_str("/>");
}

fn emit_clipped_shape_stroke(
    defs: &DefRegistry,
    body: &mut String,
    clip_id: DefId,
    rect: LayoutRect,
    shape: &BoxShape,
    stroke_w: f32,
    color: ColorRgba,
) {
    body.push_str("<g clip-path=\"");
    clip_id.write_url(defs.id_prefix(), body);
    body.push_str("\"><path d=\"");
    let mut first = true;
    let _ = write_box_shape_subpath(body, rect, shape, 0.0, &mut first);
    body.push_str("\" fill=\"none\"");
    write_stroke_attrs(body, color);
    body.push_str(" stroke-width=\"");
    write_num(body, stroke_w);
    body.push_str("\" stroke-linejoin=\"round\"/></g>");
}

pub(crate) fn paint_fill_rrect_gradient(
    defs: &mut DefRegistry,
    stop_scratch: &mut Vec<GradientStop>,
    body: &mut String,
    rect: LayoutRect,
    radius: f32,
    fill: &BackgroundFill,
    curve: CornerCurve,
) {
    match resolve_background_fill(defs, stop_scratch, rect, fill, true) {
        ResolvedFill::None => {}
        ResolvedFill::Solid(c) => paint_fill_rrect(body, rect, radius, c, curve),
        ResolvedFill::Gradient(gid) => {
            write_rrect_element_open(body, rect, radius, curve);
            body.push_str(" fill=\"");
            gid.write_url(defs.id_prefix(), body);
            body.push_str("\"/>");
        }
        ResolvedFill::Conic => {
            if let BackgroundFill::Conic(cg) = fill {
                let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
                    out.push('>');
                    write_rrect_element_open(out, rect, radius, curve);
                    out.push_str("/></clipPath>");
                });
                body.push_str("<g clip-path=\"");
                clip_id.write_url(defs.id_prefix(), body);
                body.push_str("\">");
                write_conic_wedges(body, stop_scratch, rect, cg);
                body.push_str("</g>");
            }
        }
    }
}

pub(crate) fn paint_fill_shape_gradient(
    defs: &mut DefRegistry,
    stop_scratch: &mut Vec<GradientStop>,
    body: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    fill: &BackgroundFill,
) {
    if shape.is_none() {
        return;
    }
    match resolve_background_fill(defs, stop_scratch, rect, fill, false) {
        ResolvedFill::None => {}
        ResolvedFill::Solid(c) => paint_fill_shape(body, rect, shape, c),
        ResolvedFill::Gradient(gid) => {
            let mark = body.len();
            body.push_str("<path d=\"");
            let mut first = true;
            if !write_box_shape_subpath(body, rect, shape, 0.0, &mut first) {
                body.truncate(mark);
                return;
            }
            body.push_str("\" fill-rule=\"");
            body.push_str(vector_fill_rule(shape));
            body.push_str("\" fill=\"");
            gid.write_url(defs.id_prefix(), body);
            body.push_str("\"/>");
        }
        ResolvedFill::Conic => {
            if let BackgroundFill::Conic(cg) = fill {
                let mut has_path = false;
                let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
                    out.push_str("><path d=\"");
                    let mut first = true;
                    has_path = write_box_shape_subpath(out, rect, shape, 0.0, &mut first);
                    out.push_str("\" clip-rule=\"");
                    out.push_str(vector_fill_rule(shape));
                    out.push_str("\"/></clipPath>");
                });
                if !has_path {
                    return;
                }
                body.push_str("<g clip-path=\"");
                clip_id.write_url(defs.id_prefix(), body);
                body.push_str("\">");
                write_conic_wedges(body, stop_scratch, rect, cg);
                body.push_str("</g>");
            }
        }
    }
}
