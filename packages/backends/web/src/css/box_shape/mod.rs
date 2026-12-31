//! Deterministic, injection-free CSS (`clip-path: shape(...)`, progressive `border-shape` /
//! `corner-shape`) and vector path `d="..."` emitters for [`BoxShape`] / [`BoxShapeView`].

mod path;

pub use path::{
    write_path_data, write_path_data_mapped, write_path_data_view, write_ring_path_data,
};

use nativeview_abi::ColorRgba;
use nativeview_abi::num::write_f32;
use nativeview_engine::shape::squircle::CONTINUOUS_CORNER_EXTENSION;
use nativeview_engine::shape::{CornerKindExt, superellipse_corner_cubics};
use nativeview_store::{Length, NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{
    CornerCurve, CornerRadiusMode, CornerShapeKind, Layout, Overflow, VisualRef,
};
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_tables::tables::is_node_rtl;
use nativeview_tables::{
    BoxShape, BoxShapeRes, BoxShapeView, CornerKind, CornerSpec, DimCoord, PolyVertex,
    PolyVerticesView, ShapeCmd, ShapeCmdsView,
};

use crate::caps::WebCap;

#[cfg(any(target_arch = "wasm32", test))]
use super::borders::load_box_borders;
use super::tokens::write_semantic_color_var;
use super::WriteCss;

pub(crate) use super::borders::push_border_shape_supports_rule;

/// Backend-managed internal vector overlay marker (ignored by child reconciliation and hydration).
pub const SHAPE_CHROME_ATTR: &str = "data-nv-shape-chrome";
/// Custom property carrying a `CustomHybrid` node's border color for native/SVG recoloring.
pub const BORDER_COLOR_VAR: &str = "--nv-bs-bc";
/// Non-inheriting custom property carrying a `CustomHybrid` node's effective border color under
/// `@supports` (`var(--nv-bs-bc)` when native shape borders are supported, else `transparent`).
pub const BORDER_COLOR_EFF_VAR: &str = "--nv-bs-eff-bc";
/// Non-inheriting custom property carrying a `CustomHybrid` node's effective clip-path under
/// `@supports` (`none` when native shape borders are supported, else fallback `clip-path`).
pub const CLIP_PATH_EFF_VAR: &str = "--nv-bs-eff-clip";
/// Custom property carrying a `CustomHybrid` node's background color/fill for `<svg>` chrome.
pub const BG_COLOR_VAR: &str = "--nv-bs-bg";

/// Web W2 progressive hybrid rendering tier for a [`BoxShapeView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxShapeWebTier {
    /// No active shape (`BoxShapeView::None` or degenerate empty path / `< 3`-vertex polygon).
    None,
    /// Pure CSS fast path (`Capsule` or per-corner `Round`).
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
            if all_round(corners) { BoxShapeWebTier::NativeCssOnly } else { BoxShapeWebTier::CustomHybrid }
        }
        BoxShapeView::RoundedPolygon(verts) => if verts.len() >= 3 { BoxShapeWebTier::CustomHybrid } else { BoxShapeWebTier::None },
        BoxShapeView::Path(cmds) => if cmds.is_empty() { BoxShapeWebTier::None } else { BoxShapeWebTier::CustomHybrid },
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } => BoxShapeWebTier::CustomHybrid,
    }
}

/// Returns the [`WebCap`] (its `@supports` condition) under which a browser natively paints borders
/// along a [`BoxShapeWebTier::CustomHybrid`] shape without needing the WASM overlay.
#[inline]
pub fn native_border_supports_condition(shape: BoxShapeView<'_>) -> Option<WebCap> {
    if classify_box_shape_web(shape) != BoxShapeWebTier::CustomHybrid { return None; }
    match shape {
        BoxShapeView::Rect { corners } => Some(if corners.iter().any(|c| c.kind.canonical() == CornerKind::Squircle) {
            WebCap::CornerShapeSquircle
        } else {
            WebCap::CornerShape
        }),
        BoxShapeView::RoundedPolygon(verts) => {
            uniform_sharp_radius(verts).map(|r| if r <= 1e-3 { WebCap::BorderShape } else { WebCap::BorderShapeRound })
        }
        BoxShapeView::Inset { corners, .. } if !all_round(corners) => Some(WebCap::BorderShapePath),
        BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } | BoxShapeView::Inset { .. } => Some(WebCap::BorderShape),
        BoxShapeView::Path(_) => Some(WebCap::BorderShapePath),
        BoxShapeView::None | BoxShapeView::Capsule => None,
    }
}

