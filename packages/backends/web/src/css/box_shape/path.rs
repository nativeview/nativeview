//! Vector path `d="..."` emitters, affine `BoxShape::Path` padding-box mapping, and exact
//! per-side even-odd border rings (including fixed-pixel `Circle` / `Ellipse` contours).

use nativeview_engine::shape::{PathVerb, emit_box_shape, emit_box_shape_view};
use nativeview_tables::{BoxShape, BoxShapeView, DimCoord};

use super::push_num;

#[inline]
fn write_path_xy(x: f32, y: f32, out: &mut String) {
    push_num(out, x);
    out.push(' ');
    push_num(out, y);
}

#[inline]
fn resolve_circle_radius_px(w: f32, h: f32, norm_radius: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || !norm_radius.is_finite() || norm_radius <= 0.0 {
        return 0.0;
    }
    norm_radius * (w * w + h * h).sqrt() * core::f32::consts::FRAC_1_SQRT_2
}

/// Formats a resolved pixel-space vector path `d="..."` string for `shape` in `(x, y, w, h)`.
pub fn write_path_data(
    shape: &BoxShape,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    out: &mut String,
) {
    emit_box_shape(shape, x, y, w, h, inset_px, |verb| write_path_verb(verb, out));
}

/// Emits `shape` into `(dx, dy, dw, dh)`; for `BoxShape::Path`, evaluates against `(0, 0, src_w, src_h)`
/// and affinely maps every Bézier vertex into `(dx, dy, dw, dh)` so absolute `px(...)` paths fit cleanly.
#[allow(clippy::too_many_arguments)]
pub fn write_path_data_mapped(
    shape: &BoxShape,
    src_w: f32,
    src_h: f32,
    dx: f32,
    dy: f32,
    dw: f32,
    dh: f32,
    out: &mut String,
) {
    if matches!(shape, BoxShape::Path(_)) && src_w > 0.0 && src_h > 0.0 {
        let (sx, sy) = (dw / src_w, dh / src_h);
        let map = |x: f32, y: f32| (dx + x * sx, dy + y * sy);
        emit_box_shape(shape, 0.0, 0.0, src_w, src_h, 0.0, |v| {
            let mv = match v {
                PathVerb::MoveTo(x, y) => {
                    let (mx, my) = map(x, y);
                    PathVerb::MoveTo(mx, my)
                }
                PathVerb::LineTo(x, y) => {
                    let (mx, my) = map(x, y);
                    PathVerb::LineTo(mx, my)
                }
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    let ((mc1x, mc1y), (mc2x, mc2y), (mx, my)) =
                        (map(c1x, c1y), map(c2x, c2y), map(x, y));
                    PathVerb::CubicTo { c1x: mc1x, c1y: mc1y, c2x: mc2x, c2y: mc2y, x: mx, y: my }
                }
                PathVerb::Close => PathVerb::Close,
            };
            write_path_verb(mv, out);
        });
    } else {
        write_path_data(shape, dx, dy, dw, dh, 0.0, out);
    }
}

