//! SSR-safe CSS custom property propagation and fallback declarations for
//! [`CornerRadiusMode::Concentric`].
//!
//! Rounded containers with explicit uniform `border_radius` publish `--nv-cr-outer` and
//! `--nv-cr-inset` (own padding + border width). Concentric descendants emit
//! `border-radius:max(<min_r>px,calc(var(--nv-cr-outer,0px) - var(--nv-cr-inset,0px)))` for
//! zero-CLS SSR rendering before the sparse WASM `ConcentricManager` upgrades them to exact
//! 4-corner geometric insets (including arbitrary nesting and `DisplayCornerRadii`).

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, CornerRadiusMode, CornerShapeKind, Layout, Visual, VisualRef,
};
use nativeview_tables::BoxShapeView;

use crate::caps::WebCap;
use crate::css::borders::{
    has_custom_dash_border, has_inset_box_shadow, load_box_borders, write_non_inset_box_shadow_css,
};
use crate::css::box_shape::active_box_shape;
use crate::css::resolved_style::ResolvedNodeStyle;
use crate::css::{format_plugin_class, write_calc_px, CssClassNaming};

#[inline]
fn finite_pos(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Extracts the uniform explicit pixel radius of `v` when eligible to seed `--nv-cr-outer`.
fn uniform_explicit_radius(store: &NodeStore, v: VisualRef<'_>) -> Option<f32> {
    if v.corner_radius_mode() != CornerRadiusMode::Explicit
        || v.corner_shape() == CornerShapeKind::Square
    {
        return None;
    }
    if let Some(shape) = active_box_shape(store, v.border_shape()) {
        return match shape {
            BoxShapeView::Rect { corners } => {
                let first = corners[0].radius;
                if first.pct.abs() <= 1e-5
                    && first.px.is_finite()
                    && first.px > 0.0
                    && corners.iter().all(|c| {
                        c.radius.pct.abs() <= 1e-5 && (c.radius.px - first.px).abs() <= 1e-3
                    })
                {
                    Some(first.px)
                } else {
                    None
                }
            }
            _ => None,
        };
    }
    let r = finite_pos(v.border_radius());
    (r > 0.0).then_some(r)
}

/// Extracts uniform point padding from `Layout` (returns the smallest non-negative point padding
/// across all four edges when all four are point lengths, or `0.0` otherwise).
fn uniform_padding_px(store: &NodeStore, id: NodeId) -> f32 {
    let Some(l) = store.try_row::<Layout>(id) else {
        return 0.0;
    };
    let lens = [l.padding_top(), l.padding_right(), l.padding_bottom(), l.padding_left()];
    if !lens.iter().all(|p| p.is_points()) {
        return 0.0;
    }
    lens.into_iter()
        .map(|p| finite_pos(p.value()))
        .fold(f32::INFINITY, f32::min)
        .min(1e6)
}

/// Extracts uniform point margin from `Layout` when all four sides are identical positive points.
fn uniform_margin_px(store: &NodeStore, id: NodeId) -> f32 {
    let Some(l) = store.try_row::<Layout>(id) else {
        return 0.0;
    };
    let lens = [l.margin_top(), l.margin_right(), l.margin_bottom(), l.margin_left()];
    if !lens.iter().all(|m| m.is_points()) {
        return 0.0;
    }
    let vals = lens.map(|m| finite_pos(m.value()));
    if vals[0] > 0.0 && vals.iter().all(|&v| (v - vals[0]).abs() <= 1e-3) {
        vals[0]
    } else {
        0.0
    }
}

/// Publishes `--nv-cr-outer` and `--nv-cr-inset` on rounded explicit containers so concentric
/// descendants render accurately in zero-JS SSR.
pub(crate) fn write_concentric_vars(
    store: &NodeStore,
    id: NodeId,
    v: VisualRef<'_>,
    out: &mut String,
) {
    let Some(outer_r) = uniform_explicit_radius(store, v) else {
        return;
    };
    let bw = if v.border_style() != BorderStyle::None { finite_pos(v.border_width()) } else { 0.0 };
    let inset = bw + uniform_padding_px(store, id);
    out.push_str("--nv-cr-outer:");
    write_calc_px(outer_r, out);
    out.push_str(";--nv-cr-inset:");
    write_calc_px(inset, out);
    out.push(';');
}

/// Returns `true` when `v` uses `CornerRadiusMode::Concentric` with a non-circular corner curve
/// (`CornerCurve::Continuous` or non-`Round`/non-`Square` `CornerShapeKind`) and no authored
/// `Visual::border_shape`, requiring SVG chrome hooks (`--nv-bs-bc`, `position:relative`, and
/// `@supports not (corner-shape:...)`) on browsers without native `corner-shape`.
#[inline]
pub(crate) fn concentric_needs_shape_chrome(v: VisualRef<'_>) -> bool {
    v.corner_radius_mode() == CornerRadiusMode::Concentric
        && v.border_shape().is_none()
        && match v.corner_shape() {
            CornerShapeKind::Round => v.corner_curve() == CornerCurve::Continuous,
            CornerShapeKind::Square => false,
            _ => true,
        }
}

/// Returns the [`WebCap`] whose CSS `@supports` condition gates native `corner-shape` painting
/// for a concentric non-circular node.
#[inline]
pub(crate) fn concentric_supports_cap(v: VisualRef<'_>) -> Option<WebCap> {
    if !concentric_needs_shape_chrome(v) {
        return None;
    }
    Some(match v.corner_shape() {
        CornerShapeKind::Squircle => WebCap::CornerShapeSquircle,
        _ => WebCap::CornerShape,
    })
}

/// Pushes the `@supports not (corner-shape:...)` fallback rule in `@layer nv-s` for a concentric
/// non-circular node (transparent CSS border so SVG chrome strokes cleanly without double-paint,
/// `border-radius:0px;` when no explicit `clip_path`, and inset-shadow suppression on fallback).
pub(crate) fn push_concentric_supports_rule(
    store: &NodeStore,
    id: NodeId,
    naming: CssClassNaming,
    allow_new: bool,
    has_rule: &impl Fn(&str) -> bool,
    out: &mut ResolvedNodeStyle,
) {
    let Some(vis) = store.try_row::<Visual>(id) else {
        return;
    };
    let Some(cond) = concentric_supports_cap(vis).and_then(WebCap::css_condition) else {
        return;
    };
    let bb = if nativeview_tables::usage::box_borders_used() {
        load_box_borders(store, vis.box_borders())
    } else {
        None
    };
    let has_custom_dash = has_custom_dash_border(vis, bb.as_ref());
    let has_inset_shadow = has_inset_box_shadow(store, vis.box_shadows());
    let mut fb_decls = String::new();
    if !has_custom_dash {
        fb_decls.push_str("border-color:transparent;");
    }
    if vis.clip_path().is_none() {
        fb_decls.push_str("border-radius:0px;");
    }
    if has_inset_shadow {
        write_non_inset_box_shadow_css(bb.as_ref(), vis.box_shadows(), store, &mut fb_decls);
    }
    if !fb_decls.is_empty() {
        let fallback = format!("not {cond}");
        let cls =
            format_plugin_class(naming, "nv-bsf-", &[fallback.as_bytes(), b"\0", fb_decls.as_bytes()]);
        if allow_new || has_rule(&cls) {
            out.push_supports_class_rule(cls, &fallback, fb_decls);
        }
    }
}

/// Emits the SSR concentric `border-radius:max(<min_r>px,calc(var(--nv-cr-outer,0px) - ...))`
/// declaration for a `CornerRadiusMode::Concentric` node.
pub(crate) fn write_concentric_radius_decl(
    store: Option<&NodeStore>,
    id: Option<NodeId>,
    min_r: f32,
    out: &mut String,
) {
    let floor_r = finite_pos(min_r);
    let margin = store.zip(id).map_or(0.0, |(s, nid)| uniform_margin_px(s, nid));
    out.push_str("border-radius:max(");
    write_calc_px(floor_r, out);
    out.push_str(",calc(var(--nv-cr-outer,0px) - var(--nv-cr-inset,0px)");
    if margin > 0.0 {
        out.push_str(" - ");
        write_calc_px(margin, out);
    }
    out.push_str("));");
}
