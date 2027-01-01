//! The corners and the clip of a rule: radius, mode, curve and shape depend on each other, and on
//! what the other rules of the node say.

use nativeview_store::{prop_written, NodeStore, ResourceId, RowPatchView, Word};
use nativeview_tables::tables::{
    ColorSchemeHint, CornerCurve, CornerRadiusMode, CornerShapeKind, Visual,
};
use nativeview_tables::{BoxShapeRes, BoxShapeView};

use crate::css::borders::{corner_shape_keyword, write_border_shape_patch_decls, ShapePatchCtx};
use crate::css::box_shape::{
    active_box_shape, apple_continuous_css_corner, classify_box_shape_web, fixed_layout_dims,
    push_num, write_clip_path_decl, write_css_border_shape_opts, BoxShapeWebTier,
};
use crate::css::patch::{sink, PatchNodeCtx, Patched};
use crate::css::{canonical_f32, write_calc_px, write_px};

struct EffectivePatchCorners<'s> {
    eff_shape: CornerShapeKind,
    eff_curve: CornerCurve,
    eff_mode: CornerRadiusMode,
    eff_r: f32,
    lw: Option<f32>,
    lh: Option<f32>,
    wrote_cs: bool,
    wrote_curve: bool,
    wrote_radius: bool,
    wrote_mode: bool,
    base_continuous_scaled: bool,
    base_continuous_r: Option<f32>,
    /// The node has no `border-radius` of its own that the patch could keep: it is square, or
    /// concentric and the patch makes it explicit.
    radius_returns: bool,
    /// The `border_shape` of the node, whose corners stand above its radius and its curve. Only
    /// concentric corners stand above them.
    shape: Option<BoxShapeView<'s>>,
}

fn effective_patch_corners<'s>(
    vw: &[Word],
    vm: &[u32],
    store: Option<&'s NodeStore>,
    node: PatchNodeCtx<'_>,
) -> EffectivePatchCorners<'s> {
    let base_v = store.and_then(|s| node.node_id.and_then(|id| s.try_row::<Visual>(id)));
    let (lw, lh) = store.and_then(|s| node.node_id.map(|id| fixed_layout_dims(s, id))).unwrap_or((None, None));
    let (wrote_cs, wrote_curve, wrote_radius, wrote_mode) = (
        prop_written(vm, Visual::CORNER_SHAPE),
        prop_written(vm, Visual::CORNER_CURVE),
        prop_written(vm, Visual::BORDER_RADIUS),
        prop_written(vm, Visual::CORNER_RADIUS_MODE),
    );
    let eff_shape = if wrote_cs { Visual::CORNER_SHAPE.get(vw) } else { base_v.map_or(CornerShapeKind::Round, |v| v.corner_shape()) };
    let eff_curve = if wrote_curve { Visual::CORNER_CURVE.get(vw) } else { base_v.map_or(CornerCurve::Circular, |v| v.corner_curve()) };
    let eff_mode = if wrote_mode { Visual::CORNER_RADIUS_MODE.get(vw) } else { base_v.map_or(CornerRadiusMode::Explicit, |v| v.corner_radius_mode()) };
    let eff_r = if wrote_radius {
        canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0)
    } else {
        base_v.map_or(0.0, |v| canonical_f32(v.border_radius()).max(0.0))
    };
    let base_continuous_r = base_v.and_then(|v| {
        let r = canonical_f32(v.border_radius());
        (v.corner_shape() == CornerShapeKind::Round
            && v.corner_curve() == CornerCurve::Continuous
            && v.corner_radius_mode() != CornerRadiusMode::Concentric
            && r > 0.0)
            .then_some(r)
    });
    let base_continuous_scaled = base_continuous_r.is_some_and(|r| apple_continuous_css_corner(r, lw, lh).is_some());
    let shape = store
        .zip(base_v)
        .filter(|_| nativeview_tables::usage::box_shape_used())
        .and_then(|(s, v)| active_box_shape(s, v.border_shape()));
    let radius_returns = !wrote_radius
        && base_v.is_some_and(|v| {
            (wrote_cs && v.corner_shape() == CornerShapeKind::Square)
                || (wrote_mode && v.corner_radius_mode() == CornerRadiusMode::Concentric)
        })
        && eff_mode == CornerRadiusMode::Explicit
        && eff_shape != CornerShapeKind::Square;
    EffectivePatchCorners {
        radius_returns, shape,
        eff_shape, eff_curve, eff_mode, eff_r, lw, lh,
        wrote_cs, wrote_curve, wrote_radius, wrote_mode, base_continuous_scaled, base_continuous_r,
    }
}

