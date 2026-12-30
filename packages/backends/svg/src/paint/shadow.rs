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
use super::filter::expanded;
use super::primitives::{intern_inverse_path_clip, intern_rrect_clip};
use super::writer::{
    open_ref_group, write_box_shape_subpath, write_fill_attrs, write_num, write_rect_attrs,
    write_rect_subpath, write_ref_attr, write_rrect_element_open, write_rrect_subpath,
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
    let relative = bounds.width.min(bounds.height) >= 4.0 && pad <= bounds.width.min(bounds.height) * 4.0;
    let region = if relative {
        // Quantize relative margins upward to 25% steps so similarly proportioned boxes share one
        // `<filter>` def while always clearing the 3.5σ tail.
        let margin = |size: f32| (((pad / size) * 4.0).ceil() * 0.25).max(0.25);
        let (x, y) = (margin(bounds.width), margin(bounds.height));
        LayoutRect { x: -x, y: -y, width: 1.0 + 2.0 * x, height: 1.0 + 2.0 * y }
    } else {
        expanded(bounds, pad)
    };
    defs.intern(DefKind::Filter, "<filter", |out| {
        if !relative {
            out.push_str(" filterUnits=\"userSpaceOnUse\"");
        }
        write_rect_attrs(out, region);
        out.push_str(" color-interpolation-filters=\"sRGB\"><feGaussianBlur stdDeviation=\"");
        write_num(out, sigma);
        out.push_str("\"/></filter>");
    })
}

/// Writes the fill and blur of a shadow.
fn write_shadow_attrs(body: &mut String, defs: &DefRegistry, color: ColorRgba, blur: Option<DefId>) {
    write_fill_attrs(body, color);
    if let Some(blur) = blur {
        write_ref_attr(body, defs.id_prefix(), "filter", blur);
    }
}

/// The box around `a` and `b`, `outset` larger on every side, unless it is not finite.
fn frame_around(a: LayoutRect, b: LayoutRect, outset: f32) -> Option<LayoutRect> {
    let (x, y) = (a.x.min(b.x) - outset, a.y.min(b.y) - outset);
    let (right, bottom) = ((a.x + a.width).max(b.x + b.width) + outset, (a.y + a.height).max(b.y + b.height) + outset);
    let frame = LayoutRect { x, y, width: right - x, height: bottom - y };
    frame.is_finite().then_some(frame)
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
        write_shadow_attrs(body, defs, color, filter_id);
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

    let clip_id = intern_rrect_clip(defs, inner_rect, inner_r, curve);
    let Some(frame) = frame_around(inner_rect, hole_rect, capped_sigma * 4.0 + 4.0) else { return };
    let clamped_hole_r = base_hole_r
        .min(hole_rect.width * 0.5)
        .min(hole_rect.height * 0.5);
    let hole_curve = if clamped_hole_r > 0.01 {
        curve
    } else {
        CornerCurve::Circular
    };
    let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, frame));

    open_ref_group(body, defs.id_prefix(), "clip-path", clip_id);
    body.push_str("<path d=\"");
    let mut first = true;
    write_rect_subpath(body, frame.x, frame.y, frame.x + frame.width, frame.y + frame.height, &mut first);
    write_rrect_subpath(body, hole_rect, clamped_hole_r, hole_curve, &mut first);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_shadow_attrs(body, defs, color, filter_id);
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
        if !write_box_shape_subpath(scratch_a, shifted, shape, -spread_radius, &mut true) {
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
        let cutout_clip = if write_box_shape_subpath(scratch_b, rect, shape, 0.0, &mut true) {
            let pad = sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA) * 4.0 + 4.0 + spread_radius.abs();
            intern_inverse_path_clip(
                defs,
                rect.x.min(shifted.x) - pad,
                rect.y.min(shifted.y) - pad,
                (rect.x + rect.width).max(shifted.x + shifted.width) + pad,
                (rect.y + rect.height).max(shifted.y + shifted.height) + pad,
                scratch_b,
            )
        } else {
            None
        };
        if let Some(cid) = cutout_clip {
            open_ref_group(body, defs.id_prefix(), "clip-path", cid);
        }
        body.push_str("<path d=\"");
        body.push_str(scratch_a);
        body.push_str("\" fill-rule=\"evenodd\"");
        write_shadow_attrs(body, defs, color, filter_id);
        body.push_str("/>");
        if cutout_clip.is_some() {
            body.push_str("</g>");
        }
        return;
    }

    let bw = border_width.max(0.0);
    scratch_a.clear();
    if !write_box_shape_subpath(scratch_a, rect, shape, bw, &mut true) {
        return;
    }
    scratch_b.clear();
    if !write_box_shape_subpath(scratch_b, shifted, shape, bw + spread_radius, &mut true) {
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
    let Some(frame) = frame_around(rect, shifted, outset) else { return };
    let filter_id = sigma.map(|s| intern_gaussian_filter(defs, s, frame));

    open_ref_group(body, defs.id_prefix(), "clip-path", clip_id);
    body.push_str("<path d=\"");
    let mut first = true;
    write_rect_subpath(body, frame.x, frame.y, frame.x + frame.width, frame.y + frame.height, &mut first);
    body.push(' ');
    body.push_str(scratch_b);
    body.push_str("\" fill-rule=\"evenodd\"");
    write_shadow_attrs(body, defs, color, filter_id);
    body.push_str("/></g>");
}