/// Computes the CSS Borders Level 4 `(border_radius_px, superellipse_k)` matching Apple's
/// G2 continuous corner (`CONTINUOUS_CORNER_EXTENSION = 1.528665`, circular core radius `r`,
/// smoothly collapsing to pure circular `round` as `r -> min(w, h) / 2`).
/// Returns `None` when `r` is non-positive/non-finite, `>= 999.0`, or collapses to a full
/// circular pill/circle (`s <= 1e-3`).
pub(crate) fn apple_continuous_css_corner(
    r: f32,
    layout_w: Option<f32>,
    layout_h: Option<f32>,
) -> Option<(f32, f32)> {
    if !r.is_finite() || r <= 0.0 || r >= 999.0 {
        return None;
    }
    let pos = |d: Option<f32>| d.filter(|&v| v.is_finite() && v > 0.0);
    let min_side = match (pos(layout_w), pos(layout_h)) {
        (Some(w), Some(h)) => Some(w.min(h)),
        (Some(d), None) | (None, Some(d)) => Some(d),
        (None, None) => None,
    };
    let s = match min_side {
        Some(ms) => ((0.5 * ms / r - 1.0) / (CONTINUOUS_CORNER_EXTENSION - 1.0)).clamp(0.0, 1.0),
        None => 1.0,
    };
    if s <= 1e-3 {
        return None;
    }
    let css_r = r * (1.0 + (CONTINUOUS_CORNER_EXTENSION - 1.0) * s);
    let css_k = 1.0 + 0.70 * s;
    Some((css_r, css_k))
}

/// Extracts fixed point `(width, height)` from `Layout` when authored as positive finite points.
#[inline]
pub(crate) fn fixed_layout_dims(store: &NodeStore, id: NodeId) -> (Option<f32>, Option<f32>) {
    let Some(l) = store.try_row::<Layout>(id) else { return (None, None) };
    let pts = |len: Length| {
        if len.is_points() {
            let v = len.value();
            (v.is_finite() && v > 0.0).then_some(v)
        } else {
            None
        }
    };
    (pts(l.width()), pts(l.height()))
}

/// Border shape `v` paints on the web (`Visual::border_shape` composed with `corner_shape`, else
/// scalar non-round `corner_shape` / `CornerCurve::Continuous` `border_radius`).
pub fn node_border_shape<'s>(store: &'s NodeStore, v: VisualRef<'_>) -> Option<BoxShapeView<'s>> {
    node_border_shape_for(store, None, v)
}

/// Layout-aware [`node_border_shape`], collapsing finite-dimension `CornerCurve::Continuous`
/// pills/circles to pure circular CSS `border-radius`.
pub(crate) fn node_border_shape_for<'s>(
    store: &'s NodeStore,
    id: Option<NodeId>,
    v: VisualRef<'_>,
) -> Option<BoxShapeView<'s>> {
    let cs = v.corner_shape();
    if let Some(shape) = active_box_shape(store, v.border_shape()) {
        if let BoxShapeView::Rect { mut corners } = shape {
            if cs == CornerShapeKind::Square {
                for c in &mut corners {
                    c.radius = DimCoord::ZERO;
                    c.kind = CornerKind::Round;
                }
                return Some(BoxShapeView::Rect { corners });
            } else if cs != CornerShapeKind::Round {
                let kind = cs.to_corner_kind();
                for c in &mut corners {
                    c.kind = kind;
                }
                return Some(BoxShapeView::Rect { corners });
            }
        }
        return Some(shape);
    }
    scalar_squircle_for(store, id, v)
}

/// Converts `Squircle`/`Smooth` corners to `Superellipse` so fallback paths match CSS `corner-shape`.
pub fn web_corner_curves(shape: BoxShape) -> BoxShape {
    let web = |corners: [CornerSpec; 4]| {
        corners.map(|c| match c.kind {
            k @ (CornerKind::Squircle | CornerKind::Smooth(_)) => {
                CornerSpec { kind: CornerKind::Superellipse(k.superellipse_param()), ..c }
            }
            _ => c,
        })
    };
    match shape {
        BoxShape::Rect { corners } => BoxShape::Rect { corners: web(corners) },
        BoxShape::Inset { top, right, bottom, left, corners } => {
            BoxShape::Inset { top, right, bottom, left, corners: web(corners) }
        }
        other => other,
    }
}

