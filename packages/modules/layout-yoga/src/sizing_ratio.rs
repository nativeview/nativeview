//! Aspect-ratio and indefinite-row height helpers split from [`crate::sizing`] to keep each
//! module lean (`< 650` lines) while sharing [`YogaLayoutCtx`] effective responsive/state style
//! resolution across width and height definiteness checks.

use nativeview_layout::{AvailableSpace, Size};
use nativeview_layout::responsive::scope::committed_container_scope;
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{AlignItems, BoxBorders, BoxSizing, LayoutRef, Position, Visual};

use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps};
use crate::responsive::resolve_len_against_basis;
use crate::sizing::{
    HeightDefiniteness, YogaLayoutCtx, is_stretched_row_item, layout_parent_is_column,
    layout_parent_of, parent_height_definiteness,
};
use crate::width_sizing::{WidthDefiniteness, parent_width_definiteness};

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
fn resolve_w_dim(tag: u8, val: f32, cb_w: Option<f32>) -> Option<f32> {
    match tag {
        1 if val.is_finite() => Some(val.max(0.0)),
        2 if val.is_finite() => cb_w
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(|w| (w * val / 100.0).max(0.0)),
        _ => None,
    }
}

/// Transfers `min-width` / `min-height` through `aspect-ratio` (CSS Sizing 4 §5.1) when both
/// `width` and `height` are `auto`, covering both:
/// - `suppressed_indef_row_ar == Some(ar)`: an indefinite-height flex-row item whose Yoga
///   `aspectRatio` was cleared to block speculative cross-height feedback (transfers BOTH
///   `min-height -> min-width` and `min-width -> min-height`, preserving `%` `min-width`), and
/// - live `aspect-ratio` with dual `min-width` (px or `%`) + `min-height`.
///
/// Must run AFTER `apply_indefinite_pct_height`, `apply_deferred_fit_content_width`, and
/// `apply_pct_calc_horizontal` so cleared `%` edges and resolved `calc()` minimums participate.
#[inline]
pub(crate) fn apply_dual_min_aspect_ratio(
    props: &mut NvYogaLayoutProps,
    ext: &NvYogaLayoutExt,
    suppressed_indef_row_ar: Option<f32>,
    cb_w: Option<f32>,
) {
    let cur_min_w = resolve_w_dim(props.min_width_tag, props.min_width_val, cb_w);
    let cur_max_w = resolve_w_dim(props.max_width_tag, props.max_width_val, cb_w);
    let cur_min_h = (props.min_height_tag == 1 && props.min_height_val.is_finite())
        .then(|| props.min_height_val.max(0.0));
    let cur_max_h = (props.max_height_tag == 1 && props.max_height_val.is_finite())
        .then(|| props.max_height_val.max(0.0));
    if let Some(ar) = suppressed_indef_row_ar.filter(|r| r.is_finite() && *r > 0.0) {
        let mut eff_min_w = cur_min_w;
        if let Some(mh) = cur_min_h.filter(|&v| v > 0.0) {
            let mut tw = mh * ar;
            if let Some(mx) = cur_max_w { tw = tw.min(mx); }
            if tw.is_finite() {
                eff_min_w = Some(eff_min_w.map_or(tw, |mw| mw.max(tw)));
            }
        }
        // Materialize resolved `%` `min-width` as pixels when known: upstream Yoga C++
        // `CalculateLayout.cpp::resolveFlexibleLength` resolves row `%` `minWidth` against
        // `mainAxisOwnerSize` (grandparent width) instead of `availableInnerMainDim` (`P1-2` B).
        if let Some(mw) = eff_min_w
            && (props.min_width_tag == 2 || cur_min_w.is_none_or(|orig| mw > orig))
        {
            (props.min_width_tag, props.min_width_val) = (1, mw);
        }
        if let Some(mw) = cur_min_w.filter(|&v| v > 0.0) {
            let mut th = mw / ar;
            if let Some(mx) = cur_max_h { th = th.min(mx); }
            if th.is_finite() && cur_min_h.is_none_or(|mh| th > mh) {
                (props.min_height_tag, props.min_height_val) = (1, th);
            }
        }
        return;
    }
    if ext.has_aspect_ratio == 0 || props.width_tag != 0 || props.height_tag != 0 {
        return;
    }
    let ar = ext.aspect_ratio;
    let (Some(mw), Some(mh)) = (cur_min_w, cur_min_h) else { return };
    if !ar.is_finite() || ar <= 0.0 {
        return;
    }
    let mut tw = mh * ar;
    if let Some(mx) = cur_max_w { tw = tw.min(mx); }
    let mut th = mw / ar;
    if let Some(mx) = cur_max_h { th = th.min(mx); }
    if tw.is_finite() && tw > mw {
        (props.min_width_tag, props.min_width_val) = (1, tw);
    }
    if th.is_finite() && th > mh {
        (props.min_height_tag, props.min_height_val) = (1, th);
    }
}

