//! Aspect-ratio and indefinite-row height helpers split from [`crate::sizing`] to keep each
//! module lean (`< 650` lines) while sharing [`YogaLayoutCtx`] effective responsive/state style
//! resolution across width and height definiteness checks.

use nativeview_engine::InteractionTracker;
use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_layout::overlay::Size as OverlaySize;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::Transform2D;
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, BoxBorders, Display, FlexWrap, LayoutRef, Position,
    Transform, Visual,
};

use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_node_get_layout_rect};
use crate::real::YogaLayoutEngine;
use crate::responsive::resolve_len_against_basis;
use crate::sizing::{
    HeightDefiniteness, YogaLayoutCtx, is_stretched_row_item, layout_parent_is_column,
    layout_parent_of, parent_height_definiteness,
};
use crate::width_sizing::{WidthDefiniteness, is_stretched_col_item, parent_width_definiteness};

#[inline]
fn is_indefinite_row_aspect_child(ctx: &YogaLayoutCtx<'_>, id: NodeId, l: &LayoutRef<'_>) -> bool {
    l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
        && l.width().is_auto()
        && l.flex_basis().is_auto()
        && l.flex_grow() == 0.0
        && (l.height().is_auto() || l.height().is_percent())
        && !ctx.store.is_inline_context_root(id)
        && !layout_parent_is_column(ctx, id)
}

#[inline]
fn is_indefinite_row_replaced_leaf(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    l: Option<&LayoutRef<'_>>,
    hook_mask: u128,
) -> bool {
    hook_mask != 0
        && (ctx.store.node_tables(id).raw() & hook_mask) != 0
        && !ctx.store.is_inline_context_root(id)
        && l.is_none_or(|l| {
            !matches!(l.position(), Position::Absolute | Position::Fixed)
                && (l.height().is_auto() || l.height().is_percent())
        })
        && !layout_parent_is_column(ctx, id)
}

/// Returns `(clear_in_pass1, deferred_stretch_host)` for `id`'s in-flow percentage height edges
/// (preserving `%` `max-height` on stretched flex-row items to match Taffy's `stretch_max_cross`)
/// and indefinite-height flex-row `aspect-ratio` / replaced-leaf children.
pub(crate) fn child_pct_height_state(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    is_hoisted_overlay: bool,
    hook_mask: u128,
) -> (bool, Option<NodeId>) {
    if is_hoisted_overlay {
        return (false, None);
    }
    ctx.with_layout(id, |layout| {
        if layout
            .is_some_and(|l| matches!(l.position(), Position::Absolute | Position::Fixed))
        {
            return (false, None);
        }
        let (has_pct_h, indef_row_ar) = if let Some(l) = layout {
            let clear_max_h = l.max_height().is_percent() && !is_stretched_row_item(ctx, id);
            let has_pct_h = l.height().is_percent()
                || l.min_height().is_percent()
                || clear_max_h
                || (l.flex_basis().is_percent() && layout_parent_is_column(ctx, id));
            let ar = is_indefinite_row_aspect_child(ctx, id, l);
            (has_pct_h, ar)
        } else {
            (false, false)
        };
        let indef_row_replaced = is_indefinite_row_replaced_leaf(ctx, id, layout, hook_mask);
        if !has_pct_h && !indef_row_ar && !indef_row_replaced {
            return (false, None);
        }
        match parent_height_definiteness(ctx, id) {
            HeightDefiniteness::Definite => (false, None),
            HeightDefiniteness::Indefinite => (true, None),
            HeightDefiniteness::DeferredStretched(host) => {
                if has_pct_h { (true, Some(host)) } else { (false, None) }
            }
        }
    })
}

#[inline]
fn resolve_dim_opt(tag: u8, val: f32, cb: Option<f32>) -> Option<f32> {
    match tag {
        1 if val.is_finite() => Some(val.max(0.0)),
        2 if val.is_finite() => cb
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(|w| (w * val / 100.0).max(0.0)),
        _ => None,
    }
}

