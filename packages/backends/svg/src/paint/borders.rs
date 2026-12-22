//! Styled SVG borders (`Solid`, `Dashed`, `Dotted`, `Double`, `None`), per-side `BoxBorders`,
//! and decoupled layout-neutral focus rings (`ring-offset`, `ring-offset-color`, `ring-inset`).

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, OutlineOuterBox, ResolvedBoxBorders, ResolvedRing,
};

use super::defs::DefRegistry;
use super::primitives::{paint_border_rrect, paint_border_shape};
use super::writer::{
    safe_radius, write_box_shape_subpath, write_fill_attrs, write_num, write_rrect_element_open,
    write_stroke_attrs,
};

#[inline]
fn write_dash_attrs(out: &mut String, width: f32, style: BorderStyle) {
    match style {
        BorderStyle::Dashed => {
            out.push_str(r#" stroke-dasharray=""#);
            write_num(out, (width * 3.0).max(3.0));
            out.push(' ');
            write_num(out, (width * 2.0).max(2.0));
            out.push('"');
        }
        BorderStyle::Dotted => {
            out.push_str(r#" stroke-linecap="round" stroke-dasharray="0.01 "#);
            write_num(out, (width * 2.0).max(2.0));
            out.push('"');
        }
        _ => {}
    }
}

pub(crate) fn paint_border_rrect_styled(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
    curve: CornerCurve,
    style: BorderStyle,
) {
    if !rect.is_finite_non_empty() || !width.is_finite() || width <= 0.0 || color.a == 0 {
        return;
    }
    match style {
        BorderStyle::None => {}
        BorderStyle::Solid => paint_border_rrect(out, rect, radius, width, color, curve),
        BorderStyle::Double => {
            if width < 1.5 {
                paint_border_rrect(out, rect, radius, width, color, curve);
                return;
            }
            let band = width / 3.0;
            paint_border_rrect(out, rect, radius, band, color, curve);
            let inset = width - band;
            let iw = rect.width - 2.0 * inset;
            let ih = rect.height - 2.0 * inset;
            if iw > 0.0 && ih > 0.0 {
                paint_border_rrect(
                    out,
                    LayoutRect { x: rect.x + inset, y: rect.y + inset, width: iw, height: ih },
                    (safe_radius(radius) - inset).max(0.0),
                    band,
                    color,
                    curve,
                );
            }
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let half = width * 0.5;
            let mw = (rect.width - width).max(0.0);
            let mh = (rect.height - width).max(0.0);
            if mw <= 0.0 || mh <= 0.0 {
                paint_border_rrect(out, rect, radius, width, color, curve);
                return;
            }
            let mid_rect = LayoutRect { x: rect.x + half, y: rect.y + half, width: mw, height: mh };
            let r = (safe_radius(radius) - half).max(0.0);
            write_rrect_element_open(out, mid_rect, r, curve);
            out.push_str(r#" fill="none""#);
            write_stroke_attrs(out, color);
            out.push_str(r#" stroke-width=""#);
            write_num(out, width);
            out.push('"');
            write_dash_attrs(out, width, style);
            out.push_str("/>");
        }
    }
}

pub(crate) fn paint_border_shape_styled(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset_px: f32,
    color: ColorRgba,
    style: BorderStyle,
) {
    if !rect.is_finite_non_empty()
        || !width.is_finite()
        || width <= 0.0
        || !inset_px.is_finite()
        || color.a == 0
        || shape.is_none()
    {
        return;
    }
    match style {
        BorderStyle::None => {}
        BorderStyle::Solid => paint_border_shape(defs, out, rect, shape, width, inset_px, color),
        BorderStyle::Double => {
            if width < 1.5 {
                paint_border_shape(defs, out, rect, shape, width, inset_px, color);
                return;
            }
            let band = width / 3.0;
            paint_border_shape(defs, out, rect, shape, band, inset_px, color);
            paint_border_shape(defs, out, rect, shape, band, inset_px + width - band, color);
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let mut d = String::new();
            let mut first = true;
            write_box_shape_subpath(&mut d, rect, shape, inset_px + 0.5 * width, &mut first);
            if d.is_empty() {
                return;
            }
            out.push_str(r#"<path d=""#);
            out.push_str(&d);
            out.push_str(r#"" fill="none""#);
            write_stroke_attrs(out, color);
            out.push_str(r#" stroke-width=""#);
            write_num(out, width);
            out.push('"');
            write_dash_attrs(out, width, style);
            out.push_str("/>");
        }
    }
}

pub(crate) fn paint_box_borders(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !borders.has_visible_border() {
        return;
    }
    let s0 = borders.sides[0];
    if borders.sides[1] == s0 && borders.sides[2] == s0 && borders.sides[3] == s0 {
        let col = ColorRgba::from(s0.color);
        if let Some(sh) = shape.filter(|s| !s.is_none()) {
            paint_border_shape_styled(defs, out, rect, sh, s0.width, 0.0, col, s0.style);
        } else {
            paint_border_rrect_styled(out, rect, radius, s0.width, col, curve, s0.style);
        }
        return;
    }
    let [wt, wr, wb, wl] =
        borders.sides.map(|s| if s.style == BorderStyle::None { 0.0 } else { s.width });
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.width;
    let y1 = rect.y + rect.height;
    let ix0 = (x0 + wl).min(x1);
    let ix1 = (x1 - wr).max(x0);
    let iy0 = (y0 + wt).min(y1);
    let iy1 = (y1 - wb).max(y0);

    for (idx, side) in borders.sides.iter().enumerate() {
        if side.width <= 0.0 || side.color.a() == 0 || side.style == BorderStyle::None {
            continue;
        }
        let col = ColorRgba::from(side.color);
        match side.style {
            BorderStyle::Solid => {
                let pts: [(f32, f32); 4] = match idx {
                    0 => [(x0, y0), (x1, y0), (ix1, iy0), (ix0, iy0)],
                    1 => [(x1, y0), (x1, y1), (ix1, iy1), (ix1, iy0)],
                    2 => [(x1, y1), (x0, y1), (ix0, iy1), (ix1, iy1)],
                    _ => [(x0, y1), (x0, y0), (ix0, iy0), (ix0, iy1)],
                };
                out.push_str(r#"<polygon points=""#);
                for (k, (px, py)) in pts.iter().enumerate() {
                    if k > 0 {
                        out.push(' ');
                    }
                    write_num(out, *px);
                    out.push(',');
                    write_num(out, *py);
                }
                out.push('"');
                write_fill_attrs(out, col);
                out.push_str("/>");
            }
            BorderStyle::Double => {
                let band = (side.width / 3.0).max(0.5);
                for off in [band * 0.5, side.width - band * 0.5] {
                    emit_side_line(out, rect, idx, off, band, col, BorderStyle::Solid);
                }
            }
            BorderStyle::Dashed | BorderStyle::Dotted => {
                emit_side_line(out, rect, idx, side.width * 0.5, side.width, col, side.style);
            }
            BorderStyle::None => {}
        }
    }
}

fn emit_side_line(
    out: &mut String,
    rect: LayoutRect,
    idx: usize,
    offset: f32,
    width: f32,
    color: ColorRgba,
    style: BorderStyle,
) {
    let (lx1, ly1, lx2, ly2) = match idx {
        0 => (rect.x, rect.y + offset, rect.x + rect.width, rect.y + offset),
        1 => (rect.x + rect.width - offset, rect.y, rect.x + rect.width - offset, rect.y + rect.height),
        2 => (rect.x, rect.y + rect.height - offset, rect.x + rect.width, rect.y + rect.height - offset),
        _ => (rect.x + offset, rect.y, rect.x + offset, rect.y + rect.height),
    };
    out.push_str(r#"<line x1=""#);
    write_num(out, lx1);
    out.push_str(r#"" y1=""#);
    write_num(out, ly1);
    out.push_str(r#"" x2=""#);
    write_num(out, lx2);
    out.push_str(r#"" y2=""#);
    write_num(out, ly2);
    out.push('"');
    write_stroke_attrs(out, color);
    out.push_str(r#" stroke-width=""#);
    write_num(out, width);
    out.push('"');
    write_dash_attrs(out, width, style);
    out.push_str("/>");
}

pub(crate) fn paint_focus_ring(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    ring: ResolvedRing,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !ring.width.is_finite() || ring.width <= 0.0 || ring.color.a() == 0 {
        return;
    }
    let offset = if ring.offset_width.is_finite() && ring.offset_width > 0.0 {
        ring.offset_width
    } else {
        0.0
    };
    let ring_col = ColorRgba::from(ring.color);
    let offset_col = ColorRgba::from(ring.offset_color);

    if let Some(sh) = shape.filter(|s| !s.is_none()) {
        if ring.inset {
            if offset > 0.0 && offset_col.a > 0 {
                paint_border_shape(defs, out, rect, sh, offset, 0.0, offset_col);
            }
            paint_border_shape(defs, out, rect, sh, ring.width, offset, ring_col);
        } else {
            if offset > 0.0 && offset_col.a > 0 {
                paint_border_shape(defs, out, rect, sh, offset, -offset, offset_col);
            }
            paint_border_shape(defs, out, rect, sh, ring.width, -(offset + ring.width), ring_col);
        }
        return;
    }

    if ring.inset {
        if offset > 0.0 && offset_col.a > 0 {
            paint_border_rrect(out, rect, radius, offset, offset_col, curve);
        }
        let iw = rect.width - 2.0 * offset;
        let ih = rect.height - 2.0 * offset;
        if iw > 0.0 && ih > 0.0 {
            paint_border_rrect(
                out,
                LayoutRect { x: rect.x + offset, y: rect.y + offset, width: iw, height: ih },
                (safe_radius(radius) - offset).max(0.0),
                ring.width,
                ring_col,
                curve,
            );
        }
    } else {
        if offset > 0.0
            && offset_col.a > 0
            && let Some(ob) = OutlineOuterBox::compute(rect.x, rect.y, rect.width, rect.height, radius, offset, 0.0)
        {
            paint_border_rrect(
                out,
                LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height },
                ob.outer_radius,
                ob.stroke_width,
                offset_col,
                curve,
            );
        }
        if let Some(ob) = OutlineOuterBox::compute(rect.x, rect.y, rect.width, rect.height, radius, ring.width, offset) {
            paint_border_rrect(
                out,
                LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height },
                ob.outer_radius,
                ob.stroke_width,
                ring_col,
                curve,
            );
        }
    }
}
