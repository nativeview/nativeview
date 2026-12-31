//! CSS Sizing Level 3 §5.3.1 / Flexbox §9.8 height definiteness, containing-block lookup,
//! stretched-row `max-height` parity, and CSS Flexbox §4.5 scroll-container intrinsic-size
//! helpers for [`crate::YogaLayoutEngine`].

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AlignSelf, AriaRole, Display, FlexDirection, FlexWrap, Layout,
    LayoutRef, Overflow, Position, Scroll, ScrollAxes, ScrollRef, TextContent, Transform, Visual,
    VisualRef,
};
use nativeview_tables::transform::Transform2D;

use crate::anchor::SubtreeRelayoutRequest;
use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_node_get_layout_rect};
use crate::real::YogaLayoutEngine;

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
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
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
        if props.width_tag != 0 || id == active_root {
            return true;
        }
        if matches!(ext.position_mode, 1 | 2) || props.max_width_tag != 0 {
            return false;
        }
        let Some(p) = layout_parent_of(store, top_layer, active_root, id) else {
            return false;
        };
        let p_layout = store.try_row::<Layout>(p);
        let p_is_col = p_layout.as_ref().is_none_or(|l| {
            matches!(l.flex_direction(), FlexDirection::Column | FlexDirection::ColumnReverse)
        });
        if !p_is_col {
            return false;
        }
        let p_align = p_layout.as_ref().map_or(AlignItems::Stretch, |l| l.align_items());
        let self_align = layout.map_or(AlignSelf::Auto, |l| l.align_self());
        matches!(self_align, AlignSelf::Stretch)
            || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch)
    } else {
        if !matches!(vis.overflow_x(), Overflow::Hidden | Overflow::Clip) || props.width_tag == 0 {
            return false;
        }
        if props.height_tag != 0 || id == active_root {
            return true;
        }
        if matches!(ext.position_mode, 1 | 2) || props.max_height_tag != 0 {
            return false;
        }
        match parent_height_definiteness(store, top_layer, active_root, id) {
            HeightDefiniteness::Indefinite => true,
            HeightDefiniteness::Definite => is_stretched_row_item(store, top_layer, active_root, id),
            HeightDefiniteness::DeferredStretched(_) => false,
        }
    }
}

/// Returns the nearest non-`display: contents` layout parent of `id` (or `active_root` if hoisted).
#[inline]
pub(crate) fn layout_parent_of(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
) -> Option<NodeId> {
    if top_layer.is_hoisted(id) {
        return Some(active_root);
    }
    let mut cur = store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let p = cur?;
        if p == active_root
            || !store.try_row::<Layout>(p).is_some_and(|l| l.display() == Display::Contents)
        {
            return Some(p);
        }
        cur = store.parent(p).filter(|&gp| gp != p);
    }
    None
}

/// Returns `true` when `id`'s layout parent is a column flex container.
#[inline]
pub(crate) fn layout_parent_is_column(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
) -> bool {
    let Some(p) = layout_parent_of(store, top_layer, active_root, id) else {
        return true;
    };
    matches!(
        store.try_row::<Layout>(p).map_or(FlexDirection::Column, |l| l.flex_direction()),
        FlexDirection::Column | FlexDirection::ColumnReverse
    )
}

/// Returns `true` when `id` is an in-flow auto-height stretched item of a horizontal flex row
/// (matching Taffy's `stretch_max_cross` in `flex1d/mod.rs` and `item_known_dimension_definiteness`
/// in `cross_and_place.rs`).
#[inline]
pub(crate) fn is_stretched_row_item(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
) -> bool {
    if top_layer.is_hoisted(id) {
        return false;
    }
    let layout = store.try_row::<Layout>(id);
    if layout.as_ref().is_some_and(|l| {
        matches!(l.position(), Position::Absolute | Position::Fixed) || !l.height().is_auto()
    }) {
        return false;
    }
    let Some(p) = layout_parent_of(store, top_layer, active_root, id) else {
        return false;
    };
    let p_layout = store.try_row::<Layout>(p);
    let p_dir = p_layout.as_ref().map_or(FlexDirection::Column, |l| l.flex_direction());
    if !matches!(p_dir, FlexDirection::Row | FlexDirection::RowReverse) {
        return false;
    }
    let p_align = p_layout.as_ref().map_or(AlignItems::Stretch, |l| l.align_items());
    let self_align = layout.as_ref().map_or(AlignSelf::Auto, |l| l.align_self());
    matches!(self_align, AlignSelf::Stretch)
        || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch)
}

