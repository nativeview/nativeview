//! CSS Sizing Level 3 §5.2.1 / Flexbox §9.8 width definiteness classification and Pass-1
//! horizontal deferral for [`crate::YogaLayoutEngine`].
//!
//! Convergence passes live in [`crate::width_pass`].

use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_layout::responsive::style::ResolvedResponsiveStyle;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{AlignItems, AlignSelf, FlexDirection, FlexWrap, LayoutRef, Position};

use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps};
use crate::responsive::calc_len_uses_percent;
use crate::sizing::{YogaLayoutCtx, layout_parent_is_column, layout_parent_of};

/// Width-definiteness classification of a node's layout parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WidthDefiniteness {
    /// Parent width is directly definite before Pass 1 (single-pass Yoga matches Chrome/Taffy).
    Definite,
    /// Parent width is auto-sized (fit-content) on `host`, so Pass 1 clears `%` widths to `auto`
    /// and top-down settled-width passes lock `host` to its settled width before restoring them.
    DeferredFitContent(NodeId),
}

#[inline]
fn is_definite_non_pct_len(l: Length) -> bool {
    (l.is_points() && l.value().is_finite())
        || l.container_unit().is_some()
        || l.is_viewport_relative()
}

#[inline]
fn has_min_max_definite_width(l: &LayoutRef<'_>) -> bool {
    let (min_w, max_w) = (l.min_width(), l.max_width());
    min_w.is_points()
        && max_w.is_points()
        && min_w.value().is_finite()
        && max_w.value().is_finite()
        && max_w.value() <= min_w.value()
}

#[inline]
pub(crate) fn node_depth(store: &NodeStore, id: NodeId) -> usize {
    let mut depth = 0usize;
    let mut cur = store.parent(id);
    while let Some(p) = cur
        && depth < MAX_TREE_DEPTH
    {
        depth += 1;
        cur = store.parent(p).filter(|&gp| gp != p);
    }
    depth
}

/// Returns `true` when `id` is an in-flow auto-width stretched item of a column flex container.
#[inline]
pub(crate) fn is_stretched_col_item(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> bool {
    if ctx.top_layer.is_hoisted(id) {
        return false;
    }
    let (ineligible, self_align) = ctx.with_layout(id, |layout| {
        let bad = layout.is_some_and(|l| {
            matches!(l.position(), Position::Absolute | Position::Fixed)
                || !l.width().is_auto()
                || l.margin_left().is_auto()
                || l.margin_right().is_auto()
        });
        (bad, layout.map_or(AlignSelf::Auto, |l| l.align_self()))
    });
    if ineligible {
        return false;
    }
    let Some(p) = layout_parent_of(ctx, id) else {
        return false;
    };
    ctx.with_layout(p, |p_layout| {
        let p_dir = p_layout.map_or(FlexDirection::Column, |l| l.flex_direction());
        if !matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse) {
            return false;
        }
        let p_nowrap = p_layout.is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap);
        let p_align = p_layout.map_or(AlignItems::Stretch, |l| l.align_items());
        p_nowrap
            && (matches!(self_align, AlignSelf::Stretch)
                || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch))
    })
}

