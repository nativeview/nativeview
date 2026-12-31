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

/// Returns `(is_definite_pct_calc, is_ar_pct_cb_dep, is_ar_flex_resync)` for `id` given its
/// resolved `deferred_w_host`, shared by [`crate::sync`] and [`crate::sync::delta`] so
/// `Column <-> Row` flips and reparents keep `post_width_resync_count` exact (`P1-5`, `P1-7`).
pub(crate) fn child_post_width_flags(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    is_hoisted_overlay: bool,
    deferred_w_host: Option<NodeId>,
) -> (bool, bool, bool) {
    if deferred_w_host.is_some() {
        return (false, false, false);
    }
    let is_col_child = layout_parent_is_column(ctx, id);
    let is_row_child = !is_col_child;
    ctx.with_resolved_layout(id, |layout, resolved| {
        let Some(l) = layout else { return (false, false, false) };
        let is_oof =
            is_hoisted_overlay || matches!(l.position(), Position::Absolute | Position::Fixed);
        let def_calc = has_calc_pct_horizontal(ctx.store, l, resolved, is_row_child && !is_oof);
        let has_ar = l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0);
        let ar_dep = has_ar
            && (l.width().is_percent()
                || l.min_width().is_percent()
                || l.max_width().is_percent()
                || l.height().is_percent()
                || l.min_height().is_percent()
                || l.max_height().is_percent());
        let ar_flex =
            has_ar && !is_oof && is_flex_ar_resync_layout(ctx.store, id, l, resolved, is_col_child);
        (def_calc, ar_dep, ar_flex)
    })
}

/// Returns `true` when an in-flow flex item with `aspect-ratio` and an explicit main size +
/// orthogonal `min_*` can grow (`flex-grow > 0`) or shrink past its automatic minimum
/// (`flex-shrink > 0` with non-`Visible` overflow), requiring Pass-1 `aspectRatio` suppression
/// followed by Pass-2 evaluation against the item's laid-out main size (`P1-7`: `C3a`, `A4c`).
#[inline]
pub(crate) fn is_flex_ar_resync_layout(
    store: &NodeStore,
    id: NodeId,
    l: &LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    parent_is_col: bool,
) -> bool {
    let (ox, oy) = if let Some(r) = resolved {
        (r.overflow_x, r.overflow_y)
    } else if let Some(v) = store.try_row::<nativeview_tables::tables::Visual>(id) {
        (v.overflow_x(), v.overflow_y())
    } else {
        (
            nativeview_tables::tables::Overflow::Visible,
            nativeview_tables::tables::Overflow::Visible,
        )
    };
    let ov_clipped = if parent_is_col {
        oy != nativeview_tables::tables::Overflow::Visible
    } else {
        ox != nativeview_tables::tables::Overflow::Visible
    };
    let can_flex = l.flex_grow() > 0.0 || (l.flex_shrink() > 0.0 && ov_clipped);
    if !can_flex {
        return false;
    }
    if parent_is_col {
        !l.height().is_auto() && l.width().is_auto() && !l.min_width().is_auto()
    } else {
        !l.width().is_auto() && l.height().is_auto() && !l.min_height().is_auto()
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
/// `flex-wrap != NoWrap` row fit-content host when Pass 1's `FlexLine` child sum exceeds
/// `settled_w - pb_w` solely from f32 subtraction loss, keeping the host's outer border-box width
/// `settled_w` bit-for-bit exact so enclosing wrapping containers and HiDPI rounding never shift
/// (`P0-1`). Returns `true` when `props`/`ext` were adjusted.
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
    let pb_w = if ext.box_sizing == 0 {
        crate::overlay_fit::box_insets(props, ext).width
    } else {
        0.0
    };
    let avail = (settled_w - pb_w).max(0.0);
    let gap = if props.column_gap.is_finite() && props.column_gap > 0.0 {
        props.column_gap
    } else {
        0.0
    };
    let mut stack = core::mem::take(&mut engine.ph_scratch.contents_stack);
    stack.clear();
    for &c in store.children(host).iter().rev() {
        stack.push(c);
    }
    let mut fl_sum = 0.0f32;
    let mut count = 0usize;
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
        let is_oof = ctx.with_layout(c, |l| {
            l.is_some_and(|l| matches!(l.position(), Position::Absolute | Position::Fixed))
        });
        if is_oof {
            continue;
        }
        // SAFETY: `ce.yg_node` is a live owned Yoga node laid out in Pass 1.
        let cr = unsafe { crate::ffi::nv_yg_node_get_layout_rect(ce.yg_node) };
        let margins = ctx.with_resolved_layout(c, |l, r| {
            let Some(l) = l else { return 0.0 };
            let cq = engine.cq_basis_of(c);
            let m = |len| {
                crate::responsive::resolve_len_against_basis(
                    store, l, r, len, &engine.resp.media_env, cq, Some(avail),
                )
                .unwrap_or(0.0)
            };
            m(l.margin_left()) + m(l.margin_right())
        });
        let item_w = cr.width + margins;
        fl_sum += if count > 0 { item_w + gap } else { item_w };
        count += 1;
    }
    engine.ph_scratch.contents_stack = stack;
    if count == 0 || !fl_sum.is_finite() || fl_sum <= avail {
        return false;
    }
    let ulp = f32::from_bits(settled_w.to_bits() + 1) - settled_w;
    if !ulp.is_finite() || ulp <= 0.0 || (fl_sum - avail) > 8.0 * ulp {
        return false;
    }
    let deficit = (fl_sum - avail) + ulp;
    if ext.box_sizing == 0 {
        if props.pad_right >= deficit {
            props.pad_right -= deficit;
            return true;
        }
        if props.pad_left >= deficit {
            props.pad_left -= deficit;
            return true;
        }
        if ext.has_pad_end != 0 && ext.pad_end >= deficit {
            ext.pad_end -= deficit;
            return true;
        }
        if ext.has_pad_start != 0 && ext.pad_start >= deficit {
            ext.pad_start -= deficit;
            return true;
        }
        if ext.border_width * 2.0 >= deficit {
            ext.border_width -= deficit * 0.5;
            return true;
        }
    }
    if count > 1 && gap > 0.0 {
        let per_gap = deficit / (count - 1) as f32;
        if props.column_gap >= per_gap {
            props.column_gap -= per_gap;
            return true;
        }
    }
    false
}
