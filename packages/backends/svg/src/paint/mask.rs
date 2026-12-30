//! SVG `<mask>` `<defs>` emission for [`MaskImage`] (`Linear`, `Radial`, `Conic`, `Image`,
//! `Cutout`) supporting both `mask-type:alpha` and `mask-type:luminance`.

use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{GradientStop, LinearGradient};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{MaskImage, MaskImageKind, MaskMode};

use super::defs::{DefId, DefKind, DefRegistry};
use super::gradient::{ResolvedFill, linear_fill, prepare_stops, radial_fill, write_conic_wedges_from};
use super::writer::{
    fill_rule_str, write_box_shape_subpath, write_fill_attrs, write_rect_attrs, write_ref_attr, xml_char,
};
use nativeview_abi::num::finite_or_f32;

/// The region outside of which the cutout mask of `rect` hides everything. Unless it clips to the
/// box, it reaches generously past `rect` for outer rings, outlines, and shadows.
pub(super) fn cutout_region(rect: LayoutRect, clip_to_box: bool) -> LayoutRect {
    super::filter::expanded(rect, if clip_to_box { 0.0 } else { rect.width.max(rect.height).max(256.0) })
}

/// The region outside of which `mask`, anchored to `rect`, hides everything.
pub(super) fn mask_region(rect: LayoutRect, mask: &MaskImage) -> LayoutRect {
    match mask.kind {
        MaskImageKind::Cutout { clip_to_box, .. } => cutout_region(rect, clip_to_box),
        _ => rect,
    }
}

/// Interns a deduplicated luminance `<mask>` punching `shapes` out of `rect`.
pub(crate) fn intern_cutout_mask_def<'a>(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    clip_to_box: bool,
    shapes: impl Iterator<Item = &'a BoxShape>,
) -> Option<DefId> {
    if !rect.is_finite_non_empty() {
        return None;
    }
    let bounds = cutout_region(rect, clip_to_box);
    let id = defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, bounds);
        out.push_str(" style=\"mask-type:luminance\"><rect");
        write_rect_attrs(out, bounds);
        out.push_str(" fill=\"#fff\"/>");
        for shape in shapes {
            let mut first = true;
            let mark = out.len();
            out.push_str("<path d=\"");
            if write_box_shape_subpath(out, rect, shape, 0.0, &mut first) {
                out.push_str("\" fill=\"#000\" fill-rule=\"");
                out.push_str(fill_rule_str(shape));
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

    let fill = match &mask.kind {
        MaskImageKind::Linear { angle_deg, stops } => {
            let norm = prepare_stops(stops, stop_scratch);
            let (p0, p1) = LinearGradient::endpoints_for(*angle_deg, rect.x, rect.y, rect.width, rect.height);
            linear_fill(defs, norm, p0, p1, false)
        }
        MaskImageKind::Radial { cx, cy, rx, ry, stops } => {
            let cx = rect.x + rect.width * finite_or_f32(*cx, 0.5);
            let cy = rect.y + rect.height * finite_or_f32(*cy, 0.5);
            let rx = finite_or_f32(*rx, 1.).max(0.) * rect.width * 0.5;
            let ry = finite_or_f32(*ry, 1.).max(0.) * rect.height * 0.5;
            radial_fill(defs, prepare_stops(stops, stop_scratch), (cx, cy, rx, ry), false)
        }
        MaskImageKind::Conic { stops, .. } => match stops.as_ref() {
            [] => return None,
            [stop] => ResolvedFill::Solid(stop.color),
            _ => ResolvedFill::Conic,
        },
        MaskImageKind::Image { uri } if MaskImage::is_valid_uri(uri) && uri.chars().all(xml_char) => {
            ResolvedFill::None
        }
        MaskImageKind::Image { .. } | MaskImageKind::Cutout { .. } => return None,
    };
    if fill == ResolvedFill::None && !matches!(mask.kind, MaskImageKind::Image { .. }) {
        return None;
    }
    Some(defs.intern_with_prefix(DefKind::Mask, "<mask", |out, prefix| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, rect);
        out.push_str(" style=\"mask-type:");
        out.push_str(mask_type);
        out.push_str("\">");
        match (&mask.kind, fill) {
            (MaskImageKind::Image { uri }, _) => {
                out.push_str("<image href=\"");
                nativeview_abi::codec::html_entity::write_xml_escaped(out, uri);
                out.push('"');
                write_rect_attrs(out, rect);
                out.push_str(" preserveAspectRatio=\"none\"/>");
            }
            (MaskImageKind::Conic { cx, cy, start_angle_rad, stops }, ResolvedFill::Conic) => {
                let x = rect.x + rect.width * finite_or_f32(*cx, 0.5);
                let y = rect.y + rect.height * finite_or_f32(*cy, 0.5);
                let start = finite_or_f32(*start_angle_rad, 0.0);
                write_conic_wedges_from(out, stop_scratch, rect, x, y, start, stops);
            }
            (_, ResolvedFill::Solid(color)) => {
                out.push_str("<rect");
                write_rect_attrs(out, rect);
                write_fill_attrs(out, color);
                out.push_str("/>");
            }
            (_, ResolvedFill::Gradient(id)) => {
                out.push_str("<rect");
                write_rect_attrs(out, rect);
                write_ref_attr(out, prefix, "fill", id);
                out.push_str("/>");
            }
            _ => {}
        }
        out.push_str("</mask>");
    }))
}