/// Laid-out or style-definite containing-block height (content-box for in-flow, padding-box for
/// OOF) used to resolve `%` `min-height`/`max-height` in `aspect-ratio` helpers (`P1-2` `B3`, `P1-4`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn containing_block_height_laid_out(
    engine: &YogaLayoutEngine,
    store: &NodeStore,
    id: NodeId,
    is_oof: bool,
    is_fixed: bool,
    hoisted_overlay: bool,
    fallback_h: f32,
    interaction: Option<&InteractionTracker>,
) -> Option<f32> {
    let ctx = engine.layout_ctx(store, interaction);
    if !is_oof && parent_height_definiteness(&ctx, id) == HeightDefiniteness::Indefinite {
        return None;
    }
    let cb = if is_oof {
        let mut found = engine.active_root;
        if !hoisted_overlay {
            let mut cur = store.parent(id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur.filter(|&p| store.is_live(p)) else { break };
                if p == engine.active_root { found = p; break; }
                if !store.is_inline(p) {
                    let is_cb = ctx.with_resolved_layout(p, |l, r| {
                        if l.is_some_and(|l| l.display() == Display::Contents) { return false; }
                        let has_tf = r.map_or_else(
                            || store.try_row::<Transform>(p).is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block()),
                            |r| r.has_transform,
                        );
                        if is_fixed {
                            has_tf
                        } else {
                            has_tf
                                || (!engine.dry_run && engine.top_layer.is_hoisted(p))
                                || l.is_some_and(|l| l.position() != Position::Static)
                                || store.try_row::<Accessibility>(p).is_some_and(|a| a.role() == Some(AriaRole::ListItem))
                        }
                    });
                    if is_cb { found = p; break; }
                }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
        }
        found
    } else {
        layout_parent_of(&ctx, id)?
    };
    let from_committed = || engine.computed_rects.get(&cb).map(|r| r.height).filter(|h| h.is_finite() && *h >= 0.0);
    let from_yg = || engine.nodes.get(&cb).and_then(|e| {
        // SAFETY: `e.yg_node` is a live owned Yoga node after `calculate_layout`.
        let pr = unsafe { nv_yg_node_get_layout_rect(e.yg_node) };
        (pr.height.is_finite() && pr.height >= 0.0).then_some(pr.height)
    });
    let outer_h = if engine.prefer_committed_rects { from_committed().or_else(from_yg) } else { from_yg().or_else(from_committed) }
        .or_else(|| ctx.with_layout(cb, |l| l.map(|l| l.height()).filter(|h| h.is_points() && h.value().is_finite()).map(|h| h.value().max(0.0))))
        .or_else(|| (cb == engine.active_root && fallback_h.is_finite() && fallback_h >= 0.0).then_some(fallback_h))?;
    let rtl = engine.resolved_rtl.get(cb.index()).copied().unwrap_or(false);
    let [bt, _, bb, _] = ctx.with_resolved_layout(cb, |_, r| {
        if let Some(r) = r {
            BoxBorders::resolve_layout_widths(r.border_width, r.border_style, r.box_borders.as_ref(), rtl)
        } else if let Some(vis) = store.try_row::<Visual>(cb) {
            let bbs = (!vis.box_borders().is_none())
                .then(|| store.resource::<BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                .flatten();
            BoxBorders::resolve_layout_widths(vis.border_width(), vis.border_style(), bbs.as_ref(), rtl)
        } else {
            [0.0; 4]
        }
    });
    if is_oof {
        return Some((outer_h - bt - bb).max(0.0));
    }
    let pad_v = ctx.with_resolved_layout(cb, |l, r| {
        let Some(l) = l else { return 0.0 };
        let cq = engine.cq_basis_of(cb);
        let pad_w_basis = engine.laid_out_or_style_outer_width(&ctx, cb, engine.resp.media_env.width_pt);
        let edge = |len: Length| {
            resolve_len_against_basis(store, l, r, len, &engine.resp.media_env, cq, pad_w_basis)
                .map_or(0.0, |v| v.max(0.0))
        };
        edge(l.padding_top()) + edge(l.padding_bottom())
    });
    Some((outer_h - bt - bb - pad_v).max(0.0))
}

/// Transfers single-axis or dual-axis `min-width` / `min-height` through `aspect-ratio`
/// (CSS Sizing 4 §5.1) when both `width` and `height` are `auto`, covering both:
/// - `suppressed_indef_row_ar == Some(ar)`: an indefinite-height flex-row item whose Yoga
///   `aspectRatio` was cleared to block speculative cross-height feedback, and
/// - live `aspect-ratio` items (including single-axis `min-width` / `min-height`, `border-box`
///   padding+border floors, and materializing flex main-axis `%` `min-*` to bypass Yoga C++'s
///   `mainAxisOwnerSize` bug, `P1-4`, `P1-6`).
///
/// Must run AFTER padding/borders, `apply_indefinite_pct_height`, `apply_deferred_fit_content_width`,
/// and `apply_pct_calc_horizontal`.
#[inline]
pub(crate) fn apply_dual_min_aspect_ratio(
    props: &mut NvYogaLayoutProps,
    ext: &NvYogaLayoutExt,
    suppressed_indef_row_ar: Option<f32>,
    cb_w: Option<f32>,
    cb_h: Option<f32>,
    is_col: bool,
    pb: OverlaySize,
) {
    let is_bb = ext.box_sizing == 0;
    let cur_min_w = resolve_dim_opt(props.min_width_tag, props.min_width_val, cb_w);
    let cur_max_w = resolve_dim_opt(props.max_width_tag, props.max_width_val, cb_w);
    let cur_min_h = resolve_dim_opt(props.min_height_tag, props.min_height_val, cb_h);
    let cur_max_h = resolve_dim_opt(props.max_height_tag, props.max_height_val, cb_h);
    if suppressed_indef_row_ar.is_none() {
        // Materialize flex main-axis `%` min-size as pixels when known: upstream Yoga C++
        // `CalculateLayout.cpp::resolveFlexibleLength` resolves main-axis `%` `minWidth`/`minHeight`
        // against `mainAxisOwnerSize` (grandparent) instead of `availableInnerMainDim` (`R1`, `R2`).
        if !is_col && props.min_width_tag == 2 && let Some(mw) = cur_min_w {
            (props.min_width_tag, props.min_width_val) = (1, mw);
        }
        if is_col && props.min_height_tag == 2 && let Some(mh) = cur_min_h {
            (props.min_height_tag, props.min_height_val) = (1, mh);
        }
    }
    let eff_floor_w = cur_min_w.map(|v| if is_bb { v.max(pb.width) } else { v });
    let eff_floor_h = cur_min_h.map(|v| if is_bb { v.max(pb.height) } else { v });
    let Some(ar) = suppressed_indef_row_ar
        .or_else(|| (ext.has_aspect_ratio != 0).then_some(ext.aspect_ratio))
        .filter(|r| r.is_finite() && *r > 0.0)
    else {
        return;
    };
    if props.width_tag != 0
        || props.height_tag != 0
        || (suppressed_indef_row_ar.is_none() && ext.flex_basis_tag != 0)
    {
        return;
    }
    let mut eff_min_w = cur_min_w;
    if let Some(mh) = eff_floor_h.filter(|&v| v > 0.0) {
        let mut tw = mh * ar;
        if let Some(mx) = cur_max_w { tw = tw.min(mx); }
        if tw.is_finite() {
            eff_min_w = Some(eff_min_w.map_or(tw, |mw| mw.max(tw)));
        }
    }
    if let Some(mw) = eff_min_w
        && ((suppressed_indef_row_ar.is_some() && props.min_width_tag == 2)
            || cur_min_w.is_none_or(|orig| mw > orig))
    {
        (props.min_width_tag, props.min_width_val) = (1, mw);
    }
    if let Some(mw) = eff_floor_w.filter(|&v| v > 0.0) {
        let mut th = mw / ar;
        if let Some(mx) = cur_max_h { th = th.min(mx); }
        if th.is_finite() && cur_min_h.is_none_or(|mh| th > mh) {
            (props.min_height_tag, props.min_height_val) = (1, th);
        }
    }
}

/// Shared single-axis pre-ratio clamping + orthogonal `min_*` backprop suppression
/// handling BOTH horizontal (`width`/`flex-basis` explicit, `height: auto`, `ratio_div = ar`)
/// and vertical (`height`/`flex-basis` explicit, `width: auto`, `ratio_div = 1.0 / ar`), including
/// CSS Flexbox §4.5 transferred automatic minimum size when `overflow == Visible && min_* == auto`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn clamp_and_suppress_axis_backprop(
    e_tag: &mut u8,
    e_val: &mut f32,
    has_explicit_dim: bool,
    min_e_tag: &mut u8,
    min_e_val: &mut f32,
    max_e_tag: u8,
    max_e_val: f32,
    min_o_tag: u8,
    min_o_val: f32,
    cb_e: Option<f32>,
    cb_o: Option<f32>,
    pb_e: f32,
    pb_o: f32,
    ratio_div: f32,
    is_flex_resync_candidate: bool,
    in_post_width_resync: bool,
    ov_clipped: bool,
    actual_self_e: Option<f32>,
    ext: &mut NvYogaLayoutExt,
) {
    let Some(raw_e) = resolve_dim_opt(*e_tag, *e_val, cb_e) else {
        return;
    };
    let max_e = resolve_dim_opt(max_e_tag, max_e_val, cb_e);
    if max_e_tag == 2 && max_e.is_none() {
        return;
    }
    let min_e = resolve_dim_opt(*min_e_tag, *min_e_val, cb_e);
    if *min_e_tag == 2 && min_e.is_none() {
        return;
    }
    let pb_floor = if ext.box_sizing == 0 { pb_e } else { 0.0 };
    let mut eff_e = raw_e;
    if let Some(mx) = max_e { eff_e = eff_e.min(mx); }
    if let Some(mn) = min_e { eff_e = eff_e.max(mn); }
    eff_e = eff_e.max(pb_floor);
    if has_explicit_dim && (eff_e - raw_e).abs() > 1e-5 {
        (*e_tag, *e_val) = (1, eff_e);
    }
    let Some(min_o) = resolve_dim_opt(min_o_tag, min_o_val, cb_o) else {
        return;
    };
    if is_flex_resync_candidate && !in_post_width_resync {
        // Pass 1 suppresses `aspectRatio` on flexible items so Yoga computes their true
        // uncontaminated grown/shrunk main size before Pass 2 evaluates backprop.
        ext.has_aspect_ratio = 0;
        return;
    }
    let check_e = if is_flex_resync_candidate {
        let actual = actual_self_e.unwrap_or(eff_e);
        if !ov_clipped && *min_e_tag == 0 {
            let min_o_eff = if ext.box_sizing == 0 { min_o.max(pb_o) } else { min_o };
            let mut t_min = (min_o_eff * ratio_div).max(pb_floor);
            if let Some(mx) = max_e {
                t_min = t_min.min(mx).max(pb_floor);
            }
            let auto_min = if has_explicit_dim { eff_e.min(t_min) } else { t_min };
            if auto_min.is_finite() && auto_min > actual + 1e-4 {
                (*min_e_tag, *min_e_val) = (1, auto_min);
                auto_min
            } else {
                actual
            }
        } else {
            actual
        }
    } else {
        eff_e
    };
    let ratio_o = check_e / ratio_div;
    if ratio_o.is_finite() && ratio_o <= min_o {
        ext.has_aspect_ratio = 0;
    }
}