/// Emits an outer-minus-inner `fill-rule="evenodd"` border ring for asymmetric / partial widths
/// `[top, right, bottom, left]` inside `(ox, oy, ow, oh)`, so every edge paints its exact active
/// thickness and `0px` / `BorderStyle::None` edges paint `0px`.
///
/// For `BoxShape::Circle` and `BoxShape::Ellipse`, shrinks radii directly by horizontal/vertical
/// insets and shifts the inner center by `((left - right) / 2, (top - bottom) / 2)` so fixed-pixel
/// circles and ellipses never collapse outer and inner contours onto the same curve.
#[allow(clippy::too_many_arguments)]
pub fn write_ring_path_data(
    shape: &BoxShape,
    src_w: f32,
    src_h: f32,
    ox: f32,
    oy: f32,
    ow: f32,
    oh: f32,
    widths: [f32; 4],
    out: &mut String,
) {
    out.clear();
    write_path_data_mapped(shape, src_w, src_h, ox, oy, ow, oh, out);
    if out.is_empty() {
        return;
    }
    let [bt, br, bb, bl] = widths;
    match shape {
        BoxShape::Circle { cx, cy, radius } => {
            let r = (resolve_circle_radius_px(ow, oh, radius.pct) + radius.px).max(0.0);
            let irx = (r - (bl + br) * 0.5).max(0.0);
            let iry = (r - (bt + bb) * 0.5).max(0.0);
            if irx > 0.0 && iry > 0.0 {
                let inner = BoxShape::Ellipse {
                    cx: DimCoord::px(cx.resolve(ow) + (bl - br) * 0.5),
                    cy: DimCoord::px(cy.resolve(oh) + (bt - bb) * 0.5),
                    rx: DimCoord::px(irx),
                    ry: DimCoord::px(iry),
                };
                out.push(' ');
                write_path_data(&inner, ox, oy, ow, oh, 0.0, out);
            }
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            let irx = (rx.resolve(ow) - (bl + br) * 0.5).max(0.0);
            let iry = (ry.resolve(oh) - (bt + bb) * 0.5).max(0.0);
            if irx > 0.0 && iry > 0.0 {
                let inner = BoxShape::Ellipse {
                    cx: DimCoord::px(cx.resolve(ow) + (bl - br) * 0.5),
                    cy: DimCoord::px(cy.resolve(oh) + (bt - bb) * 0.5),
                    rx: DimCoord::px(irx),
                    ry: DimCoord::px(iry),
                };
                out.push(' ');
                write_path_data(&inner, ox, oy, ow, oh, 0.0, out);
            }
        }
        _ => {
            let iw = (ow - bl - br).max(0.0);
            let ih = (oh - bt - bb).max(0.0);
            if iw > 0.0 && ih > 0.0 {
                out.push(' ');
                write_path_data_mapped(shape, src_w, src_h, ox + bl, oy + bt, iw, ih, out);
            }
        }
    }
}

/// Zero-copy [`BoxShapeView`] counterpart of [`write_path_data`].
pub fn write_path_data_view(
    shape: BoxShapeView<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    out: &mut String,
) {
    emit_box_shape_view(shape, x, y, w, h, inset_px, |verb| write_path_verb(verb, out));
}

