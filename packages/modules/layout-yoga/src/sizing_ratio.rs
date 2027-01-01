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
use crate::overlay_fit::{box_margins, outside_lengths};
use crate::sizing::{
    HeightDefiniteness, YogaLayoutCtx, is_stretched_row_item, layout_parent_is_column,
    layout_parent_of, parent_height_definiteness,
};
use crate::width_sizing::{WidthDefiniteness, is_axis_overflow_clipped, is_stretched_col_item, parent_width_definiteness};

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

/// What gives an item with an `aspect-ratio` its main size if it stretches to a definite cross size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DefiniteStretch {
    /// It does not stretch, or to a size that is not definite.
    #[default]
    No,
    /// Its own lengths, so it has no use for the ratio (CSS Flexbox §9.4).
    Lengths,
    /// The ratio, as its automatic minimum is larger than its `flex-basis`.
    Ratio,
}

/// What a flex item with an `aspect-ratio` does beside its own lengths.
pub(crate) struct FlexedItem {
    /// It grows or shrinks, so its main size is known after a first pass only.
    pub(crate) resync: bool,
    /// It clips its contents along the main axis.
    pub(crate) clipped: bool,
    /// It stretches along the cross axis of its container.
    pub(crate) stretches: bool,
    pub(crate) definite: DefiniteStretch,
    /// Its `(width, height)` after the first pass.
    pub(crate) size: (Option<f32>, Option<f32>),
}

/// Gives Yoga the main size of an item within its limits, and the `aspect-ratio` only if the cross
/// size follows from it. Yoga applies the ratio before the limits, takes a minimum of the cross size
/// back through the ratio, and lets the ratio win over stretching.
///
/// `cb` is the containing block. Nothing happens to a length that it does not resolve.
pub(crate) fn apply_ratio_after_main_size(
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
    cb: (Option<f32>, Option<f32>),
    is_col: bool,
    pb: OverlaySize,
    item: FlexedItem,
) {
    if ext.has_aspect_ratio == 0 || !ext.aspect_ratio.is_finite() || ext.aspect_ratio <= 0.0 {
        return;
    }
    if item.definite == DefiniteStretch::Ratio {
        apply_ratio_of_stretched_size(props, ext, cb.0, is_col, pb);
        return;
    }
    let stretched = item.definite == DefiniteStretch::Lengths;
    let basis = (ext.flex_basis_tag, ext.flex_basis_val);
    let p = props;
    // The axis that is set, and the other one that follows.
    let along_w = (p.width_tag != 0 || (!is_col && basis.0 != 0)) && p.height_tag == 0;
    let along_h = (p.height_tag != 0 || (is_col && basis.0 != 0)) && p.width_tag == 0;
    let (size, min, max, other, other_min, other_max, cb_e, cb_o, pb_e, pb_o, ratio, actual) = if along_w {
        (
            (&mut p.width_tag, &mut p.width_val), (p.min_width_tag, p.min_width_val),
            (p.max_width_tag, p.max_width_val), (&mut p.height_tag, &mut p.height_val),
            (p.min_height_tag, p.min_height_val), (p.max_height_tag, p.max_height_val),
            cb.0, cb.1, pb.width, pb.height, ext.aspect_ratio, item.size.0,
        )
    } else if along_h {
        (
            (&mut p.height_tag, &mut p.height_val), (p.min_height_tag, p.min_height_val),
            (p.max_height_tag, p.max_height_val), (&mut p.width_tag, &mut p.width_val),
            (p.min_width_tag, p.min_width_val), (p.max_width_tag, p.max_width_val),
            cb.1, cb.0, pb.height, pb.width, 1.0 / ext.aspect_ratio, item.size.1,
        )
    } else {
        return;
    };
    let flexes = item.resync && along_h == is_col;
    let min_o = resolve_dim_opt(other_min.0, other_min.1, cb_o);
    let max_o = resolve_dim_opt(other_max.0, other_max.1, cb_o);
    if flexes && min_o.is_some() && actual.is_none() {
        // Yoga finds the main size without the ratio first.
        ext.has_aspect_ratio = 0;
        return;
    }
    let is_set = *size.0 != 0;
    let (tag, val) = if is_set { (*size.0, *size.1) } else { basis };
    let Some(raw) = resolve_dim_opt(tag, val, cb_e) else { return };
    if stretched {
        ext.has_aspect_ratio = 0;
    }
    let limit = |tag: u8, val: f32| (tag == 0).then_some(None).or_else(|| resolve_dim_opt(tag, val, cb_e).map(Some));
    let (Some(lo), Some(hi)) = (limit(min.0, min.1), limit(max.0, max.1)) else { return };
    let border_box = ext.box_sizing == 0;
    let floor = if border_box { pb_e } else { 0.0 };
    let mut main = raw.min(hi.unwrap_or(f32::INFINITY)).max(lo.unwrap_or(0.0)).max(floor);
    if is_set && (main - raw).abs() > 1e-5 {
        (*size.0, *size.1) = (1, main);
    }
    if stretched || (min_o.is_none() && max_o.is_none()) {
        return;
    }
    let min_o = min_o.unwrap_or(0.0);
    if flexes {
        // CSS Flexbox §4.5: the minimum of the cross size is one of the main size too.
        let auto_min = if item.clipped || lo.is_some() {
            0.0
        } else {
            let through = (if border_box { min_o.max(pb_o) } else { min_o }) * ratio;
            through.max(floor).min(hi.unwrap_or(f32::INFINITY)).min(if is_set { main } else { f32::INFINITY })
        };
        main = actual.unwrap_or(main);
        if auto_min.is_finite() && auto_min > main + 1e-4 {
            // The item stays at its minimum, and its neighbours share the rest. As a `min_*`, Yoga
            // would let all of them overflow if the item alone is as large as the container.
            main = auto_min;
            (*size.0, *size.1) = (1, main);
            (ext.flex_basis_tag, ext.flex_basis_val) = (1, main);
            (p.flex_grow, p.flex_shrink) = (0.0, 0.0);
        }
    }
    if main / ratio <= min_o {
        ext.has_aspect_ratio = 0;
        if !item.stretches {
            (*other.0, *other.1) = (1, min_o);
        }
    } else if let Some(max_o) = max_o.filter(|max| main / ratio > *max) {
        ext.has_aspect_ratio = 0;
        (*other.0, *other.1) = (1, max_o.max(min_o));
    }
}

