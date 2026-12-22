//! SVG `<filter>` graphs for lowered [`FilterStages`] and `<mask>` alpha gradients for scroll
//! [`FadingEdgeExtents`].

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::{FilterStage, FilterStages};
use nativeview_tables::tables::{fading_edge_mask_stops, FadingEdgeExtents};

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{write_alpha, write_hex_rgb, write_num};

/// Interns a deduplicated `<filter>` element implementing every stage in `stages`.
///
/// Uses `color-interpolation-filters="sRGB"` so color matrices, blurs, and drop shadows match
/// Skia and CSS sRGB compositing.
pub(crate) fn intern_filter_stages(
    defs: &mut DefRegistry,
    stages: &FilterStages,
) -> Option<DefId> {
    let slice = stages.as_slice();
    if slice.is_empty() {
        return None;
    }
    // Generous objectBoundingBox filter region so wide blurs and drop shadows on small elements
    // (e.g. glowing dots/halos) are not clipped.
    let outset = stages.paint_outset();
    let (fx, fy, fw, fh) = if outset > 24.0 {
        ("-500%", "-500%", "1100%", "1100%")
    } else if outset > 12.0 {
        ("-200%", "-200%", "500%", "500%")
    } else if outset > 0.0 {
        ("-100%", "-100%", "300%", "300%")
    } else {
        ("-10%", "-10%", "120%", "120%")
    };
    let id = defs.intern(DefKind::Filter, "<filter", |out| {
        out.push_str(" x=\"");
        out.push_str(fx);
        out.push_str("\" y=\"");
        out.push_str(fy);
        out.push_str("\" width=\"");
        out.push_str(fw);
        out.push_str("\" height=\"");
        out.push_str(fh);
        out.push_str("\" color-interpolation-filters=\"sRGB\">");
        let mut prev_res: Option<usize> = None;
        for (i, stage) in slice.iter().enumerate() {
            let write_in = |out: &mut String| {
                out.push_str(" in=\"");
                match prev_res {
                    Some(idx) => {
                        let _ = write!(out, "s{idx}");
                    }
                    None => out.push_str("SourceGraphic"),
                }
                out.push('"');
            };
            match *stage {
                FilterStage::Blur { sigma } => {
                    out.push_str("<feGaussianBlur");
                    write_in(out);
                    out.push_str(" stdDeviation=\"");
                    write_num(out, sigma.max(0.0));
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::Matrix(m) => {
                    out.push_str("<feColorMatrix");
                    write_in(out);
                    out.push_str(" type=\"matrix\" values=\"");
                    for (k, &v) in m.0.iter().enumerate() {
                        if k > 0 {
                            out.push(' ');
                        }
                        write_num(out, v);
                    }
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::DropShadow {
                    dx,
                    dy,
                    sigma,
                    spread,
                    color,
                } => {
                    let c = ColorRgba::from(color);
                    let src_name = prev_res;
                    if spread != 0.0 {
                        let r = spread.abs();
                        out.push_str("<feMorphology");
                        write_in(out);
                        out.push_str(" operator=\"");
                        out.push_str(if spread > 0.0 { "dilate" } else { "erode" });
                        out.push_str("\" radius=\"");
                        write_num(out, r);
                        let _ = write!(out, "\" result=\"sh_m{i}\"/>");
                    }
                    out.push_str("<feGaussianBlur in=\"");
                    if spread != 0.0 {
                        let _ = write!(out, "sh_m{i}");
                    } else if let Some(p) = src_name {
                        let _ = write!(out, "s{p}");
                    } else {
                        out.push_str("SourceAlpha");
                    }
                    out.push_str("\" stdDeviation=\"");
                    write_num(out, sigma.max(0.0));
                    let _ = write!(out, "\" result=\"sh_b{i}\"/>");
                    out.push_str("<feOffset in=\"sh_b");
                    let _ = write!(out, "{i}\" dx=\"");
                    write_num(out, dx);
                    out.push_str("\" dy=\"");
                    write_num(out, dy);
                    let _ = write!(out, "\" result=\"sh_o{i}\"/>");
                    out.push_str("<feFlood flood-color=\"");
                    write_hex_rgb(out, c);
                    out.push('"');
                    if c.a < 255 {
                        out.push_str(" flood-opacity=\"");
                        write_alpha(out, f32::from(c.a) / 255.0);
                        out.push('"');
                    }
                    let _ = write!(out, " result=\"sh_c{i}\"/>");
                    let _ = write!(
                        out,
                        "<feComposite in=\"sh_c{i}\" in2=\"sh_o{i}\" operator=\"in\" result=\"sh_s{i}\"/>"
                    );
                    out.push_str("<feMerge result=\"s");
                    let _ = write!(out, "{i}\"><feMergeNode in=\"sh_s{i}\"/><feMergeNode in=\"");
                    match src_name {
                        Some(p) => {
                            let _ = write!(out, "s{p}");
                        }
                        None => out.push_str("SourceGraphic"),
                    }
                    out.push_str("\"/></feMerge>");
                }
                FilterStage::Morphology { erode, rx, ry } => {
                    out.push_str("<feMorphology");
                    write_in(out);
                    out.push_str(" operator=\"");
                    out.push_str(if erode { "erode" } else { "dilate" });
                    out.push_str("\" radius=\"");
                    write_num(out, rx.max(0.0));
                    out.push(' ');
                    write_num(out, ry.max(0.0));
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::DirectionalBlur { sigma, angle_deg } => {
                    // Standard SVG 1.1 filter primitives cannot rotate intermediate raster planes;
                    // project `sigma` onto the X/Y axes (exact for 0°/90°/180°/270°).
                    let rad = angle_deg.to_radians();
                    let sx = (sigma * rad.cos().abs()).max(0.0);
                    let sy = (sigma * rad.sin().abs()).max(0.0);
                    out.push_str("<feGaussianBlur");
                    write_in(out);
                    out.push_str(" stdDeviation=\"");
                    write_num(out, sx);
                    out.push(' ');
                    write_num(out, sy);
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
            }
            prev_res = Some(i);
        }
        out.push_str("</filter>");
    });
    Some(id)
}

/// Interns up to two `<mask>` definitions (vertical and/or horizontal) implementing
/// [`FadingEdgeExtents`] over `rect` via [`fading_edge_mask_stops`].
pub(crate) fn intern_fading_edge_masks(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    edges: FadingEdgeExtents,
) -> (Option<DefId>, Option<DefId>) {
    if !rect.is_finite_non_empty() || !edges.is_active() {
        return (None, None);
    }
    let vert = fading_edge_mask_stops(edges.top, edges.bottom, rect.height).map(|(pos, alphas)| {
        intern_axis_mask(defs, rect, false, pos, alphas)
    });
    let horiz = fading_edge_mask_stops(edges.left, edges.right, rect.width).map(|(pos, alphas)| {
        intern_axis_mask(defs, rect, true, pos, alphas)
    });
    (vert, horiz)
}

fn intern_axis_mask(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    horizontal: bool,
    pos: [f32; 4],
    alphas: [f32; 4],
) -> DefId {
    let grad = defs.intern(DefKind::Gradient, "<linearGradient", |out| {
        if horizontal {
            out.push_str(" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">");
        } else {
            out.push_str(" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">");
        }
        for i in 0..4 {
            out.push_str("<stop offset=\"");
            write_alpha(out, pos[i]);
            out.push_str("\" stop-color=\"#ffffff\"");
            if alphas[i] < 0.9999 {
                out.push_str(" stop-opacity=\"");
                write_alpha(out, alphas[i]);
                out.push('"');
            }
            out.push_str("/>");
        }
        out.push_str("</linearGradient>");
    });
    defs.intern_with_prefix(DefKind::Mask, "<mask", |out, prefix| {
        out.push_str(" maskUnits=\"userSpaceOnUse\" x=\"");
        write_num(out, rect.x);
        out.push_str("\" y=\"");
        write_num(out, rect.y);
        out.push_str("\" width=\"");
        write_num(out, rect.width);
        out.push_str("\" height=\"");
        write_num(out, rect.height);
        out.push_str("\"><rect x=\"");
        write_num(out, rect.x);
        out.push_str("\" y=\"");
        write_num(out, rect.y);
        out.push_str("\" width=\"");
        write_num(out, rect.width);
        out.push_str("\" height=\"");
        write_num(out, rect.height);
        out.push_str("\" fill=\"");
        grad.write_url(prefix, out);
        out.push_str("\"/></mask>");
    })
}