/// Classifies the width definiteness of `id`'s layout parent chain using active responsive/state
/// layout styles.
pub(crate) fn parent_width_definiteness(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> WidthDefiniteness {
    let Some(mut node) = layout_parent_of(ctx, id) else {
        return WidthDefiniteness::Definite;
    };
    for _ in 0..=MAX_TREE_DEPTH {
        if node == ctx.active_root {
            if !ctx.root_width_is_fit_content {
                return WidthDefiniteness::Definite;
            }
            let root_definite = ctx.with_layout(node, |l| {
                l.is_some_and(|l| is_definite_non_pct_len(l.width()) || has_min_max_definite_width(l))
            });
            return if root_definite {
                WidthDefiniteness::Definite
            } else {
                WidthDefiniteness::DeferredFitContent(node)
            };
        }
        let (w, min_max_def, pos, oof_stretched, self_align, auto_margin, basis, grow_pos) =
            ctx.with_layout(node, |l| {
                (
                    l.map_or(Length::AUTO, |l| l.width()),
                    l.is_some_and(has_min_max_definite_width),
                    l.map_or(Position::Static, |l| l.position()),
                    l.is_some_and(|l| !l.inset_left().is_auto() && !l.inset_right().is_auto()),
                    l.map_or(AlignSelf::Auto, |l| l.align_self()),
                    l.is_some_and(|l| l.margin_left().is_auto() || l.margin_right().is_auto()),
                    l.map_or(Length::AUTO, |l| l.flex_basis()),
                    l.is_some_and(|l| l.flex_grow() > 0.0),
                )
            });
        if is_definite_non_pct_len(w) || min_max_def {
            return WidthDefiniteness::Definite;
        }
        let is_oof =
            matches!(pos, Position::Absolute | Position::Fixed) || ctx.top_layer.is_hoisted(node);
        if is_oof {
            return if w.is_percent() || oof_stretched {
                WidthDefiniteness::Definite
            } else {
                WidthDefiniteness::DeferredFitContent(node)
            };
        }
        let Some(p) = layout_parent_of(ctx, node) else {
            return WidthDefiniteness::Definite;
        };
        if w.is_percent() {
            node = p;
            continue;
        }
        let (p_dir, p_nowrap, p_align) = ctx.with_layout(p, |pl| {
            (
                pl.map_or(FlexDirection::Column, |l| l.flex_direction()),
                pl.is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap),
                pl.map_or(AlignItems::Stretch, |l| l.align_items()),
            )
        });
        if matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse) {
            let stretched = !auto_margin
                && (matches!(self_align, AlignSelf::Stretch)
                    || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch));
            if p_nowrap && stretched {
                node = p;
                continue;
            }
            return WidthDefiniteness::DeferredFitContent(node);
        }
        if is_definite_non_pct_len(basis) {
            if grow_pos {
                node = p;
                continue;
            }
            return WidthDefiniteness::Definite;
        }
        if basis.is_percent() {
            node = p;
            continue;
        }
        return WidthDefiniteness::DeferredFitContent(node);
    }
    WidthDefiniteness::Definite
}

#[inline]
pub(crate) fn has_calc_pct_horizontal(
    store: &NodeStore,
    l: &LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    is_row_child: bool,
) -> bool {
    calc_len_uses_percent(store, l, resolved, l.width())
        || calc_len_uses_percent(store, l, resolved, l.min_width())
        || calc_len_uses_percent(store, l, resolved, l.max_width())
        || (is_row_child && calc_len_uses_percent(store, l, resolved, l.flex_basis()))
}

/// Returns `(clear_in_pass1, deferred_width_host)` for `id`'s in-flow percentage/`calc(%)`
/// horizontal edges or stretched/grown `aspect-ratio` / replaced sizing under a fit-content box.
pub(crate) fn child_pct_width_state(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    is_hoisted_overlay: bool,
    hook_mask: u128,
) -> (bool, Option<NodeId>) {
    if is_hoisted_overlay {
        return (false, None);
    }
    let is_row_child = !layout_parent_is_column(ctx, id);
    let has_hook = hook_mask != 0
        && !ctx.store.is_inline_context_root(id)
        && (ctx.store.node_tables(id).raw() & hook_mask) != 0;
    ctx.with_resolved_layout(id, |layout, resolved| {
        if layout
            .is_some_and(|l| matches!(l.position(), Position::Absolute | Position::Fixed))
        {
            return (false, None);
        }
        let (has_pct_w, width_dep_ar) = if let Some(l) = layout {
            let row_basis = l.flex_basis().is_percent() && is_row_child;
            let has_pct_w = l.width().is_percent()
                || l.min_width().is_percent()
                || l.max_width().is_percent()
                || row_basis
                || has_calc_pct_horizontal(ctx.store, l, resolved, is_row_child);
            let has_ar = l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0);
            let stretched = !has_pct_w
                && l.width().is_auto()
                && l.height().is_auto()
                && (has_ar || has_hook)
                && is_stretched_col_item(ctx, id);
            let row_grow = !has_pct_w
                && l.width().is_auto()
                && l.height().is_auto()
                && l.flex_grow() > 0.0
                && (has_ar || has_hook)
                && is_row_child;
            (has_pct_w, stretched || row_grow)
        } else {
            let stretched = has_hook && is_stretched_col_item(ctx, id);
            (false, stretched)
        };
        if !has_pct_w && !width_dep_ar {
            return (false, None);
        }
        match parent_width_definiteness(ctx, id) {
            WidthDefiniteness::Definite => (false, None),
            WidthDefiniteness::DeferredFitContent(host) => (has_pct_w, Some(host)),
        }
    })
}

