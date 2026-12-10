//! Deterministic, injection-free CSS (`clip-path: shape(...)`, progressive `border-shape` /
//! `corner-shape`) and SVG `d="..."` path emitters for [`BoxShape`] / [`BoxShapeView`].

use std::fmt::Write as _;

use crate::clip::PathVerb;
use crate::shape::geometry::{emit_box_shape, emit_box_shape_view};
use crate::shape::resource::BoxShapeView;
use crate::shape::types::{BoxShape, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd};

#[inline]
fn push_num(out: &mut String, v: f32) {
    let clean = if !v.is_finite() || v == 0.0 { 0.0 } else { v };
    let rounded = (clean * 1000.0).round() / 1000.0;
    let _ = write!(out, "{}", if rounded == 0.0 { 0.0 } else { rounded });
}

/// Formats a [`DimCoord`] as a CSS length/percentage value (`0px`, `100%`, `24px`, `calc(100% - 24px)`).
pub(crate) fn write_css_coord(c: DimCoord, out: &mut String) {
    let has_pct = c.pct.abs() > 1e-5;
    let has_px = c.px.abs() > 1e-4;
    match (has_pct, has_px) {
        (false, false) => out.push_str("0px"),
        (true, false) => {
            push_num(out, c.pct * 100.0);
            out.push('%');
        }
        (false, true) => {
            push_num(out, c.px);
            out.push_str("px");
        }
        (true, true) => {
            out.push_str("calc(");
            push_num(out, c.pct * 100.0);
            if c.px >= 0.0 {
                out.push_str("% + ");
                push_num(out, c.px);
            } else {
                out.push_str("% - ");
                push_num(out, -c.px);
            }
            out.push_str("px)");
        }
    }
}

/// Formats a resolved pixel-space SVG `d="..."` path string for `shape` in `(x, y, w, h)` with
/// optional `inset_px`, using the single-source Rust geometry kernel.
pub fn write_svg_path_data(
    shape: &BoxShape,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    out: &mut String,
) {
    emit_box_shape(shape, x, y, w, h, inset_px, |verb| write_svg_verb(verb, out));
}

/// Zero-copy [`BoxShapeView`] counterpart of [`write_svg_path_data`].
pub fn write_svg_path_data_view(
    shape: BoxShapeView<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    out: &mut String,
) {
    emit_box_shape_view(shape, x, y, w, h, inset_px, |verb| write_svg_verb(verb, out));
}

fn write_svg_verb(verb: PathVerb, out: &mut String) {
    if !out.is_empty() {
        out.push(' ');
    }
    match verb {
        PathVerb::MoveTo(x, y) => {
            out.push('M');
            push_num(out, x);
            out.push(' ');
            push_num(out, y);
        }
        PathVerb::LineTo(x, y) => {
            out.push('L');
            push_num(out, x);
            out.push(' ');
            push_num(out, y);
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            out.push('C');
            push_num(out, c1x);
            out.push(' ');
            push_num(out, c1y);
            out.push(' ');
            push_num(out, c2x);
            out.push(' ');
            push_num(out, c2y);
            out.push(' ');
            push_num(out, x);
            out.push(' ');
            push_num(out, y);
        }
        PathVerb::Close => out.push('Z'),
    }
}

/// Formats a CSS `corner-shape` keyword for [`CornerKind`].
pub(crate) fn write_css_corner_kind(kind: CornerKind, out: &mut String) {
    match kind {
        CornerKind::Round => out.push_str("round"),
        CornerKind::Squircle => out.push_str("squircle"),
        CornerKind::Bevel => out.push_str("bevel"),
        CornerKind::Scoop => out.push_str("scoop"),
        CornerKind::Notch => out.push_str("notch"),
        CornerKind::Superellipse(k) => {
            out.push_str("superellipse(");
            push_num(out, k);
            out.push(')');
        }
    }
}