/// Prevents Yoga from back-propagating orthogonal `min_* * aspectRatio` onto an explicit axis
/// (`width`/`height` OR definite `flex-basis` — symmetric dual), clamps the
/// explicit axis against `(min_*, max_*, border-box pb)` before Yoga transfers through
/// `aspect-ratio`, and applies CSS Flexbox §4.5 transferred automatic minimum size on Pass 2.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn suppress_yoga_min_height_width_backprop(
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
    cb_w: Option<f32>,
    cb_h: Option<f32>,
    is_col: bool,
    pb: OverlaySize,
    is_ar_flex_resync: bool,
    in_post_width_resync: bool,
    ov_clipped: bool,
    actual_self: (Option<f32>, Option<f32>),
) {
    if ext.has_aspect_ratio == 0
        || !ext.aspect_ratio.is_finite()
        || ext.aspect_ratio <= 0.0
    {
        return;
    }
    let ar = ext.aspect_ratio;
    if (props.width_tag != 0 || (!is_col && ext.flex_basis_tag != 0)) && props.height_tag == 0 {
        let has_dim = props.width_tag != 0;
        let (mut fb_t, mut fb_v) = (ext.flex_basis_tag, ext.flex_basis_val);
        let (e_t, e_v) = if has_dim { (&mut props.width_tag, &mut props.width_val) } else { (&mut fb_t, &mut fb_v) };
        clamp_and_suppress_axis_backprop(
            e_t, e_v, has_dim,
            &mut props.min_width_tag, &mut props.min_width_val,
            props.max_width_tag, props.max_width_val,
            props.min_height_tag, props.min_height_val,
            cb_w, cb_h, pb.width, pb.height, ar,
            is_ar_flex_resync && !is_col, in_post_width_resync, ov_clipped, actual_self.0,
            ext,
        );
    } else if (props.height_tag != 0 || (is_col && ext.flex_basis_tag != 0)) && props.width_tag == 0 {
        let has_dim = props.height_tag != 0;
        let (mut fb_t, mut fb_v) = (ext.flex_basis_tag, ext.flex_basis_val);
        let (e_t, e_v) = if has_dim { (&mut props.height_tag, &mut props.height_val) } else { (&mut fb_t, &mut fb_v) };
        clamp_and_suppress_axis_backprop(
            e_t, e_v, has_dim,
            &mut props.min_height_tag, &mut props.min_height_val,
            props.max_height_tag, props.max_height_val,
            props.min_width_tag, props.min_width_val,
            cb_h, cb_w, pb.height, pb.width, 1.0 / ar,
            is_ar_flex_resync && is_col, in_post_width_resync, ov_clipped, actual_self.1,
            ext,
        );
    }
}

