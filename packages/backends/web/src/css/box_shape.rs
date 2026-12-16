//! Deterministic, injection-free CSS (`clip-path: shape(...)`, progressive `border-shape` /
//! `corner-shape`) and vector path `d="..."` emitters for [`BoxShape`] / [`BoxShapeView`].

use nativeview_abi::ColorRgba;
use nativeview_abi::num::write_f32;
use nativeview_store::{NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{Visual, VisualRef};
use nativeview_tables::{
    BoxShape, BoxShapeRes, BoxShapeView, CornerKind, CornerSpec, DimCoord, PathVerb, PolyVertex,
    PolyVerticesView, ShapeCmd, ShapeCmdsView, emit_box_shape, emit_box_shape_view,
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
/// CSS `@supports` condition for native `border-shape: shape(...)`.
pub const SUPPORTS_BORDER_SHAPE_PATH: &str = "(border-shape:shape(from 0px 0px, line to 1px 1px, close))";
/// CSS `@supports` condition for `clip-path: shape(...)`.
pub const SUPPORTS_CLIP_PATH_SHAPE: &str = "(clip-path:shape(from 0px 0px, line to 1px 1px, close))";
/// Custom property carrying a [`BoxShapeWebTier::CustomHybrid`] node's border color: the
/// rectangular CSS border stays transparent, and the native `border-shape` upgrade and the vector
/// overlay stroke read the color from here, so state and conditional rules recolor it.
pub const BORDER_COLOR_VAR: &str = "--nv-bs-bc";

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
            if all_round(corners)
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
            uniform_sharp_radius(verts).map(|r| if r <= 1e-3 { SUPPORTS_BORDER_SHAPE } else { SUPPORTS_BORDER_SHAPE_ROUND })
        }
        BoxShapeView::Inset { corners, .. } if !all_round(corners) => Some(SUPPORTS_BORDER_SHAPE_PATH),
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } => Some(SUPPORTS_BORDER_SHAPE),
        BoxShapeView::Path(_) => Some(SUPPORTS_BORDER_SHAPE_PATH),
        BoxShapeView::None | BoxShapeView::Capsule => None,
    }
}

/// The shared vertex radius of a polygon CSS `border-shape: polygon(round r, ...)` paints exactly:
/// every vertex has the same radius and no squircle smoothing. `None` otherwise.
fn uniform_sharp_radius(verts: PolyVerticesView<'_>) -> Option<f32> {
    let first_r = verts.get(0).map_or(0.0, |v| v.radius);
    (0..verts.len())
        .all(|i| verts.get(i).is_some_and(|v: PolyVertex| (v.radius - first_r).abs() < 1e-3 && v.smoothing <= 1e-4))
        .then_some(first_r)
}

#[inline]
fn all_round(corners: [CornerSpec; 4]) -> bool {
    corners.iter().all(|c| matches!(c.kind, CornerKind::Round) || c.radius.is_zero())
}

/// Returns `true` when `shape` requires the live `wasm32` `ResizeObserver` + pixel-exact
/// `clip-path: path(...)` / vector border overlay, given whether the browser `supports` each
/// `@supports` condition.
///
/// Exact complement of [`native_border_supports_condition`].
#[inline]
pub fn needs_wasm_box_shape_overlay(shape: BoxShapeView<'_>, supports: impl FnOnce(&'static str) -> bool) -> bool {
    classify_box_shape_web(shape) == BoxShapeWebTier::CustomHybrid
        && native_border_supports_condition(shape).is_none_or(|cond| !supports(cond))
}

/// Returns `true` when CSS `clip-path` cannot paint `Visual::clip_path` `shape` exactly, so the live
/// `wasm32` overlay sets a pixel-fitted `clip-path: path(...)`: rounded polygon vertices (CSS
/// `polygon()` has no vertex rounding), or `shape()` (custom corners, paths) where the browser
/// lacks it per `supports`.
#[inline]
pub fn needs_wasm_clip_path_overlay(shape: BoxShapeView<'_>, supports: impl FnOnce(&'static str) -> bool) -> bool {
    match shape {
        BoxShapeView::RoundedPolygon(verts) => {
            verts.len() >= 3 && (0..verts.len()).any(|i| verts.get(i).is_some_and(|v| v.radius > 1e-3))
        }
        BoxShapeView::Rect { corners } | BoxShapeView::Inset { corners, .. } if !all_round(corners) => {
            !supports(SUPPORTS_CLIP_PATH_SHAPE)
        }
        BoxShapeView::Path(cmds) => !cmds.is_empty() && !supports(SUPPORTS_CLIP_PATH_SHAPE),
        _ => false,
    }
}

