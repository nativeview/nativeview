//! Deterministic, injection-free CSS (`clip-path: shape(...)`, progressive `border-shape` /
//! `corner-shape`) and vector path `d="..."` emitters for [`BoxShape`] / [`BoxShapeView`].

use nativeview_abi::ColorRgba;
use nativeview_abi::num::write_f32;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Visual, VisualRef};
use nativeview_tables::{
    BoxShape, BoxShapeRes, BoxShapeView, CornerKind, CornerSpec, DimCoord, PathVerb, PolyVertex,
    ShapeCmd, ShapeCmdsView, emit_box_shape, emit_box_shape_view,
};

use super::resolved_style::ResolvedNodeStyle;
use super::tokens::write_semantic_color_var;
use super::{CssClassNaming, WriteCss, format_plugin_class};

/// Attribute marking the backend-managed internal vector border overlay child so child-slot
/// reconciliation and SSR hydration strictly ignore it.
pub const SHAPE_CHROME_ATTR: &str = "data-nv-shape-chrome";
/// CSS `@supports` condition for native `corner-shape`.
pub const SUPPORTS_CORNER_SHAPE: &str = "(corner-shape:scoop)";
/// CSS `@supports` condition for native `border-shape`.
pub const SUPPORTS_BORDER_SHAPE: &str = "(border-shape:polygon(0 0))";
/// CSS `@supports` condition for native `border-shape: polygon(round ...)`.
pub const SUPPORTS_BORDER_SHAPE_ROUND: &str =
    "(border-shape:polygon(round 1px, 0 0, 100% 0, 0 100%))";

/// Web W2 progressive hybrid rendering tier for a [`BoxShapeView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxShapeWebTier {
    /// No active shape (`BoxShapeView::None` or degenerate empty path / `< 3`-vertex polygon).
    None,
    /// Pure CSS fast path (`Capsule`, per-corner/uniform `Round`, or uniform `Squircle`).
    NativeCssOnly,
    /// Custom shape using Baseline 2026 CSS `clip-path`, progressive `border-shape`/`corner-shape`,
    /// and sparse `wasm32` `ResizeObserver` + vector border fallback when native CSS lacks support.
    CustomHybrid,
}

/// Classifies `shape` into its Web W2 progressive hybrid rendering tier.
#[inline]
pub fn classify_box_shape_web(shape: BoxShapeView<'_>) -> BoxShapeWebTier {
    match shape {
        BoxShapeView::None => BoxShapeWebTier::None,
        BoxShapeView::Capsule => BoxShapeWebTier::NativeCssOnly,
        BoxShapeView::Rect { corners } => {
            if corners.iter().all(|c| matches!(c.kind, CornerKind::Round))
                || corners.iter().all(|c| matches!(c.kind, CornerKind::Squircle) && c.radius == corners[0].radius)
            {
                BoxShapeWebTier::NativeCssOnly
            } else {
                BoxShapeWebTier::CustomHybrid
            }
        }
        BoxShapeView::RoundedPolygon(verts) => if verts.len() >= 3 { BoxShapeWebTier::CustomHybrid } else { BoxShapeWebTier::None },
        BoxShapeView::Path(cmds) => if cmds.is_empty() { BoxShapeWebTier::None } else { BoxShapeWebTier::CustomHybrid },
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } => BoxShapeWebTier::CustomHybrid,
    }
}

/// Returns the `@supports` feature-query condition under which a browser natively paints borders
/// along a [`BoxShapeWebTier::CustomHybrid`] shape without needing the WASM overlay.
#[inline]
pub fn native_border_supports_condition(shape: BoxShapeView<'_>) -> Option<&'static str> {
    if classify_box_shape_web(shape) != BoxShapeWebTier::CustomHybrid { return None; }
    match shape {
        BoxShapeView::Rect { .. } => Some(SUPPORTS_CORNER_SHAPE),
        BoxShapeView::RoundedPolygon(verts) => {
            let first_r = verts.get(0).map_or(0.0, |v| v.radius);
            let uniform = (0..verts.len()).all(|i| verts.get(i).is_some_and(|v: PolyVertex| (v.radius - first_r).abs() < 1e-3 && v.smoothing <= 1e-4));
            if !uniform { None } else if first_r <= 1e-3 { Some(SUPPORTS_BORDER_SHAPE) } else { Some(SUPPORTS_BORDER_SHAPE_ROUND) }
        }
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } | BoxShapeView::Path(_) => Some(SUPPORTS_BORDER_SHAPE),
        BoxShapeView::None | BoxShapeView::Capsule => None,
    }
}