/// Which axes of the containing block `(width, height)` a box needs to transfer its lengths through
/// a ratio: its own `aspect-ratio`, or the natural one of a replaced leaf, which only counts if it
/// has a minimum size.
pub(crate) fn ratio_cb_deps(store: &NodeStore, id: NodeId, l: &LayoutRef<'_>, parent_is_col: bool, hook_mask: u128) -> (bool, bool) {
    let has_ar = l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0);
    let natural = !has_ar
        && (!l.min_width().is_auto() || !l.min_height().is_auto())
        && (store.node_tables(id).raw() & hook_mask) != 0;
    if !has_ar && !natural {
        return (false, false);
    }
    let dep = |x: Length| x.is_percent() || (natural && x.calc_slot().is_some());
    let limits = [l.min_width(), l.max_width(), l.max_height()];
    // Such an item can stretch, and take its height from there.
    let stretches = has_ar && parent_is_col && !l.flex_basis().is_auto() && limits.iter().any(|v| !v.is_auto());
    (
        stretches || dep(l.width()) || dep(l.min_width()) || dep(l.max_width()) || (!parent_is_col && dep(l.flex_basis())),
        dep(l.height()) || dep(l.min_height()) || dep(l.max_height()) || (parent_is_col && dep(l.flex_basis())),
    )
}

/// Returns `(is_definite_pct_calc, is_ar_pct_cb_dep, is_ar_flex_resync)` for `id` given its
/// resolved `deferred_w_host`, shared by [`crate::sync`] and [`crate::sync::delta`] so
/// `Column <-> Row` flips and reparents keep `post_width_resync_count` exact.
/// Note: `ar_flex` stays enabled even when `deferred_w_host.is_some()` so flexible `%`-sized
/// `aspect-ratio` items inside fit-content hosts still run Pass-2 backprop evaluation.
pub(crate) fn child_post_width_flags(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    is_hoisted_overlay: bool,
    hook_mask: u128,
    deferred_w_host: Option<NodeId>,
) -> (bool, bool, bool) {
    let is_col_child = layout_parent_is_column(ctx, id);
    let is_row_child = !is_col_child;
    ctx.with_resolved_layout(id, |layout, resolved| {
        let Some(l) = layout else { return (false, false, false) };
        let is_oof =
            is_hoisted_overlay || matches!(l.position(), Position::Absolute | Position::Fixed);
        let has_ar = l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0);
        let ar_flex =
            has_ar && !is_oof && is_flex_ar_resync_layout(l, is_col_child);
        if deferred_w_host.is_some() {
            return (false, false, ar_flex);
        }
        let def_calc = has_calc_pct_horizontal(ctx.store, l, resolved, is_row_child && !is_oof);
        let (dep_w, dep_h) = ratio_cb_deps(ctx.store, id, l, is_col_child, hook_mask);
        (def_calc, dep_w || dep_h, ar_flex)
    })
}