/// Emits a Baseline-compatible CSS `clip-path` value (`inset(...)`, `circle(...)`, `ellipse(...)`,
/// `polygon(...)`, or Baseline 2026 `shape(...)`) for zero-JS SSR & responsive Web clipping.
///
/// Returns `true` if a non-`none` CSS shape value was written into `out`.
pub fn write_css_clip_shape(shape: BoxShapeView<'_>, out: &mut String) -> bool {
    match shape {
        BoxShapeView::None => {
            out.push_str("none");
            false
        }
        BoxShapeView::Capsule => {
            out.push_str("inset(0px round 9999px)");
            true
        }
        BoxShapeView::Rect { corners } => {
            if corners.iter().all(|c| matches!(c.kind, CornerKind::Round)) {
                out.push_str("inset(0px round ");
                write_css_corners_radii(corners, out);
                out.push(')');
            } else {
                write_css_rect_as_shape(corners, out);
            }
            true
        }
        BoxShapeView::Circle { cx, cy, radius } => {
            out.push_str("circle(");
            write_css_coord(radius, out);
            out.push_str(" at ");
            write_css_coord(cx, out);
            out.push(' ');
            write_css_coord(cy, out);
            out.push(')');
            true
        }
        BoxShapeView::Ellipse { cx, cy, rx, ry } => {
            out.push_str("ellipse(");
            write_css_coord(rx, out);
            out.push(' ');
            write_css_coord(ry, out);
            out.push_str(" at ");
            write_css_coord(cx, out);
            out.push(' ');
            write_css_coord(cy, out);
            out.push(')');
            true
        }
        BoxShapeView::Inset { top, right, bottom, left, corners } => {
            out.push_str("inset(");
            write_css_coord(top, out);
            out.push(' ');
            write_css_coord(right, out);
            out.push(' ');
            write_css_coord(bottom, out);
            out.push(' ');
            write_css_coord(left, out);
            if corners.iter().any(|c| !c.radius.is_zero()) {
                out.push_str(" round ");
                write_css_corners_radii(corners, out);
            }
            out.push(')');
            true
        }
        BoxShapeView::RoundedPolygon(verts) => {
            if verts.len() < 3 {
                out.push_str("none");
                return false;
            }
            // Emit Baseline polygon() when unrounded, or CSS polygon(evenodd, ...) fallback for SSR
            // (client WebBackend refines rounded polygons via ResizeObserver + exact WASM path()).
            out.push_str("polygon(evenodd");
            for i in 0..verts.len() {
                let v = verts.get(i).unwrap_or_default();
                out.push_str(", ");
                write_css_coord(v.x, out);
                out.push(' ');
                write_css_coord(v.y, out);
            }
            out.push(')');
            true
        }
        BoxShapeView::Path(cmds) => {
            if cmds.is_empty() {
                out.push_str("none");
                return false;
            }
            write_css_shape_cmds(cmds, out);
            true
        }
    }
}