/// The radius of a rule, for another rule of the same node that only sets the radius mode. The two
/// have to come to the same in both orders, so the one with the mode writes `border-radius` and reads
/// the radius from here.
const RULE_RADIUS_VAR: &str = "--nv-cr-min";

/// `true` if a rule of the node sets the radius mode and no radius.
fn rule_has_only_the_mode(store: Option<&NodeStore>, node: PatchNodeCtx<'_>) -> bool {
    node.any_rule(store, |rule| {
        rule.get_prop(Visual::CORNER_RADIUS_MODE).is_some() && rule.get_prop(Visual::BORDER_RADIUS).is_none()
    })
}

/// Hands the radius of this patch to a rule that only has the mode.
pub(crate) fn write_rule_radius_var(
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    radius: f32,
    out: &mut String,
) {
    if rule_has_only_the_mode(store, node) {
        out.push_str(RULE_RADIUS_VAR);
        out.push(':');
        write_calc_px(canonical_f32(radius).max(0.0), out);
        out.push(';');
    }
}

/// The radius of the node, or the one of a rule.
pub(crate) fn write_own_radius(
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    radius: f32,
    out: &mut String,
) {
    let said = says_radius(store, node);
    if said {
        out.push_str("var(");
        out.push_str(RULE_RADIUS_VAR);
        out.push(',');
    }
    write_calc_px(radius, out);
    if said {
        out.push(')');
    }
}

fn says_radius(store: Option<&NodeStore>, node: PatchNodeCtx<'_>) -> bool {
    node.any_rule(store, |rule| rule.get_prop(Visual::BORDER_RADIUS).is_some())
}

/// `true` if a radius of this patch must not stand above those of the other rules of the node: it
/// comes from the node and a rule sets another one, a rule only has the mode, or a rule makes the
/// corners square.
pub(crate) fn radius_goes_below(
    vw: &[Word],
    vm: &[u32],
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
) -> bool {
    let square = !prop_written(vm, Visual::CORNER_SHAPE)
        && node.any_rule(store, |rule| rule.get_prop(Visual::CORNER_SHAPE) == Some(CornerShapeKind::Square));
    let says_shape = || node.any_rule(store, |rule| rule.get_res_id(Visual::BORDER_SHAPE).is_some());
    let mode = prop_written(vm, Visual::CORNER_RADIUS_MODE);
    square
        || if prop_written(vm, Visual::BORDER_RADIUS) {
            !mode && rule_has_only_the_mode(store, node)
        } else if mode {
            Visual::CORNER_RADIUS_MODE.get(vw) == CornerRadiusMode::Explicit && says_shape()
        } else {
            says_radius(store, node)
                || says_shape()
                || node.any_rule(store, |rule| {
                    rule.get_prop(Visual::CORNER_RADIUS_MODE) == Some(CornerRadiusMode::Concentric)
                })
        }
}

/// `true` if the corners of the node are square, and no rule rounds them: a radius or a shape in this
/// patch has nothing to show.
pub(crate) fn stays_square(
    vm: &[u32],
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
) -> bool {
    !prop_written(vm, Visual::CORNER_SHAPE)
        && store
            .zip(node.node_id)
            .and_then(|(s, id)| s.try_row::<Visual>(id))
            .is_some_and(|v| v.corner_shape() == CornerShapeKind::Square)
        && !node.any_rule(store, |rule| {
            rule.get_prop(Visual::CORNER_SHAPE).is_some_and(|shape| shape != CornerShapeKind::Square)
        })
}

fn write_returned_radius_decl(
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    radius: f32,
    out: &mut String,
) {
    if says_radius(store, node) {
        out.push_str("border-radius:");
        write_own_radius(store, node, radius, out);
        out.push(';');
    } else {
        write_radius_decl(radius, out);
    }
}

fn write_radius_decl(radius: f32, out: &mut String) {
    out.push_str("border-radius:");
    write_px(radius, out);
    out.push(';');
}

