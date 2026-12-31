//! CSS Sizing Level 3 §5.3.1 / Flexbox §9.8 height definiteness, containing-block lookup,
//! stretched-row `max-height` parity, and CSS Flexbox §4.5 scroll-container intrinsic-size
//! helpers for [`crate::YogaLayoutEngine`].

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::responsive::scope::committed_container_scope;
use nativeview_layout::responsive::style::{ResolvedResponsiveStyle, resolve_responsive_style};
use nativeview_layout::{MAX_TREE_DEPTH, is_ancestor_of};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AlignSelf, AriaRole, Display, FlexDirection, FlexWrap, Layout,
    LayoutRef, Overflow, Position, Responsive, Scroll, ScrollAxes, ScrollRef, TextContent,
    Transform, Visual, VisualRef,
};
use nativeview_tables::transform::Transform2D;

use crate::anchor::SubtreeRelayoutRequest;
use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_node_get_layout_rect};
use crate::real::YogaLayoutEngine;
use crate::responsive::YogaResponsiveState;

/// Read-only layout-definiteness context shared across width/height definiteness helpers so
/// `@media`, `@container`, and `:focus`/`:hover` state rules on parents and children are always
/// honored with zero heap allocations.
#[derive(Clone, Copy)]
pub(crate) struct YogaLayoutCtx<'a> {
    pub(crate) store: &'a NodeStore,
    pub(crate) top_layer: &'a nativeview_layout::TopLayerIndex,
    pub(crate) resp: &'a YogaResponsiveState,
    pub(crate) interaction: Option<&'a InteractionTracker>,
    pub(crate) active_root: NodeId,
    pub(crate) root_width_is_fit_content: bool,
}

impl<'a> YogaLayoutCtx<'a> {
    #[inline]
    pub(crate) fn with_resolved_layout<R>(
        &self,
        id: NodeId,
        f: impl FnOnce(Option<&LayoutRef<'_>>, Option<&ResolvedResponsiveStyle>) -> R,
    ) -> R {
        if (self.resp.active() || self.store.has::<Responsive>(id))
            && let Some(r) = resolve_responsive_style(
                self.store,
                id,
                &self.resp.media_env,
                committed_container_scope(&self.resp.container_scopes, id),
                Some(&self.resp.container_records),
                self.interaction,
            )
        {
            let l = self.store.row_from_words::<Layout>(&r.layout_words);
            return f(Some(&l), Some(&r));
        }
        let l = self.store.try_row::<Layout>(id);
        f(l.as_ref(), None)
    }

    #[inline]
    pub(crate) fn with_layout<R>(&self, id: NodeId, f: impl FnOnce(Option<&LayoutRef<'_>>) -> R) -> R {
        self.with_resolved_layout(id, |l, _| f(l))
    }
}

/// Height-definiteness classification of a node's layout parent under CSS Sizing Level 3 §5.3.1,
/// Flexbox §9.8, CSS Positioned Layout 3 §4.1, and Taffy's `item_known_dimension_definiteness`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeightDefiniteness {
    /// Parent height is CSS-indefinite (clear `%` height to `auto`).
    Indefinite,
    /// Parent height is directly definite before Pass 1 (single-pass Yoga matches Taffy).
    Definite,
    /// Parent height becomes definite only because `host` is a stretched item of a single-line
    /// flex row whose own height is indefinite (`auto`). Yoga's Pass 1 `FitContent` leaks the
    /// ancestor height into `%` descendants, so Pass 1 clears them to `auto` and a localized
    /// post-pass re-lays out `host` at its settled stretched size with `%` heights restored.
    DeferredStretched(NodeId),
}

/// Returns `true` when a `Position::Static` box establishes a containing block for
/// `Position::Absolute` descendants under CSS (matching `TaffyStoreLayout`'s
/// `StyleView::is_containing_block`: `AriaRole::ListItem` for outside `::marker`s, or any
/// non-identity `Transform`).
#[inline]
pub(crate) fn static_node_forms_containing_block(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.role() == Some(AriaRole::ListItem))
        || store
            .try_row::<Transform>(id)
            .is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block())
}

