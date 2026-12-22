//! Outer and inset CSS `box-shadow` and `BoxShape` shadow emission sharing exact geometry with
//! `nativeview_engine::shape::shadow`.

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::{
    InsetGeometry, MAX_BLUR_SIGMA, OuterShadowGeometry, physical_blur_sigma,
    resolve_inset_geometry, resolve_outer_shadow_geometry,
};
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{
    write_box_shape_subpath, write_fill_attrs, write_num, write_rect_subpath,
    write_rrect_element_open, write_rrect_subpath,
};

/// Interns a deduplicated Gaussian filter `<filter>` for `sigma` with explicit padded region.
///
/// Uses `filterUnits="objectBoundingBox"` with quantized generous margins when `bounds` is
/// non-degenerate so identical-sigma shadows across cards share one `<filter>` definition without
/// clipping blur tails; falls back to `filterUnits="userSpaceOnUse"` for thin/degenerate boxes.
fn intern_gaussian_filter(
    defs: &mut DefRegistry,
    sigma: f32,
    bounds: LayoutRect,
) -> DefId {
    let pad = (sigma * 3.5 + 4.0).min(MAX_BLUR_SIGMA * 4.0);
    if bounds.width >= 4.0
        && bounds.height >= 4.0
        && pad <= bounds.width * 4.0
        && pad <= bounds.height * 4.0
    {
        // Quantize relative margins upward to 25% steps so similarly proportioned boxes share one
        // `<filter>` def while always clearing the 3.5σ tail.
        let px = (((pad / bounds.width) * 4.0).ceil() * 0.25).max(0.25);
        let py = (((pad / bounds.height) * 4.0).ceil() * 0.25).max(0.25);
        defs.intern(DefKind::Filter, "<filter", |out| {
            out.push_str(" x=\"");
            write_num(out, -px);
            out.push_str("\" y=\"");
            write_num(out, -py);
            out.push_str("\" width=\"");
            write_num(out, 1.0 + 2.0 * px);
            out.push_str("\" height=\"");
            write_num(out, 1.0 + 2.0 * py);
            out.push_str("\" color-interpolation-filters=\"sRGB\"><feGaussianBlur stdDeviation=\"");
            write_num(out, sigma);
            out.push_str("\"/></filter>");
        })
    } else {
        defs.intern(DefKind::Filter, "<filter", |out| {
            out.push_str(" filterUnits=\"userSpaceOnUse\" x=\"");
            write_num(out, bounds.x - pad);
            out.push_str("\" y=\"");
            write_num(out, bounds.y - pad);
            out.push_str("\" width=\"");
            write_num(out, bounds.width + 2.0 * pad);
            out.push_str("\" height=\"");
            write_num(out, bounds.height + 2.0 * pad);
            out.push_str("\" color-interpolation-filters=\"sRGB\"><feGaussianBlur stdDeviation=\"");
            write_num(out, sigma);
            out.push_str("\"/></filter>");
        })
    }
}