/// Gives an item the main size that its ratio makes of its stretched cross size. Yoga alone takes it
/// from the whole size of the container, and applies the limits of the cross size afterwards.
fn apply_ratio_of_stretched_size(
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
    cb_w: Option<f32>,
    is_col: bool,
    pb: OverlaySize,
) {
    let basis = resolve_dim_opt(ext.flex_basis_tag, ext.flex_basis_val, None);
    ext.flex_basis_tag = 0;
    let Some(room) = cb_w.filter(|_| is_col) else {
        // A row can fit its contents, and its width is settled before its height is known here. Pixels
        // are known from the start.
        let (ratio, max_o, max) = if is_col {
            (1.0 / ext.aspect_ratio, (props.max_width_tag, props.max_width_val), (&mut props.max_height_tag, &mut props.max_height_val))
        } else {
            (ext.aspect_ratio, (props.max_height_tag, props.max_height_val), (&mut props.max_width_tag, &mut props.max_width_val))
        };
        if let Some(through) = resolve_dim_opt(max_o.0, max_o.1, None).map(|v| v * ratio)
            && resolve_dim_opt(*max.0, *max.1, None).is_none_or(|v| through < v)
        {
            (*max.0, *max.1) = (1, through);
        }
        return;
    };
    let floor = if ext.box_sizing == 0 { pb } else { OverlaySize::new(0.0, 0.0) };
    let limit = |tag, val| resolve_dim_opt(tag, val, Some(room));
    let width = (room - outside_lengths(props, ext).width - box_margins(props, ext).width)
        .min(limit(props.max_width_tag, props.max_width_val).unwrap_or(f32::INFINITY))
        .max(limit(props.min_width_tag, props.min_width_val).unwrap_or(0.0))
        .max(floor.width);
    // The column has no height, so a percentage of it is none either.
    let max = resolve_dim_opt(props.max_height_tag, props.max_height_val, None).unwrap_or(f32::INFINITY);
    // CSS Flexbox §4.5: the height through the ratio is the least one.
    let least = (width / ext.aspect_ratio).min(max).max(floor.height);
    let height = basis.unwrap_or(0.0).min(max).max(least);
    (props.height_tag, props.height_val) = (1, height);
    if height <= least {
        props.flex_shrink = 0.0;
    }
    ext.has_aspect_ratio = 0;
}

pub(crate) fn definite_stretch(ctx: &YogaLayoutCtx<'_>, id: NodeId, hook_mask: u128) -> DefiniteStretch {
    if (ctx.store.node_tables(id).raw() & hook_mask) != 0 || ctx.store.is_inline_context_root(id) {
        return DefiniteStretch::No;
    }
    let is_col = layout_parent_is_column(ctx, id);
    let (fits, sized) = ctx.with_resolved_layout(id, |l, resolved| {
        let Some(l) = l else { return (false, false) };
        let (main, main_min, margins) = if is_col {
            (l.height(), l.min_height(), [l.margin_left(), l.margin_right()])
        } else {
            (l.width(), l.min_width(), [l.margin_top(), l.margin_bottom()])
        };
        (
            l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0) && !margins.iter().any(|m| m.is_auto()),
            !main.is_auto() || !main_min.is_auto() || is_axis_overflow_clipped(ctx.store, id, resolved, is_col),
        )
    });
    if !fits || !layout_parent_of(ctx, id).is_some_and(|p| {
        ctx.with_layout(p, |l| l.is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap))
    }) {
        return DefiniteStretch::No;
    }
    let width = || parent_width_definiteness(ctx, id) == WidthDefiniteness::Definite;
    let height = || parent_height_definiteness(ctx, id) == HeightDefiniteness::Definite;
    let (stretches, along) = if is_col {
        (is_stretched_col_item(ctx, id) && width(), sized || height())
    } else {
        (is_stretched_row_item(ctx, id) && height(), sized || width())
    };
    match (stretches, along) {
        (false, _) => DefiniteStretch::No,
        (true, true) => DefiniteStretch::Lengths,
        (true, false) => DefiniteStretch::Ratio,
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