/// Whether a flex item with a main size and an automatic cross size stretches to the definite cross
/// size of its container and not to the one that its `aspect-ratio` gives (CSS Flexbox §9.4). Yoga
/// lets the ratio win, so it gets none for such an item.
pub(crate) fn stretches_over_ratio(ctx: &YogaLayoutCtx<'_>, id: NodeId, hook_mask: u128) -> bool {
    if (ctx.store.node_tables(id).raw() & hook_mask) != 0 || ctx.store.is_inline_context_root(id) {
        return false;
    }
    let is_col = layout_parent_is_column(ctx, id);
    let sizes_fit = ctx.with_layout(id, |l| {
        l.is_some_and(|l| {
            let (main, margins) = if is_col {
                (l.height(), [l.margin_left(), l.margin_right()])
            } else {
                (l.width(), [l.margin_top(), l.margin_bottom()])
            };
            l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
                && (!main.is_auto() || !l.flex_basis().is_auto())
                && !margins.iter().any(|m| m.is_auto())
        })
    });
    sizes_fit
        && layout_parent_of(ctx, id).is_some_and(|p| {
            ctx.with_layout(p, |l| l.is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap))
        })
        && if is_col {
            is_stretched_col_item(ctx, id) && parent_width_definiteness(ctx, id) == WidthDefiniteness::Definite
        } else {
            is_stretched_row_item(ctx, id) && parent_height_definiteness(ctx, id) == HeightDefiniteness::Definite
        }
}