/// Paints an outer or inset rounded-rect / squircle `box-shadow` matching Skia's geometry.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_box_shadow(
    defs: &mut DefRegistry,
    body: &mut String,
    rect: LayoutRect,
    radius: f32,
    offset_x: f32,
    offset_y: f32,
    radius_sigma_px: f32,
    spread_radius: f32,
    color: ColorRgba,
    border_width: f32,
    inset: bool,
    curve: CornerCurve,
) {
    if color.a == 0 || !radius_sigma_px.is_finite() {
        return;
    }
    let sigma = physical_blur_sigma(radius_sigma_px, 1.0);
    if !inset {
        let Some(OuterShadowGeometry {
            rect: sr,
            radius: clamped_r,
        }) = resolve_outer_shadow_geometry(rect, radius, offset_x, offset_y, spread_radius)
        else {
            return;
        };
        let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, sr));
        write_rrect_element_open(body, sr, clamped_r, curve);
        write_fill_attrs(body, color);
        if let Some(fid) = filter_id {
            body.push_str(" filter=\"");
            fid.write_url(defs.id_prefix(), body);
            body.push('"');
        }
        body.push_str("/>");
        return;
    }

    let capped_sigma = sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA);
    let margin = if sigma.is_some() {
        capped_sigma * 4.0 + 2.0
    } else {
        1.0
    };
    let (inner_rect, inner_r, hole_rect, base_hole_r) = match resolve_inset_geometry(
        rect,
        radius,
        border_width,
        offset_x,
        offset_y,
        radius_sigma_px,
        spread_radius,
        1.0,
        margin,
    ) {
        InsetGeometry::Empty => return,
        InsetGeometry::SolidFill {
            inner_rect,
            inner_radius,
        } => {
            write_rrect_element_open(body, inner_rect, inner_radius, curve);
            write_fill_attrs(body, color);
            body.push_str("/>");
            return;
        }
        InsetGeometry::Ring {
            inner_rect,
            inner_radius,
            hole_rect,
            base_hole_r,
        } => (inner_rect, inner_radius, hole_rect, base_hole_r),
    };

    let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push('>');
        write_rrect_element_open(out, inner_rect, inner_r, curve);
        out.push_str("/></clipPath>");
    });
    let outset = capped_sigma * 4.0 + 4.0;
    let outer_l = inner_rect.x.min(hole_rect.x) - outset;
    let outer_t = inner_rect.y.min(hole_rect.y) - outset;
    let outer_r = (inner_rect.x + inner_rect.width).max(hole_rect.x + hole_rect.width) + outset;
    let outer_b = (inner_rect.y + inner_rect.height).max(hole_rect.y + hole_rect.height) + outset;
    if !outer_l.is_finite()
        || !outer_t.is_finite()
        || !outer_r.is_finite()
        || !outer_b.is_finite()
        || !(outer_r - outer_l).is_finite()
        || !(outer_b - outer_t).is_finite()
    {
        return;
    }
    let clamped_hole_r = base_hole_r
        .min(hole_rect.width * 0.5)
        .min(hole_rect.height * 0.5);
    let hole_curve = if clamped_hole_r > 0.01 {
        curve
    } else {
        CornerCurve::Circular
    };
    let frame_bounds = LayoutRect {
        x: outer_l,
        y: outer_t,
        width: outer_r - outer_l,
        height: outer_b - outer_t,
    };
    let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, frame_bounds));

    body.push_str("<g clip-path=\"");
    clip_id.write_url(defs.id_prefix(), body);
    body.push_str("\"><path d=\"");
    let mut first = true;
    write_rect_subpath(body, outer_l, outer_t, outer_r, outer_b, &mut first);
    write_rrect_subpath(body, hole_rect, clamped_hole_r, hole_curve, &mut first);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_fill_attrs(body, color);
    if let Some(fid) = filter_id {
        body.push_str(" filter=\"");
        fid.write_url(defs.id_prefix(), body);
        body.push('"');
    }
    body.push_str("/></g>");
}