/// Emits progressive CSS `border-shape` / `corner-shape` declarations into `out` for browsers
/// supporting CSS Borders & Box Decorations Level 4 (e.g. `corner-shape: scoop;` or
/// `border-shape: polygon(round 16px, ...);`).
pub fn write_css_border_shape(shape: BoxShapeView<'_>, out: &mut String) {
    match shape {
        BoxShapeView::None => {}
        BoxShapeView::Capsule => {
            out.push_str("border-radius:9999px;");
        }
        BoxShapeView::Rect { corners } => {
            out.push_str("border-radius:");
            write_css_corners_radii(corners, out);
            out.push(';');
            if corners.iter().any(|c| !matches!(c.kind, CornerKind::Round)) {
                out.push_str("corner-shape:");
                let all_same = corners.iter().all(|c| c.kind == corners[0].kind);
                if all_same {
                    write_css_corner_kind(corners[0].kind, out);
                } else {
                    for (idx, c) in corners.iter().enumerate() {
                        if idx > 0 {
                            out.push(' ');
                        }
                        write_css_corner_kind(c.kind, out);
                    }
                }
                out.push(';');
            }
        }
        BoxShapeView::RoundedPolygon(verts) => {
            if verts.len() < 3 {
                return;
            }
            // Emit progressive CSS `border-shape: polygon(round <r>, ...)` when radius is uniform.
            let first_r = verts.get(0).map_or(0.0, |v| v.radius);
            let uniform_r = (0..verts.len()).all(|i| {
                verts.get(i).is_some_and(|v: PolyVertex| (v.radius - first_r).abs() < 1e-3)
            });
            out.push_str("border-shape:polygon(");
            if uniform_r && first_r > 0.0 {
                out.push_str("round ");
                push_num(out, first_r);
                out.push_str("px");
            } else {
                out.push_str("evenodd");
            }
            for i in 0..verts.len() {
                let v = verts.get(i).unwrap_or_default();
                out.push_str(", ");
                write_css_coord(v.x, out);
                out.push(' ');
                write_css_coord(v.y, out);
            }
            out.push_str(");");
        }
        BoxShapeView::Circle { .. }
        | BoxShapeView::Ellipse { .. }
        | BoxShapeView::Inset { .. }
        | BoxShapeView::Path(_) => {
            out.push_str("border-shape:");
            write_css_clip_shape(shape, out);
            out.push(';');
        }
    }
}

fn write_css_corners_radii(corners: [CornerSpec; 4], out: &mut String) {
    let all_same = corners.iter().all(|c| c.radius == corners[0].radius);
    if all_same {
        write_css_coord(corners[0].radius, out);
    } else {
        for (idx, c) in corners.iter().enumerate() {
            if idx > 0 {
                out.push(' ');
            }
            write_css_coord(c.radius, out);
        }
    }
}

/// Emits a Baseline 2026 CSS `shape(from ...)` representation for a `Rect` with non-round corners
/// (`bevel`, `notch`, `scoop`, `round`, `squircle`) so SSR Frame 0 clips responsively with 0 JS.
fn write_css_rect_as_shape(corners: [CornerSpec; 4], out: &mut String) {
    const KAPPA: f32 = 0.552_284_8;
    let r = [corners[0].radius, corners[1].radius, corners[2].radius, corners[3].radius];
    let x_left = |d: DimCoord| d;
    let x_right = |d: DimCoord| DimCoord::FULL - d;
    let y_top = |d: DimCoord| d;
    let y_bot = |d: DimCoord| DimCoord::FULL - d;

    out.push_str("shape(from ");
    write_css_coord(x_left(r[0]), out);
    out.push(' ');
    write_css_coord(DimCoord::ZERO, out);

    // Top edge -> TR corner
    out.push_str(", line to ");
    write_css_coord(x_right(r[1]), out);
    out.push(' ');
    write_css_coord(DimCoord::ZERO, out);
    write_css_rect_corner_cmd(corners[1], |u, v| (x_right(u), y_top(v)), KAPPA, out);

    // Right edge -> BR corner
    out.push_str(", line to ");
    write_css_coord(DimCoord::FULL, out);
    out.push(' ');
    write_css_coord(y_bot(r[2]), out);
    write_css_rect_corner_cmd(corners[2], |u, v| (x_right(v), y_bot(u)), KAPPA, out);

    // Bottom edge -> BL corner
    out.push_str(", line to ");
    write_css_coord(x_left(r[3]), out);
    out.push(' ');
    write_css_coord(DimCoord::FULL, out);
    write_css_rect_corner_cmd(corners[3], |u, v| (x_left(u), y_bot(v)), KAPPA, out);

    // Left edge -> TL corner
    out.push_str(", line to ");
    write_css_coord(DimCoord::ZERO, out);
    out.push(' ');
    write_css_coord(y_top(r[0]), out);
    write_css_rect_corner_cmd(corners[0], |u, v| (x_left(v), y_top(u)), KAPPA, out);

    out.push_str(", close)");
}