/// Prevents Yoga from back-propagating `minHeight * aspectRatio` onto an explicit `width` when
/// `height` is `auto` and `min_height >= effective_width / aspect_ratio` (CSS Sizing 4 §5.1), and
/// clamps explicit `width` against `(min_width, max_width)` before Yoga transfers `width / ratio`
/// (matching Blink & Taffy `ratio::clamped_size` when e.g. `width: 20%; min-width: 80%`).
/// Preserves `aspect-ratio` on growing flex-row items (`!is_col && flex_grow > 0`).
#[inline]
pub(crate) fn suppress_yoga_min_height_width_backprop(
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
    cb_w: Option<f32>,
    is_col: bool,
) {
    if (!is_col && props.flex_grow > 0.0)
        || ext.has_aspect_ratio == 0
        || props.height_tag != 0
        || !ext.aspect_ratio.is_finite()
        || ext.aspect_ratio <= 0.0
    {
        return;
    }
    let Some(raw_w) = resolve_w_dim(props.width_tag, props.width_val, cb_w) else {
        return;
    };
    let mut eff_w = raw_w;
    if let Some(max_w) = resolve_w_dim(props.max_width_tag, props.max_width_val, cb_w) {
        eff_w = eff_w.min(max_w);
    } else if props.max_width_tag == 2 {
        return;
    }
    if let Some(min_w) = resolve_w_dim(props.min_width_tag, props.min_width_val, cb_w) {
        eff_w = eff_w.max(min_w);
    } else if props.min_width_tag == 2 {
        return;
    }
    if eff_w > raw_w {
        if props.width_tag == 2 && props.min_width_tag == 2 && props.max_width_tag != 1 {
            props.width_val = props.min_width_val.max(props.width_val);
        } else {
            (props.width_tag, props.width_val) = (1, eff_w);
        }
    }
    if props.min_height_tag == 1 && props.min_height_val.is_finite() {
        let ratio_h = eff_w / ext.aspect_ratio;
        if ratio_h.is_finite() && ratio_h <= props.min_height_val.max(0.0) {
            ext.has_aspect_ratio = 0;
        }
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

#[inline]
fn parent_definite_axis_basis(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    cq: (f32, f32),
    vertical: bool,
    avail: AvailableSpace,
) -> Option<f32> {
    let media = &ctx.resp.media_env;
    if let Some(p) = layout_parent_of(ctx, id) {
        if p == ctx.active_root {
            if !vertical && ctx.root_width_is_fit_content {
                return None;
            }
            return Some(if vertical { media.height_pt } else { media.width_pt });
        }
        let own = ctx.with_resolved_layout(p, |l, r| {
            let l = l?;
            let dim = if vertical { l.height() } else { l.width() };
            let px = resolve_len_against_basis(ctx.store, l, r, dim, media, cq, None)?;
            if l.box_sizing() == BoxSizing::ContentBox {
                return Some(px.max(0.0));
            }
            let edge = |len: Length| {
                resolve_len_against_basis(ctx.store, l, r, len, media, cq, None).map_or(0.0, |v| v.max(0.0))
            };
            let [bt, br, bb, bl] = if let Some(r) = r {
                BoxBorders::resolve_layout_widths(r.border_width, r.border_style, r.box_borders.as_ref(), false)
            } else if let Some(vis) = ctx.store.try_row::<Visual>(p) {
                let bbs = (!vis.box_borders().is_none())
                    .then(|| ctx.store.resource::<BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                    .flatten();
                BoxBorders::resolve_layout_widths(vis.border_width(), vis.border_style(), bbs.as_ref(), false)
            } else {
                [0.0; 4]
            };
            let inset = if vertical {
                edge(l.padding_top()) + edge(l.padding_bottom()) + bt + bb
            } else {
                let ex_l = if l.padding_phys_left().is_finite() { l.padding_phys_left().max(0.0) } else { 0.0 };
                let ex_r = if l.padding_phys_right().is_finite() { l.padding_phys_right().max(0.0) } else { 0.0 };
                edge(l.padding_left()) + ex_l + edge(l.padding_right()) + ex_r + bl + br
            };
            Some((px - inset).max(0.0))
        });
        if own.is_some() {
            return own;
        }
    }
    match avail {
        AvailableSpace::Definite(v) if v.is_finite() => Some(v.max(0.0)),
        _ => None,
    }
}

/// Transfers definite `min_width`/`min_height` through a replaced element's effective aspect
/// ratio when Yoga measures it with neither axis fixed (`known == (None, None)`), reading
/// resolved responsive/state styles, additive physical+logical padding, `%`/`calc(...)` lengths,
/// and honoring CSS Sizing 4 §5.1 border-box explicit `aspect-ratio` transfer (`C5a`, `C5f`, `P2-1`, `P3-1`).
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn apply_min_ratio_to_replaced(
    ctx: &YogaLayoutCtx<'_>,
    rtl: bool,
    id: NodeId,
    mut width: f32,
    mut height: f32,
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    strip_h: bool,
    explicit_ratio: Option<f32>,
) -> (f32, f32) {
    if known.width.is_some() || known.height.is_some() {
        return (width, height);
    }
    let Some(ratio) = explicit_ratio
        .filter(|r| r.is_finite() && *r > 0.0)
        .or_else(|| (width > 0.0 && height > 0.0).then_some(width / height))
    else {
        return (width, height);
    };
    let cq = if ctx.resp.has_container_nodes {
        let env = committed_container_scope(&ctx.resp.container_scopes, id).env;
        (env.inline_pt.unwrap_or(ctx.resp.media_env.width_pt), env.size_pt.map_or(ctx.resp.media_env.height_pt, |(_, h)| h))
    } else {
        (ctx.resp.media_env.width_pt, ctx.resp.media_env.height_pt)
    };
    let eff_pw = (parent_width_definiteness(ctx, id) == WidthDefiniteness::Definite)
        .then(|| parent_definite_axis_basis(ctx, id, cq, false, available.width))
        .flatten();
    let eff_ph = (!strip_h && parent_height_definiteness(ctx, id) == HeightDefiniteness::Definite)
        .then(|| parent_definite_axis_basis(ctx, id, cq, true, available.height))
        .flatten();
    ctx.with_resolved_layout(id, |layout, resolved_resp| {
        let Some(l) = layout else { return (width, height) };
        let media = &ctx.resp.media_env;
        let res_w = |len: Length| resolve_len_against_basis(ctx.store, l, resolved_resp, len, media, cq, eff_pw);
        let res_h = |len: Length| resolve_len_against_basis(ctx.store, l, resolved_resp, len, media, cq, eff_ph);
        let is_border_box = l.box_sizing() == BoxSizing::BorderBox;
        let border_box_explicit =
            explicit_ratio.is_some_and(|r| r.is_finite() && r > 0.0) && is_border_box;
        let (pad_w, pad_h) = if is_border_box {
            let px = |len: Length| res_w(len).map_or(0.0, |v| v.max(0.0));
            let [bt, br, bb, bl] = if let Some(r) = resolved_resp {
                BoxBorders::resolve_layout_widths(r.border_width, r.border_style, r.box_borders.as_ref(), rtl)
            } else if let Some(vis) = ctx.store.try_row::<Visual>(id) {
                let bbs = (!vis.box_borders().is_none())
                    .then(|| ctx.store.resource::<BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                    .flatten();
                BoxBorders::resolve_layout_widths(vis.border_width(), vis.border_style(), bbs.as_ref(), rtl)
            } else {
                [0.0; 4]
            };
            let (log_l, log_r) = if l.padding_inline_logical() && rtl {
                (px(l.padding_right()), px(l.padding_left()))
            } else {
                (px(l.padding_left()), px(l.padding_right()))
            };
            let ex_l = if l.padding_phys_left().is_finite() { l.padding_phys_left().max(0.0) } else { 0.0 };
            let ex_r = if l.padding_phys_right().is_finite() { l.padding_phys_right().max(0.0) } else { 0.0 };
            (log_l + ex_l + log_r + ex_r + bl + br, px(l.padding_top()) + px(l.padding_bottom()) + bt + bb)
        } else {
            (0.0, 0.0)
        };
        let min_w_raw = res_w(l.min_width());
        let max_w_raw = res_w(l.max_width());
        let min_h_raw = res_h(l.min_height());
        let max_h_raw = res_h(l.max_height());
        if border_box_explicit {
            if let Some(mh) = min_h_raw.filter(|&v| v > 0.0) {
                height = height.max((mh - pad_h).max(0.0));
                let mut tw = mh * ratio;
                if let Some(mx) = max_w_raw { tw = tw.min(mx.max(0.0)); }
                if tw.is_finite() { width = width.max((tw - pad_w).max(0.0)); }
            }
            if let Some(mw) = min_w_raw.filter(|&v| v > 0.0) {
                width = width.max((mw - pad_w).max(0.0));
                let mut th = mw / ratio;
                if let Some(mx) = max_h_raw { th = th.min(mx.max(0.0)); }
                if th.is_finite() { height = height.max((th - pad_h).max(0.0)); }
            }
        } else {
            let to_content = |v: Option<f32>, inset: f32| v.map(|x| (x - inset).max(0.0));
            let (min_w, max_w) = (to_content(min_w_raw, pad_w), to_content(max_w_raw, pad_w));
            let (min_h, max_h) = (to_content(min_h_raw, pad_h), to_content(max_h_raw, pad_h));
            if let Some(mh) = min_h.filter(|&v| v > 0.0) {
                height = height.max(mh);
                let mut tw = mh * ratio;
                if let Some(mx) = max_w { tw = tw.min(mx); }
                if tw.is_finite() { width = width.max(tw); }
            }
            if let Some(mw) = min_w.filter(|&v| v > 0.0) {
                width = width.max(mw);
                let mut th = mw / ratio;
                if let Some(mx) = max_h { th = th.min(mx); }
                if th.is_finite() { height = height.max(th); }
            }
        }
        (width, height)
    })
}