/// Returns `true` when `shape` requires the live `wasm32` `ResizeObserver` + pixel-exact
/// `clip-path: path(...)` / vector border overlay given browser CSS feature support.
///
/// Exact complement of [`native_border_supports_condition`].
#[inline]
pub fn needs_wasm_box_shape_overlay(
    shape: BoxShapeView<'_>,
    supports_border_shape: bool,
    supports_border_shape_round: bool,
    supports_corner_shape: bool,
) -> bool {
    if classify_box_shape_web(shape) != BoxShapeWebTier::CustomHybrid { return false; }
    match native_border_supports_condition(shape) {
        Some(SUPPORTS_CORNER_SHAPE) => !supports_corner_shape,
        Some(SUPPORTS_BORDER_SHAPE) => !supports_border_shape,
        Some(SUPPORTS_BORDER_SHAPE_ROUND) => !supports_border_shape_round,
        _ => true,
    }
}

/// Writes the resolved CSS border color (`var(--nv-...)` when semantically bound, else `#rrggbb` /
/// `rgba(...)`) into `out` when visible. Returns `false` when transparent.
pub(crate) fn write_visible_border_color(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) -> bool {
    let bc_slot = store.tokens().has_any_palette().then(|| store.semantic_color_bindings(id)).flatten().map(|b| b.border_color).filter(|s| s.is_some());
    if let Some(slot) = bc_slot {
        write_semantic_color_var(slot, out);
        true
    } else if v.border_color().a() > 0 {
        ColorRgba::from(v.border_color()).write_css(out);
        true
    } else {
        false
    }
}

/// Pushes an `@supports` native border-color upgrade rule in `@layer nv-s` when `id` has a
/// bordered [`BoxShapeWebTier::CustomHybrid`] shape.
pub(crate) fn push_border_shape_supports_rule(
    store: &NodeStore,
    id: NodeId,
    naming: CssClassNaming,
    allow_new: bool,
    has_rule: &impl Fn(&str) -> bool,
    out: &mut ResolvedNodeStyle,
) {
    let Some(vis) = store.try_row::<Visual>(id).filter(|v| v.border_width() > 0.0 && !v.border_shape().is_none()) else { return };
    let Some(cond) = store.resource::<BoxShapeRes>(vis.border_shape()).and_then(native_border_supports_condition) else { return };
    let mut bc = String::new();
    if !write_visible_border_color(store, id, vis, &mut bc) { return; }
    let mut sup_decls = String::with_capacity(bc.len() + 32);
    sup_decls.push_str("border-color:");
    sup_decls.push_str(&bc);
    sup_decls.push(';');
    if vis.clip_path().is_none() { sup_decls.push_str("clip-path:none;"); }
    let cls = format_plugin_class(naming, "nv-bs-", &[cond.as_bytes(), b"\0", sup_decls.as_bytes()]);
    if allow_new || has_rule(&cls) { out.push_supports_class_rule(cls, cond, sup_decls); }
}

#[inline]
fn push_num(out: &mut String, v: f32) {
    let clean = if !v.is_finite() || v == 0.0 { 0.0 } else { v };
    let rounded = (clean * 1000.0).round() / 1000.0;
    write_f32(out, if rounded == 0.0 { 0.0 } else { rounded });
}

#[inline]
fn write_css_xy(x: DimCoord, y: DimCoord, out: &mut String) {
    write_css_coord(x, out);
    out.push(' ');
    write_css_coord(y, out);
}

#[inline]
fn write_path_xy(x: f32, y: f32, out: &mut String) {
    push_num(out, x);
    out.push(' ');
    push_num(out, y);
}

