//! Styled uniform SVG borders (`Solid`, `Dashed`, `Dotted`, `Double`, `None`) and decoupled
//! layout-neutral focus rings (`ring-offset`, `ring-offset-color`, `ring-inset`).

use nativeview_abi::ColorRgba;
use nativeview_engine::{resolve_dash_pattern, rrect_perimeter, LayoutRect};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, DashPattern, OutlineOuterBox, ResolvedRing, StrokeCap,
};

use super::SvgDocumentBuffers;
use super::primitives::{paint_border_rrect, paint_border_shape};
use super::writer::{
    Contour, safe_radius, write_num, write_rrect_element_open, write_stroke_attrs,
};

#[inline]
pub(super) fn write_dash_attrs(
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

/// Measure the same inset geometry we stroke. For a cubic the chord and control
/// polygon bound its length from below and above, converging under subdivision.
fn perimeter(path: Contour<'_>) -> f32 {
    let len = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let mut total = 0.;
    path.pieces(|_, [a, b, c, d]| {
        total += 0.5 * (len(a, b) + len(b, c) + len(c, d) + len(a, d));
    });
    total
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
    buffers: &mut SvgDocumentBuffers,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset_px: f32,
    color: ColorRgba,
    style: BorderStyle,
    dash: Option<DashPattern>,
) {
    match style {
        BorderStyle::None => {}
        BorderStyle::Double if width >= 1.5 => {
            let band = width / 3.0;
            paint_border_shape(buffers, rect, shape, band, inset_px, color);
            paint_border_shape(buffers, rect, shape, band, inset_px + width - band, color);
        }
        BorderStyle::Solid | BorderStyle::Double => paint_border_shape(buffers, rect, shape, width, inset_px, color),
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let path = buffers.polygons.contour(rect, shape, inset_px + 0.5 * width);
            let out = &mut buffers.body;
            let mark = out.len();
            out.push_str(r#"<path d=""#);
            if !path.write(out, &mut true) {
                out.truncate(mark);
                return;
            }
            let perimeter = if dash.is_some() { perimeter(path) } else { 0.0 };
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

pub(crate) fn paint_focus_ring(
    buffers: &mut SvgDocumentBuffers,
    rect: LayoutRect,
    radius: f32,
    ring: ResolvedRing,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !ring.width.is_finite() || ring.width <= 0.0 || ring.color.a() == 0 {
        return;
    }
    let offset = safe_radius(ring.offset_width);
    for (width, gap, color) in [(offset, 0.0, ring.offset_color), (ring.width, offset, ring.color)] {
        if width <= 0.0 || color.a() == 0 { continue; }
        if let Some(sh) = shape.filter(|s| !s.is_none()) {
            let inset = if ring.inset { gap } else { -(gap + width) };
            paint_border_shape(buffers, rect, sh, width, inset, color.into());
        } else if ring.inset {
            let inner = LayoutRect {
                x: rect.x + gap, y: rect.y + gap,
                width: rect.width - 2.0 * gap, height: rect.height - 2.0 * gap,
            };
            paint_border_rrect(&mut buffers.body, inner, (safe_radius(radius) - gap).max(0.0), width, color.into(), curve);
        } else if let Some(ob) = OutlineOuterBox::compute(rect.x, rect.y, rect.width, rect.height, radius, width, gap) {
            let outer = LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height };
            paint_border_rrect(&mut buffers.body, outer, ob.outer_radius, ob.stroke_width, color.into(), curve);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::sides::paint_box_borders;
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{ResolvedBoxBorders, ResolvedSideBorder};

    #[test]
    fn uniform_rounded_even_dash_emits_exact_dasharray_and_round_cap() {
        let mut buffers = super::super::SvgDocumentBuffers::new();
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
        paint_box_borders(&mut buffers, rect, 50.0, &borders, None, CornerCurve::Circular);
        let out = buffers.body;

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
        use nativeview_tables::shape::{CornerSpec, DimCoord};
        let shape = BoxShape::Inset {
            top: DimCoord::px(10.0),
            right: DimCoord::px(10.0),
            bottom: DimCoord::px(10.0),
            left: DimCoord::px(10.0),
            corners: [CornerSpec::new(DimCoord::pct(25.0), nativeview_tables::shape::CornerKind::Round); 4],
        };
        // Outer inset box is 80x80 (`min_dim = 80`), so 25% = 20px; after `inset_px = 4` the
        // centerline box is 72x72 with `r = 20 - 4 = 16` (NOT `0.25 * 72 - 4 = 14`).
        let rect = LayoutRect { width: 100., height: 100., ..LayoutRect::default() };
        let got = perimeter(Contour::new(rect, &shape, 4.0));
        let expected = rrect_perimeter(72.0, 72.0, 16.0, CornerCurve::Circular);
        assert!(
            (got - expected).abs() < 0.05,
            "expected outer-resolved perimeter {expected:.3}, got {got:.3}"
        );
    }
}