/// Shaped rect for a scalar non-round `corner_shape` or `CornerCurve::Continuous` `border_radius`.
#[allow(dead_code)]
pub(crate) fn scalar_squircle<'s>(v: VisualRef<'_>) -> Option<BoxShapeView<'s>> {
    scalar_squircle_dims(v, (None, None))
}

/// Layout-aware [`scalar_squircle`], collapsing finite-dimension `CornerCurve::Continuous`
/// pills/circles to `None` so they stay on pure CSS `border-radius`.
pub(crate) fn scalar_squircle_for<'s>(
    store: &'s NodeStore,
    id: Option<NodeId>,
    v: VisualRef<'_>,
) -> Option<BoxShapeView<'s>> {
    let dims = id.map_or((None, None), |nid| fixed_layout_dims(store, nid));
    scalar_squircle_dims(v, dims)
}

fn scalar_squircle_dims<'s>(
    v: VisualRef<'_>,
    (lw, lh): (Option<f32>, Option<f32>),
) -> Option<BoxShapeView<'s>> {
    if v.corner_radius_mode() == CornerRadiusMode::Concentric {
        return None;
    }
    let r = v.border_radius();
    if !v.border_shape().is_none() || !r.is_finite() || r <= 0.0 {
        return None;
    }
    match v.corner_shape() {
        CornerShapeKind::Round => (v.corner_curve() == CornerCurve::Continuous)
            .then(|| apple_continuous_css_corner(r, lw, lh))
            .flatten()
            .map(|(css_r, css_k)| BoxShapeView::Rect {
                corners: [CornerSpec::new(css_r, CornerKind::Superellipse(css_k)); 4],
            }),
        CornerShapeKind::Square => None,
        other => Some(BoxShapeView::Rect {
            corners: [CornerSpec::new(r, other.to_corner_kind()); 4],
        }),
    }
}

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

/// Returns `true` when `shape` requires the live `wasm32` overlay (complement of [`native_border_supports_condition`]).
#[inline]
pub fn needs_wasm_box_shape_overlay(shape: BoxShapeView<'_>, supports: impl FnOnce(WebCap) -> bool) -> bool {
    classify_box_shape_web(shape) == BoxShapeWebTier::CustomHybrid
        && native_border_supports_condition(shape).is_none_or(|cap| !supports(cap))
}

/// Returns `true` when CSS `clip-path` cannot paint `Visual::clip_path` `shape` exactly.
#[inline]
pub fn needs_wasm_clip_path_overlay(shape: BoxShapeView<'_>, supports: impl FnOnce(WebCap) -> bool) -> bool {
    match shape {
        BoxShapeView::RoundedPolygon(verts) => {
            verts.len() >= 3 && (0..verts.len()).any(|i| verts.get(i).is_some_and(|v| v.radius > 1e-3))
        }
        BoxShapeView::Rect { corners } | BoxShapeView::Inset { corners, .. } if !all_round(corners) => {
            !supports(WebCap::ClipPathShape)
        }
        BoxShapeView::Path(cmds) => {
            !cmds.is_empty() && !is_pure_px_path(cmds) && !supports(WebCap::ClipPathShape)
        }
        _ => false,
    }
}

/// Interned `nv.res.box_shape` behind `res`, `None` when unset or `BoxShape::None`.
pub fn active_box_shape(store: &NodeStore, res: ResourceId) -> Option<BoxShapeView<'_>> {
    (!res.is_none()).then(|| store.resource::<BoxShapeRes>(res)).flatten().filter(|s| !s.is_none())
}

/// Writes the WASM overlay's `clip-path` value for SVG path data `d` with explicit fill rule.
pub fn write_clip_path_path_with_rule(
    d: &str,
    rule: nativeview_tables::ShapeFillRule,
    out: &mut String,
) {
    out.push_str(match rule {
        nativeview_tables::ShapeFillRule::EvenOdd => "path(evenodd, '",
        nativeview_tables::ShapeFillRule::NonZero => "path(nonzero, '",
    });
    out.push_str(d);
    out.push_str("')");
}