/// Classifies the height definiteness of `id`'s layout parent under CSS Sizing Level 3 §5.3.1,
/// Flexbox §9.8, CSS Positioned Layout 3 §4.1 (matching Taffy `oof.rs:561-701` and Yoga
/// `AbsoluteLayout.cpp:291-335`), and Taffy `cross_and_place.rs:item_known_dimension_definiteness`.
pub(crate) fn parent_height_definiteness(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
) -> HeightDefiniteness {
    let Some(mut node) = layout_parent_of(store, top_layer, active_root, id) else {
        return HeightDefiniteness::Indefinite;
    };
    let mut deferred_host: Option<NodeId> = None;
    for _ in 0..=MAX_TREE_DEPTH {
        if node == active_root {
            return HeightDefiniteness::Definite;
        }
        let layout = store.try_row::<Layout>(node);
        let h = layout.as_ref().map_or(Length::AUTO, |l| l.height());
        if h.is_points() && h.value().is_finite() {
            return HeightDefiniteness::Definite;
        }
        let pos = layout.as_ref().map_or(Position::Static, |l| l.position());
        let is_oof = matches!(pos, Position::Absolute | Position::Fixed) || top_layer.is_hoisted(node);
        if is_oof {
            // CSS Positioned Layout 3 §4.1 / Taffy `oof.rs:561-701` / Yoga `AbsoluteLayout.cpp:291-335`:
            // an OOF box's `%` height or top+bottom inset stretch resolves against its CB's used
            // padding-box height and is definite even when the CB has `height: auto`. An OOF box
            // with `height: auto` and without both top+bottom insets is content-sized (indefinite).
            let stretched = layout
                .as_ref()
                .is_some_and(|l| !l.inset_top().is_auto() && !l.inset_bottom().is_auto());
            return if h.is_percent() || stretched {
                HeightDefiniteness::Definite
            } else {
                deferred_host.map_or(HeightDefiniteness::Indefinite, HeightDefiniteness::DeferredStretched)
            };
        }
        let Some(p) = layout_parent_of(store, top_layer, active_root, node) else {
            break;
        };
        if h.is_percent() {
            node = p;
            continue;
        }
        let p_layout = store.try_row::<Layout>(p);
        let p_dir = p_layout.as_ref().map_or(FlexDirection::Column, |l| l.flex_direction());
        if matches!(p_dir, FlexDirection::Row | FlexDirection::RowReverse) {
            let p_nowrap = p_layout.as_ref().is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap);
            let p_align = p_layout.as_ref().map_or(AlignItems::Stretch, |l| l.align_items());
            let self_align = layout.as_ref().map_or(AlignSelf::Auto, |l| l.align_self());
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
        let basis = layout.as_ref().map_or(Length::AUTO, |l| l.flex_basis());
        if basis.is_points() && basis.value().is_finite() {
            return HeightDefiniteness::Definite;
        }
        if layout.as_ref().is_some_and(|l| l.flex_grow() > 0.0) || basis.is_percent() {
            node = p;
            continue;
        }
        break;
    }
    deferred_host.map_or(HeightDefiniteness::Indefinite, HeightDefiniteness::DeferredStretched)
}

#[inline]
fn is_indefinite_row_aspect_leaf(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    l: &LayoutRef<'_>,
) -> bool {
    l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
        && l.width().is_auto()
        && l.min_width().is_auto()
        && l.min_height().is_auto()
        && l.flex_basis().is_auto()
        && (l.height().is_auto() || l.height().is_percent())
        && !store.is_inline_context_root(id)
        && store.children(id).is_empty()
        && !layout_parent_is_column(store, top_layer, active_root, id)
}

/// Returns `(clear_in_pass1, deferred_stretch_host)` for `id`'s in-flow percentage height edges
/// (preserving `%` `max-height` on stretched flex-row items to match Taffy's `stretch_max_cross`)
/// and indefinite-height flex-row `aspect-ratio` leaves.
pub(crate) fn child_pct_height_state(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    is_hoisted_overlay: bool,
) -> (bool, Option<NodeId>) {
    if is_hoisted_overlay {
        return (false, None);
    }
    let Some(l) = store.try_row::<Layout>(id) else {
        return (false, None);
    };
    if matches!(l.position(), Position::Absolute | Position::Fixed) {
        return (false, None);
    }
    let clear_max_h =
        l.max_height().is_percent() && !is_stretched_row_item(store, top_layer, active_root, id);
    let has_pct_h = l.height().is_percent()
        || l.min_height().is_percent()
        || clear_max_h
        || (l.flex_basis().is_percent() && layout_parent_is_column(store, top_layer, active_root, id));
    let indef_row_ar = is_indefinite_row_aspect_leaf(store, top_layer, active_root, id, &l);
    if !has_pct_h && !indef_row_ar {
        return (false, None);
    }
    match parent_height_definiteness(store, top_layer, active_root, id) {
        HeightDefiniteness::Definite => (false, None),
        HeightDefiniteness::Indefinite => (true, None),
        HeightDefiniteness::DeferredStretched(host) => {
            if has_pct_h { (true, Some(host)) } else { (false, None) }
        }
    }
}

