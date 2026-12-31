//! CSS Sizing Level 3 §5.2.1 / Flexbox §9.8 width definiteness and top-down settled-width
//! convergence for [`YogaLayoutEngine`].
//!
//! Yoga's `computeFlexBasisForChild` passes a finite `ownerWidth` even under
//! `SizingMode::FitContent` (auto-width out-of-flow boxes, unstretched column items, auto-basis
//! row items), leaking the outer containing block's width into `%`-width descendants and leaving
//! stretched `aspect-ratio` / `flex-grow` / replaced items at height `0` during measurement.
//! Pass 1 clears deferred `%` horizontal dimensions so each fit-content host settles its true
//! content width; top-down depth-ordered passes then lock each depth level's settled hosts and
//! restore their direct deferred descendants (allocating zero bytes in steady state).

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::responsive::style::ResolvedResponsiveStyle;
use nativeview_layout::{MAX_TREE_DEPTH, is_ancestor_of, sanitize_scale_factor};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{AlignItems, AlignSelf, FlexDirection, FlexWrap, Layout, Position};

use crate::ffi::{
    NvYogaLayoutExt, NvYogaLayoutProps, YGNodeRef, nv_yg_config_set_point_scale_factor,
    nv_yg_node_calculate_layout, nv_yg_node_get_layout_rect, nv_yg_node_set_fixed_size,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;
use crate::responsive::calc_len_uses_percent;
use crate::sizing::{layout_parent_is_column, layout_parent_of};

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
fn has_min_max_definite_width(l: &nativeview_tables::tables::LayoutRef<'_>) -> bool {
    let (min_w, max_w) = (l.min_width(), l.max_width());
    min_w.is_points()
        && max_w.is_points()
        && min_w.value().is_finite()
        && max_w.value().is_finite()
        && max_w.value() <= min_w.value()
}

#[inline]
fn node_depth(store: &NodeStore, id: NodeId) -> usize {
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
pub(crate) fn is_stretched_col_item(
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
        matches!(l.position(), Position::Absolute | Position::Fixed)
            || !l.width().is_auto()
            || l.margin_left().is_auto()
            || l.margin_right().is_auto()
    }) {
        return false;
    }
    let Some(p) = layout_parent_of(store, top_layer, active_root, id) else {
        return false;
    };
    let p_layout = store.try_row::<Layout>(p);
    let p_dir = p_layout
        .as_ref()
        .map_or(FlexDirection::Column, |l| l.flex_direction());
    if !matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse) {
        return false;
    }
    let p_nowrap = p_layout
        .as_ref()
        .is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap);
    let p_align = p_layout
        .as_ref()
        .map_or(AlignItems::Stretch, |l| l.align_items());
    let self_align = layout
        .as_ref()
        .map_or(AlignSelf::Auto, |l| l.align_self());
    p_nowrap
        && (matches!(self_align, AlignSelf::Stretch)
            || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch))
}

/// Classifies the width definiteness of `id`'s layout parent chain.
pub(crate) fn parent_width_definiteness(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
) -> WidthDefiniteness {
    let Some(mut node) = layout_parent_of(store, top_layer, active_root, id) else {
        return WidthDefiniteness::Definite;
    };
    for _ in 0..=MAX_TREE_DEPTH {
        if node == active_root {
            return WidthDefiniteness::Definite;
        }
        let layout = store.try_row::<Layout>(node);
        let w = layout.as_ref().map_or(Length::AUTO, |l| l.width());
        if is_definite_non_pct_len(w)
            || layout.as_ref().is_some_and(has_min_max_definite_width)
        {
            return WidthDefiniteness::Definite;
        }
        let pos = layout.as_ref().map_or(Position::Static, |l| l.position());
        let is_oof =
            matches!(pos, Position::Absolute | Position::Fixed) || top_layer.is_hoisted(node);
        if is_oof {
            let stretched = layout
                .as_ref()
                .is_some_and(|l| !l.inset_left().is_auto() && !l.inset_right().is_auto());
            return if w.is_percent() || stretched {
                WidthDefiniteness::Definite
            } else {
                WidthDefiniteness::DeferredFitContent(node)
            };
        }
        let Some(p) = layout_parent_of(store, top_layer, active_root, node) else {
            return WidthDefiniteness::Definite;
        };
        if w.is_percent() {
            node = p;
            continue;
        }
        let p_layout = store.try_row::<Layout>(p);
        let p_dir = p_layout
            .as_ref()
            .map_or(FlexDirection::Column, |l| l.flex_direction());
        if matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse) {
            let p_nowrap = p_layout
                .as_ref()
                .is_none_or(|l| l.flex_wrap() == FlexWrap::NoWrap);
            let p_align = p_layout
                .as_ref()
                .map_or(AlignItems::Stretch, |l| l.align_items());
            let self_align = layout
                .as_ref()
                .map_or(AlignSelf::Auto, |l| l.align_self());
            let auto_margin = layout
                .as_ref()
                .is_some_and(|l| l.margin_left().is_auto() || l.margin_right().is_auto());
            let stretched = !auto_margin
                && (matches!(self_align, AlignSelf::Stretch)
                    || (self_align == AlignSelf::Auto && p_align == AlignItems::Stretch));
            if p_nowrap && stretched {
                node = p;
                continue;
            }
            return WidthDefiniteness::DeferredFitContent(node);
        }
        let basis = layout.as_ref().map_or(Length::AUTO, |l| l.flex_basis());
        if is_definite_non_pct_len(basis) {
            return WidthDefiniteness::Definite;
        }
        if layout.as_ref().is_some_and(|l| l.flex_grow() > 0.0) || basis.is_percent() {
            node = p;
            continue;
        }
        return WidthDefiniteness::DeferredFitContent(node);
    }
    WidthDefiniteness::Definite
}