/// Returns `true` when `id` is an auto-sized, visible-overflow child along a scroll container's
/// scrolling main axis.
pub(crate) fn preserve_scroll_child_intrinsic_size(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    id: NodeId,
) -> bool {
    let is_contents = |nid: NodeId| {
        store.try_row::<Layout>(nid).is_some_and(|l| l.display() == Display::Contents)
    };
    if top_layer.is_hoisted(id) || is_contents(id) {
        return false;
    }
    let Some(mut parent) = store.parent(id) else {
        return false;
    };
    let mut hops = 0usize;
    while is_contents(parent) && hops < MAX_TREE_DEPTH {
        let Some(next) = store.parent(parent) else {
            return false;
        };
        parent = next;
        hops += 1;
    }
    let p_dir = store
        .try_row::<Layout>(parent)
        .map_or(FlexDirection::Column, |l| l.flex_direction());
    let is_col = matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse);
    // Avoid disabling shrink on wrapping text children inside horizontal `Row` containers.
    if !is_col && (store.is_inline_context_root(id) || store.has::<TextContent>(id)) {
        return false;
    }
    let has_scroll_table = store.try_row::<Scroll>(parent).is_some_and(|s| match s.axes() {
        ScrollAxes::Vertical => is_col,
        ScrollAxes::Horizontal => !is_col,
        ScrollAxes::Both => true,
        ScrollAxes::None => false,
    });
    let p_vis = store.try_row::<Visual>(parent);
    let scroll_main = has_scroll_table
        || p_vis.as_ref().is_some_and(|v| {
            let axis_ov = if is_col { v.overflow_y() } else { v.overflow_x() };
            matches!(axis_ov, Overflow::Scroll | Overflow::Auto)
        });
    let clipped_col_main = !scroll_main
        && is_col
        && p_vis.as_ref().is_some_and(|v| matches!(v.overflow_y(), Overflow::Hidden | Overflow::Clip));
    if !scroll_main && !clipped_col_main {
        return false;
    }
    let child_overflow_visible = store.try_row::<Scroll>(id).is_none()
        && store.try_row::<Visual>(id).is_none_or(|v| {
            if is_col {
                v.overflow_y() == Overflow::Visible
            } else {
                v.overflow_x() == Overflow::Visible
            }
        });
    if !child_overflow_visible {
        return false;
    }
    let l = store.try_row::<Layout>(id);
    if clipped_col_main {
        if l.as_ref().is_some_and(|l| l.flex_grow() > 0.0) {
            return false;
        }
        // Preserve CSS Flexbox §4.5 automatic `min-height: auto` for visible children carrying
        // intrinsic text/paragraph content while letting empty fixed-height flex items shrink.
        let has_text_intrinsic = store.is_inline_context_root(id)
            || store
                .children(id)
                .iter()
                .any(|&c| store.is_live(c) && store.is_inline_context_root(c));
        if !has_text_intrinsic {
            return false;
        }
    }
    let Some(l) = l else {
        return true;
    };
    if l.aspect_ratio().is_some_and(|ar| ar.is_finite() && ar > 0.0) {
        return false;
    }
    let (main_size, min_main) = if is_col {
        (l.height(), l.min_height())
    } else {
        (l.width(), l.min_width())
    };
    main_size.is_auto() && l.flex_basis().is_auto() && min_main.is_auto()
}