/// Formats a [`DimCoord`] as a CSS length/percentage value (`0px`, `100%`, `24px`, `calc(100% - 24px)`).
pub(crate) fn write_css_coord(c: DimCoord, out: &mut String) {
    match (c.pct.is_finite() && c.pct.abs() > 1e-5, c.px.is_finite() && c.px.abs() > 1e-4) {
        (false, false) => out.push_str("0px"),
        (true, false) => { push_num(out, c.pct * 100.0); out.push('%'); }
        (false, true) => { push_num(out, c.px); out.push_str("px"); }
        (true, true) => {
            out.push_str("calc(");
            push_num(out, c.pct * 100.0);
            out.push_str(if c.px >= 0.0 { "% + " } else { "% - " });
            push_num(out, c.px.abs());
            out.push_str("px)");
        }
    }
}

/// Formats a resolved pixel-space vector path `d="..."` string for `shape` in `(x, y, w, h)` with
/// optional `inset_px`, using the single-source Rust geometry kernel.
pub fn write_path_data(shape: &BoxShape, x: f32, y: f32, w: f32, h: f32, inset_px: f32, out: &mut String) {
    emit_box_shape(shape, x, y, w, h, inset_px, |verb| write_path_verb(verb, out));
}

/// Zero-copy [`BoxShapeView`] counterpart of [`write_path_data`].
pub fn write_path_data_view(shape: BoxShapeView<'_>, x: f32, y: f32, w: f32, h: f32, inset_px: f32, out: &mut String) {
    emit_box_shape_view(shape, x, y, w, h, inset_px, |verb| write_path_verb(verb, out));
}

fn write_path_verb(verb: PathVerb, out: &mut String) {
    if !out.is_empty() { out.push(' '); }
    match verb {
        PathVerb::MoveTo(x, y) => { out.push('M'); write_path_xy(x, y, out); }
        PathVerb::LineTo(x, y) => { out.push('L'); write_path_xy(x, y, out); }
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

fn write_css_corner_kind(kind: CornerKind, out: &mut String) {
    match kind {
        CornerKind::Round => out.push_str("round"),
        CornerKind::Squircle => out.push_str("squircle"),
        CornerKind::Bevel => out.push_str("bevel"),
        CornerKind::Scoop => out.push_str("scoop"),
        CornerKind::Notch => out.push_str("notch"),
        CornerKind::Superellipse(k) => { out.push_str("superellipse("); push_num(out, k); out.push(')'); }
    }
}

/// Emits a Baseline-compatible CSS `clip-path` value (`inset(...)`, `circle(...)`, `ellipse(...)`,
/// `polygon(...)`, or Baseline 2026 `shape(...)`) for zero-JS SSR & responsive Web clipping.
pub fn write_css_clip_shape(shape: BoxShapeView<'_>, out: &mut String) -> bool {
    match shape {
        BoxShapeView::None => { out.push_str("none"); false }
        BoxShapeView::Capsule => { out.push_str("inset(0px round 9999px)"); true }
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
            write_css_xy(cx, cy, out);
            out.push(')');
            true
        }
        BoxShapeView::Ellipse { cx, cy, rx, ry } => {
            out.push_str("ellipse(");
            write_css_xy(rx, ry, out);
            out.push_str(" at ");
            write_css_xy(cx, cy, out);
            out.push(')');
            true
        }
        BoxShapeView::Inset { top, right, bottom, left, corners } => {
            out.push_str("inset(");
            write_css_xy(top, right, out);
            out.push(' ');
            write_css_xy(bottom, left, out);
            if corners.iter().any(|c| !c.radius.is_zero()) {
                out.push_str(" round ");
                write_css_corners_radii(corners, out);
            }
            out.push(')');
            true
        }
        BoxShapeView::RoundedPolygon(verts) => {
            if verts.len() < 3 { out.push_str("none"); return false; }
            out.push_str("polygon(evenodd");
            for i in 0..verts.len() {
                let v = verts.get(i).unwrap_or_default();
                out.push_str(", ");
                write_css_xy(v.x, v.y, out);
            }
            out.push(')');
            true
        }
        BoxShapeView::Path(cmds) => {
            if cmds.is_empty() { out.push_str("none"); return false; }
            write_css_shape_cmds(cmds, out);
            true
        }
    }
}

/// Emits progressive CSS `border-shape` / `corner-shape` / `border-radius` declarations into `out`
/// for browsers supporting CSS Borders & Box Decorations Level 4.
pub fn write_css_border_shape(shape: BoxShapeView<'_>, out: &mut String) {
    match shape {
        BoxShapeView::None => {}
        BoxShapeView::Capsule => out.push_str("border-radius:9999px;"),
        BoxShapeView::Rect { corners } => {
            out.push_str("border-radius:");
            write_css_corners_radii(corners, out);
            out.push(';');
            if corners.iter().any(|c| !matches!(c.kind, CornerKind::Round)) {
                out.push_str("corner-shape:");
                if corners.iter().all(|c| c.kind == corners[0].kind) {
                    write_css_corner_kind(corners[0].kind, out);
                } else {
                    for (idx, c) in corners.iter().enumerate() {
                        if idx > 0 { out.push(' '); }
                        write_css_corner_kind(c.kind, out);
                    }
                }
                out.push(';');
            }
        }
        BoxShapeView::RoundedPolygon(verts) => {
            if verts.len() < 3 { return; }
            let first_r = verts.get(0).map_or(0.0, |v| v.radius);
            let uniform_r = (0..verts.len()).all(|i| verts.get(i).is_some_and(|v: PolyVertex| (v.radius - first_r).abs() < 1e-3));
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
                write_css_xy(v.x, v.y, out);
            }
            out.push_str(");");
        }
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } | BoxShapeView::Path(_) => {
            let mark = out.len();
            out.push_str("border-shape:");
            if write_css_clip_shape(shape, out) { out.push(';'); } else { out.truncate(mark); }
        }
    }
}