/// Paints an outer or inset [`BoxShape`] shadow using `emit_box_shape` geometry.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_shape_shadow(
    defs: &mut DefRegistry,
    body: &mut String,
    scratch_a: &mut String,
    scratch_b: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    offset_x: f32,
    offset_y: f32,
    radius_sigma_px: f32,
    spread_radius: f32,
    color: ColorRgba,
    border_width: f32,
    inset: bool,
) {
    if !rect.is_finite_non_empty()
        || !offset_x.is_finite()
        || !offset_y.is_finite()
        || !radius_sigma_px.is_finite()
        || !spread_radius.is_finite()
        || !border_width.is_finite()
        || color.a == 0
        || shape.is_none()
    {
        return;
    }
    let sigma = physical_blur_sigma(radius_sigma_px, 1.0);
    let shifted = LayoutRect {
        x: rect.x + offset_x,
        y: rect.y + offset_y,
        width: rect.width,
        height: rect.height,
    };

    if !inset {
        scratch_a.clear();
        let mut first = true;
        if !write_box_shape_subpath(scratch_a, shifted, shape, -spread_radius, &mut first) {
            return;
        }
        let approx_bounds = LayoutRect {
            x: shifted.x - spread_radius.max(0.0),
            y: shifted.y - spread_radius.max(0.0),
            width: (shifted.width + 2.0 * spread_radius.max(0.0)).max(1.0),
            height: (shifted.height + 2.0 * spread_radius.max(0.0)).max(1.0),
        };
        let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, approx_bounds));
        // Match Skia's `ClipOp::Difference` against the shape's interior (`inset = 0`) so outer
        // shadows on transparent or translucent `BoxShape` elements never bleed inside the shape.
        scratch_b.clear();
        let mut first_outer = true;
        let has_cutout = write_box_shape_subpath(scratch_b, rect, shape, 0.0, &mut first_outer);
        let cutout_clip = if has_cutout {
            let capped_sigma = sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA);
            let pad = capped_sigma * 4.0 + 4.0 + spread_radius.abs();
            let cl = rect.x.min(shifted.x) - pad;
            let ct = rect.y.min(shifted.y) - pad;
            let cr = (rect.x + rect.width).max(shifted.x + shifted.width) + pad;
            let cb = (rect.y + rect.height).max(shifted.y + shifted.height) + pad;
            if cl.is_finite() && ct.is_finite() && cr.is_finite() && cb.is_finite() {
                Some(defs.intern(DefKind::Clip, "<clipPath", |out| {
                    out.push_str("><path d=\"");
                    let mut first_c = true;
                    write_rect_subpath(out, cl, ct, cr, cb, &mut first_c);
                    out.push(' ');
                    out.push_str(scratch_b);
                    out.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
                }))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(cid) = cutout_clip {
            body.push_str("<g clip-path=\"");
            cid.write_url(defs.id_prefix(), body);
            body.push_str("\">");
        }
        body.push_str("<path d=\"");
        body.push_str(scratch_a);
        body.push_str("\" fill-rule=\"evenodd\"");
        write_fill_attrs(body, color);
        if let Some(fid) = filter_id {
            body.push_str(" filter=\"");
            fid.write_url(defs.id_prefix(), body);
            body.push('"');
        }
        body.push_str("/>");
        if cutout_clip.is_some() {
            body.push_str("</g>");
        }
        return;
    }

    let bw = border_width.max(0.0);
    scratch_a.clear();
    let mut first_inner = true;
    if !write_box_shape_subpath(scratch_a, rect, shape, bw, &mut first_inner) {
        return;
    }
    scratch_b.clear();
    let mut first_hole = true;
    if !write_box_shape_subpath(scratch_b, shifted, shape, bw + spread_radius, &mut first_hole) {
        body.push_str("<path d=\"");
        body.push_str(scratch_a);
        body.push_str("\" fill-rule=\"evenodd\"");
        write_fill_attrs(body, color);
        body.push_str("/>");
        return;
    }
    let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
        out.push_str("><path d=\"");
        out.push_str(scratch_a);
        out.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
    });
    let capped_sigma = sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA);
    let outset = capped_sigma * 4.0 + 4.0 + spread_radius.abs();
    let outer_l = rect.x.min(shifted.x) - outset;
    let outer_t = rect.y.min(shifted.y) - outset;
    let outer_r = (rect.x + rect.width).max(shifted.x + shifted.width) + outset;
    let outer_b = (rect.y + rect.height).max(shifted.y + shifted.height) + outset;
    if !outer_l.is_finite()
        || !outer_t.is_finite()
        || !outer_r.is_finite()
        || !outer_b.is_finite()
        || !(outer_r - outer_l).is_finite()
        || !(outer_b - outer_t).is_finite()
    {
        return;
    }
    let frame_bounds = LayoutRect {
        x: outer_l,
        y: outer_t,
        width: (outer_r - outer_l).max(1.0),
        height: (outer_b - outer_t).max(1.0),
    };
    let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, frame_bounds));

    body.push_str("<g clip-path=\"");
    clip_id.write_url(defs.id_prefix(), body);
    body.push_str("\"><path d=\"");
    let mut first = true;
    write_rect_subpath(body, outer_l, outer_t, outer_r, outer_b, &mut first);
    body.push(' ');
    body.push_str(scratch_b);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_fill_attrs(body, color);
    if let Some(fid) = filter_id {
        body.push_str(" filter=\"");
        fid.write_url(defs.id_prefix(), body);
        body.push('"');
    }
    body.push_str("/></g>");
}