/// Yoga only exempts `YGOverflowScroll` (never `YGOverflowHidden`) from constraining an
/// auto-sized child's main-axis flex basis to `FitContent(parent_main_size)` in
/// `computeFlexBasisForChild`, yet `YGOverflowScroll` also self-clamps a `FitContent` node to
/// its parent's available space (`CalculateLayout.cpp:2022-2072`).
///
/// Promote a clipped container (`Hidden | Clip` along its main axis, without a `Scroll` table)
/// to `YGOverflowScroll` ONLY when both axes avoid Yoga's `FitContent` self-clamping (checked
/// after `apply_indefinite_pct_height` so indefinite `%` heights are already cleared).
#[allow(clippy::too_many_arguments)]
pub(crate) fn clipped_container_needs_scroll_overflow(
    ctx: &YogaLayoutCtx<'_>,
    id: NodeId,
    layout: Option<&LayoutRef<'_>>,
    visual: Option<&VisualRef<'_>>,
    scroll: Option<&ScrollRef<'_>>,
    props: &NvYogaLayoutProps,
    ext: &NvYogaLayoutExt,
) -> bool {
    if scroll.is_some() || ext.overflow >= 2 {
        return false;
    }
    let Some(vis) = visual else {
        return false;
    };
    let is_col = layout.is_none_or(|l| {
        matches!(l.flex_direction(), FlexDirection::Column | FlexDirection::ColumnReverse)
    });
    if is_col {
        if !matches!(vis.overflow_y(), Overflow::Hidden | Overflow::Clip) || props.height_tag == 0 {
            return false;
        }
        if props.width_tag != 0 || id == ctx.active_root {
            return true;
        }
        if matches!(ext.position_mode, 1 | 2) || props.max_width_tag != 0 {
            return false;
        }
        let Some(p) = layout_parent_of(ctx, id) else {
            return false;
        };
        ctx.with_layout(p, |p_layout| {
            let p_is_col = p_layout.is_none_or(|l| {
                matches!(l.flex_direction(), FlexDirection::Column | FlexDirection::ColumnReverse)
            });
            if !p_is_col {
                return false;
            }
            let p_align = p_layout.map_or(AlignItems::Stretch, |l| l.align_items());
            let self_align = layout.map_or(AlignSelf::Auto, |l| l.align_self());
            matches!(self_align, AlignSelf::Stretch)
                || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch)
        })
    } else {
        if !matches!(vis.overflow_x(), Overflow::Hidden | Overflow::Clip) || props.width_tag == 0 {
            return false;
        }
        if props.height_tag != 0 || id == ctx.active_root {
            return true;
        }
        if matches!(ext.position_mode, 1 | 2) || props.max_height_tag != 0 {
            return false;
        }
        match parent_height_definiteness(ctx, id) {
            HeightDefiniteness::Indefinite => true,
            HeightDefiniteness::Definite => is_stretched_row_item(ctx, id),
            HeightDefiniteness::DeferredStretched(_) => false,
        }
    }
}

/// Returns the nearest non-`display: contents` layout parent of `id` (or `active_root` if hoisted).
#[inline]
pub(crate) fn layout_parent_of(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> Option<NodeId> {
    if ctx.top_layer.is_hoisted(id) {
        return Some(ctx.active_root);
    }
    let mut cur = ctx.store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let p = cur?;
        if p == ctx.active_root
            || !ctx.with_layout(p, |l| l.is_some_and(|l| l.display() == Display::Contents))
        {
            return Some(p);
        }
        cur = ctx.store.parent(p).filter(|&gp| gp != p);
    }
    None
}