/// Returns `true` when [`write_patch_corner_and_clip_css`] owns `border-radius:` emission for this
/// patch (scalar `CornerCurve::Continuous` scaling or pill collapse) so `emit_visual_decls` avoids
/// emitting a duplicate unscaled `border-radius:`.
pub(crate) fn patch_owns_continuous_radius(
    vw: &[Word],
    vm: &[u32],
    has_border_shape_patch: bool,
    shape_owns_radius: bool,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
) -> bool {
    if shape_owns_radius || has_border_shape_patch { return false; }
    let c = effective_patch_corners(vw, vm, store, node);
    !c.wrote_cs
        && c.eff_shape == CornerShapeKind::Round
        && c.eff_mode != CornerRadiusMode::Concentric
        && c.eff_curve == CornerCurve::Continuous
        && c.wrote_radius
        && c.eff_r > 0.0
}

/// `visual` is the patched Visual `(words, write mask)` when the patch touches the table.
#[allow(clippy::too_many_arguments)]
pub(in crate::css) fn write_patch_corner_and_clip_css(
    visual: Option<(&[Word], &[u32])>,
    clip_id: Option<ResourceId>,
    border_shape_id: Option<ResourceId>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
    out: &mut String,
    restored: &mut String,
) {
    let has_border_shape_patch = border_shape_id.is_some();
    if let Some((vw, vm)) = visual {
        let c = effective_patch_corners(vw, vm, store, node);
        let below = radius_goes_below(vw, vm, store, node);
        let corners_logical =
            Patched::<Visual>::over(vw, vm, store, node.node_id).effective(Visual::CORNERS_LOGICAL);
        if c.wrote_cs {
            let cs = Visual::CORNER_SHAPE.get(vw);
            if cs == CornerShapeKind::Square {
                out.push_str("border-radius:0px;");
                // A node with a shape says this with the radius alone.
                if c.shape.is_none() || node.shape_owns_radius || c.eff_mode == CornerRadiusMode::Concentric {
                    out.push_str("corner-shape:square;");
                }
            } else {
                let own_shape = c.shape.filter(|_| c.radius_returns);
                if let Some(shape) = own_shape {
                    write_css_border_shape_opts(shape, corners_logical, sink(below, out, restored));
                }
                let radius = if own_shape.is_some() {
                    None
                } else if c.radius_returns {
                    Some(c.eff_r)
                } else {
                    c.base_continuous_r.filter(|_| !c.wrote_radius && c.base_continuous_scaled)
                };
                if let Some(radius) = radius {
                    let out = sink(below, out, restored);
                    if c.wrote_mode && c.radius_returns {
                        write_returned_radius_decl(store, node, radius, out);
                    } else {
                        write_radius_decl(radius, out);
                    }
                }
                out.push_str("corner-shape:"); out.push_str(corner_shape_keyword(cs)); out.push(';');
            }
        } else if !has_border_shape_patch && !node.shape_owns_radius
            && c.eff_mode == CornerRadiusMode::Explicit
            && !c.wrote_radius
            && let Some(shape) = c.shape
        {
            if c.radius_returns {
                write_css_border_shape_opts(shape, corners_logical, sink(below, out, restored));
            }
        } else if !has_border_shape_patch && !node.shape_owns_radius && c.eff_shape == CornerShapeKind::Round {
            // A rule that only changes the radius or the mode leaves the curve to the others.
            let curve_below = !c.wrote_curve
                && node.any_rule(store, |rule| {
                    rule.get_prop(Visual::CORNER_CURVE).is_some() || rule.get_prop(Visual::CORNER_SHAPE).is_some()
                });
            if c.eff_mode == CornerRadiusMode::Concentric {
                if c.wrote_curve || (c.wrote_mode && c.eff_curve == CornerCurve::Continuous) {
                    sink(curve_below, out, restored).push_str(if c.eff_curve == CornerCurve::Continuous { "corner-shape:superellipse(1.7);" } else { "corner-shape:round;" });
                }
            } else if c.wrote_curve || c.wrote_radius || c.wrote_mode {
                match c.eff_curve {
                    CornerCurve::Continuous => {
                        // Curve and radius are one value here, which cannot read the radius of a rule.
                        let below = below || (!c.wrote_radius && says_radius(store, node));
                        if c.eff_r <= 0.0 {
                            if c.wrote_curve { out.push_str("corner-shape:superellipse(1.25);"); }
                        } else if let Some((css_r, css_k)) = apple_continuous_css_corner(c.eff_r, c.lw, c.lh) {
                            let radius = sink(below, out, restored);
                            radius.push_str("border-radius:"); push_num(radius, css_r); radius.push_str("px;");
                            let curve = sink(curve_below, out, restored);
                            curve.push_str("corner-shape:superellipse("); push_num(curve, css_k); curve.push_str(");");
                        } else {
                            if c.wrote_radius || c.base_continuous_scaled || c.wrote_mode {
                                write_radius_decl(c.eff_r, sink(below, out, restored));
                            }
                            sink(curve_below, out, restored).push_str("corner-shape:round;");
                        }
                    }
                    CornerCurve::Circular if c.wrote_curve => {
                        out.push_str("corner-shape:round;");
                        if !c.wrote_radius && let Some(base_r) = c.base_continuous_r {
                            write_radius_decl(base_r, sink(below, out, restored));
                        }
                    }
                    CornerCurve::Circular if c.radius_returns => {
                        write_returned_radius_decl(store, node, c.eff_r, sink(below, out, restored));
                    }
                    CornerCurve::Circular => {}
                }
            }
        }
        if prop_written(vm, Visual::COLOR_SCHEME) {
            out.push_str(match Visual::COLOR_SCHEME.get(vw) {
                ColorSchemeHint::Auto => "color-scheme:inherit;",
                ColorSchemeHint::Light => "color-scheme:light;",
                ColorSchemeHint::Dark => "color-scheme:dark;",
            });
        }
    }
    if nativeview_tables::usage::box_shape_used() {
        let table = visual.map(|(vw, vm)| Patched::<Visual>::over(vw, vm, store, node.node_id));
        // Which corner is which depends on the direction: the shape of the node is written again.
        let turned = table
            .as_ref()
            .filter(|v| v.written(Visual::CORNERS_LOGICAL).is_some())
            .and_then(|v| v.base_res(Visual::BORDER_SHAPE));
        if let (Some(store), Some(rid)) = (store, border_shape_id.or(turned)) {
            let shape = (!rid.is_none()).then(|| store.resource::<BoxShapeRes>(rid)).flatten();
            let logical = table.as_ref().is_some_and(|v| v.effective(Visual::CORNERS_LOGICAL));
            let radius = table.as_ref().map_or(0.0, |v| v.effective(Visual::BORDER_RADIUS).max(0.0));
            // Concentric and square corners stand above those of a box with round corners, as in the
            // node.
            let covered = (visual.is_some_and(|(_, vm)| stays_square(vm, Some(store), node))
                || nativeview_tables::usage::concentric_corners_used()
                    && table.as_ref().is_some_and(|v| {
                        v.effective(Visual::CORNER_RADIUS_MODE) == CornerRadiusMode::Concentric
                    }))
                && !node.shape_owns_radius
                && shape.is_none_or(|shape| classify_box_shape_web(shape) != BoxShapeWebTier::CustomHybrid);
            if !covered {
                let ctx = ShapePatchCtx::new(visual, clip_id.is_some(), logical, radius, node);
                let any_rule = |says: &dyn Fn(RowPatchView<'_>) -> bool| node.any_rule(Some(store), says);
                // The shape of the node stays below the corners of a rule, and every shape below
                // concentric ones.
                let below = any_rule(&|rule| {
                    rule.get_prop(Visual::CORNER_RADIUS_MODE) == Some(CornerRadiusMode::Concentric)
                        || (border_shape_id.is_none()
                            && (rule.get_res_id(Visual::BORDER_SHAPE).is_some()
                                || rule.get_prop(Visual::BORDER_RADIUS).is_some()
                                || rule.get_prop(Visual::CORNER_SHAPE) == Some(CornerShapeKind::Square)))
                });
                if below {
                    let mut lower = String::new();
                    write_border_shape_patch_decls(shape, ctx, any_rule, restored, &mut lower);
                    restored.insert_str(0, &lower);
                } else {
                    write_border_shape_patch_decls(shape, ctx, any_rule, out, restored);
                }
            }
        }
        if let (Some(store), Some(rid)) = (store, clip_id) {
            if rid.is_none() {
                out.push_str("clip-path:none;");
            } else if let Some(shape) = store.resource::<BoxShapeRes>(rid) {
                write_clip_path_decl(shape, out);
            }
        }
    }
}
