//! CSS Sizing Level 3 §5.2.1 / Flexbox §9.8 width definiteness and two-pass settled-width
//! resolution for [`YogaLayoutEngine`].
//!
//! Yoga's `computeFlexBasisForChild` passes a finite `ownerWidth` even under
//! `SizingMode::FitContent` (auto-width out-of-flow boxes, unstretched column items, auto-basis
//! row items), leaking the outer containing block's width into `%`-width descendants and leaving
//! stretched `aspect-ratio` items at height `0` during measurement. Pass 1 clears deferred `%`
//! widths so each fit-content host settles its true content width; Pass 2 locks those settled
//! widths and restores `%` widths in one root layout pass so every descendant resolves against
//! the settled inner width.

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{AlignItems, AlignSelf, FlexDirection, FlexWrap, Layout, Position};

use crate::ffi::{
    NvYogaLayoutExt, NvYogaLayoutProps, YGNodeRef, nv_yg_config_set_point_scale_factor,
    nv_yg_node_calculate_layout, nv_yg_node_get_layout_rect, nv_yg_node_set_fixed_size,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;
use crate::sizing::{layout_parent_is_column, layout_parent_of};

/// Width-definiteness classification of a node's layout parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WidthDefiniteness {
    /// Parent width is directly definite before Pass 1 (single-pass Yoga matches Chrome/Taffy).
    Definite,
    /// Parent width is auto-sized (fit-content) on `host`, so Pass 1 clears `%` widths to `auto`
    /// and Pass 2 re-runs Yoga with `host`'s width locked to its settled Pass-1 width.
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

/// Returns `(clear_in_pass1, deferred_width_host)` for `id`'s in-flow percentage horizontal edges
/// or stretched auto-width `aspect-ratio` sizing inside a fit-content container.
pub(crate) fn child_pct_width_state(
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
    let row_basis =
        l.flex_basis().is_percent() && !layout_parent_is_column(store, top_layer, active_root, id);
    let has_pct_w =
        l.width().is_percent() || l.min_width().is_percent() || l.max_width().is_percent() || row_basis;
    let stretched_ar = !has_pct_w
        && l.width().is_auto()
        && l.height().is_auto()
        && l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
        && is_stretched_col_item(store, top_layer, active_root, id);
    if !has_pct_w && !stretched_ar {
        return (false, None);
    }
    match parent_width_definiteness(store, top_layer, active_root, id) {
        WidthDefiniteness::Definite => (false, None),
        WidthDefiniteness::DeferredFitContent(host) => (has_pct_w, Some(host)),
    }
}

/// Clears Pass-1-deferred percentage horizontal dimensions under a fit-content host so Yoga's
/// `FitContent` measurement does not leak the outer width, returning `(cleared, deferred_host)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_deferred_fit_content_width(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    active_root: NodeId,
    id: NodeId,
    hoisted_overlay: bool,
    allow_deferred_w: bool,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) -> (bool, Option<NodeId>) {
    if hoisted_overlay || ext.position_mode == 1 {
        return (false, None);
    }
    let row_basis =
        ext.flex_basis_tag == 2 && !layout_parent_is_column(store, top_layer, active_root, id);
    let has_pct_w =
        props.width_tag == 2 || props.min_width_tag == 2 || props.max_width_tag == 2 || row_basis;
    let stretched_ar = !has_pct_w
        && props.width_tag == 0
        && props.height_tag == 0
        && ext.has_aspect_ratio != 0
        && is_stretched_col_item(store, top_layer, active_root, id);
    if !has_pct_w && !stretched_ar {
        return (false, None);
    }
    let WidthDefiniteness::DeferredFitContent(host) =
        parent_width_definiteness(store, top_layer, active_root, id)
    else {
        return (false, None);
    };
    if allow_deferred_w {
        return (false, Some(host));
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
    (has_pct_w, Some(host))
}

impl YogaLayoutEngine {
    /// Runs one Yoga root layout pass, followed by a settled-width Pass 2 when any live node
    /// defers a percentage width or stretched `aspect-ratio` under a fit-content container.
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
            &self.measurer_panicked,
        );
        // SAFETY: `self.config` and `root_yg` are live owned Yoga handles; `_scope` stays live.
        unsafe {
            nv_yg_config_set_point_scale_factor(self.config, scale);
            nv_yg_node_set_fixed_size(root_yg, viewport.width, viewport.height);
            nv_yg_node_calculate_layout(root_yg, viewport.width, viewport.height);
        }
    }

    /// Pass 2 for fit-content hosts: locks each host's Pass-1 settled width, restores deferred
    /// `%` widths on its descendants, runs one Yoga root pass, and restores Pass-1 props so
    /// subsequent passes always measure fresh content widths.
    fn run_deferred_width_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut hosts: Vec<(NodeId, f32)> = Vec::new();
        let mut children: Vec<NodeId> = Vec::new();
        for (&cid, entry) in &self.nodes {
            if entry.is_display_none || !store.is_live(cid) {
                continue;
            }
            let Some(host) = entry.deferred_width_host else {
                continue;
            };
            let Some(host_entry) = self.nodes.get(&host) else {
                continue;
            };
            if host_entry.is_display_none || !store.is_live(host) {
                continue;
            }
            children.push(cid);
            if !hosts.iter().any(|&(h, _)| h == host) {
                // SAFETY: `host_entry.yg_node` is a live owned Yoga node laid out in Pass 1.
                let rect = unsafe { nv_yg_node_get_layout_rect(host_entry.yg_node) };
                if rect.width.is_finite() && rect.width >= 0.0 {
                    hosts.push((host, rect.width));
                }
            }
        }
        if hosts.is_empty() {
            return;
        }
        for &(host, settled_w) in &hosts {
            self.sync_node_props_with_size_override_interaction(
                store,
                host,
                Some(settled_w),
                None,
                false,
                interaction,
            );
        }
        for &cid in &children {
            self.sync_node_props_deferred_width(store, cid, true, interaction);
        }
        self.invoke_yoga_root_pass(store, root_yg, viewport, scale);
        for &cid in &children {
            self.sync_node_props_deferred_width(store, cid, false, interaction);
        }
        for &(host, _) in &hosts {
            self.sync_node_props_with_interaction(store, host, 0, interaction);
        }
    }

    /// Collects live nodes whose `deferred_width_host` equals `host` so localized subtree
    /// measurements (`overlay_fit`, in-tree anchoring) resolve `%` widths at the host's new width.
    pub(crate) fn deferred_width_children_of(&self, store: &NodeStore, host: NodeId) -> Vec<NodeId> {
        if self.deferred_width_count == 0 {
            return Vec::new();
        }
        self.nodes
            .iter()
            .filter_map(|(&cid, entry)| {
                (!entry.is_display_none
                    && store.is_live(cid)
                    && entry.deferred_width_host == Some(host))
                .then_some(cid)
            })
            .collect()
    }
}
