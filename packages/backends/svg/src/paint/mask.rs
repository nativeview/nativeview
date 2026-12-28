//! SVG `<mask>` `<defs>` emission for [`MaskImage`] (`Linear`, `Radial`, `Conic`, `Image`,
//! `Cutout`) supporting both `mask-type:alpha` and `mask-type:luminance`.

use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{GradientStop, LinearGradient};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{MaskImage, MaskImageKind, MaskMode};

use super::defs::{DefId, DefKind, DefRegistry};
use super::gradient::{prepare_stops, write_conic_wedges_from, write_gradient_stops};
use super::writer::{write_box_shape_subpath, write_num, write_scale};

/// Interns a deduplicated luminance `<mask>` punching `shapes` out of `rect`.
///
/// When `clip_to_box` is `false`, expands the `<mask>` bounds and white matte generously past
/// `rect` so outer rings, outlines, and shadows remain visible while still punched through by the
/// black cutout paths.
pub(crate) fn intern_cutout_mask_def<'a>(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    clip_to_box: bool,
    shapes: impl Iterator<Item = &'a BoxShape>,
) -> Option<DefId> {
    if !rect.is_finite_non_empty() {
        return None;
    }
    let pad = if clip_to_box {
        0.0
    } else {
        rect.width.max(rect.height).max(256.0)
    };
    let mx = rect.x - pad;
    let my = rect.y - pad;
    let mw = rect.width + pad * 2.0;
    let mh = rect.height + pad * 2.0;
    let id = defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\" x=\"");
        write_num(out, mx);
        out.push_str("\" y=\"");
        write_num(out, my);
        out.push_str("\" width=\"");
        write_num(out, mw);
        out.push_str("\" height=\"");
        write_num(out, mh);
        out.push_str("\" style=\"mask-type:luminance\"><rect x=\"");
        write_num(out, mx);
        out.push_str("\" y=\"");
        write_num(out, my);
        out.push_str("\" width=\"");
        write_num(out, mw);
        out.push_str("\" height=\"");
        write_num(out, mh);
        out.push_str("\" fill=\"#fff\"/>");
        for shape in shapes {
            let mut first = true;
            let mark = out.len();
            out.push_str("<path d=\"");
            if write_box_shape_subpath(out, rect, shape, 0.0, &mut first) {
                let rule = match shape.fill_rule() {
                    nativeview_tables::ShapeFillRule::NonZero => "nonzero",
                    nativeview_tables::ShapeFillRule::EvenOdd => "evenodd",
                };
                out.push_str("\" fill=\"#000\" fill-rule=\"");
                out.push_str(rule);
                out.push_str("\"/>");
            } else {
                out.truncate(mark);
            }
        }
        out.push_str("</mask>");
    });
    Some(id)
}