/// Writes the WASM overlay's `clip-path` value for SVG path data `d`: `path(evenodd, '<d>')`.
pub fn write_clip_path_path(d: &str, out: &mut String) {
    write_clip_path_path_with_rule(d, nativeview_tables::ShapeFillRule::EvenOdd, out);
}

/// Writes `clip-path:<value>;` for a `Visual::clip_path` shape.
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

/// Resolved active border widths `[top, right, bottom, left]` (`0.0` when `width <= 0` or
/// `BorderStyle::None`), honoring inherited ancestor `Layout::DIRECTION` for logical inline sides.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn resolved_border_widths(store: &NodeStore, id: NodeId, v: VisualRef<'_>) -> [f32; 4] {
    let bb = if nativeview_tables::usage::box_borders_used() { load_box_borders(store, v.box_borders()) } else { None };
    let is_rtl = is_node_rtl(store, id);
    nativeview_tables::BoxBorders::resolve_layout_widths(v.border_width(), v.border_style(), bb.as_ref(), is_rtl)
}

/// Emits `--nv-bs-bg` and per-axis overflow space toggles (`--nv-bs-vx`/`--nv-bs-vy` -> `--nv-bs-vis`
/// -> `--nv-bs-ov-*`) so overlapping CSS state rules compose purely in CSS without ancestor leakage.
pub(crate) fn write_custom_bg_and_state_var_decls(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) {
    out.push_str(BG_COLOR_VAR);
    out.push(':');
    if nativeview_tables::usage::background_fill_used()
        && !v.background_fill().is_none()
        && let Some(fill) = store.resource::<nativeview_tables::tables::BackgroundFillRes>(v.background_fill())
    {
        fill.write_css(out);
    } else if nativeview_tables::usage::token_palette_used()
        && store.tokens().has_any_palette()
        && let Some(slot) = store.semantic_color_bindings(id).map(|b| b.background).filter(|s| s.is_some())
    {
        write_semantic_color_var(slot, out);
    } else if v.background() != nativeview_store::Rgba::TRANSPARENT {
        ColorRgba::from(v.background()).write_css(out);
    } else {
        out.push_str("transparent");
    }
    out.push_str(if v.overflow_x() == Overflow::Visible { ";--nv-bs-vx: ;" } else { ";--nv-bs-vx:initial;" });
    out.push_str(if v.overflow_y() == Overflow::Visible { "--nv-bs-vy: ;" } else { "--nv-bs-vy:initial;" });
    out.push_str("--nv-bs-vis:var(--nv-bs-vx) var(--nv-bs-vy);--nv-bs-ov-clip:var(--nv-bs-vis) none;--nv-bs-ov-bg:var(--nv-bs-vis) transparent;--nv-bs-ov-bc:var(--nv-bs-vis) transparent;--nv-bs-ov-fo:var(--nv-bs-vis) block;--nv-bs-ov-pad:var(--nv-bs-vis) none;--nv-bs-ov-z:var(--nv-bs-vis) -1;");
}

#[inline]
pub(crate) fn push_num(out: &mut String, v: f32) {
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

/// Superellipse parameters at or above this are written as the `square` keyword.
const SQUARE_PARAM: f32 = 1e4;

pub(crate) fn write_css_corner_kind(kind: CornerKind, out: &mut String) {
    match kind.canonical() {
        CornerKind::Round => out.push_str("round"),
        CornerKind::Squircle => out.push_str("squircle"),
        CornerKind::Bevel => out.push_str("bevel"),
        CornerKind::Scoop => out.push_str("scoop"),
        CornerKind::Notch => out.push_str("notch"),
        k @ (CornerKind::Superellipse(_) | CornerKind::Smooth(_)) => {
            let k = k.superellipse_param();
            if k >= SQUARE_PARAM {
                out.push_str("square");
            } else {
                out.push_str("superellipse(");
                push_num(out, k);
                out.push(')');
            }
        }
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
            if is_pure_px_path(cmds) {
                write_css_pure_px_path(cmds, out);
            } else {
                write_css_shape_cmds(cmds, out);
            }
            true
        }
    }
}