/// Returns `true` when `id`'s layout parent is a column flex container.
#[inline]
pub(crate) fn layout_parent_is_column(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> bool {
    let Some(p) = layout_parent_of(ctx, id) else {
        return true;
    };
    ctx.with_layout(p, |l| {
        matches!(
            l.map_or(FlexDirection::Column, |l| l.flex_direction()),
            FlexDirection::Column | FlexDirection::ColumnReverse
        )
    })
}

/// Returns `true` when `id` is an in-flow auto-height stretched item of a horizontal flex row
/// (matching Taffy's `stretch_max_cross` in `flex1d/mod.rs` and `item_known_dimension_definiteness`
/// in `cross_and_place.rs`).
#[inline]
pub(crate) fn is_stretched_row_item(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> bool {
    if ctx.top_layer.is_hoisted(id) {
        return false;
    }
    let (ineligible, self_align) = ctx.with_layout(id, |layout| {
        let bad = layout.is_some_and(|l| {
            matches!(l.position(), Position::Absolute | Position::Fixed) || !l.height().is_auto()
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
        if !matches!(p_dir, FlexDirection::Row | FlexDirection::RowReverse) {
            return false;
        }
        let p_align = p_layout.map_or(AlignItems::Stretch, |l| l.align_items());
        matches!(self_align, AlignSelf::Stretch)
            || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch)
    })
}

/// Classifies the height definiteness of `id`'s layout parent under CSS Sizing Level 3 §5.3.1,
/// Flexbox §9.8, CSS Positioned Layout 3 §4.1 (matching Taffy `oof.rs:561-701` and Yoga
/// `AbsoluteLayout.cpp:291-335`), and Taffy `cross_and_place.rs:item_known_dimension_definiteness`.
pub(crate) fn parent_height_definiteness(ctx: &YogaLayoutCtx<'_>, id: NodeId) -> HeightDefiniteness {
    let Some(mut node) = layout_parent_of(ctx, id) else {
        return HeightDefiniteness::Indefinite;
    };
    let mut deferred_host: Option<NodeId> = None;
    for _ in 0..=MAX_TREE_DEPTH {
        if node == ctx.active_root {
            return HeightDefiniteness::Definite;
        }
        let (h, pos, oof_stretched, self_align, basis, grow_pos) = ctx.with_layout(node, |l| {
            (
                l.map_or(Length::AUTO, |l| l.height()),
                l.map_or(Position::Static, |l| l.position()),
                l.is_some_and(|l| !l.inset_top().is_auto() && !l.inset_bottom().is_auto()),
                l.map_or(AlignSelf::Auto, |l| l.align_self()),
                l.map_or(Length::AUTO, |l| l.flex_basis()),
                l.is_some_and(|l| l.flex_grow() > 0.0),
            )
        });
        if h.is_points() && h.value().is_finite() {
            return HeightDefiniteness::Definite;
        }
        let is_oof =
            matches!(pos, Position::Absolute | Position::Fixed) || ctx.top_layer.is_hoisted(node);
        if is_oof {
            // CSS Positioned Layout 3 §4.1 / Taffy `oof.rs:561-701` / Yoga `AbsoluteLayout.cpp:291-335`:
            // an OOF box's `%` height or top+bottom inset stretch resolves against its CB's used
            // padding-box height and is definite even when the CB has `height: auto`. An OOF box
            // with `height: auto` and without both top+bottom insets is content-sized (indefinite).
            return if h.is_percent() || oof_stretched {
                HeightDefiniteness::Definite
            } else {
                deferred_host
                    .map_or(HeightDefiniteness::Indefinite, HeightDefiniteness::DeferredStretched)
            };
        }
        let Some(p) = layout_parent_of(ctx, node) else {
            break;
        };
        if h.is_percent() {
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
        if matches!(p_dir, FlexDirection::Row | FlexDirection::RowReverse) {
            let stretched = matches!(self_align, AlignSelf::Stretch)
                || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch);
            if p_nowrap && stretched {
                // Keep walking into `p`: if `p` itself is directly definite, Yoga's single pass
                // stretches `node` directly; if `p` has indefinite height, defer `%` resolution
                // to a localized Pass-2 subtree relayout of `node` once `p`'s cross size settles.
                deferred_host = Some(node);
                node = p;
                continue;
            }
            break;
        }
        if basis.is_points() && basis.value().is_finite() {
            return HeightDefiniteness::Definite;
        }
        if grow_pos || basis.is_percent() {
            node = p;
            continue;
        }
        break;
    }
    deferred_host.map_or(HeightDefiniteness::Indefinite, HeightDefiniteness::DeferredStretched)
}

impl YogaLayoutEngine {
    /// Localized Pass-2 subtree relayout for stretched items of indefinite-height single-line
    /// flex rows whose `%`-height descendants were cleared during Pass 1 so Yoga's `FitContent`
    /// measurement would not leak grandparent height into the row's cross size.
    pub(crate) fn relayout_deferred_stretched_subtrees(
        &mut self,
        store: &NodeStore,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        self.relayout_deferred_stretched_subtrees_in(store, None, viewport, interaction);
    }

    /// Scoped Pass-2 deferred-stretch relayout: when `scope_root == Some(sr)`, only refreshes
    /// `deferred_stretch_host` descendants strictly inside `sr` (used after `fit_overlay`,
    /// `refit_overlays`, and anchor subtree relayouts so `%`-height items never collapse to `0`).
    pub(crate) fn relayout_deferred_stretched_subtrees_in(
        &mut self,
        store: &NodeStore,
        scope_root: Option<NodeId>,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.in_deferred_stretch_pass || self.deferred_stretch_count == 0 {
            return;
        }
        self.in_deferred_stretch_pass = true;
        let mut pending = core::mem::take(&mut self.ph_scratch.ds_pending);
        pending.clear();
        for (&cid, entry) in &self.nodes {
            if entry.committed_hidden || entry.is_display_none {
                continue;
            }
            if let Some(host) = entry.deferred_stretch_host {
                if let Some(sr) = scope_root
                    && (host == sr || !is_ancestor_of(store, sr, host))
                {
                    continue;
                }
                let mut depth = 0usize;
                let mut cur = store.parent(host);
                while let Some(p) = cur
                    && depth < MAX_TREE_DEPTH
                {
                    depth += 1;
                    cur = store.parent(p).filter(|&gp| gp != p);
                }
                pending.push((depth, host, cid));
            }
        }
        if !pending.is_empty() {
            pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            let mut i = 0;
            while i < pending.len() {
                let host = pending[i].1;
                let mut j = i + 1;
                while j < pending.len() && pending[j].1 == host {
                    j += 1;
                }
                let host_visible = self
                    .nodes
                    .get(&host)
                    .is_some_and(|e| !e.committed_hidden && !e.is_display_none);
                if host_visible
                    && let Some(rect) = self.computed_rects.get(&host).copied()
                {
                    for &(_, _, cid) in &pending[i..j] {
                        let _ = self.sync_node_props_with_deferred(
                            store, cid, Some(true), None, None, interaction,
                        );
                    }
                    let _ = self.relayout_subtree_with_size(
                        store,
                        SubtreeRelayoutRequest {
                            id: host,
                            origin_x: rect.x,
                            origin_y: rect.y,
                            known_w: Some(rect.width),
                            known_h: Some(rect.height),
                            viewport,
                            clear_min_max: true,
                        },
                        interaction,
                    );
                    for &(_, _, cid) in &pending[i..j] {
                        let _ = self.sync_node_props_with_deferred(
                            store, cid, Some(false), None, None, interaction,
                        );
                    }
                }
                i = j;
            }
        }
        self.ph_scratch.ds_pending = pending;
        self.in_deferred_stretch_pass = false;
    }

    #[inline]
    pub(crate) fn laid_out_or_style_outer_width(
        &self,
        ctx: &YogaLayoutCtx<'_>,
        p: NodeId,
        fallback_w: f32,
    ) -> Option<f32> {
        let from_committed = || {
            self.computed_rects
                .get(&p)
                .map(|r| r.width)
                .filter(|w| w.is_finite() && *w >= 0.0)
        };
        let from_yg = || {
            self.nodes.get(&p).and_then(|e| {
                // SAFETY: `e.yg_node` is a live owned Yoga node after `calculate_layout`.
                let pr = unsafe { nv_yg_node_get_layout_rect(e.yg_node) };
                (pr.width.is_finite() && pr.width >= 0.0).then_some(pr.width)
            })
        };
        self.calc_override_width
            .filter(|&(h, w)| h == p && w.is_finite() && w >= 0.0)
            .map(|(_, w)| w)
            .or_else(|| if self.prefer_committed_rects { from_committed().or_else(from_yg) } else { from_yg().or_else(from_committed) })
            .or_else(|| {
                ctx.with_layout(p, |l| {
                    l.map(|l| l.width())
                        .filter(|w| w.is_points() && w.value().is_finite())
                        .map(|w| w.value().max(0.0))
                })
            })
            .or_else(|| {
                (p == self.active_root && fallback_w.is_finite() && fallback_w >= 0.0)
                    .then_some(fallback_w)
            })
    }

    /// CSS containing-block content-box width via shared [`StyleCascade::containing_block_content_width`].
    pub(crate) fn containing_block_width_laid_out(
        &self, store: &NodeStore, id: NodeId, fallback_w: f32, interaction: Option<&InteractionTracker>,
    ) -> f32 {
        let ctx = self.layout_ctx(store, interaction);
        let env = crate::responsive::display_env_of(&self.resp, interaction);
        let cascade = nativeview_layout::StyleCascade {
            responsive: &env, interaction, inert: None,
        };
        cascade.containing_block_content_width(store, id, fallback_w, |p| {
            self.laid_out_or_style_outer_width(&ctx, p, fallback_w)
        })
    }

    /// CSS Positioned Layout 3 §2.1 containing-block padding-box width for out-of-flow
    /// (`Position::Absolute`, `Position::Fixed`, or hoisted overlay) boxes: border-box width of
    /// the actual containing block minus horizontal border widths (padding stays included).
    pub(crate) fn oof_containing_block_width_laid_out(
        &self,
        store: &NodeStore,
        id: NodeId,
        is_fixed: bool,
        hoisted_overlay: bool,
        fallback_w: f32,
        interaction: Option<&InteractionTracker>,
    ) -> f32 {
        let ctx = self.layout_ctx(store, interaction);
        let mut cb = self.active_root;
        if !hoisted_overlay {
            let mut cur = store.parent(id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur.filter(|&p| store.is_live(p)) else { break };
                if p == self.active_root {
                    cb = p;
                    break;
                }
                if !store.is_inline(p) {
                    let is_cb = ctx.with_resolved_layout(p, |l, r| {
                        if l.is_some_and(|l| l.display() == Display::Contents) {
                            return false;
                        }
                        let has_tf = r.map_or_else(
                            || store.try_row::<Transform>(p).is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block()),
                            |r| r.has_transform,
                        );
                        if is_fixed {
                            has_tf
                        } else {
                            has_tf
                                || (!self.dry_run && self.top_layer.is_hoisted(p))
                                || l.is_some_and(|l| l.position() != Position::Static)
                                || store.try_row::<Accessibility>(p).is_some_and(|a| a.role() == Some(AriaRole::ListItem))
                        }
                    });
                    if is_cb {
                        cb = p;
                        break;
                    }
                }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
        }
        let outer_w = self
            .laid_out_or_style_outer_width(&ctx, cb, fallback_w)
            .unwrap_or_else(|| if fallback_w.is_finite() && fallback_w >= 0.0 { fallback_w } else { 0.0 });
        let rtl = self.resolved_rtl.get(cb.index()).copied().unwrap_or(false);
        let [_, br, _, bl] = ctx.with_resolved_layout(cb, |_, r| {
            if let Some(r) = r {
                nativeview_tables::tables::BoxBorders::resolve_layout_widths(
                    r.border_width, r.border_style, r.box_borders.as_ref(), rtl,
                )
            } else if let Some(vis) = store.try_row::<Visual>(cb) {
                let bb = (!vis.box_borders().is_none())
                    .then(|| store.resource::<nativeview_tables::tables::BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                    .flatten();
                nativeview_tables::tables::BoxBorders::resolve_layout_widths(
                    vis.border_width(), vis.border_style(), bb.as_ref(), rtl,
                )
            } else {
                [0.0; 4]
            }
        });
        (outer_w - bl - br).max(0.0)
    }

    /// Pre-layout estimate of CSS containing-block content-box width.
    pub(crate) fn containing_block_width_estimate(
        &self, store: &NodeStore, id: NodeId, fallback_w: f32, interaction: Option<&InteractionTracker>,
    ) -> f32 {
        let env = crate::responsive::display_env_of(&self.resp, interaction);
        let cascade = nativeview_layout::StyleCascade {
            responsive: &env, interaction, inert: None,
        };
        cascade.containing_block_content_width(store, id, fallback_w, |p| {
            self.computed_rects.get(&p).map(|r| r.width).filter(|w| w.is_finite() && *w >= 0.0)
                .or_else(|| store.try_row::<Layout>(p).map(|l| l.width())
                    .filter(|w| w.is_points() && w.value().is_finite()).map(|w| w.value().max(0.0)))
                .or_else(|| (p == self.active_root && fallback_w.is_finite() && fallback_w >= 0.0).then_some(fallback_w))
        })
    }
}