pub(crate) fn write_border_shape_node_decls(shape: BoxShapeView<'_>, emit_clip_path: bool, out: &mut String) {
    match classify_box_shape_web(shape) {
        BoxShapeWebTier::None => {}
        BoxShapeWebTier::NativeCssOnly => write_css_border_shape(shape, out),
        BoxShapeWebTier::CustomHybrid => {
            if emit_clip_path {
                let mark = out.len();
                out.push_str("clip-path:");
                if write_css_clip_shape(shape, out) { out.push(';'); } else { out.truncate(mark); }
            }
            write_css_border_shape(shape, out);
        }
    }
}

pub(crate) fn write_border_shape_patch_decls(shape: Option<BoxShapeView<'_>>, emit_clip_path: bool, out: &mut String) {
    match shape.map(|s| (s, classify_box_shape_web(s))) {
        None | Some((_, BoxShapeWebTier::None)) => {
            out.push_str("border-shape:none;corner-shape:round;");
            if emit_clip_path { out.push_str("clip-path:none;"); }
        }
        Some((s, BoxShapeWebTier::NativeCssOnly)) => {
            write_css_border_shape(s, out);
            out.push_str("border-shape:none;");
            if !matches!(s, BoxShapeView::Rect { corners } if matches!(corners[0].kind, CornerKind::Squircle)) {
                out.push_str("corner-shape:round;");
            }
            if emit_clip_path { out.push_str("clip-path:none;"); }
        }
        Some((s, BoxShapeWebTier::CustomHybrid)) => write_border_shape_node_decls(s, emit_clip_path, out),
    }
}

fn write_css_corners_radii(corners: [CornerSpec; 4], out: &mut String) {
    if corners.iter().all(|c| c.radius == corners[0].radius) {
        write_css_coord(corners[0].radius, out);
    } else {
        for (idx, c) in corners.iter().enumerate() {
            if idx > 0 { out.push(' '); }
            write_css_coord(c.radius, out);
        }
    }
}