/// Emits progressive CSS `border-shape` / `corner-shape` / `border-radius` declarations into `out`
/// for browsers supporting CSS Borders & Box Decorations Level 4.
pub fn write_css_border_shape(shape: BoxShapeView<'_>, out: &mut String) {
    write_css_border_shape_opts(shape, false, out);
}

fn write_css_border_shape_opts_rect(corners: [CornerSpec; 4], corners_logical: bool, out: &mut String) {
    if corners_logical {
        for (prop, c) in [
            ("border-start-start-radius:", corners[0]), ("border-start-end-radius:", corners[1]),
            ("border-end-end-radius:", corners[2]), ("border-end-start-radius:", corners[3]),
        ] {
            out.push_str(prop); write_css_coord(c.radius, out); out.push(';');
        }
    } else {
        out.push_str("border-radius:"); write_css_corners_radii(corners, out); out.push(';');
    }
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

pub(crate) fn write_css_border_shape_opts(shape: BoxShapeView<'_>, corners_logical: bool, out: &mut String) {
    match shape {
        BoxShapeView::None => {}
        BoxShapeView::Capsule => out.push_str("border-radius:9999px;"),
        BoxShapeView::Rect { corners } => write_css_border_shape_opts_rect(corners, corners_logical, out),
        BoxShapeView::RoundedPolygon(verts) => {
            let Some(r) = uniform_sharp_radius(verts).filter(|_| verts.len() >= 3) else { return };
            out.push_str("border-shape:polygon(");
            if r > 0.0 { out.push_str("round "); push_num(out, r); out.push_str("px"); }
            else { out.push_str("evenodd"); }
            for i in 0..verts.len() {
                let v = verts.get(i).unwrap_or_default();
                out.push_str(", "); write_css_xy(v.x, v.y, out);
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

pub(crate) fn write_border_shape_node_decls(shape: BoxShapeView<'_>, emit_clip_path: bool, corners_logical: bool, use_eff_clip_var: bool, out: &mut String) {
    match classify_box_shape_web(shape) {
        BoxShapeWebTier::None => {}
        BoxShapeWebTier::NativeCssOnly => write_css_border_shape_opts(shape, corners_logical, out),
        BoxShapeWebTier::CustomHybrid => {
            if emit_clip_path {
                let mark = out.len();
                out.push_str(if use_eff_clip_var { "clip-path:var(--nv-bs-eff-clip," } else { "clip-path:" });
                if write_css_clip_shape(shape, out) {
                    if use_eff_clip_var { out.push(')'); }
                    out.push(';');
                } else { out.truncate(mark); }
            }
            write_css_border_shape_opts(shape, corners_logical, out);
        }
    }
}

fn write_css_corners_radii(corners: [CornerSpec; 4], out: &mut String) {
    if corners.iter().all(|c| c.radius == corners[0].radius) { write_css_coord(corners[0].radius, out); }
    else {
        for (idx, c) in corners.iter().enumerate() {
            if idx > 0 { out.push(' '); }
            write_css_coord(c.radius, out);
        }
    }
}

fn write_css_rect_as_shape(corners: [CornerSpec; 4], [top, right, bottom, left]: [DimCoord; 4], out: &mut String) {
    let r = [corners[0].radius, corners[1].radius, corners[2].radius, corners[3].radius];
    let (x0, y0, x1, y1) = (left, top, DimCoord::FULL - right, DimCoord::FULL - bottom);
    out.push_str("shape(from "); write_css_xy(x0 + r[0], y0, out);
    out.push_str(", line to "); write_css_xy(x1 - r[1], y0, out);
    write_css_rect_corner_cmd(corners[1], |u, v| (x1 - u, y0 + v), out);
    out.push_str(", line to "); write_css_xy(x1, y1 - r[2], out);
    write_css_rect_corner_cmd(corners[2], |u, v| (x1 - v, y1 - u), out);
    out.push_str(", line to "); write_css_xy(x0 + r[3], y1, out);
    write_css_rect_corner_cmd(corners[3], |u, v| (x0 + u, y1 - v), out);
    out.push_str(", line to "); write_css_xy(x0, y0 + r[0], out);
    write_css_rect_corner_cmd(corners[0], |u, v| (x0 + v, y0 + u), out);
    out.push_str(", close)");
}

fn write_css_rect_corner_cmd(spec: CornerSpec, map: impl Fn(DimCoord, DimCoord) -> (DimCoord, DimCoord), out: &mut String) {
    let r = spec.radius;
    let [c1, c2, mid, c3, c4] = superellipse_corner_cubics(spec.kind.canonical().superellipse_param());
    let at = |(u, v): (f32, f32)| map(r * u, r * v);
    let ((c1x, c1y), (c2x, c2y), (mx, my)) = (at(c1), at(c2), at(mid));
    write_css_curve_to(c1x, c1y, c2x, c2y, mx, my, out);
    let ((c3x, c3y), (c4x, c4y), (ex, ey)) = (at(c3), at(c4), map(DimCoord::ZERO, r));
    write_css_curve_to(c3x, c3y, c4x, c4y, ex, ey, out);
}

fn write_css_curve_to(c1x: DimCoord, c1y: DimCoord, c2x: DimCoord, c2y: DimCoord, ex: DimCoord, ey: DimCoord, out: &mut String) {
    out.push_str(", curve to "); write_css_xy(ex, ey, out);
    out.push_str(" with "); write_css_xy(c1x, c1y, out);
    out.push_str(" / "); write_css_xy(c2x, c2y, out);
}

fn is_pure_px_path(cmds: ShapeCmdsView<'_>) -> bool {
    let (mut pure_px, is_px) = (true, |c: DimCoord| !c.pct.is_finite() || c.pct.abs() <= 1e-5);
    cmds.for_each(|cmd| match cmd {
        ShapeCmd::MoveTo(x, y) | ShapeCmd::LineTo(x, y) => pure_px &= is_px(x) && is_px(y),
        ShapeCmd::QuadTo { cx, cy, x, y } => pure_px &= is_px(cx) && is_px(cy) && is_px(x) && is_px(y),
        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => pure_px &= is_px(c1x) && is_px(c1y) && is_px(c2x) && is_px(c2y) && is_px(x) && is_px(y),
        ShapeCmd::Close => {}
    });
    pure_px
}

fn write_css_pure_px_path(cmds: ShapeCmdsView<'_>, out: &mut String) {
    out.push_str(if cmds.fill_rule() == nativeview_tables::ShapeFillRule::EvenOdd { "path(evenodd, '" } else { "path(nonzero, '" });
    let mut first = true;
    cmds.for_each(|cmd| {
        if !first { out.push(' '); }
        first = false;
        match cmd {
            ShapeCmd::MoveTo(x, y) => { out.push('M'); write_path_xy(x.px, y.px, out); }
            ShapeCmd::LineTo(x, y) => { out.push('L'); write_path_xy(x.px, y.px, out); }
            ShapeCmd::QuadTo { cx, cy, x, y } => { out.push('Q'); write_path_xy(cx.px, cy.px, out); out.push(' '); write_path_xy(x.px, y.px, out); }
            ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                out.push('C'); write_path_xy(c1x.px, c1y.px, out); out.push(' ');
                write_path_xy(c2x.px, c2y.px, out); out.push(' '); write_path_xy(x.px, y.px, out);
            }
            ShapeCmd::Close => out.push('Z'),
        }
    });
    out.push_str("')");
}

fn write_css_shape_cmds(cmds: ShapeCmdsView<'_>, out: &mut String) {
    out.push_str(if cmds.fill_rule() == nativeview_tables::ShapeFillRule::EvenOdd { "shape(evenodd from " } else { "shape(nonzero from " });
    let mut started = false;
    cmds.for_each(|cmd| match cmd {
        ShapeCmd::MoveTo(x, y) => { if !started { started = true; } else { out.push_str(", move to "); } write_css_xy(x, y, out); }
        ShapeCmd::LineTo(x, y) => { if !started { out.push_str("0px 0px"); started = true; } out.push_str(", line to "); write_css_xy(x, y, out); }
        ShapeCmd::QuadTo { cx, cy, x, y } => {
            if !started { out.push_str("0px 0px"); started = true; }
            out.push_str(", curve to "); write_css_xy(x, y, out); out.push_str(" with "); write_css_xy(cx, cy, out);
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
