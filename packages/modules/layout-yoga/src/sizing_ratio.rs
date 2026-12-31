//! Aspect-ratio and indefinite-row height helpers split from [`crate::sizing`] to keep each
//! module lean (`< 650` lines) while sharing [`YogaLayoutCtx`] effective responsive/state style
//! resolution across width and height definiteness checks.

use nativeview_layout::Size;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{AlignItems, BoxSizing, Layout, LayoutRef, Position};

use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps};
use crate::sizing::{
    HeightDefiniteness, YogaLayoutCtx, is_stretched_row_item, layout_parent_is_column,
    layout_parent_of, parent_height_definiteness,
};

#[inline]
fn is_indefinite_row_aspect_child(ctx: &YogaLayoutCtx<'_>, id: NodeId, l: &LayoutRef<'_>) -> bool {
    l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
        && l.width().is_auto()
        && l.min_width().is_auto()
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

/// Transfers dual definite `min_width` + `min_height` through `aspect-ratio` when both `width`
/// and `height` are `auto` (CSS Sizing 4 §5.1). Yoga clamps each axis independently when both
/// `minWidth` and `minHeight` are set without propagating the stronger minimum through
/// `aspectRatio`.
#[inline]
pub(crate) fn apply_dual_min_aspect_ratio(
    props: &mut NvYogaLayoutProps,
    ext: &NvYogaLayoutExt,
) {
    if ext.has_aspect_ratio == 0
        || props.width_tag != 0
        || props.height_tag != 0
        || props.min_width_tag != 1
        || props.min_height_tag != 1
    {
        return;
    }
    let ar = ext.aspect_ratio;
    if !ar.is_finite()
        || ar <= 0.0
        || !props.min_width_val.is_finite()
        || !props.min_height_val.is_finite()
    {
        return;
    }
    let (mw, mh) = (props.min_width_val.max(0.0), props.min_height_val.max(0.0));
    let mut tw = mh * ar;
    if props.max_width_tag == 1 && props.max_width_val.is_finite() {
        tw = tw.min(props.max_width_val.max(0.0));
    }
    let mut th = mw / ar;
    if props.max_height_tag == 1 && props.max_height_val.is_finite() {
        th = th.min(props.max_height_val.max(0.0));
    }
    if tw.is_finite() {
        props.min_width_val = mw.max(tw);
    }
    if th.is_finite() {
        props.min_height_val = mh.max(th);
    }
}

/// Clears indefinite or Pass-1-deferred percentage height/min-height/max-height/column-basis on
/// `props`/`ext` to `auto` so Yoga matches Taffy (preserving `%` `max-height` on stretched
/// flex-row items), suppresses speculative `aspect-ratio` cross-to-main transfer inside
/// indefinite-height flex rows (while transferring definite `min-height` to `min-width`), and
/// flags replaced leaves inside indefinite-height rows.
///
/// Returns `(cleared_or_suppressed, deferred_stretch_host, indef_row_replaced)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_indefinite_pct_height(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    hoisted_overlay: bool,
    allow_deferred_pct: bool,
    hook_mask: u128,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) -> (bool, Option<NodeId>, bool) {
    apply_dual_min_aspect_ratio(props, ext);
    if hoisted_overlay || ext.position_mode == 1 {
        return (false, None, false);
    }
    let is_col = layout_parent_is_column(ctx, id);
    let clear_max_h = props.max_height_tag == 2 && !is_stretched_row_item(ctx, id);
    let col_basis = ext.flex_basis_tag == 2 && is_col;
    let has_pct_h = props.height_tag == 2 || props.min_height_tag == 2 || clear_max_h || col_basis;
    let indef_row_ar = !is_col
        && ext.has_aspect_ratio != 0
        && props.width_tag == 0
        && props.min_width_tag == 0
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
        return (false, None, false);
    }
    let host = match parent_height_definiteness(ctx, id) {
        HeightDefiniteness::Definite => return (false, None, false),
        HeightDefiniteness::Indefinite => None,
        HeightDefiniteness::DeferredStretched(host) => {
            if !has_pct_h {
                return (false, None, false);
            }
            if allow_deferred_pct {
                return (false, Some(host), false);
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
    if host.is_none() && indef_row_ar {
        let ar = ext.aspect_ratio;
        ext.has_aspect_ratio = 0;
        // Transfer definite `min-height` through `aspect-ratio` into `min-width` (CSS Sizing 4 §5.1).
        if props.min_height_tag == 1
            && props.min_height_val.is_finite()
            && props.min_height_val > 0.0
            && ar.is_finite()
            && ar > 0.0
        {
            let mut min_w = props.min_height_val * ar;
            if props.max_width_tag == 1 && props.max_width_val.is_finite() {
                min_w = min_w.min(props.max_width_val.max(0.0));
            }
            if min_w.is_finite() {
                (props.min_width_tag, props.min_width_val) = (1, min_w);
            }
        }
    }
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
    (true, host, host.is_none() && indef_row_replaced)
}

/// Transfers definite pixel `min_width`/`min_height` through a replaced element's effective aspect
/// ratio when Yoga measures it with neither axis fixed (`known == (None, None)`), matching Chrome
/// and Taffy (`C5a`, `C5f`).
#[inline]
pub(crate) fn apply_min_ratio_to_replaced(
    store: &NodeStore,
    id: NodeId,
    mut width: f32,
    mut height: f32,
    known: Size<Option<f32>>,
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
    let Some(l) = store.try_row::<Layout>(id) else {
        return (width, height);
    };
    let (pad_w, pad_h) = if l.box_sizing() == BoxSizing::BorderBox {
        let px = |len: nativeview_store::Length| {
            if len.is_points() && len.value().is_finite() {
                len.value().max(0.0)
            } else {
                0.0
            }
        };
        let bw = store
            .try_row::<nativeview_tables::tables::Visual>(id)
            .map_or(0.0, |v| {
                let w = v.border_width();
                if w.is_finite() && w > 0.0 { 2.0 * w } else { 0.0 }
            });
        (
            px(l.padding_left()) + px(l.padding_right()) + bw,
            px(l.padding_top()) + px(l.padding_bottom()) + bw,
        )
    } else {
        (0.0, 0.0)
    };
    let pts = |len: nativeview_store::Length, inset: f32| {
        (len.is_points() && len.value().is_finite()).then(|| (len.value() - inset).max(0.0))
    };
    let min_w = pts(l.min_width(), pad_w);
    let max_w = pts(l.max_width(), pad_w);
    let min_h = pts(l.min_height(), pad_h);
    let max_h = pts(l.max_height(), pad_h);
    if let Some(mh) = min_h.filter(|&v| v > 0.0) {
        height = height.max(mh);
        let mut tw = mh * ratio;
        if let Some(mx) = max_w {
            tw = tw.min(mx);
        }
        if tw.is_finite() {
            width = width.max(tw);
        }
    }
    if let Some(mw) = min_w.filter(|&v| v > 0.0) {
        width = width.max(mw);
        let mut th = mw / ratio;
        if let Some(mx) = max_h {
            th = th.min(mx);
        }
        if th.is_finite() {
            height = height.max(th);
        }
    }
    (width, height)
}