fn write_path_verb(verb: PathVerb, out: &mut String) {
    if !out.is_empty() {
        out.push(' ');
    }
    match verb {
        PathVerb::MoveTo(x, y) => {
            out.push('M');
            write_path_xy(x, y, out);
        }
        PathVerb::LineTo(x, y) => {
            out.push('L');
            write_path_xy(x, y, out);
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            out.push('C');
            write_path_xy(c1x, c1y, out);
            out.push(' ');
            write_path_xy(c2x, c2y, out);
            out.push(' ');
            write_path_xy(x, y, out);
        }
        PathVerb::Close => out.push('Z'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_tables::tables::{Direction, Layout, Visual, register_core_tables};
    use nativeview_tables::BoxBorders;

    fn bounds_of(d: &str) -> (f32, f32, f32, f32) {
        let nums: Vec<f32> = d
            .split_whitespace()
            .filter(|t| *t != "Z")
            .map(|t| t.trim_start_matches(|c: char| matches!(c, 'M' | 'L' | 'C')))
            .map(|n| n.parse::<f32>().expect("number"))
            .collect();
        let (mut x0, mut x1, mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for c in nums.chunks_exact(2) {
            x0 = x0.min(c[0]);
            x1 = x1.max(c[0]);
            y0 = y0.min(c[1]);
            y1 = y1.max(c[1]);
        }
        (x0, x1, y0, y1)
    }

    fn split_ring(d: &str) -> (&str, &str) {
        let i = d[1..].find(" M").map(|k| k + 2).expect("two M subpaths");
        (d[..i].trim(), d[i..].trim())
    }

    #[test]
    fn circle_and_ellipse_ring_insets_fixed_pixel_radii_per_side() {
        let circle = BoxShape::Circle {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            radius: DimCoord::px(40.0),
        };
        let mut d = String::new();
        write_ring_path_data(&circle, 200.0, 120.0, 0.0, 0.0, 200.0, 120.0, [6.0, 4.0, 6.0, 4.0], &mut d);
        let (outer, inner) = split_ring(&d);
        assert_ne!(outer, inner, "fixed-px Circle ring must produce a strictly inset inner contour");
        let (ox0, ox1, oy0, oy1) = bounds_of(outer);
        let (ix0, ix1, iy0, iy1) = bounds_of(inner);
        assert!((ox0 - 60.0).abs() < 0.1 && (ox1 - 140.0).abs() < 0.1);
        assert!((oy0 - 20.0).abs() < 0.1 && (oy1 - 100.0).abs() < 0.1);
        assert!(((iy0 - oy0) - 6.0).abs() < 0.1 && ((oy1 - iy1) - 6.0).abs() < 0.1);
        assert!(((ix0 - ox0) - 4.0).abs() < 0.1 && ((ox1 - ix1) - 4.0).abs() < 0.1);

        // Asymmetric Ellipse + zeroed sides.
        let ellipse = BoxShape::Ellipse {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            rx: DimCoord::px(50.0),
            ry: DimCoord::px(30.0),
        };
        write_ring_path_data(&ellipse, 200.0, 120.0, 0.0, 0.0, 200.0, 120.0, [6.0, 0.0, 0.0, 8.0], &mut d);
        let (eo, ei) = split_ring(&d);
        let (ex0, ex1, ey0, ey1) = bounds_of(eo);
        let (eix0, eix1, eiy0, eiy1) = bounds_of(ei);
        assert!(((eiy0 - ey0) - 6.0).abs() < 0.1 && ((eix0 - ex0) - 8.0).abs() < 0.1);
        assert!((ex1 - eix1).abs() < 0.1 && (ey1 - eiy1).abs() < 0.1);
    }

    #[test]
    fn inherited_rtl_resolves_logical_inline_border_widths() {
        register_core_tables();
        nativeview_tables::usage::BOX_BORDERS.mark();
        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let (parent, child) = {
            let mut tx = store.tx();
            let parent = tx.create();
            let child = tx.create();
            tx.edit::<Layout>(parent).direction(Direction::Rtl);
            let mut bb = BoxBorders::EMPTY;
            bb.logical_inline = true;
            bb.set_side_width(3, 8.0); // inline-start
            bb.set_side_width(1, 2.0); // inline-end
            tx.edit::<Visual>(child).box_borders(Some(&bb));
            tx.set_children(parent, &[child]);
            tx.set_children(NodeId::ROOT, &[parent]);
            tx.commit_into(&mut changes);
            (parent, child)
        };
        let v = store.row::<Visual>(child);
        assert_eq!(super::super::resolved_border_widths(&store, child, v), [0.0, 8.0, 0.0, 2.0]);

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(parent).direction(Direction::Ltr);
            tx.commit_into(&mut changes);
        }
        let v2 = store.row::<Visual>(child);
        assert_eq!(super::super::resolved_border_widths(&store, child, v2), [0.0, 2.0, 0.0, 8.0]);
    }

    #[test]
    fn write_path_data_mapped_fits_abs_px_path_into_padding_box() {
        use nativeview_tables::ShapeCmd;
        let abs_px = BoxShape::path([
            ShapeCmd::MoveTo(DimCoord::px(16.0), DimCoord::px(0.0)),
            ShapeCmd::LineTo(DimCoord::px(220.0), DimCoord::px(0.0)),
            ShapeCmd::LineTo(DimCoord::px(220.0), DimCoord::px(104.0)),
            ShapeCmd::LineTo(DimCoord::px(204.0), DimCoord::px(120.0)),
            ShapeCmd::LineTo(DimCoord::px(0.0), DimCoord::px(120.0)),
            ShapeCmd::LineTo(DimCoord::px(0.0), DimCoord::px(16.0)),
            ShapeCmd::Close,
        ]);
        let mut d = String::new();
        write_path_data_mapped(&abs_px, 220.0, 120.0, 2.0, 2.0, 216.0, 116.0, &mut d);
        let (x0, x1, y0, y1) = bounds_of(&d);
        assert!((x0 - 2.0).abs() < 0.1 && (x1 - 218.0).abs() < 0.1, "x=[{x0}..{x1}]");
        assert!((y0 - 2.0).abs() < 0.1 && (y1 - 118.0).abs() < 0.1, "y=[{y0}..{y1}]");
    }
}