/// Returns `true` when `id`'s effective overflow along the parent flex container's main axis is
/// non-`Visible` (checking BOTH `Scroll::axes()` / `resolved.scroll_axes` AND `Visual` overflow
/// to match `TaffyStoreLayout::StyleView::effective_overflow`).
#[inline]
pub(crate) fn is_axis_overflow_clipped(
    store: &NodeStore,
    id: NodeId,
    resolved: Option<&ResolvedResponsiveStyle>,
    parent_is_col: bool,
) -> bool {
    use nativeview_tables::tables::{Overflow, Scroll, Visual};
    let (ox, oy) = if let Some(r) = resolved {
        let (sx, sy) = r.scroll_axes.map_or((Overflow::Visible, Overflow::Visible), |a| a.to_overflow());
        (
            if r.overflow_x != Overflow::Visible { r.overflow_x } else { sx },
            if r.overflow_y != Overflow::Visible { r.overflow_y } else { sy },
        )
    } else {
        let (sx, sy) = store.try_row::<Scroll>(id).map_or((Overflow::Visible, Overflow::Visible), |s| s.axes().to_overflow());
        let (vx, vy) = store.try_row::<Visual>(id).map_or((Overflow::Visible, Overflow::Visible), |v| (v.overflow_x(), v.overflow_y()));
        (
            if vx != Overflow::Visible { vx } else { sx },
            if vy != Overflow::Visible { vy } else { sy },
        )
    };
    if parent_is_col { oy != Overflow::Visible } else { ox != Overflow::Visible }
}

/// Returns `true` when an in-flow flex item with `aspect-ratio` and an explicit main size (or
/// definite `flex-basis`) + orthogonal `min_*` or `max_*` can flex (`flex-grow > 0 || flex-shrink > 0`),
/// requiring Pass-1 `aspectRatio` suppression followed by Pass-2 evaluation against its laid-out
/// main size + CSS Flexbox §4.5 transferred automatic minimum size.
#[inline]
pub(crate) fn is_flex_ar_resync_layout(l: &LayoutRef<'_>, parent_is_col: bool) -> bool {
    if l.flex_grow() <= 0.0 && l.flex_shrink() <= 0.0 {
        return false;
    }
    let has_fb = !l.flex_basis().is_auto() && !l.flex_basis().is_intrinsic_keyword();
    if parent_is_col {
        (!l.height().is_auto() || has_fb) && l.width().is_auto() && !(l.min_width().is_auto() && l.max_width().is_auto())
    } else {
        (!l.width().is_auto() || has_fb) && l.height().is_auto() && !(l.min_height().is_auto() && l.max_height().is_auto())
    }
}

/// Clears Pass-1-deferred percentage horizontal dimensions under a fit-content host so Yoga's
/// `FitContent` measurement does not leak the outer width, returning
/// `(cleared, deferred_host, has_pct_calc)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_deferred_fit_content_width(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    eff_layout: Option<&LayoutRef<'_>>,
    resolved: Option<&ResolvedResponsiveStyle>,
    hoisted_overlay: bool,
    allow_deferred_w: bool,
    hook_mask: u128,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) -> (bool, Option<NodeId>, bool) {
    if hoisted_overlay || ext.position_mode == 1 {
        return (false, None, false);
    }
    let is_row_child = !layout_parent_is_column(ctx, id);
    let row_basis = ext.flex_basis_tag == 2 && is_row_child;
    let has_calc_pct =
        eff_layout.is_some_and(|l| has_calc_pct_horizontal(ctx.store, l, resolved, is_row_child));
    let has_pct_w = props.width_tag == 2
        || props.min_width_tag == 2
        || props.max_width_tag == 2
        || row_basis
        || has_calc_pct;
    let has_hook = hook_mask != 0
        && !ctx.store.is_inline_context_root(id)
        && (ctx.store.node_tables(id).raw() & hook_mask) != 0;
    let width_dep_ar = !has_pct_w
        && props.width_tag == 0
        && props.height_tag == 0
        && (ext.has_aspect_ratio != 0 || has_hook)
        && (is_stretched_col_item(ctx, id) || (is_row_child && props.flex_grow > 0.0));
    if !has_pct_w && !width_dep_ar {
        return (false, None, false);
    }
    let WidthDefiniteness::DeferredFitContent(host) = parent_width_definiteness(ctx, id) else {
        return (false, None, false);
    };
    if allow_deferred_w {
        return (false, Some(host), has_calc_pct);
    }
    if has_pct_w {
        if props.width_tag == 2 {
            (props.width_tag, props.width_val) = (0, 0.0);
        }
        if props.min_width_tag == 2 {
            (props.min_width_tag, props.min_width_val) = (0, 0.0);
        }
        if props.max_width_tag == 2 {
            (props.max_width_tag, props.max_width_val) = (0, 0.0);
        }
        if row_basis {
            (ext.flex_basis_tag, ext.flex_basis_val) = (0, 0.0);
        }
    }
    (has_pct_w, Some(host), has_calc_pct)
}

