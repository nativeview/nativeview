//! Styled SVG borders (`Solid`, `Dashed`, `Dotted`, `Double`, `None`), per-side `BoxBorders`,
//! and decoupled layout-neutral focus rings (`ring-offset`, `ring-offset-color`, `ring-inset`).

use nativeview_abi::ColorRgba;
use nativeview_engine::{
    box_shape_perimeter, emit_box_shape, resolve_dash_pattern, rrect_perimeter, LayoutRect,
    PathVerb,
};
use nativeview_tables::shape::{BoxShape, BoxShapeView, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, DashPattern, OutlineOuterBox, ResolvedBoxBorders, ResolvedRing,
    StrokeCap,
};

use super::defs::DefRegistry;
use super::primitives::{paint_border_rrect, paint_border_shape};
use super::writer::{
    safe_radius, write_box_shape_subpath, write_num, write_rrect_element_open,
    write_stroke_attrs,
};

#[inline]
fn write_dash_attrs(
    out: &mut String,
    width: f32,
    style: BorderStyle,
    perimeter_px: f32,
    dash: Option<DashPattern>,
) {
    let Some(resolved) = resolve_dash_pattern(style, width, perimeter_px, dash) else {
        return;
    };
    let cap_str = match resolved.cap {
        StrokeCap::Butt => "butt",
        StrokeCap::Round => "round",
        StrokeCap::Square => "square",
    };
    let (on, off) = if resolved.on < 1e-3 && resolved.cap != StrokeCap::Butt {
        let eps = 0.01f32.min(resolved.off * 0.5);
        (eps, (resolved.on + resolved.off - eps).max(0.01))
    } else {
        (resolved.on, resolved.off)
    };
    out.push_str(r#" stroke-linecap=""#);
    out.push_str(cap_str);
    out.push_str(r#"" stroke-dasharray=""#);
    write_num(out, on);
    out.push(' ');
    write_num(out, off);
    out.push('"');
}

/// Computes the centerline perimeter of `shape` inset by `inset_px`, delegating analytic shapes
/// directly to [`box_shape_perimeter`].
fn shape_inset_perimeter(shape: &BoxShape, w: f32, h: f32, inset_px: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 || !inset_px.is_finite() {
        return 0.0;
    }
    match shape {
        BoxShape::None => box_shape_perimeter(BoxShapeView::None, w, h),
        BoxShape::Capsule => {
            let mw = (w - 2.0 * inset_px).max(0.0);
            let mh = (h - 2.0 * inset_px).max(0.0);
            box_shape_perimeter(BoxShapeView::Capsule, mw, mh)
        }
        BoxShape::Circle { cx, cy, radius } => {
            let r = (radius.resolve(w.hypot(h) * core::f32::consts::FRAC_1_SQRT_2) - inset_px)
                .max(0.0);
            box_shape_perimeter(
                BoxShapeView::Circle { cx: *cx, cy: *cy, radius: DimCoord::px(r) },
                w,
                h,
            )
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            let rx_m = (rx.resolve(w) - inset_px).max(0.0);
            let ry_m = (ry.resolve(h) - inset_px).max(0.0);
            box_shape_perimeter(
                BoxShapeView::Ellipse {
                    cx: *cx,
                    cy: *cy,
                    rx: DimCoord::px(rx_m),
                    ry: DimCoord::px(ry_m),
                },
                w,
                h,
            )
        }
        BoxShape::Rect { corners } => {
            let mw = (w - 2.0 * inset_px).max(0.0);
            let mh = (h - 2.0 * inset_px).max(0.0);
            let min_dim = w.min(h);
            let shrunk = corners.map(|c| {
                let r = (c.radius.resolve(min_dim) - inset_px).max(0.0);
                CornerSpec::new(DimCoord::px(r), c.kind)
            });
            box_shape_perimeter(BoxShapeView::Rect { corners: shrunk }, mw, mh)
        }
        BoxShape::Inset { top, right, bottom, left, corners } => {
            let iw_outer = (w - left.resolve(w) - right.resolve(w)).max(0.0);
            let ih_outer = (h - top.resolve(h) - bottom.resolve(h)).max(0.0);
            let min_dim = iw_outer.min(ih_outer);
            let iw = (iw_outer - 2.0 * inset_px).max(0.0);
            let ih = (ih_outer - 2.0 * inset_px).max(0.0);
            let shrunk = corners.map(|c| {
                let r = (c.radius.resolve(min_dim) - inset_px).max(0.0);
                CornerSpec::new(DimCoord::px(r), c.kind)
            });
            box_shape_perimeter(BoxShapeView::Rect { corners: shrunk }, iw, ih)
        }
        BoxShape::RoundedPolygon(_) | BoxShape::Path(_) => {
            let mut start = (0.0f32, 0.0f32);
            let mut cur = (0.0f32, 0.0f32);
            let mut open = false;
            let mut total = 0.0f32;
            emit_box_shape(shape, 0.0, 0.0, w, h, inset_px, |v| match v {
                PathVerb::MoveTo(x, y) => {
                    start = (x, y);
                    cur = (x, y);
                    open = true;
                }
                PathVerb::LineTo(x, y) => {
                    total += (x - cur.0).hypot(y - cur.1);
                    cur = (x, y);
                }
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    let mut prev = cur;
                    for step in 1..=4 {
                        let t = step as f32 * 0.25;
                        let mt = 1.0 - t;
                        let px = mt * mt * mt * cur.0
                            + 3.0 * mt * mt * t * c1x
                            + 3.0 * mt * t * t * c2x
                            + t * t * t * x;
                        let py = mt * mt * mt * cur.1
                            + 3.0 * mt * mt * t * c1y
                            + 3.0 * mt * t * t * c2y
                            + t * t * t * y;
                        total += (px - prev.0).hypot(py - prev.1);
                        prev = (px, py);
                    }
                    cur = (x, y);
                }
                PathVerb::Close => {
                    if open {
                        total += (start.0 - cur.0).hypot(start.1 - cur.1);
                        cur = start;
                        open = false;
                    }
                }
            });
            total
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_border_rrect_styled(
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
    curve: CornerCurve,
    style: BorderStyle,
    dash: Option<DashPattern>,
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
            let perimeter = rrect_perimeter(mw, mh, r, curve);
            write_rrect_element_open(out, mid_rect, r, curve);
            out.push_str(r#" fill="none""#);
            write_stroke_attrs(out, color);
            out.push_str(r#" stroke-width=""#);
            write_num(out, width);
            out.push('"');
            write_dash_attrs(out, width, style, perimeter, dash);
            out.push_str("/>");
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_border_shape_styled(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset_px: f32,
    color: ColorRgba,
    style: BorderStyle,
    dash: Option<DashPattern>,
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
            let mid_inset = inset_px + 0.5 * width;
            let mark = out.len();
            out.push_str(r#"<path d=""#);
            if !write_box_shape_subpath(out, rect, shape, mid_inset, &mut true) {
                out.truncate(mark);
                return;
            }
            let perimeter = shape_inset_perimeter(shape, rect.width, rect.height, mid_inset);
            out.push_str(r#"" fill="none""#);
            write_stroke_attrs(out, color);
            out.push_str(r#" stroke-width=""#);
            write_num(out, width);
            out.push('"');
            write_dash_attrs(out, width, style, perimeter, dash);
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
    let shape = shape.filter(|s| !s.is_none());
    let uniform = borders.is_uniform_border();
    let widths = borders.sides.map(|s| if s.style == BorderStyle::None { 0. } else { safe_radius(s.width) });
    let (x, y, w, h) = (rect.x, rect.y, rect.width, rect.height);
    let corners = [(x,y), (x+w,y), (x+w,y+h), (x,y+h)];
    // Extend each shared miter along the ratio of adjacent widths until it reaches
    // a midline. The wedge includes the curved part of each side beyond its straight band.
    let miter = |i: usize| {
        let dx = widths[if i == 0 || i == 3 { 3 } else { 1 }];
        let dy = widths[if i < 2 { 0 } else { 2 }];
        let k = (dx / w).max(dy / h);
        let (x, y) = corners[i];
        if k <= 0.0 { return (x, y); }
        let sx = if i == 0 || i == 3 { 0.5 } else { -0.5 };
        let sy = if i < 2 { 0.5 } else { -0.5 };
        (x + sx * dx / k, y + sy * dy / k)
    };

    for (i, side) in borders.sides.iter().enumerate() {
        let width = widths[i];
        if width == 0. || side.color.a() == 0 {
            continue;
        }
        if !uniform {
            let j = (i+1) % 4;
            let clip = defs.intern(super::defs::DefKind::Clip, "<clipPath", |out| {
                out.push_str("><path d=\"M");
                for (x,y) in [corners[i], corners[j], miter(j), miter(i)] {
                    write_num(out, x);
                    out.push(' ');
                    write_num(out, y);
                    out.push(' ');
                }
                out.push_str("Z\"/></clipPath>");
            });
            out.push_str("<g clip-path=\"");
            clip.write_url(defs.id_prefix(), out);
            out.push_str("\">");
        }
        let color = ColorRgba::from(side.color);
        if let Some(sh) = shape {
            paint_border_shape_styled(defs, out, rect, sh, width, 0.0, color, side.style, borders.dash);
        } else if !uniform && safe_radius(radius) <= 0.01 && matches!(side.style,BorderStyle::Dashed|BorderStyle::Dotted) {
            emit_side_line(out, rect, i, width * 0.5, width, color, side.style, borders.dash);
        } else {
            paint_border_rrect_styled(out, rect, radius, width, color, curve, side.style, borders.dash);
        }
        if uniform { break; }
        out.push_str("</g>");
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_side_line(
    out: &mut String,
    rect: LayoutRect,
    idx: usize,
    offset: f32,
    width: f32,
    color: ColorRgba,
    style: BorderStyle,
    dash: Option<DashPattern>,
) {
    let (lx1, ly1, lx2, ly2, len) = match idx {
        0 => (rect.x, rect.y + offset, rect.x + rect.width, rect.y + offset, rect.width),
        1 => (rect.x + rect.width - offset, rect.y, rect.x + rect.width - offset, rect.y + rect.height, rect.height),
        2 => (rect.x + rect.width, rect.y + rect.height - offset, rect.x, rect.y + rect.height - offset, rect.width),
        _ => (rect.x + offset, rect.y + rect.height, rect.x + offset, rect.y, rect.height),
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
    write_dash_attrs(out, width, style, len, dash);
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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::Rgba;
    use nativeview_tables::tables::ResolvedSideBorder;

    #[test]
    fn uniform_rounded_even_dash_emits_exact_dasharray_and_round_cap() {
        let mut defs = DefRegistry::default();
        let mut out = String::new();
        let side = ResolvedSideBorder {
            width: 2.0,
            color: Rgba::rgb(255, 255, 255),
            style: BorderStyle::Dashed,
        };
        let pattern = DashPattern::rounded_even(6.0, 6.0);
        let borders = ResolvedBoxBorders {
            sides: [side; 4],
            ring: None,
            dash: Some(pattern),
        };
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        paint_box_borders(&mut defs, &mut out, rect, 50.0, &borders, None, CornerCurve::Circular);

        let perim = rrect_perimeter(98.0, 98.0, 49.0, CornerCurve::Circular);
        let resolved = resolve_dash_pattern(BorderStyle::Dashed, 2.0, perim, Some(pattern))
            .expect("resolved dash");
        let mut expected_da = String::from(r#"stroke-dasharray=""#);
        write_num(&mut expected_da, resolved.on);
        expected_da.push(' ');
        write_num(&mut expected_da, resolved.off);
        expected_da.push('"');

        assert!(out.contains(r#"stroke-linecap="round""#), "missing round linecap: {out}");
        assert!(out.contains(&expected_da), "expected {expected_da} in {out}");
    }

    #[test]
    fn square_and_butt_caps_serialize_distinct_linecaps() {
        let mut out_sq = String::new();
        let mut out_butt = String::new();
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 80.0, height: 40.0 };
        paint_border_rrect_styled(
            &mut out_sq,
            rect,
            8.0,
            2.0,
            ColorRgba::WHITE,
            CornerCurve::Circular,
            BorderStyle::Dashed,
            Some(DashPattern::new(8.0, 4.0).cap(StrokeCap::Square)),
        );
        paint_border_rrect_styled(
            &mut out_butt,
            rect,
            8.0,
            2.0,
            ColorRgba::WHITE,
            CornerCurve::Circular,
            BorderStyle::Dashed,
            Some(DashPattern::new(8.0, 4.0).cap(StrokeCap::Butt)),
        );
        assert!(out_sq.contains(r#"stroke-linecap="square""#), "missing square cap: {out_sq}");
        assert!(out_butt.contains(r#"stroke-linecap="butt""#), "missing butt cap: {out_butt}");
    }

    #[test]
    fn inset_shape_percent_corner_radius_resolves_against_outer_box_before_inset() {
        let shape = BoxShape::Inset {
            top: DimCoord::px(10.0),
            right: DimCoord::px(10.0),
            bottom: DimCoord::px(10.0),
            left: DimCoord::px(10.0),
            corners: [CornerSpec::new(DimCoord::pct(25.0), nativeview_tables::shape::CornerKind::Round); 4],
        };
        // Outer inset box is 80x80 (`min_dim = 80`), so 25% = 20px; after `inset_px = 4` the
        // centerline box is 72x72 with `r = 20 - 4 = 16` (NOT `0.25 * 72 - 4 = 14`).
        let got = shape_inset_perimeter(&shape, 100.0, 100.0, 4.0);
        let expected = rrect_perimeter(72.0, 72.0, 16.0, CornerCurve::Circular);
        assert!(
            (got - expected).abs() < 0.05,
            "expected outer-resolved perimeter {expected:.3}, got {got:.3}"
        );
    }
}