/// Interns a deduplicated `<mask>` element in `defs` for `mask` anchored to `rect`.
pub(crate) fn intern_mask_def(
    defs: &mut DefRegistry,
    stop_scratch: &mut Vec<GradientStop>,
    rect: LayoutRect,
    mask: &MaskImage,
) -> Option<DefId> {
    if !rect.is_finite_non_empty() {
        return None;
    }
    if let MaskImageKind::Cutout { shapes, clip_to_box } = &mask.kind {
        return intern_cutout_mask_def(defs, rect, *clip_to_box, shapes.iter());
    }
    let mask_type = match mask.mode {
        MaskMode::Alpha => "alpha",
        MaskMode::Luminance => "luminance",
    };

    let grad_id = match &mask.kind {
        MaskImageKind::Linear { angle_deg, stops } => {
            if stops.is_empty() {
                return None;
            }
            let norm = prepare_stops(stops, stop_scratch);
            let (p0, p1) = LinearGradient::endpoints_for(
                *angle_deg,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
            );
            Some(defs.intern(DefKind::Gradient, "<linearGradient", |out| {
                out.push_str(" gradientUnits=\"userSpaceOnUse\" x1=\"");
                write_num(out, p0.0);
                out.push_str("\" y1=\"");
                write_num(out, p0.1);
                out.push_str("\" x2=\"");
                write_num(out, p1.0);
                out.push_str("\" y2=\"");
                write_num(out, p1.1);
                out.push_str("\">");
                write_gradient_stops(out, norm);
                out.push_str("</linearGradient>");
            }))
        }
        MaskImageKind::Radial {
            cx: center_x,
            cy: center_y,
            rx: radius_x,
            ry: radius_y,
            stops,
        } => {
            if stops.is_empty() {
                return None;
            }
            let cx = rect.x + rect.width * if center_x.is_finite() { *center_x } else { 0.5 };
            let cy = rect.y + rect.height * if center_y.is_finite() { *center_y } else { 0.5 };
            let rx = (if radius_x.is_finite() { radius_x.max(0.0) } else { 1.0 }) * rect.width * 0.5;
            let ry = (if radius_y.is_finite() { radius_y.max(0.0) } else { 1.0 }) * rect.height * 0.5;
            let r = rx.max(ry).max(1e-3);
            let norm = prepare_stops(stops, stop_scratch);
            Some(defs.intern(DefKind::Gradient, "<radialGradient", |out| {
                out.push_str(" gradientUnits=\"userSpaceOnUse\" cx=\"");
                write_num(out, cx);
                out.push_str("\" cy=\"");
                write_num(out, cy);
                out.push_str("\" r=\"");
                write_num(out, r);
                out.push('"');
                if (rx - ry).abs() > 1e-4 && r > 0.0 {
                    out.push_str(" gradientTransform=\"translate(");
                    write_num(out, cx);
                    out.push(' ');
                    write_num(out, cy);
                    out.push_str(") scale(");
                    write_scale(out, rx / r);
                    out.push(' ');
                    write_scale(out, ry / r);
                    out.push_str(") translate(");
                    write_num(out, -cx);
                    out.push(' ');
                    write_num(out, -cy);
                    out.push_str(")\"");
                }
                out.push('>');
                write_gradient_stops(out, norm);
                out.push_str("</radialGradient>");
            }))
        }
        MaskImageKind::Conic { .. } | MaskImageKind::Image { .. } | MaskImageKind::Cutout { .. } => None,
    };

    if let MaskImageKind::Image { uri } = &mask.kind
        && !MaskImage::is_valid_uri(uri)
    {
        return None;
    }

    let mut prefix_buf = [0u8; 64];
    let prefix_raw = defs.id_prefix();
    let prefix_len = prefix_raw.len().min(prefix_buf.len());
    prefix_buf[..prefix_len].copy_from_slice(&prefix_raw.as_bytes()[..prefix_len]);
    let prefix_overflow = (prefix_raw.len() > prefix_buf.len()).then(|| prefix_raw.to_owned());
    let prefix: &str = match prefix_overflow.as_deref() {
        Some(s) => s,
        None => core::str::from_utf8(&prefix_buf[..prefix_len]).unwrap_or(""),
    };
    let id = defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\" x=\"");
        write_num(out, rect.x);
        out.push_str("\" y=\"");
        write_num(out, rect.y);
        out.push_str("\" width=\"");
        write_num(out, rect.width);
        out.push_str("\" height=\"");
        write_num(out, rect.height);
        out.push_str("\" style=\"mask-type:");
        out.push_str(mask_type);
        out.push_str("\">");
        match &mask.kind {
            MaskImageKind::Linear { .. } | MaskImageKind::Radial { .. } => {
                if let Some(gid) = grad_id {
                    out.push_str("<rect x=\"");
                    write_num(out, rect.x);
                    out.push_str("\" y=\"");
                    write_num(out, rect.y);
                    out.push_str("\" width=\"");
                    write_num(out, rect.width);
                    out.push_str("\" height=\"");
                    write_num(out, rect.height);
                    out.push_str("\" fill=\"");
                    gid.write_url(prefix, out);
                    out.push_str("\"/>");
                }
            }
            MaskImageKind::Conic {
                cx: center_x,
                cy: center_y,
                start_angle_rad,
                stops,
            } => {
                let cx = rect.x + rect.width * if center_x.is_finite() { *center_x } else { 0.5 };
                let cy = rect.y + rect.height * if center_y.is_finite() { *center_y } else { 0.5 };
                let start = if start_angle_rad.is_finite() { *start_angle_rad } else { 0.0 };
                write_conic_wedges_from(out, stop_scratch, rect, cx, cy, start, stops);
            }
            MaskImageKind::Image { uri } => {
                out.push_str("<image href=\"");
                write_xml_attr_escaped(out, uri);
                out.push_str("\" x=\"");
                write_num(out, rect.x);
                out.push_str("\" y=\"");
                write_num(out, rect.y);
                out.push_str("\" width=\"");
                write_num(out, rect.width);
                out.push_str("\" height=\"");
                write_num(out, rect.height);
                out.push_str("\" preserveAspectRatio=\"none\"/>");
            }
            MaskImageKind::Cutout { .. } => {}
        }
        out.push_str("</mask>");
    });
    Some(id)
}

fn write_xml_attr_escaped(out: &mut String, s: &str) {
    nativeview_abi::write_xml_escaped(out, s);
}