/// The interned `nv.res.box_shape` behind `res` (a `Visual::border_shape` / `clip_path`), `None`
/// when unset or an interned `BoxShape::None`.
pub fn active_box_shape(store: &NodeStore, res: ResourceId) -> Option<BoxShapeView<'_>> {
    (!res.is_none()).then(|| store.resource::<BoxShapeRes>(res)).flatten().filter(|s| !s.is_none())
}

/// Writes the WASM overlay's `clip-path` value for SVG path data `d`: `path(evenodd, '<d>')`, the
/// `EvenOdd` fill every backend and `box_shape_contains_point` use for self-intersecting shapes.
pub fn write_clip_path_path(d: &str, out: &mut String) {
    out.push_str("path(evenodd, '");
    out.push_str(d);
    out.push_str("')");
}

/// Writes the `clip-path:<value>;` declaration of a `Visual::clip_path` shape (`none` when it is
/// degenerate).
pub(crate) fn write_clip_path_decl(shape: BoxShapeView<'_>, out: &mut String) {
    out.push_str("clip-path:");
    write_css_clip_shape(shape, out);
    out.push(';');
}

/// Writes the resolved CSS border color (`var(--nv-...)` when semantically bound, else `#rrggbb` /
/// `rgba(...)`, `transparent` when unset) into `out`.
pub(crate) fn write_border_color(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) {
    let bc_slot = store.tokens().has_any_palette().then(|| store.semantic_color_bindings(id)).flatten().map(|b| b.border_color).filter(|s| s.is_some());
    match bc_slot {
        Some(slot) => { write_semantic_color_var(slot, out); }
        None => ColorRgba::from(v.border_color()).write_css(out),
    }
}

/// Pushes the `@supports` native upgrade rule in `@layer nv-s` for a
/// [`BoxShapeWebTier::CustomHybrid`] node, bordered or not: browsers painting the shape natively
/// show the border in [`BORDER_COLOR_VAR`] (also when a state rule adds the width) and drop the
/// fallback `clip-path` the shape emitted (kept when it is an explicit `Visual::clip_path`).
pub(crate) fn push_border_shape_supports_rule(
    store: &NodeStore,
    id: NodeId,
    naming: CssClassNaming,
    allow_new: bool,
    has_rule: &impl Fn(&str) -> bool,
    out: &mut ResolvedNodeStyle,
) {
    let Some(vis) = store.try_row::<Visual>(id).filter(|v| !v.border_shape().is_none()) else { return };
    let Some(cond) = store.resource::<BoxShapeRes>(vis.border_shape()).and_then(native_border_supports_condition) else { return };
    let decls = if vis.clip_path().is_none() {
        "border-color:var(--nv-bs-bc);clip-path:none;"
    } else {
        "border-color:var(--nv-bs-bc);"
    };
    let cls = format_plugin_class(naming, "nv-bs-", &[cond.as_bytes(), b"\0", decls.as_bytes()]);
    if allow_new || has_rule(&cls) { out.push_supports_class_rule(cls, cond, decls.to_owned()); }
}