fn write_css_rect_corner_cmd(
    spec: CornerSpec,
    map: impl Fn(DimCoord, DimCoord) -> (DimCoord, DimCoord),
    kappa: f32,
    out: &mut String,
) {
    let r = spec.radius;
    if r.is_zero() {
        return;
    }
    match spec.kind {
        CornerKind::Bevel => {
            let (ex, ey) = map(DimCoord::ZERO, r);
            out.push_str(", line to ");
            write_css_coord(ex, out);
            out.push(' ');
            write_css_coord(ey, out);
        }
        CornerKind::Notch => {
            let (mx, my) = map(r, r);
            let (ex, ey) = map(DimCoord::ZERO, r);
            out.push_str(", line to ");
            write_css_coord(mx, out);
            out.push(' ');
            write_css_coord(my, out);
            out.push_str(", line to ");
            write_css_coord(ex, out);
            out.push(' ');
            write_css_coord(ey, out);
        }
        CornerKind::Scoop => {
            let (c1x, c1y) = map(r, r * kappa);
            let (c2x, c2y) = map(r * kappa, r);
            let (ex, ey) = map(DimCoord::ZERO, r);
            write_css_curve_to(c1x, c1y, c2x, c2y, ex, ey, out);
        }
        CornerKind::Round | CornerKind::Squircle | CornerKind::Superellipse(_) => {
            let (c1x, c1y) = map(r * (1.0 - kappa), DimCoord::ZERO);
            let (c2x, c2y) = map(DimCoord::ZERO, r * (1.0 - kappa));
            let (ex, ey) = map(DimCoord::ZERO, r);
            write_css_curve_to(c1x, c1y, c2x, c2y, ex, ey, out);
        }
    }
}

fn write_css_curve_to(
    c1x: DimCoord,
    c1y: DimCoord,
    c2x: DimCoord,
    c2y: DimCoord,
    ex: DimCoord,
    ey: DimCoord,
    out: &mut String,
) {
    out.push_str(", curve to ");
    write_css_coord(ex, out);
    out.push(' ');
    write_css_coord(ey, out);
    out.push_str(" with ");
    write_css_coord(c1x, out);
    out.push(' ');
    write_css_coord(c1y, out);
    out.push_str(" / ");
    write_css_coord(c2x, out);
    out.push(' ');
    write_css_coord(c2y, out);
}

fn write_css_shape_cmds(cmds: crate::shape::resource::ShapeCmdsView<'_>, out: &mut String) {
    out.push_str("shape(evenodd from ");
    let mut started = false;
    cmds.for_each(|cmd| match cmd {
        ShapeCmd::MoveTo(x, y) => {
            if !started {
                write_css_coord(x, out);
                out.push(' ');
                write_css_coord(y, out);
                started = true;
            } else {
                out.push_str(", move to ");
                write_css_coord(x, out);
                out.push(' ');
                write_css_coord(y, out);
            }
        }
        ShapeCmd::LineTo(x, y) => {
            if !started {
                out.push_str("0px 0px");
                started = true;
            }
            out.push_str(", line to ");
            write_css_coord(x, out);
            out.push(' ');
            write_css_coord(y, out);
        }
        ShapeCmd::QuadTo { cx, cy, x, y } => {
            if !started {
                out.push_str("0px 0px");
                started = true;
            }
            out.push_str(", curve to ");
            write_css_coord(x, out);
            out.push(' ');
            write_css_coord(y, out);
            out.push_str(" with ");
            write_css_coord(cx, out);
            out.push(' ');
            write_css_coord(cy, out);
        }
        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            if !started {
                out.push_str("0px 0px");
                started = true;
            }
            write_css_curve_to(c1x, c1y, c2x, c2y, x, y, out);
        }
        ShapeCmd::Close => {
            if started {
                out.push_str(", close");
            }
        }
    });
    if !started {
        out.push_str("0px 0px");
    }
    out.push(')');
}