/// Clears indefinite or Pass-1-deferred percentage height/min-height/max-height/column-basis on
/// `props`/`ext` to `auto` so Yoga matches Taffy (preserving `%` `max-height` on stretched
/// flex-row items), suppresses speculative `aspect-ratio` cross-to-main transfer inside
/// indefinite-height flex rows (returning `Some(ar)` so [`apply_dual_min_aspect_ratio`] transfers
/// both `min-height <-> min-width` after `%`/`calc` resolution), and flags replaced leaves inside
/// indefinite-height rows.
///
/// Returns `(cleared_or_suppressed, deferred_stretch_host, indef_row_replaced, suppressed_row_ar)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_indefinite_pct_height(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    hoisted_overlay: bool,
    allow_deferred_pct: bool,
    hook_mask: u128,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) -> (bool, Option<NodeId>, bool, Option<f32>) {
    if hoisted_overlay || ext.position_mode == 1 {
        return (false, None, false, None);
    }
    let is_col = layout_parent_is_column(ctx, id);
    let clear_max_h = props.max_height_tag == 2 && !is_stretched_row_item(ctx, id);
    let col_basis = ext.flex_basis_tag == 2 && is_col;
    let has_pct_h = props.height_tag == 2 || props.min_height_tag == 2 || clear_max_h || col_basis;
    let indef_row_ar = !is_col
        && ext.has_aspect_ratio != 0
        && props.width_tag == 0
        && ext.flex_basis_tag == 0
        && props.flex_grow == 0.0
        && (props.height_tag == 0 || props.height_tag == 2)
        && !ctx.store.is_inline_context_root(id);
    let indef_row_replaced = !is_col
        && hook_mask != 0
        && (ctx.store.node_tables(id).raw() & hook_mask) != 0
        && !ctx.store.is_inline_context_root(id)
        && (props.height_tag == 0 || props.height_tag == 2);
    if !has_pct_h && !indef_row_ar && !indef_row_replaced {
        return (false, None, false, None);
    }
    let host = match parent_height_definiteness(ctx, id) {
        HeightDefiniteness::Definite => return (false, None, false, None),
        HeightDefiniteness::Indefinite => None,
        HeightDefiniteness::DeferredStretched(host) => {
            if !has_pct_h {
                return (false, None, false, None);
            }
            if allow_deferred_pct {
                return (false, Some(host), false, None);
            }
            Some(host)
        }
    };
    let cleared_pct_height = props.height_tag == 2;
    if props.height_tag == 2 {
        (props.height_tag, props.height_val) = (0, 0.0);
    }
    if props.min_height_tag == 2 {
        (props.min_height_tag, props.min_height_val) = (0, 0.0);
    }
    if clear_max_h {
        (props.max_height_tag, props.max_height_val) = (0, 0.0);
    }
    if col_basis {
        (ext.flex_basis_tag, ext.flex_basis_val) = (0, 0.0);
    }
    let suppressed_ar = if host.is_none() && indef_row_ar {
        let ar = ext.aspect_ratio;
        ext.has_aspect_ratio = 0;
        (ar.is_finite() && ar > 0.0).then_some(ar)
    } else {
        None
    };
    if host.is_none() && cleared_pct_height && !is_col {
        let parent_stretch = layout_parent_of(ctx, id)
            .map_or(AlignItems::Stretch, |p| {
                ctx.with_layout(p, |pl| pl.map_or(AlignItems::Stretch, |l| l.align_items()))
            })
            == AlignItems::Stretch;
        // CSS Flexbox §9.4: `align-self: stretch` only applies when computed `height` is `auto`,
        // not when `height: <percentage>` behaves as `auto` against an indefinite parent.
        if ext.align_self == 1 || (ext.align_self == 0 && parent_stretch) {
            ext.align_self = 2;
        }
    }
    (true, host, host.is_none() && indef_row_replaced, suppressed_ar)
}
