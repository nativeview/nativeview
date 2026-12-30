//! Styled SVG borders (`Solid`, `Dashed`, `Dotted`, `Double`, `None`), per-side `BoxBorders`,
//! and decoupled layout-neutral focus rings (`ring-offset`, `ring-offset-color`, `ring-inset`).

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::ContinuousCornerParams;
use nativeview_engine::{
    box_shape_perimeter, emit_box_shape, resolve_dash_pattern, rrect_perimeter, LayoutRect,
    PathVerb,
};
use nativeview_tables::shape::{BoxShape, BoxShapeView, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, DashPattern, OutlineOuterBox, ResolvedBoxBorders, ResolvedRing,
    StrokeCap,
};

use super::defs::{DefKind, DefRegistry};
use super::primitives::{paint_border_rrect, paint_border_shape};
use super::writer::{
    box_shape_bounds, fill_rule_str, open_clip_group, safe_radius, write_asymmetric_rrect_subpath,
    write_box_shape_subpath, write_fill_attrs, write_num, write_path_verb, write_rect_subpath,
    write_rrect_element_open, write_rrect_subpath, write_stroke_attrs,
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
    let shrink = |corners: [CornerSpec; 4], min_dim: f32| {
        corners.map(|c| CornerSpec::new(DimCoord::px((c.radius.resolve(min_dim) - inset_px).max(0.0)), c.kind))
    };
    match shape {
        BoxShape::None => box_shape_perimeter(BoxShapeView::None, w, h),
        BoxShape::Capsule => box_shape_perimeter(BoxShapeView::Capsule, (w - 2.0 * inset_px).max(0.0), (h - 2.0 * inset_px).max(0.0)),
        BoxShape::Circle { cx, cy, radius } => {
            let r = (radius.resolve(w.hypot(h) * core::f32::consts::FRAC_1_SQRT_2) - inset_px).max(0.0);
            box_shape_perimeter(BoxShapeView::Circle { cx: *cx, cy: *cy, radius: DimCoord::px(r) }, w, h)
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            let (rx_m, ry_m) = ((rx.resolve(w) - inset_px).max(0.0), (ry.resolve(h) - inset_px).max(0.0));
            box_shape_perimeter(BoxShapeView::Ellipse { cx: *cx, cy: *cy, rx: DimCoord::px(rx_m), ry: DimCoord::px(ry_m) }, w, h)
        }
        BoxShape::Rect { corners } => box_shape_perimeter(
            BoxShapeView::Rect { corners: shrink(*corners, w.min(h)) },
            (w - 2.0 * inset_px).max(0.0),
            (h - 2.0 * inset_px).max(0.0),
        ),
        BoxShape::Inset { top, right, bottom, left, corners } => {
            let (iw_o, ih_o) = ((w - left.resolve(w) - right.resolve(w)).max(0.0), (h - top.resolve(h) - bottom.resolve(h)).max(0.0));
            box_shape_perimeter(
                BoxShapeView::Rect { corners: shrink(*corners, iw_o.min(ih_o)) },
                (iw_o - 2.0 * inset_px).max(0.0),
                (ih_o - 2.0 * inset_px).max(0.0),
            )
        }
        BoxShape::RoundedPolygon(_) | BoxShape::Path(_) => {
            let (mut start, mut cur, mut open, mut total) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), false, 0.0f32);
            emit_box_shape(shape, 0.0, 0.0, w, h, inset_px, |v| match v {
                PathVerb::MoveTo(x, y) => { start = (x, y); cur = (x, y); open = true; }
                PathVerb::LineTo(x, y) => { total += (x - cur.0).hypot(y - cur.1); cur = (x, y); }
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    let mut prev = cur;
                    let bez = |p0: f32, c1: f32, c2: f32, p3: f32, t: f32| {
                        let m = 1.0 - t;
                        m * m * m * p0 + 3.0 * m * m * t * c1 + 3.0 * m * t * t * c2 + t * t * t * p3
                    };
                    for step in 1..=4 {
                        let t = step as f32 * 0.25;
                        let p = (bez(cur.0, c1x, c2x, x, t), bez(cur.1, c1y, c2y, y, t));
                        total += (p.0 - prev.0).hypot(p.1 - prev.1);
                        prev = p;
                    }
                    cur = (x, y);
                }
                PathVerb::Close if open => { total += (start.0 - cur.0).hypot(start.1 - cur.1); cur = start; open = false; }
                PathVerb::Close => {}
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

fn write_quad_d(out: &mut String, pts: [(f32, f32); 4]) {
    for (k, (px, py)) in pts.into_iter().enumerate() {
        out.push(if k == 0 { 'M' } else { 'L' });
        write_num(out, px);
        out.push(' ');
        write_num(out, py);
    }
    out.push('Z');
}

fn side_wedge_pts(rect: LayoutRect, widths: [f32; 4], ext: f32, side_idx: usize) -> [(f32, f32); 4] {
    let [wt, wr, wb, wl] = widths;
    let sx = if wl + wr > rect.width && wl + wr > 0.0 { rect.width / (wl + wr) } else { 1.0 };
    let sy = if wt + wb > rect.height && wt + wb > 0.0 { rect.height / (wt + wb) } else { 1.0 };
    let [wt, wr, wb, wl] = [wt * sy, wr * sx, wb * sy, wl * sx];
    let pt = |dx: f32, dy: f32, opp_x: f32, opp_y: f32| -> (f32, f32) {
        if ext <= 0.0 || (dx == 0.0 && dy == 0.0) { return (dx, dy); }
        if dx == 0.0 { return (0.0, dy.max(ext).min((rect.height - opp_y).max(dy))); }
        if dy == 0.0 { return (dx.max(ext).min((rect.width - opp_x).max(dx)), 0.0); }
        let t = (ext / dx.max(dy)).max(1.0).min(((rect.width - opp_x) / dx).min((rect.height - opp_y) / dy).max(1.0));
        (dx * t, dy * t)
    };
    let ((tl_x, tl_y), (tr_x, tr_y)) = (pt(wl, wt, wr, wb), pt(wr, wt, wl, wb));
    let ((br_x, br_y), (bl_x, bl_y)) = (pt(wr, wb, wl, wt), pt(wl, wb, wr, wt));
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    match side_idx {
        0 => [(x0, y0), (x1, y0), (x1 - tr_x, y0 + tr_y), (x0 + tl_x, y0 + tl_y)],
        1 => [(x1, y0), (x1, y1), (x1 - br_x, y1 - br_y), (x1 - tr_x, y0 + tr_y)],
        2 => [(x1, y1), (x0, y1), (x0 + bl_x, y1 - bl_y), (x1 - br_x, y1 - br_y)],
        _ => [(x0, y1), (x0, y0), (x0 + tl_x, y0 + tl_y), (x0 + bl_x, y1 - bl_y)],
    }
}

fn open_rrect_annulus(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    outer_r: f32,
    widths: [f32; 4],
    curve: CornerCurve,
) -> (f32, u8) {
    let max_s = if curve == CornerCurve::Continuous { 1.0 } else { 0.0 };
    let Some(c) = ContinuousCornerParams::compute_smoothed(rect.width, rect.height, outer_r, max_s) else {
        return (0.0, 0);
    };
    let [wt, wr, wb, wl] = widths;
    let (iw, ih) = (rect.width - wl - wr, rect.height - wt - wb);
    let mut px = [(c.p - wl).max(0.0), (c.p - wr).max(0.0), (c.p - wr).max(0.0), (c.p - wl).max(0.0)];
    let mut py = [(c.p - wt).max(0.0), (c.p - wt).max(0.0), (c.p - wb).max(0.0), (c.p - wb).max(0.0)];
    for (x, y) in px.iter_mut().zip(&mut py) { if *x <= 0.01 || *y <= 0.01 { (*x, *y) = (0.0, 0.0); } }
    let mut scale = 1.0f32;
    if iw > 0.0 && ih > 0.0 {
        for (sum, lim) in [(px[0] + px[1], iw), (px[3] + px[2], iw), (py[0] + py[3], ih), (py[1] + py[2], ih)] {
            if sum > lim && sum > 0.0 { scale = scale.min(lim / sum); }
        }
        if scale < 1.0 { for (x, y) in px.iter_mut().zip(&mut py) { *x *= scale; *y *= scale; } }
    }
    let mut clips = 0u8;
    if iw > 0.0 && ih > 0.0 && scale < 1.0 {
        let outer = defs.intern(DefKind::Clip, "<clipPath", |s| {
            s.push('>'); write_rrect_element_open(s, rect, outer_r, curve); s.push_str("/></clipPath>");
        });
        open_clip_group(out, defs.id_prefix(), outer);
        clips += 1;
    }
    let annulus = defs.intern(DefKind::Clip, "<clipPath", |s| {
        s.push_str("><path d=\"");
        let mut first = true;
        write_rrect_subpath(s, rect, outer_r, curve, &mut first);
        if iw > 0.0 && ih > 0.0 {
            write_asymmetric_rrect_subpath(s, LayoutRect { x: rect.x + wl, y: rect.y + wt, width: iw, height: ih }, c, px, py, &mut first);
            s.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
        } else { s.push_str("\"/></clipPath>"); }
    });
    open_clip_group(out, defs.id_prefix(), annulus);
    (c.p, clips + 1)
}

fn open_shape_annulus(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    sh: &BoxShape,
    widths: [f32; 4],
) -> Option<(LayoutRect, f32, u8)> {
    let sb = box_shape_bounds(rect, sh, 0.0).filter(|b| b.is_finite_non_empty())?;
    let mut has_outer = false;
    let outer = defs.intern(DefKind::Clip, "<clipPath", |s| {
        s.push_str("><path d=\"");
        has_outer = write_box_shape_subpath(s, rect, sh, 0.0, &mut true);
        s.push_str("\" clip-rule=\""); s.push_str(fill_rule_str(sh)); s.push_str("\"/></clipPath>");
    });
    if !has_outer { return None; }
    open_clip_group(out, defs.id_prefix(), outer);
    let [wt, wr, wb, wl] = widths;
    let (iw, ih) = (sb.width - wl - wr, sb.height - wt - wb);
    let mut clips = 1u8;
    if iw > 0.0 && ih > 0.0 {
        let (sx, sy) = (iw / sb.width, ih / sb.height);
        let (ox, oy) = (sb.x + wl - sb.x * sx, sb.y + wt - sb.y * sy);
        let inner = defs.intern(DefKind::Clip, "<clipPath", |s| {
            s.push_str("><path d=\"");
            let mut first = true;
            write_rect_subpath(s, sb.x - 4.0, sb.y - 4.0, sb.x + sb.width + 4.0, sb.y + sb.height + 4.0, &mut first);
            emit_box_shape(sh, rect.x, rect.y, rect.width, rect.height, 0.0, |v| {
                let tv = match v {
                    PathVerb::MoveTo(x, y) => PathVerb::MoveTo(ox + x * sx, oy + y * sy),
                    PathVerb::LineTo(x, y) => PathVerb::LineTo(ox + x * sx, oy + y * sy),
                    PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => PathVerb::CubicTo {
                        c1x: ox + c1x * sx, c1y: oy + c1y * sy, c2x: ox + c2x * sx, c2y: oy + c2y * sy,
                        x: ox + x * sx, y: oy + y * sy,
                    },
                    PathVerb::Close => PathVerb::Close,
                };
                write_path_verb(s, tv, &mut first);
            });
            s.push_str("\" clip-rule=\"evenodd\"/></clipPath>");
        });
        open_clip_group(out, defs.id_prefix(), inner);
        clips += 1;
    }
    Some((sb, sb.width.min(sb.height) * 0.5, clips))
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
    if !rect.is_finite_non_empty() || !borders.has_visible_border() { return; }
    let shape = shape.filter(|s| !s.is_none());
    let widths = borders.sides.map(|s| if s.style == BorderStyle::None { 0. } else { safe_radius(s.width) });
    if borders.is_uniform_border() {
        let side = borders.sides[0];
        if widths[0] > 0.0 && side.color.a() > 0 {
            let color = ColorRgba::from(side.color);
            if let Some(sh) = shape {
                paint_border_shape_styled(defs, out, rect, sh, widths[0], 0.0, color, side.style, borders.dash);
            } else {
                paint_border_rrect_styled(out, rect, radius, widths[0], color, curve, side.style, borders.dash);
            }
        }
        return;
    }
    let outer_r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    let (wedge_box, ext, clips) = if let Some(sh) = shape {
        let Some(opened) = open_shape_annulus(defs, out, rect, sh, widths) else { return };
        opened
    } else if outer_r > 0.01 {
        let (ext, clips) = open_rrect_annulus(defs, out, rect, outer_r, widths, curve);
        (rect, ext, clips)
    } else { (rect, 0.0, 0) };
    for (i, side) in borders.sides.iter().enumerate() {
        let width = widths[i];
        if width == 0.0 || side.color.a() == 0 { continue; }
        let pts = side_wedge_pts(wedge_box, widths, ext, i);
        let color = ColorRgba::from(side.color);
        if side.style == BorderStyle::Solid || (side.style == BorderStyle::Double && width < 1.5) {
            out.push_str("<path d=\""); write_quad_d(out, pts); out.push('"'); write_fill_attrs(out, color); out.push_str("/>");
            continue;
        }
        let wedge = defs.intern(DefKind::Clip, "<clipPath", |s| { s.push_str("><path d=\""); write_quad_d(s, pts); s.push_str("\"/></clipPath>"); });
        open_clip_group(out, defs.id_prefix(), wedge);
        if let Some(sh) = shape {
            paint_border_shape_styled(defs, out, rect, sh, width, 0.0, color, side.style, borders.dash);
        } else if ext == 0.0 && side.style != BorderStyle::Double {
            emit_side_line(out, rect, i, width * 0.5, width, color, side.style, borders.dash);
        } else if ext == 0.0 {
            let band = width / 3.0;
            for off in [0.0, width - band] {
                let strip = match i {
                    0 => LayoutRect { x: rect.x, y: rect.y + off, width: rect.width, height: band },
                    1 => LayoutRect { x: rect.x + rect.width - off - band, y: rect.y, width: band, height: rect.height },
                    2 => LayoutRect { x: rect.x, y: rect.y + rect.height - off - band, width: rect.width, height: band },
                    _ => LayoutRect { x: rect.x + off, y: rect.y, width: band, height: rect.height },
                };
                write_rrect_element_open(out, strip, 0.0, CornerCurve::Circular);
                write_fill_attrs(out, color);
                out.push_str("/>");
            }
        } else {
            paint_border_rrect_styled(out, rect, radius, width, color, curve, side.style, borders.dash);
        }
        out.push_str("</g>");
    }
    for _ in 0..clips { out.push_str("</g>"); }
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
        let (iw, ih) = (rect.width - 2.0 * offset, rect.height - 2.0 * offset);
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
        for (band_w, band_off, col) in [(offset, 0.0, offset_col), (ring.width, offset, ring_col)] {
            if band_w > 0.0
                && col.a > 0
                && let Some(ob) = OutlineOuterBox::compute(rect.x, rect.y, rect.width, rect.height, radius, band_w, band_off)
            {
                paint_border_rrect(
                    out,
                    LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height },
                    ob.outer_radius,
                    ob.stroke_width,
                    col,
                    curve,
                );
            }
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