#[inline]
fn has_calc_pct_horizontal(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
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
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    is_hoisted_overlay: bool,
    hook_mask: u128,
) -> (bool, Option<NodeId>) {
    if is_hoisted_overlay {
        return (false, None);
    }
    let layout = store.try_row::<Layout>(id);
    if layout
        .as_ref()
        .is_some_and(|l| matches!(l.position(), Position::Absolute | Position::Fixed))
    {
        return (false, None);
    }
    let is_row_child = !layout_parent_is_column(store, top_layer, active_root, id);
    let has_hook = hook_mask != 0
        && !store.is_inline_context_root(id)
        && (store.node_tables(id).raw() & hook_mask) != 0;
    let (has_pct_w, width_dep_ar) = if let Some(ref l) = layout {
        let row_basis = l.flex_basis().is_percent() && is_row_child;
        let has_pct_w = l.width().is_percent()
            || l.min_width().is_percent()
            || l.max_width().is_percent()
            || row_basis
            || has_calc_pct_horizontal(store, l, None, is_row_child);
        let has_ar = l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0);
        let stretched = !has_pct_w
            && l.width().is_auto()
            && l.height().is_auto()
            && (has_ar || has_hook)
            && is_stretched_col_item(store, top_layer, active_root, id);
        let row_grow = !has_pct_w
            && l.width().is_auto()
            && l.height().is_auto()
            && l.flex_grow() > 0.0
            && (has_ar || has_hook)
            && is_row_child;
        (has_pct_w, stretched || row_grow)
    } else {
        let stretched = has_hook && is_stretched_col_item(store, top_layer, active_root, id);
        (false, stretched)
    };
    if !has_pct_w && !width_dep_ar {
        return (false, None);
    }
    match parent_width_definiteness(store, top_layer, active_root, id) {
        WidthDefiniteness::Definite => (false, None),
        WidthDefiniteness::DeferredFitContent(host) => (has_pct_w, Some(host)),
    }
}

