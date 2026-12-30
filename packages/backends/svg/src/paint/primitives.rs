//! Rounded-rect and [`BoxShape`] fill and border emitters.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;

use super::defs::{DefId, DefKind, DefRegistry};
use super::gradient::{resolve_background_fill, write_conic_wedges, ResolvedFill};
use super::writer::{
    Contour, fill_rule_str, open_ref_group, safe_radius, write_fill_attrs,
    write_num, write_rect_subpath, write_ref_attr, write_rrect_element_open, write_rrect_subpath,
    write_stroke_attrs,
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

/// Interns the `<clipPath>` of a rounded rect; an empty rect clips everything.
pub(crate) fn intern_rrect_clip(defs: &mut DefRegistry, rect: LayoutRect, radius: f32, curve: CornerCurve) -> DefId {
    defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push('>');
        write_rrect_element_open(out, if rect.is_finite_non_empty() { rect } else { LayoutRect::default() }, radius, curve);
        out.push_str("/></clipPath>");
    })
}

/// Interns the clip and reports whether it contains a contour. An empty clip hides everything.
pub(super) fn intern_shape_clip(defs: &mut DefRegistry, path: Contour<'_>) -> (DefId, bool) {
    intern_path_clip(defs, path.shape, |out| { path.write(out, &mut true); })
}

pub(super) fn intern_path_clip(defs: &mut DefRegistry, shape: &BoxShape, write: impl FnOnce(&mut String)) -> (DefId, bool) {
    let mut has_contour = false;
    let id = defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push_str("><path d=\"");
        let mark = out.len();
        write(out);
        has_contour = out.len() > mark;
        if !has_contour {
            out.push_str("M0 0");
        }
        out.push_str("\" clip-rule=\"");
        out.push_str(fill_rule_str(shape));
        out.push_str("\"/></clipPath>");
    });
    (id, has_contour)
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

pub(super) fn paint_border_shape(
    buffers: &mut super::SvgDocumentBuffers,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset: f32,
    color: ColorRgba,
) {
    if !rect.is_finite_non_empty() || !width.is_finite() || width <= 0.0 || !inset.is_finite() || color.a == 0 || shape.is_none() {
        return;
    }
    let (defs, out) = (&mut buffers.defs, &mut buffers.body);
    let path = buffers.polygons.contour(rect, shape, inset);
    // Paths ignore insets. Keep either the inner or outer half of the stroke instead.
    let clip = if inset == 0.0 {
        let (id, true) = intern_shape_clip(defs, path) else { return };
        Some(id)
    } else if !matches!(shape, BoxShape::Path(_)) {
        let mark = out.len();
        out.push_str("<path d=\"");
        let mut first = true;
        if !path.write(out, &mut first) { out.truncate(mark); return; }
        buffers.polygons.contour(rect, shape, inset + width).write(out, &mut first);
        out.push_str("\" fill-rule=\"evenodd\"");
        write_fill_attrs(out, color);
        out.push_str("/>");
        return;
    } else if inset < 0.0 {
        let pad = width - inset + 4.0;
        buffers.path_scratch_a.clear();
        path.write(&mut buffers.path_scratch_a, &mut true);
        let Some(id) = intern_inverse_path_clip(defs, rect.x - pad, rect.y - pad,
            rect.x + rect.width + pad, rect.y + rect.height + pad, &buffers.path_scratch_a) else { return };
        Some(id)
    } else {
        None
    };
    if let Some(id) = clip { open_ref_group(out, defs.id_prefix(), "clip-path", id); }
    let mark = out.len();
    out.push_str("<path d=\"");
    if !path.write(out, &mut true) { out.truncate(mark); return; }
    out.push_str("\" fill=\"none\"");
    write_stroke_attrs(out, color);
    out.push_str(" stroke-width=\"");
    let half = inset == 0.0 || (inset < 0.0 && (inset + width).abs() <= 1e-3);
    write_num(out, if half { width * 2.0 } else { width });
    out.push_str("\" stroke-linejoin=\"round\"/>");
    if clip.is_some() { out.push_str("</g>"); }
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
            write_ref_attr(body, defs.id_prefix(), "fill", gid);
            body.push_str("/>");
        }
        ResolvedFill::Conic => {
            if let BackgroundFill::Conic(cg) = fill {
                let clip_id = intern_rrect_clip(defs, rect, radius, curve);
                open_ref_group(body, defs.id_prefix(), "clip-path", clip_id);
                write_conic_wedges(body, stop_scratch, rect, cg);
                body.push_str("</g>");
            }
        }
    }
}

pub(super) fn paint_fill_shape(
    defs: &mut DefRegistry,
    stop_scratch: &mut Vec<GradientStop>,
    body: &mut String,
    path: Contour<'_>,
    fill: &BackgroundFill,
) {
    let rect = path.rect;
    let resolved = resolve_background_fill(defs, stop_scratch, rect, fill, false);
    match resolved {
        ResolvedFill::None => {}
        ResolvedFill::Solid(_) | ResolvedFill::Gradient(_) => {
            let mark = body.len();
            body.push_str("<path d=\"");
            if !path.write(body, &mut true) {
                body.truncate(mark);
                return;
            }
            body.push_str("\" fill-rule=\"");
            body.push_str(fill_rule_str(path.shape));
            body.push('"');
            if let ResolvedFill::Solid(c) = resolved { write_fill_attrs(body, c); }
            if let ResolvedFill::Gradient(id) = resolved { write_ref_attr(body, defs.id_prefix(), "fill", id); }
            body.push_str("/>");
        }
        ResolvedFill::Conic => {
            if let BackgroundFill::Conic(cg) = fill {
                let (clip_id, true) = intern_shape_clip(defs, path) else { return };
                open_ref_group(body, defs.id_prefix(), "clip-path", clip_id);
                write_conic_wedges(body, stop_scratch, rect, cg);
                body.push_str("</g>");
            }
        }
    }
}