/// Writes `--nv-bs-bc:<color>;` and, for a bordered `position: static` node, the
/// `position:relative;` the vector border overlay anchors to, for a
/// [`BoxShapeWebTier::CustomHybrid`] node.
pub(crate) fn write_custom_border_decls(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) {
    out.push_str(BORDER_COLOR_VAR);
    out.push(':');
    write_border_color(store, id, v, out);
    out.push(';');
    let is_static = store.try_row::<nativeview_tables::tables::Layout>(id)
        .is_none_or(|l| l.position() == nativeview_tables::tables::Position::Static);
    if v.border_width() > 0.0 && is_static { out.push_str("position:relative;"); }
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
            if all_round(corners) {
                out.push_str("inset(0px round ");
                write_css_corners_radii(corners, out);
                out.push(')');
            } else {
                write_css_rect_as_shape(corners, [DimCoord::ZERO; 4], out);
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
        BoxShapeView::Inset { top, right, bottom, left, corners } if !all_round(corners) => {
            write_css_rect_as_shape(corners, [top, right, bottom, left], out);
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
            // Heterogeneous radii or squircle smoothing: native `border-shape` would paint sharp
            // or circular vertices over the exact fallback, so leave it to `clip-path` + overlay.
            let Some(r) = uniform_sharp_radius(verts).filter(|_| verts.len() >= 3) else { return };
            out.push_str("border-shape:polygon(");
            if r > 0.0 {
                out.push_str("round ");
                push_num(out, r);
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

/// What a state/conditional patch staging `Visual::border_shape` must leave to other decls.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShapePatchCtx {
    /// No `clip-path` is patched or set on the base: the shape owns `clip-path`.
    pub(crate) owns_clip_path: bool,
    /// The patch writes `Visual::border_radius` itself.
    pub(crate) radius_patched: bool,
    /// The base shape is [`BoxShapeWebTier::CustomHybrid`] and the patch leaves the border color:
    /// a patched non-custom shape shows the base color from [`BORDER_COLOR_VAR`] again.
    pub(crate) restore_border_color: bool,
}

impl ShapePatchCtx {
    /// Context for a patch with Visual write mask `vm` on a node with base facts `node`.
    pub(crate) fn new(vm: Option<&[u32]>, clip_patched: bool, node: crate::patch_css::PatchNodeCtx<'_>) -> Self {
        let written = |f: fn(&[u32]) -> bool| vm.is_some_and(f);
        Self {
            owns_clip_path: !clip_patched && !node.clip_path,
            radius_patched: written(|m| nativeview_store::prop_written(m, Visual::BORDER_RADIUS)),
            restore_border_color: node.custom_border_shape
                && !written(|m| nativeview_store::prop_written(m, Visual::BORDER_COLOR)),
        }
    }
}

pub(crate) fn write_border_shape_patch_decls(shape: Option<BoxShapeView<'_>>, ctx: ShapePatchCtx, out: &mut String) {
    let tier = shape.map_or(BoxShapeWebTier::None, classify_box_shape_web);
    match (shape, tier) {
        (Some(s), BoxShapeWebTier::CustomHybrid) => {
            write_border_shape_node_decls(s, ctx.owns_clip_path, out);
            return;
        }
        (Some(s), BoxShapeWebTier::NativeCssOnly) => {
            write_css_border_shape(s, out);
            out.push_str("border-shape:none;");
            if !matches!(s, BoxShapeView::Rect { corners } if matches!(corners[0].kind, CornerKind::Squircle)) {
                out.push_str("corner-shape:round;");
            }
        }
        _ => {
            out.push_str("border-shape:none;corner-shape:round;");
            if !ctx.radius_patched { out.push_str("border-radius:0px;"); }
        }
    }
    if ctx.owns_clip_path { out.push_str("clip-path:none;"); }
    if ctx.restore_border_color { out.push_str("border-color:var(--nv-bs-bc);"); }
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

/// Emits `shape(...)` for a per-corner rect inset by `[top, right, bottom, left]`.
fn write_css_rect_as_shape(corners: [CornerSpec; 4], [top, right, bottom, left]: [DimCoord; 4], out: &mut String) {
    const KAPPA: f32 = 0.552_284_8;
    let r = [corners[0].radius, corners[1].radius, corners[2].radius, corners[3].radius];
    let (x0, y0, x1, y1) = (left, top, DimCoord::FULL - right, DimCoord::FULL - bottom);

    out.push_str("shape(from ");
    write_css_xy(x0 + r[0], y0, out);
    out.push_str(", line to ");
    write_css_xy(x1 - r[1], y0, out);
    write_css_rect_corner_cmd(corners[1], |u, v| (x1 - u, y0 + v), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(x1, y1 - r[2], out);
    write_css_rect_corner_cmd(corners[2], |u, v| (x1 - v, y1 - u), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(x0 + r[3], y1, out);
    write_css_rect_corner_cmd(corners[3], |u, v| (x0 + u, y1 - v), KAPPA, out);
    out.push_str(", line to ");
    write_css_xy(x0, y0 + r[0], out);
    write_css_rect_corner_cmd(corners[0], |u, v| (x0 + v, y0 + u), KAPPA, out);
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