fn write_css_rect_as_shape(corners: [CornerSpec; 4], out: &mut String) {
    const KAPPA: f32 = 0.552_284_8;
    let r = [corners[0].radius, corners[1].radius, corners[2].radius, corners[3].radius];
    let right = |d: DimCoord| DimCoord::FULL - d;

    out.push_str("shape(from ");
    write_css_xy(r[0], DimCoord::ZERO, out);
    out.push_str(", line to ");
    write_css_xy(right(r[1]), DimCoord::ZERO, out);
    write_css_rect_corner_cmd(corners[1], |u, v| (right(u), v), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(DimCoord::FULL, right(r[2]), out);
    write_css_rect_corner_cmd(corners[2], |u, v| (right(v), right(u)), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(r[3], DimCoord::FULL, out);
    write_css_rect_corner_cmd(corners[3], |u, v| (u, right(v)), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(DimCoord::ZERO, r[0], out);
    write_css_rect_corner_cmd(corners[0], |u, v| (v, u), KAPPA, out);
    out.push_str(", close)");
}

fn write_css_rect_corner_cmd(spec: CornerSpec, map: impl Fn(DimCoord, DimCoord) -> (DimCoord, DimCoord), kappa: f32, out: &mut String) {
    let r = spec.radius;
    if r.is_zero() { return; }
    match spec.kind {
        CornerKind::Bevel => {
            let (ex, ey) = map(DimCoord::ZERO, r);
            out.push_str(", line to ");
            write_css_xy(ex, ey, out);
        }
        CornerKind::Notch => {
            let ((mx, my), (ex, ey)) = (map(r, r), map(DimCoord::ZERO, r));
            out.push_str(", line to ");
            write_css_xy(mx, my, out);
            out.push_str(", line to ");
            write_css_xy(ex, ey, out);
        }
        CornerKind::Scoop => {
            let ((c1x, c1y), (c2x, c2y), (ex, ey)) = (map(r, r * kappa), map(r * kappa, r), map(DimCoord::ZERO, r));
            write_css_curve_to(c1x, c1y, c2x, c2y, ex, ey, out);
        }
        CornerKind::Round | CornerKind::Squircle | CornerKind::Superellipse(_) => {
            let ((c1x, c1y), (c2x, c2y), (ex, ey)) = (map(r * (1.0 - kappa), DimCoord::ZERO), map(DimCoord::ZERO, r * (1.0 - kappa)), map(DimCoord::ZERO, r));
            write_css_curve_to(c1x, c1y, c2x, c2y, ex, ey, out);
        }
    }
}

fn write_css_curve_to(c1x: DimCoord, c1y: DimCoord, c2x: DimCoord, c2y: DimCoord, ex: DimCoord, ey: DimCoord, out: &mut String) {
    out.push_str(", curve to ");
    write_css_xy(ex, ey, out);
    out.push_str(" with ");
    write_css_xy(c1x, c1y, out);
    out.push_str(" / ");
    write_css_xy(c2x, c2y, out);
}

fn write_css_shape_cmds(cmds: ShapeCmdsView<'_>, out: &mut String) {
    out.push_str("shape(evenodd from ");
    let mut started = false;
    cmds.for_each(|cmd| match cmd {
        ShapeCmd::MoveTo(x, y) => {
            if !started { started = true; } else { out.push_str(", move to "); }
            write_css_xy(x, y, out);
        }
        ShapeCmd::LineTo(x, y) => {
            if !started { out.push_str("0px 0px"); started = true; }
            out.push_str(", line to ");
            write_css_xy(x, y, out);
        }
        ShapeCmd::QuadTo { cx, cy, x, y } => {
            if !started { out.push_str("0px 0px"); started = true; }
            out.push_str(", curve to ");
            write_css_xy(x, y, out);
            out.push_str(" with ");
            write_css_xy(cx, cy, out);
        }
        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            if !started { out.push_str("0px 0px"); started = true; }
            write_css_curve_to(c1x, c1y, c2x, c2y, x, y, out);
        }
        ShapeCmd::Close => if started { out.push_str(", close"); },
    });
    if !started { out.push_str("0px 0px"); }
    out.push(')');
}