/// Clears indefinite or Pass-1-deferred percentage height/min-height/max-height/column-basis on
/// `props`/`ext` to `auto` so Yoga matches Taffy (preserving `%` `max-height` on stretched
/// flex-row items), and disables speculative `aspect-ratio` cross-to-main transfer on empty
/// leaves inside indefinite-height flex rows, returning `(cleared, deferred_stretch_host)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_indefinite_pct_height(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    hoisted_overlay: bool,
    allow_deferred_pct: bool,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) -> (bool, Option<NodeId>) {
    if hoisted_overlay || ext.position_mode == 1 {
        return (false, None);
    }
    let is_col = layout_parent_is_column(store, top_layer, active_root, id);
    let clear_max_h =
        props.max_height_tag == 2 && !is_stretched_row_item(store, top_layer, active_root, id);
    let col_basis = ext.flex_basis_tag == 2 && is_col;
    let has_pct_h = props.height_tag == 2 || props.min_height_tag == 2 || clear_max_h || col_basis;
    let indef_row_ar = !is_col
        && ext.has_aspect_ratio != 0
        && props.width_tag == 0
        && props.min_width_tag == 0
        && props.min_height_tag == 0
        && ext.flex_basis_tag == 0
        && (props.height_tag == 0 || props.height_tag == 2)
        && !store.is_inline_context_root(id)
        && store.children(id).is_empty();
    if !has_pct_h && !indef_row_ar {
        return (false, None);
    }
    let host = match parent_height_definiteness(store, top_layer, active_root, id) {
        HeightDefiniteness::Definite => return (false, None),
        HeightDefiniteness::Indefinite => None,
        HeightDefiniteness::DeferredStretched(host) => {
            if !has_pct_h {
                return (false, None);
            }
            if allow_deferred_pct {
                return (false, Some(host));
            }
            Some(host)
        }
    };
    let cleared_pct_height = props.height_tag == 2;
    if props.height_tag == 2 { (props.height_tag, props.height_val) = (0, 0.0); }
    if props.min_height_tag == 2 { (props.min_height_tag, props.min_height_val) = (0, 0.0); }
    if clear_max_h { (props.max_height_tag, props.max_height_val) = (0, 0.0); }
    if col_basis { (ext.flex_basis_tag, ext.flex_basis_val) = (0, 0.0); }
    if host.is_none() && indef_row_ar {
        ext.has_aspect_ratio = 0;
    }
    if host.is_none() && cleared_pct_height && !is_col {
        let parent_stretch = layout_parent_of(store, top_layer, active_root, id)
            .and_then(|p| store.try_row::<Layout>(p))
            .map_or(AlignItems::Stretch, |pl| pl.align_items())
            == AlignItems::Stretch;
        // CSS Flexbox §9.4: `align-self: stretch` only applies when computed `height` is `auto`,
        // not when `height: <percentage>` behaves as `auto` against an indefinite parent.
        if ext.align_self == 1 || (ext.align_self == 0 && parent_stretch) {
            ext.align_self = 2;
        }
    }
    (true, host)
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
        let mut pending: Vec<(usize, NodeId, NodeId)> = Vec::new();
        for (&cid, entry) in &self.nodes {
            if entry.committed_hidden || entry.is_display_none {
                continue;
            }
            if let Some(host) = entry.deferred_stretch_host {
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
        if pending.is_empty() {
            return;
        }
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
                    self.sync_node_props_deferred(store, cid, true);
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
                    self.sync_node_props_deferred(store, cid, false);
                }
            }
            i = j;
        }
    }
    /// CSS containing-block content-box width via shared [`StyleCascade::containing_block_content_width`].
    pub(crate) fn containing_block_width_laid_out(
        &self, store: &NodeStore, id: NodeId, fallback_w: f32, interaction: Option<&InteractionTracker>,
    ) -> f32 {
        let cascade = nativeview_layout::StyleCascade {
            responsive: &nativeview_layout::NoResponsivePatches, interaction, inert: None,
        };
        cascade.containing_block_content_width(store, id, fallback_w, |p| {
            self.nodes.get(&p).and_then(|e| {
                // SAFETY: `e.yg_node` is a live owned Yoga node after `calculate_layout`.
                let pr = unsafe { nv_yg_node_get_layout_rect(e.yg_node) };
                (pr.width.is_finite() && pr.width >= 0.0).then_some(pr.width)
            }).or_else(|| self.computed_rects.get(&p).map(|r| r.width))
        })
    }

    /// Pre-layout estimate of CSS containing-block content-box width.
    pub(crate) fn containing_block_width_estimate(
        &self, store: &NodeStore, id: NodeId, fallback_w: f32, interaction: Option<&InteractionTracker>,
    ) -> f32 {
        let cascade = nativeview_layout::StyleCascade {
            responsive: &nativeview_layout::NoResponsivePatches, interaction, inert: None,
        };
        cascade.containing_block_content_width(store, id, fallback_w, |p| {
            self.computed_rects.get(&p).map(|r| r.width).filter(|w| w.is_finite() && *w >= 0.0)
                .or_else(|| store.try_row::<Layout>(p).map(|l| l.width())
                    .filter(|w| w.is_points() && w.value().is_finite()).map(|w| w.value().max(0.0)))
                .or_else(|| (p == self.active_root && fallback_w.is_finite() && fallback_w >= 0.0).then_some(fallback_w))
        })
    }
}