/// Shaves ONLY an internal `<= 8 ULP` padding/gap/border precision deficit on a locked
/// `flex-wrap != NoWrap` row fit-content host when any Pass-1 `FlexLine` child sum exceeds the
/// host's inner available width solely from f32 subtraction loss, keeping the host's outer
/// border-box width `settled_w` bit-for-bit exact across `border-box` and `content-box`,
/// multi-line wraps, `Layout::ORDER`, and uniform borders without altering vertical height.
/// Returns `true` when `props`/`ext` were adjusted.
pub(crate) fn shave_flex_wrap_ulp_deficit(
    engine: &mut crate::real::YogaLayoutEngine,
    store: &NodeStore,
    host: NodeId,
    settled_w: f32,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
    interaction: Option<&nativeview_engine::InteractionTracker>,
) -> bool {
    if ext.flex_wrap == 0
        || !(props.flex_direction == 1 || props.flex_direction == 3)
        || !settled_w.is_finite()
        || settled_w <= 0.0
        || settled_w >= 1.0e30
    {
        return false;
    }
    let pb_w = crate::overlay_fit::box_insets(props, ext).width;
    let avail = if ext.box_sizing == 0 {
        (settled_w - pb_w).max(0.0)
    } else {
        props.width_val.max(0.0)
    };
    let gap = if props.column_gap.is_finite() && props.column_gap > 0.0 {
        props.column_gap
    } else {
        0.0
    };
    let host_rtl = engine.resolved_rtl.get(host.index()).copied().unwrap_or(false);
    let mut stack = core::mem::take(&mut engine.ph_scratch.contents_stack);
    let mut items = core::mem::take(&mut engine.ph_scratch.dw_wrap_items);
    stack.clear();
    items.clear();
    for &c in store.children(host).iter().rev() {
        stack.push(c);
    }
    let mut any_order = false;
    let ctx = engine.layout_ctx(store, interaction);
    while let Some(c) = stack.pop() {
        if !store.is_live(c) || store.is_inline(c) || (!engine.dry_run && engine.top_layer.is_hoisted(c)) {
            continue;
        }
        let Some(ce) = engine.nodes.get(&c) else { continue };
        if ce.is_display_none {
            continue;
        }
        if ce.is_display_contents {
            for &gc in store.children(c).iter().rev() {
                stack.push(gc);
            }
            continue;
        }
        let (is_oof, order, margins) = ctx.with_resolved_layout(c, |l, r| {
            let Some(l) = l else { return (false, 0, 0.0) };
            let oof = matches!(l.position(), Position::Absolute | Position::Fixed);
            let ord = l.order();
            let cq = engine.cq_basis_of(c);
            let m = |len| {
                crate::responsive::resolve_len_against_basis(
                    store, l, r, len, &engine.resp.media_env, cq, Some(avail),
                )
                .unwrap_or(0.0)
            };
            (oof, ord, m(l.margin_left()) + m(l.margin_right()))
        });
        if is_oof {
            continue;
        }
        if order != 0 {
            any_order = true;
        }
        // SAFETY: `ce.yg_node` is a live owned Yoga node laid out in Pass 1.
        let cr = unsafe { crate::ffi::nv_yg_node_get_layout_rect(ce.yg_node) };
        items.push((order, items.len(), cr.x, cr.width + margins));
    }
    engine.ph_scratch.contents_stack = stack;
    if any_order {
        items.sort_unstable_by_key(|&(ord, idx, _, _)| (ord, idx));
    }
    let ulp = f32::from_bits(settled_w.to_bits() + 1) - settled_w;
    let main_ltr = (props.flex_direction == 1) ^ host_rtl;
    let (mut max_excess, mut best_count) = (0.0f32, 0usize);
    let (mut line_sum, mut line_count, mut prev_x) = (0.0f32, 0usize, 0.0f32);
    let mut finish_line = |sum: f32, cnt: usize| {
        if cnt >= 2 && sum.is_finite() && sum > avail {
            let ex = sum - avail;
            if ex <= 8.0 * ulp && ex > max_excess {
                max_excess = ex;
                best_count = cnt;
            }
        }
    };
    for &(_, _, x, item_w) in &items {
        let wrapped = line_count > 0
            && if main_ltr { x < prev_x - 1e-4 } else { x > prev_x + 1e-4 };
        if wrapped {
            finish_line(line_sum, line_count);
            line_sum = item_w;
            line_count = 1;
        } else {
            line_sum += if line_count > 0 { item_w + gap } else { item_w };
            line_count += 1;
        }
        prev_x = x;
    }
    finish_line(line_sum, line_count);
    engine.ph_scratch.dw_wrap_items = items;
    if best_count == 0 || !ulp.is_finite() || ulp <= 0.0 || max_excess <= 0.0 {
        return false;
    }
    let deficit = max_excess + ulp;
    let is_cb = ext.box_sizing == 1;
    let shave_edge = |edge: &mut f32, width_val: &mut f32| -> bool {
        if *edge >= deficit {
            *edge -= deficit;
            if is_cb {
                *width_val += deficit;
            }
            true
        } else {
            false
        }
    };
    if shave_edge(&mut props.pad_right, &mut props.width_val)
        || shave_edge(&mut props.pad_left, &mut props.width_val)
        || (ext.has_pad_end != 0 && shave_edge(&mut ext.pad_end, &mut props.width_val))
        || (ext.has_pad_start != 0 && shave_edge(&mut ext.pad_start, &mut props.width_val))
    {
        return true;
    }
    if ext.border_width * 2.0 >= deficit {
        // Fold uniform border into all 4 pads and shave ONLY horizontal `pad_right` so vertical
        // border height (`pad_top + pad_bottom`) stays exact.
        if ext.has_pad_start != 0 || ext.has_pad_end != 0 {
            let (pl, pr) = if host_rtl { (ext.pad_end, ext.pad_start) } else { (ext.pad_start, ext.pad_end) };
            (props.pad_left, props.pad_right) = (pl, pr);
            (ext.has_pad_start, ext.has_pad_end, ext.pad_start, ext.pad_end) = (0, 0, 0.0, 0.0);
        }
        let b = ext.border_width;
        props.pad_top += b;
        props.pad_bottom += b;
        props.pad_left += b;
        props.pad_right = (props.pad_right + b - deficit).max(0.0);
        ext.border_width = 0.0;
        if is_cb {
            props.width_val += deficit;
        }
        return true;
    }
    if best_count > 1 && gap > 0.0 {
        let per_gap = deficit / (best_count - 1) as f32;
        if props.column_gap >= per_gap {
            props.column_gap -= per_gap;
            return true;
        }
    }
    false
}