/// Clears Pass-1-deferred percentage horizontal dimensions under a fit-content host so Yoga's
/// `FitContent` measurement does not leak the outer width, returning
/// `(cleared, deferred_host, has_pct_calc)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_deferred_fit_content_width(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    layout: Option<&nativeview_tables::tables::LayoutRef<'_>>,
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
    let is_row_child = !layout_parent_is_column(store, top_layer, active_root, id);
    let row_basis = ext.flex_basis_tag == 2 && is_row_child;
    let has_calc_pct = layout
        .is_some_and(|l| has_calc_pct_horizontal(store, l, resolved, is_row_child));
    let has_pct_w = props.width_tag == 2
        || props.min_width_tag == 2
        || props.max_width_tag == 2
        || row_basis
        || has_calc_pct;
    let has_hook = hook_mask != 0
        && !store.is_inline_context_root(id)
        && (store.node_tables(id).raw() & hook_mask) != 0;
    let width_dep_ar = !has_pct_w
        && props.width_tag == 0
        && props.height_tag == 0
        && (ext.has_aspect_ratio != 0 || has_hook)
        && (is_stretched_col_item(store, top_layer, active_root, id)
            || (is_row_child && props.flex_grow > 0.0));
    if !has_pct_w && !width_dep_ar {
        return (false, None, false);
    }
    let WidthDefiniteness::DeferredFitContent(host) =
        parent_width_definiteness(store, top_layer, active_root, id)
    else {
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

impl YogaLayoutEngine {
    /// Runs one Yoga root layout pass, followed by top-down settled-width convergence passes when
    /// any live node defers a percentage/`calc(%)` width or stretched/grown `aspect-ratio` under
    /// a fit-content container.
    pub(crate) fn run_yoga_layout_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        self.invoke_yoga_root_pass(store, root_yg, viewport, scale);
        if self.deferred_width_count > 0 {
            self.run_deferred_width_pass(store, root_yg, viewport, scale, interaction);
        }
    }

    #[inline]
    fn invoke_yoga_root_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
    ) {
        let _scope = ActiveYogaMeasureScope::enter(
            store,
            &self.paragraphs,
            &*self.text_measurer,
            &self.measure_hooks,
            &self.resolved_text,
            &self.indef_row_leaves,
            &self.measurer_panicked,
        );
        // SAFETY: `self.config` and `root_yg` are live owned Yoga handles; `_scope` stays live.
        unsafe {
            nv_yg_config_set_point_scale_factor(self.config, scale);
            nv_yg_node_set_fixed_size(root_yg, viewport.width, viewport.height);
            nv_yg_node_calculate_layout(root_yg, viewport.width, viewport.height);
        }
    }

    #[inline]
    fn invoke_yoga_subtree_pass(
        &mut self,
        store: &NodeStore,
        yg: YGNodeRef,
        width: f32,
        height: Option<f32>,
        viewport: Viewport,
    ) {
        let _scope = ActiveYogaMeasureScope::enter(
            store,
            &self.paragraphs,
            &*self.text_measurer,
            &self.measure_hooks,
            &self.resolved_text,
            &self.indef_row_leaves,
            &self.measurer_panicked,
        );
        let scale = sanitize_scale_factor(viewport.scale_factor);
        // SAFETY: `self.config` and `yg` are live owned Yoga handles; `_scope` stays live.
        unsafe {
            nv_yg_config_set_point_scale_factor(self.config, scale);
            nv_yg_node_calculate_layout(yg, width, height.unwrap_or(f32::NAN));
        }
    }

    /// Runs top-down depth-ordered convergence over sorted `(depth, host, cid)` entries in
    /// `pending`, invoking `run_pass` once per distinct depth level, appending every locked host
    /// into `touched_hosts`.
    fn converge_deferred_width_levels(
        &mut self,
        store: &NodeStore,
        pending: &[(usize, NodeId, NodeId)],
        level_hosts: &mut Vec<(NodeId, f32)>,
        touched_hosts: &mut Vec<NodeId>,
        interaction: Option<&InteractionTracker>,
        mut run_pass: impl FnMut(&mut Self),
    ) {
        let mut i = 0;
        while i < pending.len() {
            let depth = pending[i].0;
            let mut j = i;
            level_hosts.clear();
            while j < pending.len() && pending[j].0 == depth {
                let host = pending[j].1;
                if !level_hosts.iter().any(|&(h, _)| h == host)
                    && let Some(he) = self.nodes.get(&host)
                {
                    // SAFETY: `he.yg_node` is a live owned Yoga node laid out in the prior pass.
                    let rect = unsafe { nv_yg_node_get_layout_rect(he.yg_node) };
                    if rect.width.is_finite() && rect.width >= 0.0 {
                        level_hosts.push((host, rect.width));
                    }
                }
                j += 1;
            }
            for &(host, settled_w) in level_hosts.iter() {
                let _ = self.sync_node_props_with_deferred(
                    store,
                    host,
                    None,
                    None,
                    Some((Some(settled_w), None, true)),
                    interaction,
                );
                touched_hosts.push(host);
            }
            for &(_, _, cid) in &pending[i..j] {
                let _ = self.sync_node_props_with_deferred(
                    store,
                    cid,
                    None,
                    Some(true),
                    None,
                    interaction,
                );
            }
            run_pass(self);
            i = j;
        }
    }

    /// Top-down depth-ordered convergence for fit-content hosts: each depth level locks its
    /// settled hosts (preserving any deferred props restored at outer levels), restores only that
    /// level's direct deferred children, and runs one Yoga root pass. Reuses `ph_scratch` for
    /// zero steady-state heap allocations.
    fn run_deferred_width_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        pending.clear();
        touched_hosts.clear();
        for (&cid, entry) in &self.nodes {
            if entry.is_display_none || !store.is_live(cid) {
                continue;
            }
            let Some(host) = entry.deferred_width_host else {
                continue;
            };
            if !store.is_live(host) || self.nodes.get(&host).is_none_or(|e| e.is_display_none) {
                continue;
            }
            pending.push((node_depth(store, host), host, cid));
        }
        if !pending.is_empty() {
            pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            self.converge_deferred_width_levels(
                store,
                &pending,
                &mut level_hosts,
                &mut touched_hosts,
                interaction,
                |eng| eng.invoke_yoga_root_pass(store, root_yg, viewport, scale),
            );
            for &(_, _, cid) in &pending {
                let _ = self.sync_node_props_with_deferred(
                    store, cid, None, Some(false), None, interaction,
                );
            }
            for &host in &touched_hosts {
                let _ = self.sync_node_props_with_deferred(store, host, None, None, None, interaction);
            }
        }
        self.ph_scratch.dw_pending = pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
    }

    /// Runs a localized Yoga subtree layout on `id` at `(width, height)`, restoring deferred-width
    /// descendants whose host is `id` or an ancestor of `id` before Pass 1 and converging nested
    /// fit-content hosts strictly inside `id`'s subtree top-down by depth (preserving
    /// `active_deferred_h` and `interaction`, zero steady-state allocations).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn calculate_subtree_with_deferred_widths(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        yg: YGNodeRef,
        width: f32,
        height: Option<f32>,
        clear_min_max: bool,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> (f32, f32) {
        let mut stack = core::mem::take(&mut self.ph_scratch.dw_subtree_stack);
        let mut direct_children = core::mem::take(&mut self.ph_scratch.dw_direct_children);
        let mut nested_pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        stack.clear();
        direct_children.clear();
        nested_pending.clear();
        touched_hosts.clear();

        if self.deferred_width_count > 0 {
            for &c in store.children(id) {
                stack.push(c);
            }
            while let Some(cid) = stack.pop() {
                if !store.is_live(cid) || store.is_inline(cid) || self.top_layer.is_hoisted(cid) {
                    continue;
                }
                let Some(entry) = self.nodes.get(&cid) else {
                    continue;
                };
                if entry.is_display_none {
                    continue;
                }
                if let Some(host) = entry.deferred_width_host
                    && store.is_live(host)
                    && self.nodes.get(&host).is_some_and(|e| !e.is_display_none)
                {
                    if host != id && is_ancestor_of(store, id, host) {
                        nested_pending.push((node_depth(store, host), host, cid));
                    } else {
                        direct_children.push(cid);
                    }
                }
                if !store.is_inline_context_root(cid) {
                    for &gc in store.children(cid) {
                        stack.push(gc);
                    }
                }
            }
        }

        let prev_calc_override = self.calc_override_width.replace((id, width));
        let _ = self.sync_node_props_with_deferred(
            store, id, None, None, Some((Some(width), height, clear_min_max)), interaction,
        );
        for &cid in &direct_children {
            let _ = self.sync_node_props_with_deferred(
                store, cid, None, Some(true), None, interaction,
            );
        }
        self.invoke_yoga_subtree_pass(store, yg, width, height, viewport);

        if !nested_pending.is_empty() {
            nested_pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            self.converge_deferred_width_levels(
                store,
                &nested_pending,
                &mut level_hosts,
                &mut touched_hosts,
                interaction,
                |eng| eng.invoke_yoga_subtree_pass(store, yg, width, height, viewport),
            );
        }

        // SAFETY: `yg` is a live owned Yoga node after `calculate_layout`.
        let raw = unsafe { nv_yg_node_get_layout_rect(yg) };
        self.calc_override_width = prev_calc_override;

        for &(_, _, cid) in &nested_pending {
            let _ = self.sync_node_props_with_deferred(
                store, cid, None, Some(false), None, interaction,
            );
        }
        for &cid in &direct_children {
            let _ = self.sync_node_props_with_deferred(
                store, cid, None, Some(false), None, interaction,
            );
        }
        for &host in &touched_hosts {
            let _ = self.sync_node_props_with_deferred(store, host, None, None, None, interaction);
        }

        self.ph_scratch.dw_subtree_stack = stack;
        self.ph_scratch.dw_direct_children = direct_children;
        self.ph_scratch.dw_pending = nested_pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
        (raw.width, raw.height)
    }
}
